//! What a new version of a draft changed since the one before. Plain code, no
//! AI.

use std::collections::{BTreeSet, HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{Line, Report, Source, State};

/// How much of its words two lines must share to be one line in new words, out
/// of 100.
const ALIKE: usize = 60;
/// Minimum coverage (out of 100) of the shorter line's rarer words, and minimum
/// rarer-word Dice score (out of 100), to pair heavily rewritten lines.
const RARE_MIN_COV: usize = 75;
const RARE_MIN_DICE: usize = 45;
const RARE_MIN_SHARED: usize = 3;
/// Past this product of unmatched lines, use an inverted index over rarer words
/// instead of checking every pair.
const EXACT_PAIR_BUDGET: usize = 200_000;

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
    /// True when the line had to move out of relative order (minimal set).
    #[serde(default)]
    pub moved: bool,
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
    /// A line that says the same, on the same papers, in the same relative
    /// order, and stands the same is left out. New numbers for the same papers
    /// are not a change.
    pub fn changes_since(&self, old: &Report) -> Changes {
        let papers = same_papers(self, old);
        let mut ids = HashMap::new();
        let mut read = |report: &Report| -> Vec<Vec<usize>> {
            let lines = report.lines.iter();
            lines.map(|l| words(&l.text, &mut ids)).collect()
        };
        let (new_words, old_words) = (read(self), read(old));
        let pairs = same_lines(&new_words, &old_words, ids.len());
        let moved = moved_flags(&pairs);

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
                moved: moved[n],
            };
            let as_it_was = change.words == Words::Same
                && !change.moved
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

/// For each new line, the place of the old line it was. First exact matches,
/// then lines that are clearly alike (plain Dice or shared rarer words), then
/// a single unmatched line standing between the same two matched neighbours.
fn same_lines(new: &[Vec<usize>], old: &[Vec<usize>], vocab: usize) -> Vec<Option<usize>> {
    let mut places: HashMap<&[usize], VecDeque<usize>> = HashMap::new();
    for (o, words) in old.iter().enumerate() {
        places.entry(words).or_default().push_back(o);
    }
    let mut pairs: Vec<Option<usize>> = new
        .iter()
        .map(|words| places.get_mut(words.as_slice())?.pop_front())
        .collect();

    let mut taken = vec![false; old.len()];
    pairs.iter().flatten().for_each(|&o| taken[o] = true);

    let free_new: Vec<usize> = (0..new.len()).filter(|&n| pairs[n].is_none()).collect();
    let free_old: Vec<usize> = (0..old.len()).filter(|&o| !taken[o]).collect();

    if !free_new.is_empty() && !free_old.is_empty() {
        let df_old = doc_freq(old, vocab);
        let df_new = doc_freq(new, vocab);
        let rare_cap = (old.len().max(new.len()) / 10).clamp(1, 200);
        let is_rare = |w: usize| df_old[w] <= rare_cap && df_new[w] <= rare_cap;

        let sorted = |all: &[Vec<usize>]| -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
            let mut full = Vec::with_capacity(all.len());
            let mut rare = Vec::with_capacity(all.len());
            for words in all {
                let mut s = words.clone();
                s.sort_unstable();
                let mut r: Vec<usize> = s.iter().copied().filter(|&w| is_rare(w)).collect();
                r.dedup();
                full.push(s);
                rare.push(r);
            }
            (full, rare)
        };
        let (new_s, new_r) = sorted(new);
        let (old_s, old_r) = sorted(old);

        let mut alike = Vec::new();
        let score_pair = |n: usize, o: usize| -> Option<usize> {
            let (a, b) = (&new_s[n], &old_s[o]);
            let both = a.len() + b.len();
            let all_dice = if 200 * a.len().min(b.len()) >= ALIKE * both {
                200 * shared(a, b) / both.max(1)
            } else {
                0
            };
            if all_dice >= ALIKE {
                return Some(1000 + all_dice);
            }
            let (ra, rb) = (&new_r[n], &old_r[o]);
            let min_r = ra.len().min(rb.len());
            if min_r >= RARE_MIN_SHARED {
                let both_r = ra.len() + rb.len();
                let sr = shared(ra, rb);
                if sr >= RARE_MIN_SHARED
                    && sr * 100 >= RARE_MIN_COV * min_r
                    && 200 * sr >= RARE_MIN_DICE * both_r
                {
                    return Some(200 * sr / both_r.max(1));
                }
            }
            None
        };

        if free_new.len().saturating_mul(free_old.len()) <= EXACT_PAIR_BUDGET {
            for &n in &free_new {
                for &o in &free_old {
                    if let Some(score) = score_pair(n, o) {
                        alike.push((score, n, o));
                    }
                }
            }
        } else {
            // Skip ubiquitous words so 2,000-line drafts stay fast.
            let idx_cap = (old.len() / 5).clamp(20, 200);
            let mut inv: Vec<Vec<usize>> = vec![Vec::new(); vocab];
            for &o in &free_old {
                let mut prev = None;
                for &w in &old_s[o] {
                    if prev != Some(w) && df_old[w] <= idx_cap {
                        inv[w].push(o);
                    }
                    prev = Some(w);
                }
            }
            let mut seen = vec![0u32; old.len()];
            let mut stamp = 0u32;
            let mut cands = Vec::new();
            for &n in &free_new {
                stamp = stamp.wrapping_add(1);
                if stamp == 0 {
                    seen.fill(0);
                    stamp = 1;
                }
                cands.clear();
                let mut prev = None;
                for &w in &new_s[n] {
                    if prev != Some(w) && df_old[w] <= idx_cap {
                        for &o in &inv[w] {
                            if seen[o] != stamp {
                                seen[o] = stamp;
                                cands.push(o);
                            }
                        }
                    }
                    prev = Some(w);
                }
                for &o in &cands {
                    if let Some(score) = score_pair(n, o) {
                        alike.push((score, n, o));
                    }
                }
            }
        }

        // The most alike first. Between equals, the closer line, then earlier.
        alike.sort_by_key(|&(score, n, o)| (std::cmp::Reverse(score), n.abs_diff(o), n));
        for (_, n, o) in alike {
            if pairs[n].is_none() && !taken[o] {
                pairs[n] = Some(o);
                taken[o] = true;
            }
        }
    }

    // Finally, pair a single unmatched old line with a single unmatched new line
    // standing between the exact same matched left and right neighbours.
    let mut old_to_new: Vec<Option<usize>> = vec![None; old.len()];
    for (n, opt_o) in pairs.iter().enumerate() {
        if let Some(o) = opt_o {
            old_to_new[*o] = Some(n);
        }
    }
    if old.len() >= 3 && new.len() >= 3 {
        for o in 1..old.len() - 1 {
            if taken[o] {
                continue;
            }
            if let (Some(nl), Some(nr)) = (old_to_new[o - 1], old_to_new[o + 1])
                && nr == nl + 2
                && pairs[nl + 1].is_none()
            {
                pairs[nl + 1] = Some(o);
                taken[o] = true;
            }
        }
    }

    pairs
}

