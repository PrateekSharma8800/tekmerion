//! Finds papers, checks them for retractions and pulls claims out of them.

mod arxiv;
mod bm25;
mod discovery;
mod draft;
mod draft_file;
mod extract;
mod http;
mod includes;
mod library;
mod lookup;
mod openalex;
mod paper;
mod quote;
mod researcher;
mod retraction;
mod text;

pub use bm25::select_passages;
pub use discovery::Discovery;
pub use draft::{
    Draft, DraftLine, DraftRef, find_dois, parse_draft, parse_refs, read_lines, split_draft,
};
pub use draft_file::{
    MAX_DRAFT_BYTES, read_docx_draft, read_draft_bytes, read_pdf_draft, read_pdf_text, text_quality,
};
pub use extract::extract;
pub use http::{Fetch, Page, Web};
pub use includes::{
    IncludeSuggestion, IncludesCheck, ReportPaper, UncheckedInclude, find_includes, is_review,
};
pub use library::{Library, Opened};
pub use lookup::Found;
pub use paper::{Kind, Paper};
pub use quote::{Text, plain};
pub use researcher::Researcher;
pub use retraction::{Crossref, MANY, Status, Why};
pub use text::read;
