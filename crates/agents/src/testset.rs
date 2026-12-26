//! The marked test set (#30): reads drafts and people's answers, and compares
//! them with what the draft check saved.

use std::collections::{BTreeSet, HashMap};

use serde_json::Value;
use tekmerion_core::{Report, Verdict};

use crate::draft::{DraftLine, Reference, same_papers};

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

/// Reads every `## Draft N: title` in a file. A row it can't place is refused,
/// so that no line or citation is lost without anyone noticing.
pub fn read_drafts(text: &str) -> Result<Vec<TestDraft>, String> {
    let mut drafts: Vec<TestDraft> = Vec::new();
    let mut in_references = false;
    // Set while the next row can still belong to the last line.
    let mut in_line = false;
    for row in text.lines().map(str::trim) {
        if let Some(rest) = row.strip_prefix("## Draft ") {
            let (number, title) = rest.split_once(':').ok_or("a draft needs `N: title`")?;
            drafts.push(TestDraft {
                number: number.trim().parse().map_err(|_| "bad draft number")?,
                title: title.trim().into(),
                lines: Vec::new(),
                references: Vec::new(),
            });
            (in_references, in_line) = (false, false);
            continue;
        }
        let Some(draft) = drafts.last_mut() else {
            continue;
        };
        let number = draft.number;
        let unread = || format!("draft {number}: cannot place the row `{row}`");
        if row.is_empty() {
            in_line = false;
        } else if row == "References" {
            (in_references, in_line) = (true, false);
        } else if in_references {
            let (n, rest) = numbered(row, '[', ']').ok_or_else(unread)?;
            if n != draft.references.len() + 1 {
                return Err(format!("draft {number}: references must be in order"));
            }
            draft.references.push(reference(rest));
        } else if let Some((n, rest)) = numbered(row, 'L', '.') {
            if n != draft.lines.len() + 1 {
                return Err(format!("draft {number}: lines must be in order"));
            }
            draft.lines.push(DraftLine {
                text: rest.into(),
                cites: Vec::new(),
            });
            in_line = true;
        } else {
            let line = draft.lines.last_mut().filter(|_| in_line);
            let line = line.ok_or_else(unread)?;
            line.text.push(' ');
            line.text.push_str(row);
        }
    }
    for draft in &mut drafts {
        let count = draft.references.len();
        for (at, line) in draft.lines.iter_mut().enumerate() {
            line.cites = cites(&line.text, count)
                .map_err(|why| format!("D{} L{}: {why}", draft.number, at + 1))?;
        }
    }
    Ok(drafts)
}

/// The references a line cites: `[1]`, `[1, 2]` or `[1-3]`. A bracket with no
/// digit in it, such as `[sic]`, is not a citation.
fn cites(text: &str, count: usize) -> Result<Vec<usize>, String> {
    let mut cites = BTreeSet::new();
    for part in text.split('[').skip(1) {
        let (inside, closed) = match part.split_once(']') {
            Some((inside, _)) => (inside, true),
            None => (part, false),
        };
        if !inside.contains(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let bad = || format!("cannot read the citation `[{inside}`");
        if !closed {
            return Err(bad());
        }
        for piece in inside.split(',') {
            let (from, to) = piece.split_once(['-', '–']).unwrap_or((piece, piece));
            let from: usize = from.trim().parse().map_err(|_| bad())?;
            let to: usize = to.trim().parse().map_err(|_| bad())?;
            if from == 0 || to > count || from > to {
                return Err(format!("there is no `[{inside}]` among {count} references"));
            }
            cites.extend(from - 1..to);
        }
    }
    Ok(cites.into_iter().collect())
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

/// Adds the filled rows of a marking sheet to `answers`, by draft number and
/// line place. A line with either answer left empty is not marked yet, and is
/// left out. An answer the draft can't have, or a line marked twice, is refused.
pub fn read_answers(
    text: &str,
    drafts: &[TestDraft],
    answers: &mut HashMap<(u32, usize), Answer>,
) -> Result<(), String> {
    let mut rows = text.lines().map(str::trim).peekable();
    while let Some(row) = rows.next() {
        let Some(rest) = row.strip_prefix("### D") else {
            continue;
        };
        let heading = || format!("cannot read the heading `{row}`");
        let (number, line) = rest.split_once(" L").ok_or_else(heading)?;
        let number: u32 = number.trim().parse().map_err(|_| heading())?;
        let line: usize = line.trim().parse().map_err(|_| heading())?;
        let here = format!("D{number} L{line}");
        let draft = drafts.iter().find(|d| d.number == number);
        let draft = draft.filter(|d| (1..=d.lines.len()).contains(&line));
        let draft = draft.ok_or_else(|| format!("{here}: the set has no such line"))?;

        let (mut backed, mut rests_on) = (None, None);
        // Up to the next heading, so the two rows can come in either order.
        while let Some(row) = rows.next_if(|row| !row.starts_with("### ")) {
            let (value, to, most, letter) = if let Some(value) = row.strip_prefix("Backed by:") {
                (value, &mut backed, draft.references.len(), false)
            } else if let Some(value) = row.strip_prefix("Rests on lines:") {
                // Only on an earlier line.
                (value, &mut rests_on, line - 1, true)
            } else {
                continue;
            };
            if to.is_some() {
                return Err(format!("{here}: answered twice"));
            }
            *to = places(value, most, letter).map_err(|why| format!("{here}: {why}"))?;
        }
        let (Some(backed), Some(rests_on)) = (backed, rests_on) else {
            continue;
        };
        let answer = Answer { backed, rests_on };
        if answers.insert((number, line - 1), answer).is_some() {
            return Err(format!("{here}: marked twice. Keep the agreed answer only"));
        }
    }
    Ok(())
}

/// `1, 3`, `L1 L2` or `-`, each number from 1 to `most`. Empty is not answered.
fn places(value: &str, most: usize, letter: bool) -> Result<Option<BTreeSet<usize>>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value == "-" {
        return Ok(Some(BTreeSet::new()));
    }
    let bad = || format!("cannot read the answer `{value}`");
    let mut places = BTreeSet::new();
    for word in value.split([',', ' ']).filter(|w| !w.is_empty()) {
        let number = match word.strip_prefix(['L', 'l']) {
            Some(number) if letter => number,
            _ => word,
        };
        let number: usize = number.parse().map_err(|_| bad())?;
        if number == 0 || number > most {
            return Err(format!("{number} is not possible in `{value}`"));
        }
        places.insert(number - 1);
    }
    if places.is_empty() {
        return Err(bad());
    }
    Ok(Some(places))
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
/// `references` is the draft's list, which the answers count places in.
pub fn compare(report: &Report, references: &[Reference], answers: &[Answer]) -> TestResult {
    // The check keeps one source for a paper the draft lists twice.
    let paper_of = same_papers(references);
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
        let marked = answer
            .backed
            .iter()
            .filter_map(|&at| paper_of.get(at).copied())
            .filter(|at| !unopened.contains(at))
            .collect();
        let rests_on = line.rests_on.iter().filter_map(|id| line_at(id)).collect();
        result.backed.add(Tally::of(&backed, &marked));
        result.rests_on.add(Tally::of(&rests_on, &answer.rests_on));
        result.unopened += unopened.len();
    }
    result
}
