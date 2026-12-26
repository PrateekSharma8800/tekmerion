//! Finds pairs of papers in one report where a review or meta-analysis lists
//! another paper in its reference list, so it can be suggested as "may already count it".

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::http::{Fetch, encode};
use crate::paper::clean_doi;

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

pub fn is_review(title: &str) -> bool {
    static REVIEW_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:meta[- ]analysis|systematic review|scoping review|literature review|umbrella review|narrative review|review of\b|synthesis)\b").unwrap()
    });
    REVIEW_RE.is_match(title)
}

/// Checks Crossref reference lists for all papers in a report.
///
/// A review or meta-analysis that lists another paper in the same report is
/// returned in `suggestions` as `"may already count it"` for user confirmation.
/// Papers without a DOI or without an available reference list are reported in
/// `unchecked` as `"couldn't check"`.
pub async fn find_includes(http: &impl Fetch, papers: &[ReportPaper]) -> IncludesCheck {
    let mut by_doi: HashMap<String, Vec<&str>> = HashMap::new();
    for paper in papers {
        if let Some(doi) = paper.doi.as_deref().and_then(clean_doi) {
            by_doi.entry(doi).or_default().push(&paper.id);
        }
    }

    let mut out = IncludesCheck::default();
    for paper in papers {
        let Some(doi) = paper.doi.as_deref().and_then(clean_doi) else {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: "no DOI".into(),
            });
            continue;
        };

        let url = format!("https://api.crossref.org/works/{}", encode(&doi));
        let Ok(page) = http.get(&url).await else {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: "Crossref could not be reached".into(),
            });
            continue;
        };
        if page.status != 200 {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: format!("Crossref answered {}", page.status),
            });
            continue;
        }
        let Ok(reply) = serde_json::from_slice::<Value>(&page.body) else {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: "Crossref sent bad JSON".into(),
            });
            continue;
        };

        let msg = &reply["message"];
        let Some(refs) = msg["reference"].as_array().filter(|r| !r.is_empty()) else {
            out.unchecked.push(UncheckedInclude {
                source_id: paper.id.clone(),
                status: "couldn't check",
                why: "no reference list available".into(),
            });
            continue;
        };

        let work_title = msg["title"][0].as_str().unwrap_or(&paper.title);
        if !is_review(&paper.title) && !is_review(work_title) {
            continue;
        }

        let mut seen = HashSet::new();
        for item in refs {
            let Some(ref_doi) = item["DOI"].as_str().and_then(clean_doi) else {
                continue;
            };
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
        }
    }
    out
}
