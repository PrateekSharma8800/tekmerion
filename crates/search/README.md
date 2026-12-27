# search

Finds papers, checks them for retractions and pulls claims out of them.

- `Discovery`: arXiv and OpenAlex, with copies of a paper merged.
- `Crossref`: retracted, corrected, clear or not checked. `check_many` asks about up to 50 papers in one request. One that is missing from the answer is asked about alone.
- `extract`: claims whose quotes are found in the paper.
- `Researcher`: all three, behind the `Search` trait in `crates/agents`.
- `draft_file`: reads `.docx` and `.pdf` drafts. For PDFs it extracts text page by page with `pdf_extract::extract_text_from_mem_by_pages`, drops running headers/footers that repeat at the top or bottom of at least 3 pages (ignoring numbers inside them) and ascending page numbers (`Page 1`, `12`, `3 of 20`), never drops rows with a citation, DOI, or reference prefix (`[12]`, `12.`), and joins the remaining pages with a single newline so sentences split across pages stay one line.

`OPENALEX_API_KEY` is optional. It raises the daily budget. Pass it to `Discovery::new`.
