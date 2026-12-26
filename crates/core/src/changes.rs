//! What a new version of a draft changed since the one before. Plain code, no
//! AI.

use std::collections::{BTreeSet, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{Line, Report, Source, State};

/// How much of its words two lines must share to be one line in new words, out
/// of 100.
const ALIKE: usize = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Changes {
    /// Lines of the new version that are not as they were, in reading order.
    pub lines: Vec<LineChange>,
    /// Lines of the earlier version that are not in the new one.
    pub lines_gone: Vec<Gone>,
    /// Ids of papers that only the new version has.
    pub sources_new: Vec<String>,
    /// Papers that only the earlier version had.
    pub sources_gone: Vec<Gone>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LineChange {
    pub line: String,
    pub words: Words,
    /// The same line in the earlier version, and how it stood there.
    pub was: Option<String>,
    pub state_before: Option<State>,
    pub state: State,
    /// Ids of the papers it cites now and did not before.
    pub sources_new: Vec<String>,
    /// Ids, in the earlier version, of papers it no longer cites.
    pub sources_gone: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Words {
    New,
    Changed,
    Same,
}

/// Something only the earlier version had, with its words, because the new
/// version can't show it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gone {
    pub id: String,
    pub text: String,
}

impl Report {
    /// A line that says the same, on the same papers, and stands the same is
    /// left out. New numbers for the same papers are not a change.
    pub fn changes_since(&self, old: &Report) -> Changes {
        let papers = same_papers(self, old);
        let mut ids = HashMap::new();
        let mut read = |report: &Report| -> Vec<Vec<usize>> {
            let lines = report.lines.iter();
            lines.map(|l| words(&l.text, &mut ids)).collect()
        };
        let (new_words, old_words) = (read(self), read(old));
        let pairs = same_lines(&new_words, &old_words);

        let (now, before) = (self.judge(), old.judge());
        let mut lines = Vec::new();
        for (n, line) in self.lines.iter().enumerate() {
            let was = pairs[n];
            let mut cites = cited(self, line);
            let mut cited_before = was.map(|o| cited(old, &old.lines[o])).unwrap_or_default();
            cites.retain(|id| {
                let same = papers.get(id);
                let had = same.is_some_and(|same| cited_before.contains(same));
                if let (true, Some(same)) = (had, same) {
                    cited_before.remove(same);
                }
                !had
            });
            let change = LineChange {
                line: line.id.clone(),
                words: match was {
                    None => Words::New,
                    Some(o) if new_words[n] == old_words[o] => Words::Same,
                    Some(_) => Words::Changed,
                },
                was: was.map(|o| old.lines[o].id.clone()),
                state_before: was.map(|o| before[o].state),
                state: now[n].state,
                sources_new: cites.into_iter().map(String::from).collect(),
                sources_gone: cited_before.into_iter().map(String::from).collect(),
            };
            let as_it_was = change.words == Words::Same
                && change.state_before == Some(change.state)
                && change.sources_new.is_empty()
                && change.sources_gone.is_empty();
            if !as_it_was {
                lines.push(change);
            }
        }

        let kept: BTreeSet<usize> = pairs.into_iter().flatten().collect();
        let kept_papers: BTreeSet<&str> = papers.values().copied().collect();
        Changes {
            lines,
            lines_gone: old
                .lines
                .iter()
                .enumerate()
                .filter(|(o, _)| !kept.contains(o))
                .map(|(_, l)| gone(&l.id, &l.text))
                .collect(),
            sources_new: self
                .sources
                .iter()
                .filter(|s| !papers.contains_key(s.id.as_str()))
                .map(|s| s.id.clone())
                .collect(),
            sources_gone: old
                .sources
                .iter()
                .filter(|s| !kept_papers.contains(s.id.as_str()))
                .map(|s| gone(&s.id, &s.title))
                .collect(),
        }
    }
}

fn gone(id: &str, text: &str) -> Gone {
    Gone {
        id: id.to_string(),
        text: text.to_string(),
    }
}

/// The papers a line cites.
fn cited<'a>(report: &'a Report, line: &Line) -> BTreeSet<&'a str> {
    let claims = report.claims.iter();
    claims
        .filter(|c| line.claims.contains(&c.id))
        .map(|c| c.source_id.as_str())
        .collect()
}

