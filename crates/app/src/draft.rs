//! Turns the text of a draft into lines and papers that can be saved. No AI.
//! What the draft leaves open is said in the title of a paper, never guessed.

use std::collections::HashMap;

use search::{Draft, DraftRef, parse_draft};
use tekmerion_core::{CitedLine, NewDraft, NewSource, OtherDoi, Problem};

/// More than the longest draft that fits, which is 1,000 lines.
const MAX_CHARS: usize = 500_000;
/// What a line and a title may have in the record.
const MAX_LINE: usize = 5_000;
const MAX_TITLE: usize = 500;

pub(crate) fn read(title: String, text: &str) -> Result<NewDraft, Problem> {
    if text.chars().count() > MAX_CHARS {
        return Err(Problem::Invalid(format!(
            "a draft can have at most {MAX_CHARS} characters. Try one chapter at a time"
        )));
    }
    make(title, parse_draft(text))
}

pub(crate) fn make(title: String, draft: Draft) -> Result<NewDraft, Problem> {
    let no = |why: &str| Err(Problem::Invalid(why.to_string()));
    let mut cited = draft.lines.iter();
    if draft.refs.is_empty() && cited.all(|l| l.cites.is_empty() && l.unmatched.is_empty()) {
        return no(
            "no citations such as [1] or (Wang, 2025) were found, and no list of references",
        );
    }
    if draft.lines.is_empty() {
        return no("only a list of references was found, and no lines above it");
    }
    if let Some(long) = draft
        .lines
        .iter()
        .find(|l| l.text.chars().count() > MAX_LINE)
    {
        let start = cut(&long.text, 60);
        return no(&format!(
            "the line that starts with \"{start}\" is longer than {MAX_LINE} characters"
        ));
    }

    let mut references = Vec::with_capacity(draft.refs.len());
    let mut other_dois = Vec::new();
    let mut place: HashMap<usize, usize> = HashMap::new();
    let mut open: HashMap<String, usize> = HashMap::new();
    for reference in &draft.refs {
        let at = references.len();
        place.insert(reference.n, at);
        references.push(paper(reference));
        let others = dois(reference).skip(1);
        other_dois.extend(others.map(|doi| OtherDoi {
            reference: at,
            doi: doi.clone(),
        }));
    }
    let mut lines = Vec::with_capacity(draft.lines.len());
    for line in draft.lines {
        let mut cites = Vec::with_capacity(line.cites.len());
        for n in line.cites {
            cites.push(*place.entry(n).or_insert_with(|| {
                references.push(NewSource {
                    title: format!("Reference {n} is not in the list"),
                    ..NewSource::default()
                });
                references.len() - 1
            }));
        }
        for written in line.unmatched {
            let written = cut(&written, 100);
            let title = format!("The list has no one reference for \"{written}\"");
            cites.push(*open.entry(written).or_insert_with(|| {
                references.push(NewSource {
                    title,
                    ..NewSource::default()
                });
                references.len() - 1
            }));
        }
        lines.push(CitedLine {
            text: line.text,
            cites,
        });
    }
    Ok(NewDraft {
        title,
        lines,
        references,
        other_dois,
        replaces: None,
    })
}

/// Whether this title is one of ours, which says what the draft left open, and
/// not a reference.
pub(crate) fn is_open(title: &str) -> bool {
    let ours = |end: &str| title.starts_with("Reference ") && title.ends_with(end);
    ours(" is not in the list")
        || ours(" is empty in the list")
        || title.starts_with("The list has no one reference for \"")
        || title.starts_with("Two references have the number ")
}

fn paper(reference: &DraftRef) -> NewSource {
    let n = reference.n;
    let title = if reference.clash {
        format!("Two references have the number {n}")
    } else if reference.text.trim().is_empty() {
        format!("Reference {n} is empty in the list")
    } else {
        cut(&reference.text, MAX_TITLE)
    };
    let doi = dois(reference).next().cloned();
    let url = if doi.is_none() && !reference.clash {
        link(&reference.text)
    } else {
        None
    };
    NewSource {
        title,
        doi,
        url,
        ..NewSource::default()
    }
}

/// A slip such as `10.1000/` must not keep the whole draft from being saved.
fn dois(reference: &DraftRef) -> impl Iterator<Item = &String> {
    let whole = |doi: &&String| !doi.ends_with('/') && doi.len() <= 1_000;
    reference.dois.iter().filter(whole)
}

