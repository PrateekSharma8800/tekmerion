# Backend

Keeps the claim record in SQLite and serves it as JSON. The types and rules are in `crates/core/src/lib.rs`, and `crates/core/example-report.json` is a full report.

```sh
cargo run -p app   # only the backend
cargo start        # the backend and the website in web/
```

The program itself is in `crates/app`, which adds the routes for the agents. `cargo start` needs Node.js, and installs the website's packages the first time. It gives the website the backend's address in `TEKMERION_BACKEND`.

The backend runs on `http://127.0.0.1:4000` and saves to `tekmerion.db` in the folder you start it from. Set `TEKMERION_ADDR` and `TEKMERION_DB` to change that. Behind https, also set `TEKMERION_HTTPS=1`, so the sign-in cookie is never sent without it.

## Accounts

| Method and path | Body |
|---|---|
| `POST /api/account`: make an account, and sign in | `email`, `password` (10 to 200 characters) |
| `POST /api/session`: sign in | `email`, `password` |
| `GET /api/session`: who is signed in. `has_password` is `false` for someone who only uses Google | |
| `GET /api/session/google`: a link, not a call. Sends the browser to Google, and back signed in | |
| `DELETE /api/session`: sign out | |
| `PUT /api/account/password`: change it. Signs out everywhere else | `password`, `new_password` |
| `POST /api/account/forgot`: sends a link by email. Needs no session | `email` |
| `POST /api/account/reset`: set a new password with the key from the link, and sign in | `key`, `new_password` |
| `DELETE /api/account`: deletes the account and everything in it, for good | `password` |

Signing in sets a cookie that lasts 30 days. The browser sends it by itself, as long as the website passes `/api` on to the backend. Without it every other route answers 401.

- A report belongs to the user who made it. To anyone else it answers 404, the same as a report that doesn't exist.
- One check in `accounts.rs` covers every route with `{report}` in it, so a new route there is covered too.
- `store.create(...)` makes a report with no owner, which nobody can open over HTTP. For a user, call `store.create_for(&user, ...)`. Reports from before accounts have no owner either.
- `password` can be left out by someone without one, when they delete the account or set a password. Then they must have signed in within the last 10 minutes. Else the answer is 403, and the website sends them to Google again.
- After 10 wrong passwords an email has to wait 15 minutes.
- A deleted account stays in the backups for up to 7 days, like a deleted report. The website must say so.
- 60 new accounts an hour can be made, for everyone together. A mistake in the form doesn't count, but an email that is already taken does. A user can have 100 reports, and 5 MB for all of them: two of the longest drafts, or about 40 usual ones. Past that nothing new can be saved, but there is 1 MB more for work on what they have. Agents and the daily check are never stopped by it.
- `forgot` is in `crates/app`, which has the mail server. It always answers 202, so it doesn't tell who has an account. Without a mail server it answers 503.
- The link is `<website>/new-password#<key>`. It works once, for one hour. One user gets at most 3 in an hour.

### Signing in with Google

The button is a plain link to `/api/session/google`, so the page loads nothing from Google. When it works, the browser lands on `/`. When it doesn't, it lands on `/sign-in?google=` and one word, which the website must explain:

| Word | Means |
|---|---|
| `taken` | This email has an account with a password. Sign in with that |
| `cancelled` | They went back without choosing an account |
| `busy` | Too many new accounts this hour |
| `failed` | Anything else. Try again |