fn doc_freq(lines: &[Vec<usize>], vocab: usize) -> Vec<usize> {
    let mut df = vec![0usize; vocab];
    let mut seen = vec![0u32; vocab];
    for (i, line) in lines.iter().enumerate() {
        let stamp = (i + 1) as u32;
        for &w in line {
            if seen[w] != stamp {
                seen[w] = stamp;
                df[w] += 1;
            }
        }
    }
    df
}

/// Marks which paired new lines had to move out of relative order, using the
/// longest increasing subsequence of old indices so the count is minimal.
fn moved_flags(pairs: &[Option<usize>]) -> Vec<bool> {
    let seq: Vec<(usize, usize)> = pairs
        .iter()
        .enumerate()
        .filter_map(|(n, o)| Some((n, (*o)?)))
        .collect();
    let mut moved = vec![false; pairs.len()];
    if seq.len() <= 1 {
        return moved;
    }
    let mut tails: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; seq.len()];
    for (i, &(_, o)) in seq.iter().enumerate() {
        let pos = tails.partition_point(|&ti| seq[ti].1 < o);
        if pos > 0 {
            prev[i] = Some(tails[pos - 1]);
        }
        if pos == tails.len() {
            tails.push(i);
        } else {
            tails[pos] = i;
        }
    }
    let mut keep = vec![false; seq.len()];
    let mut cur = tails.last().copied();
    while let Some(i) = cur {
        keep[i] = true;
        cur = prev[i];
    }
    for (i, &(n, _)) in seq.iter().enumerate() {
        if !keep[i] {
            moved[n] = true;
        }
    }
    moved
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
