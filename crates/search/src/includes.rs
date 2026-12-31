//! Finds pairs of papers in one report where a review or meta-analysis lists
//! another paper in its reference list, so it can be suggested as "may already count it".

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::http::Fetch;
use crate::paper::clean_doi;
use crate::retraction::{Crossref, Why};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportPaper {
    pub id: String,
    pub title: String,
    pub doi: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludeSuggestion {
    pub source_id: String,
    pub includes_id: String,
    pub message: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UncheckedInclude {
    pub source_id: String,
    pub status: &'static str,
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncludesCheck {
    pub suggestions: Vec<IncludeSuggestion>,
    pub unchecked: Vec<UncheckedInclude>,
}

fn normalize_hyphens(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            _ => c,
        })
        .collect()
}

pub fn is_review(title: &str) -> bool {
    static REVIEW_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:meta-?\s?analy(?:sis|ses|tic(?:al)?)|systematic reviews?|scoping reviews?|literature reviews?|umbrella reviews?|narrative reviews?|review of\b|evidence synthesis|research synthesis|systematic synthesis)\b",
        )
        .unwrap()
    });
    // In a draft the title is the whole reference, with the name of the journal.
    static JOURNAL_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\bReview of \p{Lu}[^.,;]*,\s*\d").unwrap());
    let title = normalize_hyphens(title);
    REVIEW_RE.is_match(&JOURNAL_RE.replace_all(&title, ""))
}

fn norm_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = true;
    for c in normalize_hyphens(s).chars() {
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

fn why_text(why: Why) -> String {
    match why {
        Why::NoDoi => "no DOI".into(),
        Why::NotInCrossref => "not in Crossref".into(),
        Why::Unreachable => "Crossref could not be reached".into(),
        Why::BadReply => "Crossref sent bad JSON".into(),
    }
}

/// Checks Crossref reference lists for review/meta-analysis papers in a report,
/// sharing `crossref` so rate limits and 429 retries apply across all calls.
///
/// A review or meta-analysis that lists another paper in the same report is
/// returned in `suggestions` as `"may already count it"` for user confirmation.
/// Reviews without a DOI, without an available reference list, or with
/// DOI-less references when a report paper was not matched are reported in
/// `unchecked` as `"couldn't check"`.
pub async fn find_includes(
    http: &impl Fetch,
    crossref: &Crossref,
    papers: &[ReportPaper],
) -> IncludesCheck {
    let mut by_doi: HashMap<String, Vec<&str>> = HashMap::new();
    let mut by_title: Vec<(&str, String)> = Vec::new();
    for paper in papers {
        if let Some(doi) = paper.doi.as_deref().and_then(clean_doi) {
            by_doi.entry(doi).or_default().push(&paper.id);
        }
        let nt = norm_title(&paper.title);
        if !nt.is_empty() {
            by_title.push((&paper.id, nt));
        }
    }

    let mut review_dois: Vec<String> = Vec::new();
    for paper in papers {
        let maybe_review = paper.title.trim().is_empty() || is_review(&paper.title);
        if maybe_review
            && let Some(doi) = paper.doi.as_deref().and_then(clean_doi)
            && !review_dois.contains(&doi)
        {
            review_dois.push(doi);
        }
    }

    let works = crossref
        .fetch_works(http, &review_dois, "DOI,title,reference")
        .await;

    let mut out = IncludesCheck::default();
    for paper in papers {
        if !paper.title.trim().is_empty() && !is_review(&paper.title) {
            continue;
        }
        let Some(doi) = paper.doi.as_deref().and_then(clean_doi) else {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: "no DOI".into(),
            });
            continue;
        };

        let msg = match works.get(&doi) {
            Some(Ok(msg)) => msg,
            Some(Err(why)) => {
                out.unchecked.push(UncheckedInclude {
                    source_id: paper.id.clone(),
                    status: "couldn't check",
                    why: why_text(*why),
                });
                continue;
            }
            None => continue,
        };

        let work_title = msg["title"][0].as_str().unwrap_or(&paper.title);
        if !is_review(&paper.title) && !is_review(work_title) {
            continue;
        }

        let Some(refs) = msg["reference"].as_array().filter(|r| !r.is_empty()) else {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: "no reference list available".into(),
            });
            continue;
        };

        let mut seen: HashSet<&str> = HashSet::new();
        let mut no_doi = 0usize;
        for item in refs {
            if let Some(ref_doi) = item["DOI"].as_str().and_then(clean_doi) {
                if let Some(targets) = by_doi.get(&ref_doi) {
                    for &target_id in targets {
                        if target_id != paper.id && seen.insert(target_id) {
                            out.suggestions.push(IncludeSuggestion {
                                source_id: paper.id.clone(),
                                includes_id: target_id.to_string(),
                                message: "may already count it",
                            });
                        }
                    }
                }
                continue;
            }

            no_doi += 1;
            let article_title = item["article-title"]
                .as_str()
                .map(norm_title)
                .filter(|t| !t.is_empty());
            let unstructured = item["unstructured"]
                .as_str()
                .map(norm_title)
                .filter(|t| !t.is_empty());

            for (target_id, target_title) in &by_title {
                if *target_id == paper.id || seen.contains(*target_id) {
                    continue;
                }
                let matched_article = article_title.as_deref() == Some(target_title.as_str());
                let matched_unstructured = target_title.split_whitespace().count() >= 3
                    && target_title.len() >= 12
                    && unstructured
                        .as_deref()
                        .is_some_and(|u| u.contains(target_title.as_str()));
                if (matched_article || matched_unstructured) && seen.insert(*target_id) {
                    out.suggestions.push(IncludeSuggestion {
                        source_id: paper.id.clone(),
                        includes_id: (*target_id).to_string(),
                        message: "may already count it",
                    });
                }
            }
        }

        let missed_paper = papers
            .iter()
            .any(|p| p.id != paper.id && !seen.contains(p.id.as_str()));
        if no_doi > 0 && missed_paper {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: format!("{no_doi} of its {} references have no DOI", refs.len()),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_review_matches_plural_systematic_reviews() {
        assert!(is_review("An overview of systematic reviews on AI tutors"));
        assert!(is_review("Scoping reviews in higher education"));
    }
}
