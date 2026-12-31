# Tekmerion

Cross out a source. See what falls.

Tekmerion (Greek for "proof") is for students with a report due and for people writing a thesis. Give it your own draft, or ask it a question and it writes a short report. Either way, it remembers which source every key line rests on. Cross out a source, for example because it was retracted, and:

- lines with another independent source stay
- lines that lost their only source fall
- lines that rest on a fallen line are marked "check again"
- agents look for new proof, then repair the line or ask you

Built by Team Outliers for GENISYS '27, problem statement 05 (AgentForge).

> **Prototype status (GENISYS '27 Round 1):** This is a **working hackathon prototype** built over 6 days (started 25 December 2026) — **not** a final or production-complete product. The core claim record, cross-out rule, live `/tower` and `/check` flows, Crossref retraction checks, SHA-256 log proof chain, and multi-LLM failover run today. Still pending or unmeasured: the 20-draft human-marked evaluation set (`#30`), the 10-question benchmark against a chatbot (`#16`), the 10-student pilot (`#40`), SMTP emails, and private-draft AI checks (`TEKMERION_PRIVATE_AI` stays off by default; local/self-hosted `LOCAL_LLM_URL` is supported).

## What works today

| Part | Status |
|---|---|
| Cross-out page (`prototype/`) | Works. The report in it was written by hand from real papers. No AI runs in it. |
| Draft check (`prototype/`) | Works. Paste text with numbered citations, and it looks up each DOI in Crossref for a retraction. No AI runs in it. |
| Agents and search (`crates/agents`, `crates/search`) | Connected to the backend in `crates/app`. One question has run from start to finish with the real AI models. Nobody has checked its lines by hand yet. Includes OpenAI-compatible LLM failover with cooldowns (`NVIDIA NIM`, `OpenRouter`, Ollama / `ekido-inference`), Okapi BM25 passage selection for long papers (`>55k` chars, never calling an excerpt the whole paper), and PDF `text_quality()` garbled-font detection. |
| Draft in the backend (`crates/app`) | Online. Accepts pasted text, Word (`.docx`) and PDF files, finds lines, citations and references, looks up each DOI in Crossref, and rechecks daily. Also supports confirming DOIs for references without one, checking reviews for included papers, adding your own PDF for an unopened paper, and comparing draft versions. AI checks against cited papers stay off until we have a paid AI plan that keeps drafts private (`TEKMERION_PRIVATE_AI=1`). |
| Claim record (`crates/core`, `crates/server`) | Online. Saves reports, sources, claims and lines in SQLite with an append-only log, SHA-256 hash-chain proof (`GET /api/reports/{report}/proof`), accounts, Google sign-in, daily backups, and read-only supervisor share links (`/shared#<key>`). |
| Tower (`web/`, at `/tower`) | Works. Opens with a sample tower ready (pull out Wang 2025 immediately, no sign-up). Paste text with numbered citations and it shows which paper most lines stand on, and what falls without it. Looks up each DOI in Crossref. `/tower#report=<id>` shows a saved report from the live backend. |
| Website (`web/`) | Live at `tekmerion.vercel.app`. `/` opens the 30-second demo directly with no login wall. `/check` handles drafts, files, questions, saved reports, new versions, crossing out, adding a PDF, finding a DOI, supervisor share links, unsettled line decisions, an optional in-browser PII scrubber, and approval-gated `.txt` / `.md` / `.json` exports. `/new-password#<key>` handles password resets once SMTP is set up. `/agents` and `/mobile` showcase a hand-written sample. `/privacy` documents data handling. |

To try it, open `prototype/index.html` in a browser. There is nothing to install.

To run the backend, install Rust and use `cargo run -p app`. Its routes are in `crates/server/README.md` and `crates/app/README.md`. `cargo start` runs the backend and the website.

The rule that decides what falls is in `crates/core/src/judge.rs`. The prototype has its own, simpler copy in `prototype/report.js`.

## Where this is going

| Stage | What it adds | We move on when |
|---|---|---|
| Finale | Paste a draft or ask a question. Cross out a source, see what falls, get a suggested new line | 8 in 10 of the right lines fall in our 10-question test |
| Pilot | Word and PDF files, accounts, private drafts, with 10 students | 5 of the 10 come back on their own |
| Later | Daily source checks with retraction emails (backend ready; SMTP not configured yet) and polish on the supervisor view (`/shared#<key>` is live) | |

Some rules hold at every stage. It never says "all good", and lists what it couldn't check. It suggests a new line, but never changes your draft by itself. Private drafts never go to a free AI tier. We use one until the pilot, so until then the AI checks run only on public text.

## Design (implemented in prototype)

Six agents share one record of claims, and an orchestrator hands out the work.

| Agent | Job |
|---|---|
| Planner | Splits the question, and re-plans when a source falls |
| Discovery | Finds papers, and new proof for fallen lines |
| Extractor | Pulls claims with the exact quote |
| Skeptic | Asks who said it first, and who disagrees |
| Analyst | Maps which line rests on which source |
| Writer | Writes from saved claims only |

## Stack (prototype)

| Part | Built with |
|---|---|
| Claim record, backend, agents, search | Rust: Axum, Tokio, reqwest, serde |
| Agent loop | Our own. It saves its state after every step, so a run can pause for the user and carry on later |
| Database and step log | SQLite |
| Writing | Gemini 3.8 Flash |
| Checking | GPT-OSS 120B on Groq |
| Papers and retraction notices | OpenAlex, arXiv, Crossref |
| Website | Next.js, TypeScript, Tailwind |
| Prototype page | HTML, CSS, JavaScript |

## Limits

- "Backed by a source" does not mean "true".
- A retraction that Crossref does not list will be missed.
- A model can link a line to the wrong source, so the user can correct the links.
- We can only read open papers. For the rest, it says "couldn't check".

## Earlier work we build on

DeepRewind, ARIS, LaunderBench and Citogenesis.

Other tools already check citations. Zotero and scite flag retracted papers, and CiteVahti and citefact check whether a source supports a line. We work on the step after that: what else falls with a source, whether two sources are really one, and what to write instead.
