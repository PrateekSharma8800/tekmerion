//! Checks a saved draft against the papers it cites, and writes what was found
//! into the same report. What the user crossed out or changed stays.
//! A paper we couldn't open can be checked against a PDF that the user adds.

use std::collections::HashSet;
use std::sync::Mutex;

use agents::{
    DraftLine, Error, Line, LinkedBy, Models, Papers, Reference, Transport,
    check_draft_without_links, link, same_papers,
};
use search::{Fetch, Library, Text, select_passages};
use server::{Checked, JobState, Store};
use tekmerion_core::{Claim, LinkedBy as Linked, Notice, Problem, Report, Verdict};

use crate::added::Added;

/// Saved after so many papers, so a limit or a restart loses little.
const AT_ONCE: usize = 5;
/// Long papers are trimmed via BM25 to fit inside the model check window.
const MAX_CHECK_PAPER: usize = 55_000;

/// One line and one paper it cites, by their places in the report.
struct Waiting {
    line: usize,
    source: usize,
    claim: String,
}

/// The papers, and which of them were read in full.
struct Shelf<'a, H> {
    library: &'a Library,
    http: &'a H,
    /// The user's own copy. Then nothing is asked from the libraries.
    added: Option<&'a Added>,
    /// Draft lines used as BM25 queries when a paper exceeds `MAX_CHECK_PAPER`.
    queries: Vec<String>,
    whole: Mutex<HashSet<String>>,
}

fn bare_doi(doi: &str) -> Option<String> {
    let doi = doi.trim().to_ascii_lowercase();
    let bare = doi.split_once("doi.org/").map_or(&*doi, |(_, rest)| rest);
    let bare = bare.strip_prefix("doi:").unwrap_or(bare).trim();
    (!bare.is_empty()).then(|| bare.to_string())
}

fn key(paper: &Reference) -> String {
    if let Some(doi) = paper.doi.as_deref().and_then(bare_doi).or_else(|| {
        let url = paper.url.as_deref()?;
        bare_doi(url.to_ascii_lowercase().split_once("doi.org/")?.1)
    }) {
        return format!("doi:{doi}");
    }
    if let Some(url) = paper
        .url
        .as_deref()
        .map(|u| u.trim().trim_end_matches('/'))
        .filter(|u| !u.is_empty())
    {
        return format!("url:{url}");
    }
    format!("title:{}", paper.title)
}

fn merge_references(references: &[Reference], same: &[usize]) -> Vec<Reference> {
    let mut merged: Vec<Reference> = Vec::new();
    for (reference, &at) in references.iter().zip(same) {
        match merged.get_mut(at) {
            Some(first) => {
                let doi = first.doi.take().filter(|d| bare_doi(d).is_some());
                first.doi = doi.or_else(|| reference.doi.clone());
                first.url = first.url.take().or_else(|| reference.url.clone());
            }
            None => merged.push(reference.clone()),
        }
    }
    merged
}

impl<H: Fetch> Papers for Shelf<'_, H> {
    async fn open(&self, paper: &Reference) -> Result<String, String> {
        let (text, whole) = match self.added {
            Some(added) => (added.text.clone(), added.whole),
            None => {
                let (doi, url) = (paper.doi.as_deref(), paper.url.as_deref());
                let opened = self.library.open(self.http, doi, url).await?;
                (opened.text, opened.whole)
            }
        };
        let (text, trimmed) = select_passages(&text, &self.queries, MAX_CHECK_PAPER);
        // Never mark a trimmed excerpt as the whole paper, so missing quotes stay "unclear".
        if whole && !trimmed {
            let mut whole = self.whole.lock().unwrap_or_else(|e| e.into_inner());
            whole.insert(key(paper));
        }
        Ok(text)
    }

    /// Looked up when the draft was saved, and again every day.
    async fn notice(&self, _: &Reference) -> Notice {
        Notice::NotChecked
    }

    fn holds(&self, paper: &str, quote: &str) -> bool {
        Text::new(paper).holds(quote)
    }
}

/// Answers with what to tell the user at the end.
pub(crate) async fn check<T: Transport, H: Fetch>(
    models: &Models<T>,
    library: &Library,
    http: &H,
    store: &Store,
    job: &str,
    report: &str,
) -> Result<Option<String>, Error> {
    let failed = |e: server::Error| Error::Store(e.to_string());
    let draft = store.get(report).map_err(failed)?;
    let waiting = waiting(&draft);
    let mut papers: Vec<usize> = waiting.iter().map(|w| w.source).collect();
    papers.sort_unstable();
    papers.dedup();

    for (n, some) in papers.chunks(AT_ONCE).enumerate() {
        let say = format!("Read {} of {} papers", n * AT_ONCE, papers.len());
        store
            .set_job(job, JobState::Working, Some(&say))
            .map_err(failed)?;
        let found = read(models, library, http, None, &draft, &waiting, some).await?;
        store.save_check(report, &found, None).map_err(failed)?;
    }

    // Again from the record, because the user may have worked on it meanwhile.
    let draft = store.get(report).map_err(failed)?;
    let mut lines: Vec<Line> = draft.lines.iter().map(line).collect();
    let linked = match link(models, &mut lines).await {
        Ok(()) => {
            let links = lines
                .into_iter()
                .map(|l| {
                    let mut rests_on = Vec::with_capacity(l.rests_on.len());
                    for id in l.rests_on {
                        if !rests_on.contains(&id) {
                            rests_on.push(id);
                        }
                    }
                    (l.id, rests_on)
                })
                .collect();
            store.save_links(report, links).map_err(failed)?;
            true
        }
        // What was found in the papers is worth having without the links.
        Err(Error::BadReply(_)) => false,
        Err(e) => return Err(e),
    };
    Ok(summary(&store.get(report).map_err(failed)?, linked))
}

