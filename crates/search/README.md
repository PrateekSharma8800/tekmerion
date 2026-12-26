# search

Finds papers, checks them for retractions and pulls claims out of them.

- `Discovery`: arXiv and OpenAlex, with copies of a paper merged.
- `Crossref`: retracted, corrected, clear or not checked. `check_many` asks about up to 50 papers in one request. One that is missing from the answer is asked about alone.
- `extract`: claims whose quotes are found in the paper.
- `Researcher`: all three, behind the `Search` trait in `crates/agents`.

`OPENALEX_API_KEY` is optional. It raises the daily budget. Pass it to `Discovery::new`.
