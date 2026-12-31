# search

Finds papers, checks them for retractions and pulls claims out of them.

- `Discovery`: arXiv and OpenAlex, with copies of a paper merged.
- `Crossref`: retracted, notice, concern, corrected, clear or not checked. `check_many` asks about up to 50 papers in one request. One that is missing from the answer is asked about alone.
- `extract`: claims whose quotes are found in the paper.
- `Researcher`: all three, behind the `Search` trait in `crates/agents`, falling back to `Library::open` (PMC, OpenAlex OA PDF copies, arXiv HTML, abstract) when direct links do not open.
- `draft` recognizes English, Hindi, Spanish, Portuguese and Indonesian reference headings, including numbered sections. It keeps wrapped author lists together and can match author-year citations to numbered entries with initialled authors and a parenthesized year. Ambiguous matches stay in `unmatched`.
- `draft_file`: reads `.docx` and `.pdf` drafts. In a PDF, a header or footer that repeats on at least 3 pages is left out, and so are page numbers that go up (`Page 1`, `12`, `3 of 20`). A row with a citation, a DOI or the start of a reference always stays. A sentence that goes on over a page break stays in the same paragraph (`\n`) so `draft` joins it into one line.

`OPENALEX_API_KEY` is optional. It raises the daily budget. Pass it to `Discovery::new`.
