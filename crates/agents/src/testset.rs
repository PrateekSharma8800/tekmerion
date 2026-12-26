//! The marked test set (#30): reads drafts and people's answers, and compares
//! them with what the draft check saved.

use std::collections::{BTreeSet, HashMap};

use serde_json::Value;
use tekmerion_core::{Report, Verdict};

use crate::draft::{DraftLine, Reference};

/// One draft of the set.
#[derive(Debug)]
pub struct TestDraft {
    pub number: u32,
    pub title: String,
    pub lines: Vec<DraftLine>,
    pub references: Vec<Reference>,
}

/// What people marked for one line, as places in the draft's lists.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub backed: BTreeSet<usize>,
    pub rests_on: BTreeSet<usize>,
}

/// Links the tool made, links people marked, and links in both.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub tool: usize,
    pub person: usize,
    pub both: usize,
}

impl Tally {
    pub fn add(&mut self, other: Tally) {
        self.tool += other.tool;
        self.person += other.person;
        self.both += other.both;
    }

    /// `None` when the tool made no link, so there is nothing to be right about.
    pub fn precision(self) -> Option<f64> {
        (self.tool > 0).then_some(self.both as f64 / self.tool as f64)
    }

    pub fn recall(self) -> Option<f64> {
        (self.person > 0).then_some(self.both as f64 / self.person as f64)
    }

