//! Finds the paper behind a reference that has no DOI. Plain code, no AI.
//!
//! It only suggests. The user says whether it is the right paper, so a match has
//! to have the whole title, the first author and the year, or it isn't shown.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::http::{Fetch, encode};
use crate::retraction::{Crossref, SEARCH_GAP, Status, Why, read_work};

/// A shorter title could be part of any reference.
const MIN_TITLE: usize = 12;
const MIN_WORDS: usize = 3;
/// Of the reference, so that an address doesn't get too long.
const MAX_ASKED: usize = 400;
/// One paper can be there twice, as a preprint and in a journal.
const MAX_FOUND: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub doi: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    /// The journal or the book it is in.
    pub journal: Option<String>,
    pub status: Status,
}

impl Crossref {
    /// Papers that this reference may be, best first. Empty if none has the same
    /// title, first author and year. Only the reference is sent.
    pub async fn look_up(&self, http: &impl Fetch, reference: &str) -> Result<Vec<Found>, Why> {
        let asked: String = reference.trim().chars().take(MAX_ASKED).collect();
        if letters(&asked).len() < MIN_TITLE {
            return Ok(Vec::new());
        }
        let url = format!(
            "https://api.crossref.org/works?rows=10\
             &select=DOI,title,subtitle,author,issued,container-title,updated-by\
             &query.bibliographic={}",
            encode(&asked)
        );
        let body = self.ask(http, &url, SEARCH_GAP).await?;
        let reply: Value = serde_json::from_slice(&body).map_err(|_| Why::BadReply)?;
        let works = reply["message"]["items"].as_array().ok_or(Why::BadReply)?;
        let years = years(reference);
        let mut found: Vec<((bool, bool), Found)> = works
            .iter()
            .filter_map(|work| {
                let one = same(reference, work)?;
                let named = one.journal.as_deref().is_some_and(|j| {
                    let journal = plain(j);
                    !journal.is_empty() && plain(reference).contains(&journal)
                });
                let dated = one.year.is_some_and(|y| years.contains(&y));
                Some(((!named, !dated), one))
            })
            .collect();
        // The version with the journal and the year of the reference comes first.
        found.sort_by_key(|(far, _)| *far);
        found.truncate(MAX_FOUND);
        Ok(found.into_iter().map(|(_, one)| one).collect())
    }
}

fn same(reference: &str, work: &Value) -> Option<Found> {
    let doi = work["DOI"].as_str()?;
    let whole = tidy(work["title"][0].as_str()?);
    let journal = work["container-title"][0].as_str().map(tidy);
    // The name of a journal is in the reference too, and isn't the paper.
    if words(&whole).split_whitespace().count() < MIN_WORDS
        || journal
            .as_deref()
            .is_some_and(|j| plain(j) == plain(&whole))
    {
        return None;
    }
    let written = letters(reference);
    let at = place(reference, &written, &whole, work["subtitle"][0].as_str())?;

    // The people come before the title in every common style.
    let first = &work["author"][0];
    let name = first["family"].as_str().or(first["name"].as_str())?;
    let title_at = written.get(at).map_or(0, |(at, _)| *at);
    // Whole words, so that Li is not found in Oliver.
    if !words(&reference[..title_at]).contains(&words(name)) || plain(name).is_empty() {
        return None;
    }

    let year = work["issued"]["date-parts"][0][0]
        .as_i64()
        .and_then(|y| i32::try_from(y).ok());
    let years = years(reference);
    // Online in one year and in print in the next is common.
    let near = |year: i32| years.iter().any(|y| y.abs_diff(year) <= 1);
    if !years.is_empty() && !year.is_some_and(near) {
        return None;
    }
    Some(Found {
        doi: doi.to_lowercase(),
        title: whole,
        authors: work["author"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["family"].as_str().or(a["name"].as_str()))
            .map(str::to_string)
            .collect(),
        year,
        journal,
        status: read_work(work),
    })
}

/// Where the title starts among the letters of the reference. It must stand on
/// its own there: "Active learning" is not the paper "Active learning in physics".
fn place(
    reference: &str,
    written: &[(usize, char)],
    title: &str,
    subtitle: Option<&str>,
) -> Option<usize> {
    let search = |title: &str| {
        let title: Vec<char> = plain(title).chars().collect();
        if title.len() < MIN_TITLE {
            return None;
        }
        (0..=written.len().checked_sub(title.len())?).find(|&at| {
            let part = &written[at..at + title.len()];
            part.iter().map(|(_, c)| c).eq(&title)
                && starts(reference, part[0].0)
                && ends(reference, part[title.len() - 1].0)
        })
    };
    let with = subtitle.and_then(|sub| search(&format!("{title} {sub}")));
    with.or_else(|| search(title))
}

fn starts(text: &str, at: usize) -> bool {
    let before = text[..at].trim_end();
    before.ends_with(|c: char| ".,)]\"“”‘'’?!;*_".contains(c))
        // "Kestin et al 2025 AI tutoring" has no sign between the two.
        || before.ends_with(|c: char| c.is_ascii_digit())
}

fn ends(text: &str, at: usize) -> bool {
    let after = text[at..].chars().skip(1).collect::<String>();
    let after = after.trim_start();
    after.is_empty() || after.starts_with(|c: char| ".,([\"“”’'?!;*_/".contains(c))
}

/// The letters and digits in lower case, each with its place in the text. Spaces,
/// signs and the hyphen at the end of a line in a PDF make no difference.
fn letters(text: &str) -> Vec<(usize, char)> {
    text.char_indices()
        .filter(|(_, c)| c.is_alphanumeric())
        .flat_map(|(at, c)| c.to_lowercase().map(move |c| (at, c)))
        .collect()
}

fn plain(text: &str) -> String {
    letters(text).into_iter().map(|(_, c)| c).collect()
}

/// The words in lower case, with a space around each.
fn words(text: &str) -> String {
    let mut out = String::from(" ");
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        if !word.is_empty() {
            out.push_str(&word.to_lowercase());
            out.push(' ');
        }
    }
    out
}

/// Without the tags, and without what a publisher adds after a retraction.
fn tidy(title: &str) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new("<[^>]{1,40}>").unwrap());
    static ADDED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^\W*(?:retracted|withdrawn|removed)(?:\s+(?:article|paper|chapter|study|manuscript))?\s*[:\])–—-]\s*|\s*[\[(](?:retracted|withdrawn)[^\])]*[\])]\s*$",
        )
        .unwrap()
    });
    let title = TAG.replace_all(title, "").replace("&amp;", "&");
    let title = ADDED.replace_all(&title, "");
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn years(text: &str) -> Vec<i32> {
    static YEAR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(1[5-9]\d\d|20\d\d)[a-z]?\b").unwrap());
    YEAR.captures_iter(text)
        .filter_map(|c| c[1].parse().ok())
        .collect()
}
