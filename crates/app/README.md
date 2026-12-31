# app

The program: the backend, the agents and the search together.

```sh
cargo run -p app   # only the backend
cargo start        # the backend and the website in web/
```

It needs `GEMINI_API_KEY` and `GROQ_API_KEY` in `.env`. Without them everything else still works, and a run stops with a message that says which key is missing.

## Runs

A run is work the agents do for a user. All of these need a session (see `crates/server/README.md`), and someone else's run answers 404.

| Method and path | Body |
|---|---|
| `POST /api/runs`: ask a question | `question` |
| `GET /api/runs`: the user's runs, newest first | |
| `GET /api/runs/{run}`: where it is, and what the agents have so far | |
| `PUT /api/runs/{run}/plan`: accept the plan, or an edited one | `plan`: 1 to 5 search tasks |
| `POST /api/runs/{run}/resume`: carry on, or try the failed step again | |
| `POST /api/runs/{run}/search-again`: new sources instead of the failed step | |
| `DELETE /api/runs/{run}`: stops it and deletes it. A report it wrote stays | |
| `POST /api/reports/{report}/repairs`: find new proof for the fallen lines | |
| `POST /api/reports/{report}/check`: check a saved draft against the papers it cites | |
| `POST /api/reports/{report}/sources/{source}/pdf`: check the lines that wait for one paper against the user's own PDF of it | a form with `file`, and `sure` |
| `POST /api/reports/{report}/second`: look for a second paper for the lines that have only one | |
| `GET /api/reports/{report}/included`: which papers may already count another one | |
| `GET /api/reports/{report}/sources/{source}/lookup`: papers that a reference without a DOI may be | |
| `PUT /api/reports/{report}/sources/{source}/doi`: the DOI that the user confirmed | `doi`, or `null` to take it away |

1. `POST /api/runs`. The Planner makes a plan, and the run waits with `state: needs_user`.
2. The user approves it with `PUT .../plan`. Ask for the run every few seconds to show progress. `run.state` has the step.
3. At `state: done`, `report` is the id of the report, which works like any other.
4. After a source is crossed out, `POST .../repairs`. The Writer first tries the claims already saved. If they aren't enough, the agents search for new papers. The new wording is saved as a suggestion, and the line itself never changes. `message` names the lines nothing was found for.
5. `POST .../second` searches for up to 3 lines, those on the heaviest paper first. Asking again goes on with the ones in `left`. When it is done, `found` on the run has the claims for each line, and `message` says the same in words. Nothing is linked: add a claim with `PUT .../lines/{id}/links`.

   ```json
   {"lines": [{"line": "l1", "backs": ["c2"], "against": []}], "left": ["l4"]}
   ```

| `state` | Means |
|---|---|
| `queued`, `working` | Ask again soon |
| `needs_user` | A plan to approve, or `message` says what went wrong and the user picks `resume` or `search-again` |
| `paused` | A limit or a missing key. `message` says which. `resume` carries on |
| `failed` | `message` says why. `resume` tries again |
| `done` | `report` is ready |

A paper that was found but not used stays in the report, with no claims. The reason is in the log.

## Two citations that are one

If a review already counted a study, a line that cites both rests on one thing. `GET /api/reports/{report}/included` reads the reference lists of the reviews in the report from Crossref. It uses no AI and changes nothing.

```json
{"suggestions": [{"source": "s4", "includes": "s3"}], "unchecked": [{"source": "s4", "why": "38 of its 155 references have no DOI"}]}
```

- A review can list a paper without counting it, so ask the user. If they say yes, send `PUT /api/reports/{report}/sources/s4/includes` with `includes`: what the source had, and `s3`.
- What the user already said is left out. Show `unchecked` too, so no suggestions doesn't read as "checked, all fine".

## Queue, limits and alerts

- Three jobs run at once, and the rest wait in order. A user has one at a time.
- A run is saved after every step. After a restart it carries on by itself.
- One report can use 1,000,000 AI tokens and one day 5,000,000, for all users together. `TEKMERION_REPORT_TOKENS` and `TEKMERION_DAY_TOKENS` change that. The day is in UTC. Deleting a run does not give back tokens to either budget. A request that is already on its way when a limit is reached still finishes.
- `TEKMERION_ALERT_URL` is a Slack or Discord webhook that hears about failures. The log and the alerts hold fixed words and a job's id, never a user's text or a key.
- `TEKMERION_WRITER=flash` writes with the better model, which has 20 free requests a day.
- Optional OpenAI-compatible fallbacks with per-route cooldowns (60s transient, 10m auth/quota) kick in when Gemini or Groq fails or hits a limit: `NVIDIA_API_KEY` (`NVIDIA_MODEL`), `OPENROUTER_API_KEY` (`OPENROUTER_MODEL`), and `LOCAL_LLM_URL` (`LOCAL_LLM_KEY`, `LOCAL_LLM_MODEL` — e.g. Ollama or `ekido-inference` `/v1/chat/completions`).

## Saving a draft

