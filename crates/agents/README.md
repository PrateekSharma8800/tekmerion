# agents

## Model helper

Make one `Models` and share it, so limits are counted in one place.

| Call | Model | Use it for |
|---|---|---|
| `generate(Tier::Lite, system, prompt)` | Gemini 3.5 Flash Lite | Small steps |
| `generate(Tier::Flash, system, prompt)` | Gemini 3.8 Flash | Final writing. 20 free requests a day |
| `generate_json(tier, system, prompt, schema)` | Either | JSON that follows a schema |
| `check(prompt)` | GPT-OSS 120B on Groq | One check |
| `check_many(instruction, items, answers)` | GPT-OSS 120B on Groq | Many checks, up to 10 in a request |

Put `GEMINI_API_KEY` and `GROQ_API_KEY` in `.env` in the repo root. Then, from the root:

```bash
cargo run -p agents --example ping   # one real call to each provider
cargo test -p agents                 # no keys or network needed
```

The limit counts are kept in memory, so a restart starts from zero.

## Known limit

The Skeptic compares claims for disagreements against the first 4,500 characters of the claim list only. In a long run, later claims are not compared.

- A claim too long for one Groq request is left unchecked, so the Writer does not use it.
- Daily counts reset 24 hours after the first request. The providers reset at a fixed hour.

## The claim record

`publish(&run, &record)` saves a finished run as a new report in `crates/server`'s `Store`, under the names Discovery,
Extractor, Skeptic and Analyst. `suggest_repairs` asks the Writer for new wording for each fallen line and saves it as a
suggestion; the line's own text never changes. Nothing checks that wording against the quotes, so it stays an offer for
the user to read.

## A second paper

`find_second` looks for another paper while a line still has only one, the lines on the heaviest paper first. A paper that backs the line or says otherwise is saved in the record with its quote, and nothing is linked: the user decides. One that does neither is not saved.

- At most 3 lines in one check, to spare the free daily quota. The next check starts with the lines that waited longest.
- A retracted paper, or one that repeats or counts the line's paper, is not offered. A paper with the same title, such as a preprint, is taken as a copy.
- A line with two papers where one repeats or counts the other has one.
- Papers that back the line and papers that say otherwise are listed apart. "Nothing found" is said when both are empty.
- For the user's own draft it needs `private_ai`, as the draft check does.

## Checking a draft

`check_draft` takes the lines and references of a pasted draft and saves a report of kind `draft`.

- For each line and each source it cites, Gemini picks the words in the paper that back the line. A quote that is not in the paper is dropped. The Skeptic then judges whether it backs the line.
- A paper listed twice is one source.
- No quote is shown as `not_supported`, and a quote that could not be matched as `unclear`. A paper that would not open is `could_not_open`. A paper longer than 60,000 characters with no quote found is `unclear`.
- The draft's words are never changed. `suggest_repairs` and crossing out work as for a written report.
- The caller says whether the providers don't train on the text (`private_ai`). If not, nothing is sent.
- The caller gives the lines and references (#31) and, through `Papers`, opens the papers. Called by `POST /api/reports/{report}/check` in `crates/app`.

Try it with made-up text: `cargo run -p agents --example draft`.
