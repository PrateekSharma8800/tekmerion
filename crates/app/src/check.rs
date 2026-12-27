//! Checks a saved draft against the papers it cites, and writes what was found
//! into the same report. What the user crossed out or changed stays.

use std::collections::HashSet;
use std::sync::Mutex;

use agents::{
    DraftLine, Error, Line, LinkedBy, Models, Papers, Reference, Transport, check_draft, link,
    same_papers,
};
use search::{Fetch, Library, Text};
use server::{Checked, JobState, Store};
use tekmerion_core::{Claim, LinkedBy as Linked, Notice, Report, Verdict};

/// Saved after so many papers, so a limit or a restart loses little.
const AT_ONCE: usize = 5;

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
    whole: Mutex<HashSet<String>>,
}

fn key(paper: &Reference) -> String {
    format!("{:?} {:?}", paper.doi, paper.url)
}

impl<H: Fetch> Papers for Shelf<'_, H> {
    async fn open(&self, paper: &Reference) -> Result<String, String> {
        let (doi, url) = (paper.doi.as_deref(), paper.url.as_deref());
        let opened = self.library.open(self.http, doi, url).await?;
        if opened.whole {
            let mut whole = self.whole.lock().unwrap_or_else(|e| e.into_inner());
            whole.insert(key(paper));
        }
        Ok(opened.text)
    }

    /// Looked up when the draft was saved, and again every day.
    async fn notice(&self, _: &Reference) -> Notice {
        Notice::NotChecked
    }

    fn holds(&self, paper: &str, quote: &str) -> bool {
        Text::new(paper).holds(quote)
    }
}

struct ProvidedPaper {
    text: String,
}

impl Papers for ProvidedPaper {
    async fn open(&self, _: &Reference) -> Result<String, String> {
        Ok(self.text.clone())
    }

    async fn notice(&self, _: &Reference) -> Notice {
        Notice::NotChecked
    }

    fn holds(&self, paper: &str, quote: &str) -> bool {
        Text::new(paper).holds(quote)
    }
}

/// Checks a single "couldn't check" line on its own using a PDF supplied by
/// the user for this report only.
pub(crate) async fn check_line_pdf<T: Transport>(
    models: &Models<T>,
    store: &Store,
    report: &str,
    line_id: &str,
    source_id: Option<&str>,
    pdf_text: String,
) -> Result<Report, server::Error> {
    let draft = store.get(report)?;
    let line_idx = draft
        .lines
        .iter()
        .position(|l| l.id == line_id && !l.dropped)
        .ok_or_else(|| {
            server::Error::Problem(tekmerion_core::Problem::NotFound(format!("line {line_id}")))
        })?;
    let line_obj = &draft.lines[line_idx];
    let claim = draft
        .claims
        .iter()
        .find(|c| {
            line_obj.claims.contains(&c.id)
                && source_id.is_none_or(|s| c.source_id == s)
                && c.quote.trim().is_empty()
                && c.review.as_ref().map(|r| r.verdict) != Some(Verdict::NotSupported)
        })
        .ok_or_else(|| {
            server::Error::Problem(tekmerion_core::Problem::Invalid(
                "this line has no unchecked citation to check".into(),
            ))
        })?;
    let source = draft
        .sources
        .iter()
        .find(|s| s.id == claim.source_id && !s.crossed_out)
        .ok_or_else(|| {
            server::Error::Problem(tekmerion_core::Problem::Invalid(
                "the cited source is crossed out or missing".into(),
            ))
        })?;

    let scratch = Store::in_memory()?;
    let asked = vec![DraftLine {
        text: line_obj.text.clone(),
        cites: vec![0],
    }];
    let references = vec![Reference {
        title: source.title.clone(),
        doi: source.doi.clone(),
        url: source.url.clone(),
    }];
    let provided = ProvidedPaper { text: pdf_text };
    let id = check_draft(
        models,
        &provided,
        &scratch,
        None,
        "Draft",
        &asked,
        &references,
        true,
    )
    .await
    .map_err(|e| server::Error::Problem(tekmerion_core::Problem::Invalid(e.to_string())))?;
    let result = scratch.get(&id)?;
    if let Some(found_claim) = result.claims.first() {
        let checked = vec![Checked {
            claim: claim.id.clone(),
            quote: found_claim.quote.clone(),
            verdict: found_claim.review.as_ref().map(|r| r.verdict),
        }];
        store.save_check(report, &checked)?;
    }
    let updated = store.get(report)?;
    let mut lines: Vec<Line> = updated.lines.iter().map(line).collect();
    if link(models, &mut lines).await.is_ok() {
        let links = lines.into_iter().map(|l| (l.id, l.rests_on)).collect();
        store.save_links(report, links)?;
    }
    store.get(report)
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
        let found = read(models, library, http, &draft, &waiting, some).await?;
        store.save_check(report, &found).map_err(failed)?;
    }

    // Again from the record, because the user may have worked on it meanwhile.
    let draft = store.get(report).map_err(failed)?;
    let mut lines: Vec<Line> = draft.lines.iter().map(line).collect();
    let linked = match link(models, &mut lines).await {
        Ok(()) => {
            let links = lines.into_iter().map(|l| (l.id, l.rests_on)).collect();
            store.save_links(report, links).map_err(failed)?;
            true
        }
        // What was found in the papers is worth having without the links.
        Err(Error::BadReply(_)) => false,
        Err(e) => return Err(e),
    };
    Ok(summary(&store.get(report).map_err(failed)?, linked))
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
        whole: Mutex::default(),
    };
    // On paper of its own, because the draft is in the record already.
    let scratch = Store::in_memory().map_err(failed)?;
    let id = check_draft(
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
            claim: w.claim.clone(),
            quote: claim.quote.clone(),
            verdict: match verdict {
                // The rest of the paper may say it.
                Some(Verdict::NotSupported) if !whole.contains(&key(&references[at])) => {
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