    fn of(tool: &BTreeSet<usize>, person: &BTreeSet<usize>) -> Self {
        Self {
            tool: tool.len(),
            person: person.len(),
            both: tool.intersection(person).count(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TestResult {
    pub backed: Tally,
    pub rests_on: Tally,
    /// Line and source pairs whose paper would not open.
    pub unopened: usize,
}

/// Reads every `## Draft N: title` in a file.
pub fn read_drafts(text: &str) -> Result<Vec<TestDraft>, String> {
    let mut drafts: Vec<TestDraft> = Vec::new();
    let mut in_references = false;
    for row in text.lines().map(str::trim) {
        if let Some(rest) = row.strip_prefix("## Draft ") {
            let (number, title) = rest.split_once(':').ok_or("a draft needs `N: title`")?;
            drafts.push(TestDraft {
                number: number.trim().parse().map_err(|_| "bad draft number")?,
                title: title.trim().into(),
                lines: Vec::new(),
                references: Vec::new(),
            });
            in_references = false;
            continue;
        }
        let Some(draft) = drafts.last_mut() else {
            continue;
        };
        if row == "References" {
            in_references = true;
        } else if in_references {
            if let Some((n, rest)) = numbered(row, '[', ']') {
                if n != draft.references.len() + 1 {
                    return Err(format!(
                        "draft {}: references must be in order",
                        draft.number
                    ));
                }
                draft.references.push(reference(rest));
            }
        } else if let Some((n, rest)) = numbered(row, 'L', '.') {
            if n != draft.lines.len() + 1 {
                return Err(format!("draft {}: lines must be in order", draft.number));
            }
            draft.lines.push(DraftLine {
                text: rest.into(),
                cites: Vec::new(),
            });
        }
    }
    for draft in &mut drafts {
        for line in &mut draft.lines {
            for part in line.text.split('[').skip(1) {
                let Some(n) = part
                    .split_once(']')
                    .and_then(|(n, _)| n.parse::<usize>().ok())
                else {
                    continue;
                };
                if n == 0 || n > draft.references.len() {
                    return Err(format!("draft {}: there is no [{n}]", draft.number));
                }
                line.cites.push(n - 1);
            }
        }
    }
    Ok(drafts)
}

/// `[3] rest` or `L3. rest`.
fn numbered(row: &str, open: char, close: char) -> Option<(usize, &str)> {
    let (n, rest) = row.strip_prefix(open)?.split_once(close)?;
    Some((n.parse().ok()?, rest.trim()))
}

fn reference(rest: &str) -> Reference {
    let (title, url) = match rest.rfind("http") {
        Some(at) => (rest[..at].trim(), Some(rest[at..].trim().to_string())),
        None => (rest, None),
    };
    Reference {
        title: title.into(),
        doi: url
            .as_deref()
            .and_then(|u| u.strip_prefix("https://doi.org/"))
            .map(str::to_string),
        url,
    }
}

/// Reads the filled rows of a marking sheet, by draft number and line place.
/// A line with either answer left empty is not marked yet, and is left out.
pub fn read_answers(text: &str) -> Result<HashMap<(u32, usize), Answer>, String> {
    let mut answers = HashMap::new();
    let mut at: Option<(u32, usize)> = None;
    let mut backed = None;
    for row in text.lines().map(str::trim) {
        if let Some(rest) = row.strip_prefix("### D") {
            let (draft, line) = rest.split_once(" L").ok_or("a heading is `### D1 L2`")?;
            let line: usize = line.trim().parse().map_err(|_| "bad line number")?;
            let draft = draft.parse().map_err(|_| "bad draft number")?;
            at = Some((draft, line.checked_sub(1).ok_or("lines start at 1")?));
            backed = None;
        } else if let Some(value) = row.strip_prefix("Backed by:") {
            backed = places(value)?;
        } else if let Some(value) = row.strip_prefix("Rests on lines:")
            && let (Some(key), Some(backed), Some(rests_on)) = (at, backed.take(), places(value)?)
        {
            answers.insert(key, Answer { backed, rests_on });
        }
    }
    Ok(answers)
}

/// `1, 3`, `L1 L2` or `-`. Empty means not answered.
fn places(value: &str) -> Result<Option<BTreeSet<usize>>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value == "-" {
        return Ok(Some(BTreeSet::new()));
    }
    value
        .split(|c: char| !c.is_ascii_digit())
        .filter(|n| !n.is_empty())
        .map(|n| n.parse::<usize>().ok().and_then(|n| n.checked_sub(1)))
        .collect::<Option<BTreeSet<_>>>()
        .filter(|set| !set.is_empty())
        .map(Some)
        .ok_or_else(|| format!("cannot read the answer `{value}`"))
}

/// The abstract of an OpenAlex work, which it keeps as each word and the places
/// that word is in.
pub fn abstract_of(work: &Value) -> Option<String> {
    let mut words: Vec<(u64, &str)> = work["abstract_inverted_index"]
        .as_object()?
        .iter()
        .flat_map(|(word, places)| {
            let places = places.as_array().into_iter().flatten();
            places
                .filter_map(Value::as_u64)
                .map(move |at| (at, word.as_str()))
        })
        .collect();
    words.sort_unstable();
    let text: Vec<&str> = words.into_iter().map(|(_, word)| word).collect();
    (!text.is_empty()).then(|| text.join(" "))
}

/// Compares a checked draft with the answers, one per line of the draft.
pub fn compare(report: &Report, answers: &[Answer]) -> TestResult {
    let source = |id: &str| report.sources.iter().position(|s| s.id == id);
    let line_at = |id: &str| report.lines.iter().position(|l| l.id == id);
    let mut result = TestResult::default();
    for (line, answer) in report.lines.iter().zip(answers) {
        let (mut backed, mut unopened) = (BTreeSet::new(), BTreeSet::new());
        for claim in report.claims.iter().filter(|c| line.claims.contains(&c.id)) {
            let (Some(at), Some(review)) = (source(&claim.source_id), &claim.review) else {
                continue;
            };
            match review.verdict {
                Verdict::Supported => backed.insert(at),
                Verdict::CouldNotOpen => unopened.insert(at),
                _ => false,
            };
        }
        let marked = answer.backed.difference(&unopened).copied().collect();
        let rests_on = line.rests_on.iter().filter_map(|id| line_at(id)).collect();
        result.backed.add(Tally::of(&backed, &marked));
        result.rests_on.add(Tally::of(&rests_on, &answer.rests_on));
        result.unopened += unopened.len();
    }
    result
}