/// For each paper that both have, its id in the new version and in the old one.
/// The DOI decides. Without one it is the title, which in a pasted draft is the
/// whole reference.
fn same_papers<'a>(new: &'a Report, old: &'a Report) -> HashMap<&'a str, &'a str> {
    let mut left: Vec<&Source> = old.sources.iter().collect();
    let mut same = HashMap::new();
    let by_doi = |a: &Source, b: &Source| a.doi.is_some() && a.doi == b.doi;
    let by_title = |a: &Source, b: &Source| {
        (a.doi.is_none() || b.doi.is_none()) && plain(&a.title) == plain(&b.title)
    };
    for rule in [&by_doi as &dyn Fn(&Source, &Source) -> bool, &by_title] {
        for source in &new.sources {
            if same.contains_key(source.id.as_str()) {
                continue;
            }
            if let Some(at) = left.iter().position(|o| rule(source, o)) {
                same.insert(source.id.as_str(), left.remove(at).id.as_str());
            }
        }
    }
    same
}

/// Letters and digits only, in lower case.
fn plain(text: &str) -> String {
    let kept = text.chars().filter(|c| c.is_alphanumeric());
    kept.flat_map(char::to_lowercase).collect()
}

/// The words of a line as numbers, the same number for the same word. Without
/// its citations, because their numbers move when a paper is added.
fn words(line: &str, ids: &mut HashMap<String, usize>) -> Vec<usize> {
    let mut text = String::new();
    let mut rest = line;
    while let Some(open) = rest.find(['[', '(']) {
        let (before, after) = rest.split_at(open);
        text.push_str(before);
        let inside = after[1..].split([']', ')']).next().unwrap_or_default();
        let cites = inside.chars().any(|c| c.is_ascii_digit())
            && inside.chars().all(|c| " ,;-–0123456789".contains(c))
            // A year is not a citation.
            && !inside.split(|c: char| !c.is_ascii_digit()).any(|n| n.len() > 3);
        let cut = if cites { 1 + inside.len() } else { 1 };
        text.push(' ');
        rest = &after[cut..];
    }
    text.push_str(rest);
    text.retain(|c| !"⁰¹²³⁴⁵⁶⁷⁸⁹".contains(c));
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            let next = ids.len();
            *ids.entry(w.to_lowercase()).or_insert(next)
        })
        .collect()
}

/// For each new line, the place of the old line it was. First the lines with
/// the same words, then the ones most alike.
fn same_lines(new: &[Vec<usize>], old: &[Vec<usize>]) -> Vec<Option<usize>> {
    let mut places: HashMap<&[usize], VecDeque<usize>> = HashMap::new();
    for (o, words) in old.iter().enumerate() {
        places.entry(words).or_default().push_back(o);
    }
    let mut pairs: Vec<Option<usize>> = new
        .iter()
        .map(|words| places.get_mut(words.as_slice())?.pop_front())
        .collect();

    let sorted = |all: &[Vec<usize>]| -> Vec<Vec<usize>> {
        let sort = |words: &Vec<usize>| {
            let mut words = words.clone();
            words.sort_unstable();
            words
        };
        all.iter().map(sort).collect()
    };
    let (new, old) = (sorted(new), sorted(old));
    let mut taken = vec![false; old.len()];
    pairs.iter().flatten().for_each(|&o| taken[o] = true);
    let mut alike = Vec::new();
    for (n, a) in new.iter().enumerate().filter(|(n, _)| pairs[*n].is_none()) {
        for (o, b) in old.iter().enumerate().filter(|(o, _)| !taken[*o]) {
            // Twice the shared words out of the words of both.
            let both = a.len() + b.len();
            if 200 * a.len().min(b.len()) < ALIKE * both {
                continue;
            }
            let score = 200 * shared(a, b) / both.max(1);
            if score >= ALIKE {
                alike.push((score, n, o));
            }
        }
    }
    // The most alike first. Between equals, the earlier line.
    alike.sort_by_key(|&(score, n, o)| (std::cmp::Reverse(score), n.abs_diff(o), n));
    for (_, n, o) in alike {
        if pairs[n].is_none() && !taken[o] {
            pairs[n] = Some(o);
            taken[o] = true;
        }
    }
    pairs
}

/// How many words two sorted lists share.
fn shared(a: &[usize], b: &[usize]) -> usize {
    let (mut i, mut j, mut count) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                count += 1;
                i += 1;
                j += 1;
            }
        }
    }
    count
}