/// Whether a PDF of this paper would settle anything.
pub(crate) fn can_add(draft: &Report, source: &str) -> Result<(), Problem> {
    let at = draft.sources.iter().position(|s| s.id == source);
    let at = at.ok_or_else(|| Problem::NotFound(format!("source {source}")))?;
    let no = |why: &str| Err(Problem::Invalid(why.into()));
    if draft.sources[at].crossed_out {
        return no("this paper is crossed out, so its PDF would change nothing");
    }
    match waiting(draft).iter().any(|w| w.source == at) {
        true => Ok(()),
        false => no("no line still waits for this paper"),
    }
}

/// Checks the lines that wait for one paper against the PDF that the user
/// added, and nothing else. Answers with what to tell the user.
pub(crate) async fn check_added<T: Transport, H: Fetch>(
    models: &Models<T>,
    library: &Library,
    http: &H,
    store: &Store,
    report: &str,
    added: &Added,
) -> Result<String, Error> {
    let failed = |e: server::Error| Error::Store(e.to_string());
    let draft = store.get(report).map_err(failed)?;
    let at = draft.sources.iter().position(|s| s.id == added.source);
    let mut waiting = waiting(&draft);
    waiting.retain(|w| Some(w.source) == at);
    let (Some(at), false) = (at, waiting.is_empty()) else {
        // The user did something else with it meanwhile.
        return Ok("No line still waits for this paper.".into());
    };
    let changed = "The paper changed. Please check the citation again.";
    if draft.sources[at].doi != added.doi {
        return Ok(changed.into());
    }
    let found = read(models, library, http, Some(added), &draft, &waiting, &[at]).await?;
    // Nobody can look this file up again, so the log must say where the words
    // are from.
    let note = format!(
        "Added a PDF of {}. What comes next about this paper was checked against that file",
        added.source
    );
    if !store
        .save_check(report, &found, Some(&note))
        .map_err(failed)?
    {
        return Ok(changed.into());
    }

    let lines = |which: fn(&Checked) -> bool| {
        let of = waiting.iter().filter(|w| {
            let mut found = found.iter().filter(|f| f.claim == w.claim);
            found.any(which)
        });
        of.map(|w| draft.lines[w.line].id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut say = Vec::new();
    for (lines, what) in [
        (
            lines(|f| f.verdict == Some(Verdict::Supported)),
            "The PDF backs",
        ),
        (
            lines(|f| f.verdict == Some(Verdict::NotSupported)),
            "The PDF doesn't back",
        ),
        (
            lines(|f| !matches!(f.verdict, Some(Verdict::Supported | Verdict::NotSupported))),
            "Still couldn't check",
        ),
    ] {
        if !lines.is_empty() {
            say.push(format!("{what} {lines}."));
        }
    }
    Ok(say.join(" "))
}

/// The citations that still need words from their paper. One that the paper
/// didn't back, or that has words already, is settled.
fn waiting(draft: &Report) -> Vec<Waiting> {
    let mut all = Vec::new();
    for (line, claim) in citations(draft) {
        let settled = claim.review.as_ref().map(|r| r.verdict) == Some(Verdict::NotSupported);
        if settled || !claim.quote.trim().is_empty() {
            continue;
        }
        let source = draft.sources.iter().position(|s| s.id == claim.source_id);
        if let Some(source) = source.filter(|&s| !draft.sources[s].crossed_out) {
            all.push(Waiting {
                line,
                source,
                claim: claim.id.clone(),
            });
        }
    }
    all
}

/// Every line that is still in the draft, with each claim under it.
fn citations(draft: &Report) -> impl Iterator<Item = (usize, &Claim)> {
    let lines = draft.lines.iter().enumerate().filter(|(_, l)| !l.dropped);
    lines.flat_map(|(n, line)| {
        let claims = draft.claims.iter();
        claims
            .filter(|c| line.claims.contains(&c.id))
            .map(move |c| (n, c))
    })
}

/// Reads `papers`, and finds the words in them for each line that cites them.
async fn read<T: Transport, H: Fetch>(
    models: &Models<T>,
    library: &Library,
    http: &H,
    added: Option<&Added>,
    draft: &Report,
    waiting: &[Waiting],
    papers: &[usize],
) -> Result<Vec<Checked>, Error> {
    let failed = |e: server::Error| Error::Store(e.to_string());
    let now: Vec<&Waiting> = waiting
        .iter()
        .filter(|w| papers.contains(&w.source))
        .collect();
    let mut lines: Vec<usize> = now.iter().map(|w| w.line).collect();
    lines.dedup();
    let place = |w: &Waiting| papers.iter().position(|&p| p == w.source);
    let asked: Vec<DraftLine> = lines
        .iter()
        .map(|&n| DraftLine {
            text: draft.lines[n].text.clone(),
            cites: now
                .iter()
                .filter(|w| w.line == n)
                .filter_map(|w| place(w))
                .collect(),
        })
        .collect();
    let references: Vec<Reference> = papers
        .iter()
        .map(|&p| Reference {
            title: draft.sources[p].title.clone(),
            doi: draft.sources[p].doi.clone(),
            url: draft.sources[p].url.clone(),
        })
        .collect();

    let shelf = Shelf {
        library,
        http,
        added,
        queries: asked.iter().map(|l| l.text.clone()).collect(),
        whole: Mutex::default(),
    };
    // On paper of its own, because the draft is in the record already.
    let scratch = Store::in_memory().map_err(failed)?;
    let id = check_draft_without_links(
        models,
        &shelf,
        &scratch,
        None,
        "Draft",
        &asked,
        &references,
        true,
    )
    .await?;
    let result = scratch.get(&id).map_err(failed)?;
    let whole = shelf.whole.into_inner().unwrap_or_else(|e| e.into_inner());
    // Two references to one paper became one source there.
    let same = same_papers(&references);
    let merged = merge_references(&references, &same);

    let mut found = Vec::new();
    for w in now {
        let (Some(at), Some(n)) = (place(w), lines.iter().position(|&l| l == w.line)) else {
            continue;
        };
        let source = &result.sources[same[at]].id;
        let claim = result
            .claims
            .iter()
            .find(|c| c.source_id == *source && result.lines[n].claims.contains(&c.id));
        let Some(claim) = claim else {
            continue;
        };
        let verdict = claim.review.as_ref().map(|r| r.verdict);
        found.push(Checked {
            source: draft.sources[w.source].id.clone(),
            doi: draft.sources[w.source].doi.clone(),
            claim: w.claim.clone(),
            quote: claim.quote.clone(),
            verdict: match verdict {
                // The rest of the paper may say it.
                Some(Verdict::NotSupported) if !whole.contains(&key(&merged[same[at]])) => {
                    Some(Verdict::Unclear)
                }
                other => other,
            },
        });
    }
    Ok(found)
}

fn line(line: &tekmerion_core::Line) -> Line {
    Line {
        id: line.id.clone(),
        text: line.text.clone(),
        rests_on: line.rests_on.clone(),
        linked_by: match line.linked_by {
            Linked::Agent => LinkedBy::Agent,
            Linked::User => LinkedBy::User,
        },
        dropped: line.dropped,
        ..Line::default()
    }
}

/// Says what is missing, and never that all is well.
fn summary(draft: &Report, linked: bool) -> Option<String> {
    let verdicts: Vec<Option<Verdict>> = citations(draft)
        .map(|(_, c)| c.review.as_ref().map(|r| r.verdict))
        .collect();
    let settled = [Some(Verdict::Supported), Some(Verdict::NotSupported)];
    let open = verdicts.iter().filter(|v| !settled.contains(v)).count();
    let mut say = Vec::new();
    if open > 0 {
        say.push(format!(
            "Couldn't check {open} of {} citations.",
            verdicts.len()
        ));
    }
    if !linked {
        say.push("Couldn't work out which lines rest on other lines.".to_string());
    }
    (!say.is_empty()).then(|| say.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference(title: &str, doi: Option<&str>, url: Option<&str>) -> Reference {
        Reference {
            title: title.to_string(),
            doi: doi.map(str::to_string),
            url: url.map(str::to_string),
        }
    }

    #[test]
    fn merged_url_and_doi_references_keep_the_same_whole_key() {
        let refs = [
            reference("First", None, Some("https://doi.org/10.1000/ABC")),
            reference("Second", Some("10.1000/abc"), None),
        ];
        let same = same_papers(&refs);
        let merged = merge_references(&refs, &same);
        assert_eq!(same, [0, 0]);
        assert_eq!(key(&refs[0]), key(&merged[same[0]]));
        assert_eq!(key(&refs[1]), key(&merged[same[1]]));
        assert_eq!(key(&merged[0]), "doi:10.1000/abc");
    }

    #[test]
    fn duplicate_url_references_with_trailing_slash_keep_the_same_whole_key() {
        let refs = [
            reference("First", Some("  "), Some("https://example.org/paper/")),
            reference("Second", None, Some("https://example.org/paper")),
        ];
        let same = same_papers(&refs);
        let merged = merge_references(&refs, &same);
        assert_eq!(same, [0, 0]);
        assert_eq!(key(&refs[0]), key(&merged[same[0]]));
        assert_eq!(key(&refs[1]), key(&merged[same[1]]));
        assert_eq!(key(&merged[0]), "url:https://example.org/paper");
    }
}