`POST /api/drafts/text` takes the text as the user pasted it, and saves it as a report. No AI reads it. It needs a session.

```json
{ "title": "Chapter 2", "text": "AI tutors can help [1, 2].\n\nReferences\n[1] Kestin et al. (2025). https://doi.org/10.1038/s41598-025-97652-6" }
```

- It reads numbered citations, `[1]`, `(1)` or `¹`, and author-year ones, `(Wang, 2025)`, with a list of references at the end. If it finds neither, the answer is 400 and says why.
- What the draft leaves open is said in the title of a source, and never guessed: "Reference 2 is not in the list", "Two references have the number 3", or "The list has no one reference for \"Smith, 2019\"".
- If one reference has two DOIs, such as a paper and its preprint, both are looked up. The second becomes a source of its own, and the two count each other. So if either was retracted, the line needs a look.
- Up to 500,000 characters.
- A new version of a saved draft can say so with `"replaces": "<id of the earlier one>"`. Both stay, and `GET /api/reports/{report}/changes` on the new one compares them. What the user crossed out in the earlier one is not carried over.

`POST /api/drafts/file` does the same for a Word (.docx) or PDF file of up to 10 MB. Send a form (`FormData` in the browser) with the field `file`, and if you want `title` and `replaces`. Without a title it gets the name of the file.

- The file is not kept, only the text of its lines and references.
- It is read in a process of its own, with at most 20 seconds and 300 MB of memory. So a file made to crash its reader can't stop the backend. The user gets a 400 that says to paste the text instead.
- A user can have one file read at a time, and two are read at once in all.

`POST /api/drafts` does the same for a draft that was already read:

```json
{
  "title": "Chapter 2",
  "lines": [{ "text": "AI tutors can help students learn [1, 2].", "cites": [0, 1] }],
  "references": [{ "title": "Kestin et al. (2025)", "doi": "10.1038/s41598-025-97652-6" }, { "title": "A book" }]
}
```

- `cites` are places in `references`, from 0. Two references with one DOI become one source.
- `other_dois` can hold more DOIs for a reference: `[{ "reference": 0, "doi": "10.1000/preprint" }]`.
- The lines start as `not_checked`, because nobody has looked whether the papers say so. A line that cites nothing is `no_source`.
- The papers are looked up in Crossref right after the answer, up to 50 in one request, and then once a day like any other report. 117 papers took 17 seconds.
- Up to 1,000 lines and 300 references. If one thing in it is wrong, nothing is saved.

## A reference without a DOI

Without a DOI nobody can ask whether a paper was retracted, so its `notice` stays `not_checked`. `GET /api/reports/{report}/sources/{source}/lookup` looks for it in Crossref. It uses no AI and changes nothing.

```json
{
  "found": [{ "doi": "10.1057/s41599-025-04787-y", "title": "The effect of ChatGPT on …", "authors": ["Wang", "Fan"], "year": 2025, "journal": "Humanities and Social Sciences Communications", "notice": "retracted" }],
  "why": null
}
```

- **Ask the user: is this the same paper?** If they say yes, send its `doi` with `PUT /api/reports/{report}/sources/{source}/doi`. The answer is the source, already checked for a retraction. If Crossref doesn't answer then, `notice` stays `not_checked` and the daily check asks again.
- `found` has at most 3 papers, best first. Only a paper with the same whole title, first author and year (one year off is fine) is in it. A preprint and the paper in a journal can both be there.
- `found` empty and `why` `null` means that no paper matched. That doesn't make the reference wrong: many books, theses and reports are not in Crossref. The user can still send a DOI they know.
- If nobody could look, `why` says so.
- Only that one reference goes to Crossref, up to 400 characters, never a line of the draft. Ask for one reference at a time, when the user wants it. An answer takes 1 to 5 seconds.
- A wrong DOI can be changed or taken away until the paper was read.

## Checking a draft against its papers

`POST /api/reports/{report}/check` starts a run on a saved draft. It opens every paper the draft cites, looks for the exact words that back each line, and a second model checks them. The answers go into the same report, so what the user crossed out or dropped stays.

- **It needs `TEKMERION_PRIVATE_AI=1`.** Without it the answer is 400, and nothing goes to an AI.
- While it works, `message` says how many papers were read. At the end it says how many citations couldn't be checked. It never says that all is well.
- It saves after every 5 papers. After a limit or a restart, `resume` goes on with what is left. The user can also start it again later: only what is still open is read.
- "The paper doesn't say this" is said only when the whole paper was read. If only the abstract was free, the line stays `not_checked`.
- Only the DOI and the link of a paper go to the libraries (OpenAlex, PubMed Central, arXiv) and to the publisher. The draft's words go only to the two AI providers.

## Adding a PDF of a paper we couldn't open

When a line is still `not_checked` after a check, the user may have the paper. `POST /api/reports/{report}/sources/{source}/pdf` takes it as a form (`FormData` in the browser) with the field `file`, up to 10 MB. It starts a run of kind `pdf`, which checks only the lines that wait for that paper. At the end `message` names them: "The PDF backs l1. The PDF doesn't back l2. Still couldn't check l4."