- We ask Google only for the email and its id for that person. We know them by the id, so a changed email still opens the same account.
- An account with a password is never joined to Google by its email. Nobody checks that email when the account is made, so someone else could be waiting in it.
- It needs three settings: `TEKMERION_GOOGLE_ID`, `TEKMERION_GOOGLE_SECRET` and `TEKMERION_URL`. Without them it answers 503.
- To make the first two: in the [Google Cloud console](https://console.cloud.google.com/auth/clients), add an OAuth client of type "Web application". Its redirect address is `<website>/api/session/google/done`, with exactly the address in `TEKMERION_URL`. Publish the app under "Audience", or only the test users you name can sign in.
- The code is in `crates/app/src/google.rs`, because this crate doesn't use the network.

**Still missing:** the website has no `/new-password` page yet, and nobody checks that a new account's email is really theirs.

## Routes

Every path below starts with `/api/reports`.

| Method and path | Body |
|---|---|
| `GET /`: the user's reports, newest first, with how many `lines` stand, fall, need a check and so on. `attention` is how many to look at first: also a line that still stands, if a paper it cites was retracted. `before` is the earlier version of a draft | |
| `POST /` | `kind` (`draft` or `question`), `title` |
| `GET /{report}` | |
| `GET /{report}?at={n}`: the report as it was after log row `n` | |
| `DELETE /{report}`: deletes the report for good | |
| `GET /{report}/log` | |
| `GET /{report}/proof` | SHA-256 hash chain over every log row (`algorithm`, `rows`, `root`) |
| `GET /{report}/saved-run`: the report and its log as one file | |
| `GET /{report}/standing`: what stands, falls, needs a check or was never checked | |
| `GET /{report}/leaning`: for each source, the lines that would fall or need a check without it. The heaviest source comes first | |
| `GET /{report}/changes`: what this draft changed since the one it replaces: new, changed, moved (`moved: true`, only the fewest lines that explain the new order) and missing lines and papers, and lines that stand differently now. Heavily rewritten lines are paired when they stand alone between the same matched neighbours or share most of their rarer words. `null` if it replaces none | |
| `PUT /{report}/share`: makes a link, or gives the one there is: `key`, `made_at`. `GET` shows it, or `null` | |
| `DELETE /{report}/share`: the link stops working at once | |
| `GET /{report}/comments`: what people with the link wrote, oldest first | |
| `DELETE /{report}/comments/{n}` | |
| `POST /{report}/sources` | `title`, and if known `authors`, `year`, `doi`, `url` |
| `PUT /{report}/sources/{id}/notice` | `notice`, `date` |
| `PUT /{report}/sources/{id}/includes` | `includes`: sources this one already counts |
| `PUT /{report}/sources/{id}/crossed-out` | `crossed_out` |
| `POST /{report}/claims` | `source_id`, `text`, `quote` |
| `PUT /{report}/claims/{id}/review` | `verdict`, `origin`, `disputed_by` |
| `POST /{report}/lines` | `text`, `claims`, `rests_on` |
| `PUT /{report}/lines/{id}/links` | `claims`, `rests_on` |
| `PUT /{report}/lines/{id}/suggestion` | `suggestion`, or `null` to remove it |
| `PUT /{report}/lines/{id}/dropped` | `dropped` |

`POST /api/saved-runs` takes such a file and opens it as a new report. `GET /health` answers `ok`.

Someone with the link needs no account. They send its key as `Authorization: Bearer <key>`:

| Method and path | Body |
|---|---|
| `GET /api/shared`: the `report`, its `standing` and its `comments` | |
| `POST /api/shared/comments`: comment on a line | `line`, `name`, `text` |

An error looks like `{ "error": "there is no claim c9" }`.

## Rules

- A line rests only on earlier lines, so links never go in a circle.
- A line stands only if a source that is left was reviewed as `supported`. Until then it is `not_checked`.
- A source that repeats or counts a crossed-out or retracted one doesn't hold a line up by itself.
- A claim with no quote can't be marked `supported`.
- An agent can't change a link the user set.
- `standing` is worked out each time from what is saved, so it is never out of date. The rule is in `crates/core/src/judge.rs`.
- A line's text never changes. A new wording is saved next to it as a suggestion.
- Every change adds a row to the log. The database refuses to edit those rows, and deletes them only together with the whole report.
- Deleting a report deletes the draft, the quotes, the log and what the agents saved while they worked on it, and overwrites the space they took in the file. A saved run that someone downloaded is theirs to delete. Backups keep it for up to 7 days.

## Sharing

- The link for the website is `<website>/shared#<key>`. What is after `#` is not sent to any server, so the page has to read it and put it in the header.
- The link shows the report as it is now, not the log, and not whose it is. Nothing can be changed with it.
- `name` is what they typed. Nobody checks who they are, so the page must not make it look verified.
- After `DELETE`, a new `PUT` makes a new key. The comments stay with the report until the user deletes them.
- Comments are not part of the record: they are not in the log or in a saved run. A report can have 200, and they count towards the owner's space.

## Saved runs

A saved run is one JSON file, so the demo works without internet. When it is opened, the report has `saved_run` set to the time it was saved. **Always show that on the page**, so nobody takes it for a live run.

To replay one, ask for `?at={n}` with each row number from the log. `saved_run` is set there too. The file has no keys in it, but it does have the user's text.

When a file is opened, every row of its log goes through the rules above again. The file is refused if a row, or the report, says anything else. That catches damaged files. It doesn't prove who made the file: someone can still write a false file that keeps every rule.

## For the agents

Agents run in the same program, so they call `Store` directly and give their name: `store.add_claim(&report, claim, Who::Agent("Extractor"))`. Anything that comes in over HTTP is logged as the user.

For a step that changes nothing, such as a search with no results, call `store.note(&report, Who::Agent("Discovery"), "Searched arXiv: 0 papers")`. It shows up in the log and in the saved run.

## Private drafts and AI

Nothing in this crate sends text to an AI. `crates/app` does, and it refuses a report with `kind: draft` unless `TEKMERION_PRIVATE_AI=1`. The draft check (#32) must ask the same. A draft may only go to a provider that doesn't train on it. Checked on 26 December 2026:

- **Gemini:** on the free tier, Google uses the text to improve its products and people may read it. On the paid tier it doesn't. Paid means that the key's Cloud project has an active billing account ([terms](https://ai.google.dev/gemini-api/terms)).
- **Groq:** may not train on what we send, on any tier. It can keep logs for up to 30 days, unless Zero Data Retention is turned on in its settings ([your data](https://console.groq.com/docs/your-data), [agreement](https://console.groq.com/docs/legal/services-agreement)).

## Why SQLite and not PostgreSQL

We stay on SQLite for the pilot.

- One program on one computer writes to it, and 10 students make far fewer changes than it can take.
- There is nothing else to install or run, so `cargo start` stays one command, and the finale works without internet.
- A backup is one file. `crates/app` makes one every day.

We move to PostgreSQL when we need more than one server, or when changes have to wait for each other. The tables are plain SQL, but the triggers, the times and the overwriting of deleted text would have to be done again.