/// Where a paper without a DOI can be read, if its reference says so.
fn link(text: &str) -> Option<String> {
    let end = |c: char| c.is_whitespace() || "\"<>`*|—“”".contains(c);
    let tidy = |s: &str| {
        s.trim_end_matches(['.', ',', ';', ':', ')', ']', '\'', '’'])
            .to_string()
    };
    let start = [text.find("https://"), text.find("http://")];
    if let Some(at) = start.into_iter().flatten().min() {
        let url = tidy(text[at..].split(end).next()?);
        let bare = url
            .split_once("://")
            .is_none_or(|(_, rest)| rest.is_empty());
        return (!bare && url.len() <= 2_000).then_some(url);
    }
    // "arXiv:2601.18685", the way most reference lists write it.
    let lower = text.to_ascii_lowercase();
    let id = lower.split_once("arxiv:")?.1.trim_start();
    let id = tidy(id.split(|c: char| end(c) || c == '[').next()?);
    let (month, number) = id.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let number = number.split('v').next()?;
    (month.len() == 4 && digits(month) && (4..=5).contains(&number.len()) && digits(number))
        .then(|| format!("https://arxiv.org/abs/{id}"))
}

fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_string();
    }
    let start: String = text.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> NewDraft {
        super::read("T".into(), text).unwrap()
    }

    #[test]
    fn what_a_draft_leaves_open_is_said_and_never_guessed() {
        let draft = read(
            "It helps [1, 3]. It hurts [7]. Time is short.\n\nReferences\n\
             [1] Kestin 10.1000/a, first 10.1000/b\n[2] LLAMA (2026). arXiv:2601.18685v2.\n\
             [3] One 10.1000/c\n[3] Two 10.1000/d\n[4]\n[5] Page (https://example.org/x).",
        );
        let titles: Vec<_> = draft.references.iter().map(|r| &*r.title).collect();
        assert_eq!(titles[2], "Two references have the number 3");
        assert_eq!(titles[3], "Reference 4 is empty in the list");
        assert_eq!(titles[5], "Reference 7 is not in the list");
        assert!(draft.references[2].doi.is_none(), "it could be either");
        assert_eq!(draft.references[0].doi.as_deref(), Some("10.1000/a"));
        assert_eq!(draft.other_dois[0].doi, "10.1000/b");
        let urls: Vec<_> = draft.references.iter().map(|r| r.url.as_deref()).collect();
        assert_eq!(urls[1], Some("https://arxiv.org/abs/2601.18685v2"));
        assert_eq!(urls[4], Some("https://example.org/x"));
        assert_eq!(urls[0], None);
        let cites: Vec<_> = draft.lines.iter().map(|l| l.cites.clone()).collect();
        assert_eq!(cites, [vec![0, 2], vec![5], vec![]]);
    }

    #[test]
    fn a_citation_by_name_that_fits_no_reference_is_said() {
        let draft = read(
            "It helps (Kestin, 2025; Smith, 2019). It hurts (Smith, 2019).\n\nReferences\n\
             Kestin, G. (2025). Tutors. https://doi.org/10.1000/a",
        );
        assert_eq!(draft.references.len(), 2);
        assert_eq!(
            draft.references[1].title,
            "The list has no one reference for \"Smith, 2019\""
        );
        let cites: Vec<_> = draft.lines.iter().map(|l| l.cites.clone()).collect();
        assert_eq!(cites, [vec![0, 1], vec![1]]);
    }

    #[test]
    fn a_draft_that_cannot_be_read_says_why() {
        let why = |text: &str| match super::read("T".into(), text) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("it was read"),
        };
        assert!(why("No citations here.").contains("such as [1]"));
        assert!(why("").contains("such as [1]"));
        assert!(why("References\n[1] A 10.1000/a").contains("no lines"));
        assert!(why(&"a".repeat(MAX_CHARS + 1)).contains("one chapter"));
        let long = format!("Tutors {} [1].", "help ".repeat(1_100));
        assert!(why(&long).contains("starts with \"Tutors help"));
        assert_eq!(
            read("It helps [1].\n\n[1] A 10.1000/...").references[0].doi,
            None
        );
        // Without a list, what stands on what can still be shown.
        assert_eq!(read("It helps [1]. So do we [1].").references.len(), 1);
    }
}
