//! Looks for a second paper while a line still has one (#67). `find_proof` only
//! looks after a line has fallen.
//!
//! It only suggests: a paper that backs the line or says otherwise is saved in
//! the record with its quote, and no line is linked to it. The user does that,
//! or doesn't. A paper that does neither is not saved.

use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;

use server::{Store as Record, Who};
use tekmerion_core as core;

use crate::publish::{add_findings, claims_of, failed, fits, known, unique, verdict};
use crate::record::{Claim, Source, Verdict};
use crate::{Error, Models, Search, Transport, review};

/// Lines one check searches for. Each costs a search, one request for each
/// paper it opens and the checks, out of a small free quota for the day.
pub const SECOND_LINES: usize = 3;

const STANCE: &str = "For each item, say how the quote, copied from a paper, bears on the line. \
Judge only from these words and do not use outside knowledge. \
Each answer is an object: {\"stance\": \"backs\" | \"against\" | \"neither\"}. \
\"backs\" only when the quote itself says what the line says, \
\"against\" only when it reports the opposite or that the effect did not happen, \
and otherwise \"neither\". A quote that only asks for more research, gives a \
limit or speaks of something narrower or different is \"neither\".";

/// What was found for one line.
#[derive(Debug, PartialEq, Serialize)]
pub struct Second {
    pub line: String,
    /// Claims from other papers that back the line. Both lists empty means
    /// nothing was found.
    pub backs: Vec<String>,
    /// Claims from other papers that say otherwise.
    pub against: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct SecondSearch {
    /// The lines searched for, those on the heaviest paper first.
    pub lines: Vec<Second>,
    /// Lines with one paper that were over the limit.
    pub left: Vec<String>,
}

/// For each line that has one paper, looks for another one. `private_ai` must
/// say that the providers don't train on what we send, when the report is the
/// user's own draft. `searched` are the lines that had a turn before, the
/// latest first. Those that waited longest go first now, so asking again gets
/// to every line.
pub async fn find_second<T: Transport, S: Search>(
    models: &Models<T>,
    search: &S,
    record: &Record,
    report_id: &str,
    private_ai: bool,
    searched: &[String],
) -> Result<SecondSearch, Error> {
    let report = record.get(report_id).map_err(failed)?;
    if report.kind == core::Kind::Draft && !private_ai {
        return Err(Error::Api(
            "a private draft can't go to the free AI we use now".into(),
        ));
    }
    let mut waiting = one_paper(&report);
    // Stable, so the heaviest paper still comes first among the new ones.
    waiting.sort_by_key(|line| {
        let ago = searched.iter().position(|s| s == line);
        std::cmp::Reverse(ago.unwrap_or(usize::MAX))
    });
    let left = waiting.split_off(waiting.len().min(SECOND_LINES));

    let mut lines = Vec::new();
    for id in waiting {
        lines.push(second_for(models, search, record, report_id, &id).await?);
    }
    Ok(SecondSearch { lines, left })
}

/// The lines that stand on one paper and have not fallen, those on the
/// heaviest paper first. Two papers where one counts or repeats the other are
/// one.
fn one_paper(report: &core::Report) -> Vec<String> {
    let heaviest: Vec<String> = report.leaning().into_iter().map(|l| l.source).collect();
    let mut lines: Vec<(usize, String)> = report
        .judge()
        .into_iter()
        .filter(|now| !matches!(now.state, core::State::Falls | core::State::Dropped))
        .filter_map(|now| {
            if !one_leg(report, &now.left) {
                return None;
            }
            let at = heaviest
                .iter()
                .position(|source| now.left.contains(source))?;
            Some((at, now.line))
        })
        .collect();
    // Stable, so lines on the same paper stay in the report's order.
    lines.sort_by_key(|(at, _)| *at);
    lines.into_iter().map(|(_, line)| line).collect()
}

/// Whether all these papers come down to one.
fn one_leg(report: &core::Report, papers: &[String]) -> bool {
    let Some((first, rest)) = papers.split_first() else {
        return false;
    };
    let mut joined = vec![first];
    let mut rest: Vec<&String> = rest.iter().collect();
    let mut at = 0;
    while at < joined.len() {
        let one = joined[at];
        let (same, other): (Vec<&String>, Vec<&String>) =
            rest.into_iter().partition(|two| linked(report, one, two));
        joined.extend(same);
        rest = other;
        at += 1;
    }
    rest.is_empty()
}

/// Whether one of these two papers counts or repeats the other, or they are two
/// copies of one.
fn linked(report: &core::Report, a: &str, b: &str) -> bool {
    let points = |from: &str, to: &str| {
        let source = report.sources.iter().find(|s| s.id == from);
        source.is_some_and(|s| s.includes.iter().any(|inside| inside == to))
            || report.claims.iter().any(|c| {
                c.source_id == from
                    && c.review.as_ref().and_then(|r| r.origin.as_deref()) == Some(to)
            })
    };
    let title = |id: &str| report.sources.iter().find(|s| s.id == id).map(|s| &s.title);
    let copies = match (title(a), title(b)) {
        (Some(a), Some(b)) => same_title(a, b) || same_title(b, a),
        _ => false,
    };
    copies || points(a, b) || points(b, a)
}

/// Letters and digits only, in lower case.
fn title_key(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `saved` names the paper titled `found`. In a pasted draft the saved
/// title is the whole reference, so the title can be a part of it.
fn same_title(saved: &str, found: &str) -> bool {
    let (saved, found) = (title_key(saved), title_key(found));
    // A very short title could be a part of anything.
    !found.is_empty() && (saved == found || (found.len() >= 20 && saved.contains(&found)))
}

/// One quote a search found that could back the line, or say otherwise.
struct Candidate {
    /// The record's claim id when it has this quote already, else one of ours.
    claim: Claim,
    /// `None` when the record has it already.
    new: bool,
}

async fn second_for<T: Transport, S: Search>(
    models: &Models<T>,
    search: &S,
    record: &Record,
    report_id: &str,
    line_id: &str,
) -> Result<Second, Error> {
    let report = record.get(report_id).map_err(failed)?;
    let line = report.lines.iter().find(|l| l.id == line_id);
    let line = line.map(|l| without_citations(&l.text)).unwrap_or_default();
    let (mut sources, claims) = search.find(std::slice::from_ref(&line)).await?;

    // The record's claims go first, so the Skeptic can compare with them.
    let mut all = claims_of(&report);
    let old = all.len();
    // They are here to be compared with, not to be reviewed again.
    for claim in &mut all {
        claim.review.get_or_insert(crate::record::Review {
            verdict: Verdict::Unclear,
            origin: None,
            disputed_by: Vec::new(),
        });
    }
    // The papers that may be offered, under the id the record or the search has.
    let mut usable = Vec::new();
    let mut titles: Vec<String> = Vec::new();
    for source in &sources {
        let saved = known(&report, source);
        let id = saved.map_or_else(|| source.id.clone(), |s| s.id.clone());
        // The record may know of a retraction the search did not get.
        let retracted = source.retracted
            || source.notice == core::Notice::Retracted
            || saved.is_some_and(|s| s.notice == core::Notice::Retracted);
        let out = saved.is_some_and(|s| s.crossed_out);
        // A preprint and the printed paper are one, so only the first is taken.
        let title = title_key(&source.title);
        let twice = !title.is_empty() && titles.contains(&title);
        if !retracted && !out && !twice && independent(&report, line_id, &id, &source.title) {
            usable.push((source.id.clone(), id));
        }
        // Kept for one that is retracted too, so its copy is not offered.
        titles.push(title);
    }
    let mut candidates = Vec::new();
    for claim in claims.iter().filter(|c| fits(c)) {
        let Some((_, source_id)) = usable.iter().find(|(found, _)| *found == claim.source_id)
        else {
            continue;
        };
        let had = report
            .claims
            .iter()
            .find(|c| &c.source_id == source_id && c.quote == claim.quote);
        match had {
            // Passed its check, and does not count a retracted paper.
            Some(had) if report.holds(&had.id) => candidates.push(Candidate {
                claim: Claim {
                    id: had.id.clone(),
                    ..claim.clone()
                },
                new: false,
            }),
            Some(_) => {}
            None => all.push(Claim {
                id: format!("new{}", all.len() - old),
                source_id: source_id.clone(),
                review: None,
                ..claim.clone()
            }),
        }
    }
    // Only the new ones are sent for review.
    if all.len() > old {
        review(models, &mut all).await?;
    }
    let origins: Vec<String> = report
        .claims
        .iter()
        .filter(|c| on_line(&report, line_id, &c.id))
        .filter_map(|c| c.review.as_ref()?.origin.clone())
        .collect();
    let had: Vec<String> = report
        .claims
        .iter()
        .filter(|c| on_line(&report, line_id, &c.id))
        .map(|c| c.source_id.clone())
        .collect();
    for claim in all.split_off(old) {
        let passed = claim.review.as_ref().is_some_and(|r| {
            r.verdict == Verdict::Supported
                // Not a repeat of the paper the line has, or the other way round.
                && !r.origin.as_ref().is_some_and(|o| had.contains(o))
                && !origins.contains(&claim.source_id)
        });
        if passed {
            candidates.push(Candidate { claim, new: true });
        }
    }

    let items: Vec<Value> = candidates
        .iter()
        .map(|c| json!({ "line": line, "quote": c.claim.quote }))
        .collect();
    let mut answers = vec![None; items.len()];
    models.check_many(STANCE, &items, &mut answers).await?;

    let (mut backs, mut against, mut skipped) = (Vec::new(), Vec::new(), 0);
    for (candidate, answer) in candidates.iter().zip(answers) {
        match answer.as_ref().and_then(|a| a["stance"].as_str()) {
            Some("backs") => backs.push(candidate),
            Some("against") => against.push(candidate),
            Some("neither") => {}
            _ => skipped += 1,
        }
    }

    // Save the papers that matter. One the record already has is passed too,
    // so that a new notice on it shows.
    let kept: Vec<&Candidate> = backs.iter().chain(&against).copied().collect();
    let new: Vec<Claim> = kept
        .iter()
        .filter(|c| c.new)
        .map(|c| c.claim.clone())
        .collect();
    let mut keep: Vec<Claim> = Vec::new();
    for claim in &new {
        // Under the id the search gave the paper.
        let found = usable.iter().find(|(_, id)| *id == claim.source_id);
        if let Some((found, _)) = found {
            keep.push(Claim {
                source_id: found.clone(),
                ..claim.clone()
            });
        }
    }
    sources.retain(|s: &Source| {
        known(&report, s).is_some() || keep.iter().any(|c| c.source_id == s.id)
    });
    let ids = add_findings(record, report_id, &sources, &keep)?;

    let saved = record.get(report_id).map_err(failed)?;
    let record_id = |candidate: &Candidate| {
        if !candidate.new {
            return Some(candidate.claim.id.clone());
        }
        let found = usable
            .iter()
            .find(|(_, id)| *id == candidate.claim.source_id)?;
        let source_id = ids.get(&found.0)?;
        let claim = saved
            .claims
            .iter()
            .find(|c| &c.source_id == source_id && c.quote == candidate.claim.quote)?;
        Some(claim.id.clone())
    };
    for candidate in kept.iter().filter(|c| c.new) {
        let (Some(id), Some(found)) = (record_id(candidate), &candidate.claim.review) else {
            continue;
        };
        let origin = found
            .origin
            .as_deref()
            .and_then(|o| record_source(&ids, &saved, o));
        let mut disputed_by = unique(&found.disputed_by);
        disputed_by.retain(|id| report.claims.iter().any(|c| &c.id == id));
        let checked = core::Review {
            verdict: verdict(found.verdict),
            origin: origin.filter(|o| Some(o) != source_of(&saved, &id).as_ref()),
            disputed_by,
        };
        record
            .set_review(report_id, &id, checked, Who::Agent("Skeptic"))
            .map_err(failed)?;
    }

    // A paper that repeats another one offered is saved, and the record knows
    // it repeats, but it is not offered as one more paper.
    let saved = record.get(report_id).map_err(failed)?;
    let mut repeats = Vec::new();
    let mut offered = |list: &[&Candidate]| {
        let ids = unique(&list.iter().filter_map(|c| record_id(c)).collect::<Vec<_>>());
        let papers: Vec<String> = ids.iter().filter_map(|id| source_of(&saved, id)).collect();
        // One at a time, so that two which name each other don't both go.
        let mut gone: Vec<String> = Vec::new();
        let mut kept = Vec::new();
        for id in ids {
            let claim = saved.claims.iter().find(|c| c.id == id);
            let repeats_one = claim.is_some_and(|claim| {
                let first = claim.review.as_ref().and_then(|r| r.origin.as_ref());
                first.is_some_and(|first| {
                    first != &claim.source_id && papers.contains(first) && !gone.contains(first)
                })
            });
            match repeats_one {
                true => {
                    gone.extend(source_of(&saved, &id));
                    repeats.push(id);
                }
                false => kept.push(id),
            }
        }
        kept
    };
    let out = Second {
        line: line_id.into(),
        backs: offered(&backs),
        against: offered(&against),
    };

    let mut what = match (out.backs.is_empty(), out.against.is_empty()) {
        (true, true) => format!("Looked for a second paper for {line_id}. Nothing found."),
        _ => format!(
            "Looked for a second paper for {line_id}. Backing it: {}. Against it: {}.",
            named(&out.backs),
            named(&out.against)
        ),
    };
    if !repeats.is_empty() {
        what.push_str(&format!(
            " Not counted, as they repeat one of these: {}.",
            named(&repeats)
        ));
    }
    if skipped > 0 {
        what.push_str(&format!(" Quotes that could not be checked: {skipped}."));
    }
    record
        .note(report_id, Who::Agent("Discovery"), &what)
        .map_err(failed)?;
    Ok(out)
}

/// The record's id for a paper named by the search's id or the record's.
fn record_source(ids: &HashMap<String, String>, report: &core::Report, id: &str) -> Option<String> {
    let id = ids.get(id).map_or(id, String::as_str);
    report
        .sources
        .iter()
        .any(|s| s.id == id)
        .then(|| id.to_string())
}

fn source_of(report: &core::Report, claim_id: &str) -> Option<String> {
    let claim = report.claims.iter().find(|c| c.id == claim_id);
    claim.map(|c| c.source_id.clone())
}

fn on_line(report: &core::Report, line_id: &str, claim_id: &str) -> bool {
    let line = report.lines.iter().find(|l| l.id == line_id);
    line.is_some_and(|l| l.claims.iter().any(|c| c == claim_id))
}

/// Whether this paper is neither one the line already has, nor a copy of one,
/// nor one that counts it, nor one it counts.
fn independent(report: &core::Report, line_id: &str, new: &str, title: &str) -> bool {
    let includes = |a: &str, b: &str| {
        let source = report.sources.iter().find(|s| s.id == a);
        source.is_some_and(|s| s.includes.iter().any(|inside| inside == b))
    };
    report
        .claims
        .iter()
        .filter(|c| on_line(report, line_id, &c.id))
        .all(|old| {
            let had = old.source_id.as_str();
            let copy = report
                .sources
                .iter()
                .any(|s| s.id == had && same_title(&s.title, title));
            had != new && !copy && !includes(new, had) && !includes(had, new)
        })
}

/// `Tests help memory [1, 2].` without the `[1, 2]`, which a search would read
/// as words.
fn without_citations(text: &str) -> String {
    let mut out = String::new();
    for (n, part) in text.split('[').enumerate() {
        match part.split_once(']') {
            Some((inside, rest)) if n > 0 && inside.contains(|c: char| c.is_ascii_digit()) => {
                out.push_str(rest);
            }
            _ => {
                if n > 0 {
                    out.push('[');
                }
                out.push_str(part);
            }
        }
    }
    let out = without_raised(&without_round(&out));
    let mut out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    for mark in [".", ",", ";", ":"] {
        out = out.replace(&format!(" {mark}"), mark);
    }
    out
}

/// Takes out `(1)` or `(2-4)`. A year such as `(2019)` stays.
fn without_round(text: &str) -> String {
    let number = |n: &str| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit());
    let cites = |inside: &str| {
        inside
            .split([',', '-', '–'])
            .all(|piece| number(piece.trim()))
    };
    let mut out = String::new();
    for (n, part) in text.split('(').enumerate() {
        match part.split_once(')') {
            Some((inside, rest)) if n > 0 && cites(inside) => out.push_str(rest),
            _ => {
                if n > 0 {
                    out.push('(');
                }
                out.push_str(part);
            }
        }
    }
    out
}

/// Takes out raised numbers that cite, as in `memory¹`. The `²` of `m²` or
/// `cm²` stays.
fn without_raised(text: &str) -> String {
    let raised = |c: char| "⁰¹²³⁴⁵⁶⁷⁸⁹".contains(c);
    let mut out = String::new();
    let mut cutting = false;
    for c in text.chars() {
        if raised(c) {
            let word = out.chars().rev().take_while(|c| c.is_alphabetic()).count();
            let after_mark = out.ends_with(['.', ',', ';', ':', ')']);
            cutting = cutting || word >= 3 || after_mark;
            if cutting {
                continue;
            }
        } else if cutting && matches!(c, ',' | '-' | '–' | '⁻') {
            // `¹,²`, but not the comma that ends the words before it.
            continue;
        } else {
            cutting = false;
        }
        out.push(c);
    }
    out
}

fn named(ids: &[String]) -> String {
    match ids.is_empty() {
        true => "none".into(),
        false => ids.join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_found_inside_a_whole_reference() {
        let reference = "Kestin et al. (2025). AI tutoring outperforms in-class active learning.";
        let found = "AI Tutoring Outperforms In-Class Active Learning";
        assert!(same_title(reference, found));
        assert!(same_title("Memory.", "memory"));
        // Too short to be looked for inside another title.
        assert!(!same_title("Memory and sleep", "Memory"));
        assert!(!same_title(reference, ""));
    }

    #[test]
    fn citations_are_taken_out_of_what_is_searched() {
        for (line, searched) in [
            ("Tests help memory [1, 2].", "Tests help memory."),
            ("Tests help memory (1).", "Tests help memory."),
            ("Tests help (2-4) memory¹.", "Tests help memory."),
            (
                "Tests help memory.¹,² So test.",
                "Tests help memory. So test.",
            ),
            (
                "Since (2019) a 5 m² room [sic].",
                "Since (2019) a 5 m² room [sic].",
            ),
        ] {
            assert_eq!(without_citations(line), searched, "{line}");
        }
    }
}
