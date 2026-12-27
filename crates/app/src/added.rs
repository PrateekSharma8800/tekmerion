//! A PDF that the user adds for a paper we couldn't open. Its text is held in
//! memory until it is checked, and never saved.

use std::collections::HashSet;

use search::plain;
use tekmerion_core::Source;

/// Far more than the agents read of one paper. The rest is not kept.
const MOST: usize = 200_000;
/// About the first two pages, where a paper says what it is. Further down it
/// names other papers.
const START: usize = 6_000;
/// Fewer words than this fit many papers.
const FEWEST_WORDS: usize = 4;

pub(crate) struct Added {
    /// The source it was added for.
    pub(crate) source: String,
    pub(crate) doi: Option<String>,
    pub(crate) text: String,
    /// It ends the way a whole paper does. Only then can it say that something
    /// is not in the paper: a file may hold only the first pages.
    pub(crate) whole: bool,
}

impl Added {
    pub(crate) fn new(source: String, text: &str) -> Self {
        Self {
            source,
            doi: None,
            text: text.chars().take(MOST).collect(),
            whole: text.lines().any(is_reference_heading),
        }
    }
}

/// "References", "7. References" or "R E F E R E N C E S", alone on its row. In
/// a table of contents a page number comes after it.
fn is_reference_heading(row: &str) -> bool {
    let row = row.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c.is_whitespace());
    let row: String = row.split_whitespace().collect();
    let row = row.trim_end_matches(':').to_lowercase();
    [
        "references",
        "bibliography",
        "workscited",
        "literaturecited",
        "referencesandnotes",
    ]
    .contains(&row.as_str())
}

/// Whether the file starts like the paper in the reference: with its DOI, or
/// with most of the words in the reference.
pub(crate) fn looks_like(text: &str, source: &Source) -> bool {
    let start: String = text.chars().take(START).collect();
    let start = plain(&start).to_lowercase();
    if let Some(doi) = &source.doi {
        let joined: String = start.split_whitespace().collect();
        if joined.contains(&doi.to_lowercase()) {
            return true;
        }
    }
    let there = words(&start);
    // A link in the reference says nothing in words.
    let title: Vec<&str> = source
        .title
        .split_whitespace()
        .filter(|w| !w.contains('/'))
        .collect();
    let asked = words(&plain(&title.join(" ")).to_lowercase());
    let found = asked.intersection(&there).count();
    asked.len() >= FEWEST_WORDS && found * 3 >= asked.len() * 2
}

/// The longer words. Short ones are in every paper.
fn words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4 && w.chars().any(char::is_alphabetic))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tekmerion_core::Notice;

    fn source(title: &str, doi: Option<&str>) -> Source {
        Source {
            id: "s1".into(),
            title: title.into(),
            authors: Vec::new(),
            year: None,
            doi: doi.map(str::to_string),
            url: None,
            notice: Notice::NotChecked,
            notice_date: None,
            includes: Vec::new(),
            crossed_out: false,
        }
    }

    const KESTIN: &str = "Kestin et al. (2025). AI tutoring outperforms in-class active \
        learning: an RCT introducing a novel research-based design in an authentic \
        educational setting. https://doi.org/10.1038/s41598-025-97652-6";
    const PAPER: &str = "Scientific Reports\nAI tutoring outper-\nforms in-class active learning: \
        an RCT introducing a novel research-based design in an authentic educational setting\n\
        Gregory Kestin, Kelly Miller\nWe ﬁnd that students learn more.";

    #[test]
    fn the_cited_paper_is_known_by_its_words_or_its_doi() {
        assert!(looks_like(PAPER, &source(KESTIN, None)));
        let doi = Some("10.1038/s41598-025-97652-6");
        let broken = "Article https://doi.org/10.1038/\nS41598-025-97652-6 Open access";
        assert!(looks_like(broken, &source("Reference 4", doi)));
    }

    #[test]
    fn another_paper_is_not_taken_for_it() {
        let doi = Some("10.1038/s41598-025-97652-6");
        let other = "Generative AI without guardrails can harm learning: evidence from high \
            school mathematics. Hamsa Bastani, Osbert Bastani. Students used a tutor in class.";
        assert!(!looks_like(other, &source(KESTIN, doi)));
        // It cites the paper on its last page.
        let cites = format!("{other}{}{KESTIN} {PAPER}", "More text. ".repeat(600));
        assert!(!looks_like(&cites, &source(KESTIN, doi)));
        // Too little to go by.
        assert!(!looks_like(
            "My book. Chapter one",
            &source("My book", None)
        ));
    }

    #[test]
    fn a_paper_is_whole_if_its_reference_list_is_there() {
        let whole = |text: &str| Added::new("s1".into(), text).whole;
        assert!(whole("Results\nIt works.\n7. References\n1. A paper"));
        assert!(whole("It works.\n R E F E R E N C E S \n"));
        assert!(!whole("Contents\nReferences 212\nIt works."));
        assert!(!whole("We thank the references we asked."));
        let long = "é".repeat(MOST + 5);
        assert_eq!(Added::new("s1".into(), &long).text.chars().count(), MOST);
    }
}