- **409 means that the file doesn't look like the cited paper.** Neither its DOI nor most of the words in the reference are on its first pages. Nothing was sent or saved. Ask the user, and if they say it is the right one, send the same form again with `sure` = `true`.
- "The PDF doesn't back" is said only if the file has a reference list, as a whole paper does. Otherwise it may be only the first pages, and the line stays `not_checked`.
- The log says that the words came from a PDF that the user added.
- The PDF is not kept, and is used for this report only. If the run stops, because of a limit or a restart, `resume` answers 400 and the user adds the file again.
- Its text goes to the two AI providers, so this needs `TEKMERION_PRIVATE_AI=1` too. No library or publisher is asked.
- It is read in a process of its own, like a draft. A scan without text gets a 400.

## Checking again after a report is done

At startup and once a day after that, every paper with a DOI, in every saved report, is looked up in Crossref again. What it finds goes into the report, so the lines change as they do after any retraction. If Crossref can't be reached at all, it tries again every hour. A paper that got no answer, because Crossref was down or the program stopped, is also asked about again every hour, not only the next day.

When a paper was retracted, its user gets one email. It names the lines that no longer stand. The same retraction is never mailed twice. For a private draft the email has only the line numbers, because an email passes through other companies.

| Method and path | Body |
|---|---|
| `GET /api/news`: retractions found after the user's reports were made | |
| `GET /api/mail`, `PUT /api/mail`: whether the user gets these emails | `on` |
| `GET /api/mail/off?key=`: the link in the email, a page with one button | |
| `POST /api/mail/off?key=`: turns them off without signing in | |

Emails need three settings. Without them the check still runs, and the news is only on the website. Nobody can get a link for a forgotten password either.

| Setting | Example |
|---|---|
| `TEKMERION_SMTP` | `smtps://user:password@smtp.example.com`. It is a secret, so it goes in `.env` |
| `TEKMERION_MAIL_FROM` | `Tekmerion <hello@example.com>` |
| `TEKMERION_URL` | The website's address, for the links |

A saved run is a copy of the past, so it is not checked again.

## Backups

- Once a day the whole database is copied to `backups/tekmerion-<day>.db`, and checked. Only today and the six previous UTC days are kept. Cleanup runs hourly once today's copy is in place. A failure goes to the alerts.
- They hold everyone's drafts, so only the user who runs the program can read them. Git ignores them.
- **They are on the same disk.** Point `TEKMERION_BACKUPS` to another disk before real users come.
- A deleted report stays in the backups for up to 7 days. The website must say so where a user deletes one.

To put one back, stop the program and run this. What was there is kept under a new name.

```sh
cargo run -p app -- --restore backups/tekmerion-2026-12-26.db
```

A report that was deleted after that day comes back too, so delete it again.

## Online

`Dockerfile` builds the program for a host. GitHub builds it on every pull request, and checks that a report is still there after a restart.

`.railway/railway.ts` has the settings for Railway, in Singapore. After a merge that changes the backend, put it online with `npx @railway/cli redeploy --service backend --from-source`. It would happen by itself if the Railway app on GitHub could see this repo.

To change the settings, sign in with `npx @railway/cli login` and link the project. Then run `npm ci` in `.railway`, look at `npx @railway/cli config plan`, and run `config apply`. **Stop if the plan destroys the volume.** It holds every account and report.

| Setting | On the host |
|---|---|
| A disk at `/data` | Needed. The database and the backups are there, and without it every new version starts empty |
| `PORT` | `4000`, so the host knows where to ask |
| `RAILWAY_RUN_UID` | `0`. Railway's disks belong to root |
| `TEKMERION_DB_MB` | How big the database may get. Seven backups are on the same disk, so use a tenth of it: `50` for 500 MB |
| `GEMINI_API_KEY`, `GROQ_API_KEY`, `OPENALEX_API_KEY` | From `.env`. Set them on the host, never in the repo |
| `TEKMERION_GOOGLE_ID`, `TEKMERION_GOOGLE_SECRET`, `TEKMERION_URL` | For signing in with Google. `crates/server/README.md` says how to get them |

The website finds the backend through `TEKMERION_BACKEND`, set on Vercel, such as `https://example.up.railway.app`. It is read when the website is built, so build it again after a change.

Run only one copy. SQLite, the queue and the limits all live in one program.

If a host lets the program sleep when nobody uses it, the daily backup and the daily check for retractions wait until it is awake.

## Private drafts

The agents don't touch a report with `kind: draft` unless `TEKMERION_PRIVATE_AI=1`. Set that only when the Gemini key belongs to a project with billing turned on. `crates/server/README.md` says why. Even then, the words of a fallen line go to OpenAlex and arXiv as a search.

## Known gaps

- If the program stops in the second between publishing a finished report and marking the job done, recovery can publish a duplicate copy.
- Search keeps nothing from a step that was cut off, so that step costs its tokens again.
