//! Opens one paper that a draft cites. Most publishers turn programs away, so
//! it asks the open libraries that are made for programs first.

use std::time::Duration;

use agents::abstract_of;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep_until};

use crate::http::{Fetch, encode};
use crate::paper::{arxiv_id, clean_doi};
use crate::text;

/// PubMed Central turns us away if we ask much faster.
const GAP: Duration = Duration::from_secs(1);
const MAX_WAIT: Duration = Duration::from_secs(10);
const MAX_COPIES: usize = 3;
/// In characters. A web page with less is likely the abstract with a menu
/// around it, and a PDF with less is likely a part of the paper.
const WHOLE_PAGE: usize = 20_000;
const WHOLE_PDF: usize = 8_000;
/// Less than this is a cookie notice or "please wait".
const SOME: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub text: String,
    /// Whether this is the full paper. If not, nobody can say that the paper
    /// doesn't back a line.
    pub whole: bool,
}

#[derive(Default)]
pub struct Library {
    openalex_key: Option<String>,
    /// When PubMed Central may be asked again. Held during a request.
    next: Mutex<Option<Instant>>,
}

impl Library {
    pub fn new(openalex_key: Option<String>) -> Self {
        Self {
            openalex_key,
            ..Self::default()
        }
    }

    /// The error says why the paper's own page didn't open.
    pub async fn open(
        &self,
        http: &impl Fetch,
        doi: Option<&str>,
        link: Option<&str>,
    ) -> Result<Opened, String> {
        if let Some(id) = [link, doi].into_iter().flatten().find_map(arxiv_id) {
            // Newer papers also have a web page, for when the PDF can't be read.
            for form in ["pdf", "html"] {
                let url = format!("https://arxiv.org/{form}/{id}");
                if let Some(paper) = long(text::read(http, &url).await, WHOLE_PDF) {
                    return Ok(paper);
                }
            }
        }
        let doi = doi.or(link).and_then(clean_doi);
        let work = match &doi {
            Some(doi) => self.work(http, doi).await.unwrap_or_default(),
            None => Value::Null,
        };
        if let Some(id) = pmc_id(&work)
            && let Some(text) = self.pmc(http, &id).await
        {
            return Ok(Opened { text, whole: true });
        }
        let link = match (link, &doi) {
            (Some(link), _) => link.to_string(),
            (None, Some(doi)) => format!("https://doi.org/{doi}"),
            (None, None) => return Err("it has no DOI and no link".into()),
        };
        let page = text::read(http, &link).await;
        if let Some(paper) = long(page.clone(), WHOLE_PAGE) {
            return Ok(paper);
        }
        for (url, published) in copies(&work) {
            if let Some(paper) = long(text::read(http, &url).await, WHOLE_PDF) {
                // The authors can change a paper after its first version, so
                // what is missing there may still be in the real one.
                return Ok(Opened {
                    whole: published,
                    ..paper
                });
            }
        }
        if let Some(text) = abstract_of(&work) {
            return Ok(Opened { text, whole: false });
        }
        match page? {
            text if text.chars().count() >= SOME => Ok(Opened { text, whole: false }),
            _ => Err("the page holds almost no text".into()),
        }
    }

    /// The full text of an open paper, without its reference list.
    async fn pmc(&self, http: &impl Fetch, id: &str) -> Option<String> {
        let url = format!(
            "https://www.ncbi.nlm.nih.gov/research/bionlp/RESTful/pmcoa.cgi/BioC_json/{id}/unicode"
        );
        let found = self.ask(http, &url).await?;
        let parts: Vec<(&str, &str)> = found[0]["documents"][0]["passages"]
            .as_array()?
            .iter()
            .filter_map(|p| Some((p["infons"]["section_type"].as_str()?, p["text"].as_str()?)))
            .filter(|(section, _)| *section != "REF")
            .collect();
        // Some publishers let out only the abstract.
        let whole = parts
            .iter()
            .any(|(section, _)| !["TITLE", "ABSTRACT"].contains(section));
        let text: Vec<&str> = parts.iter().map(|(_, text)| *text).collect();
        whole.then(|| text.join("\n"))
    }

    async fn ask(&self, http: &impl Fetch, url: &str) -> Option<Value> {
        let mut next = self.next.lock().await;
        for _ in 0..3 {
            if let Some(at) = *next {
                sleep_until(at).await;
            }
            let page = http.get(url).await;
            *next = Some(Instant::now() + GAP);
            match page {
                Ok(page) if page.status == 200 => return serde_json::from_slice(&page.body).ok(),
                Ok(page) if page.status == 429 => {
                    let wait = page.retry_after.unwrap_or(3 * GAP).min(MAX_WAIT);
                    *next = Some(Instant::now() + wait);
                }
                _ => return None,
            }
        }
        None
    }

    async fn work(&self, http: &impl Fetch, doi: &str) -> Option<Value> {
        let mut url = format!("https://api.openalex.org/works/doi:{}", encode(doi));
        if let Some(key) = &self.openalex_key {
            url.push_str("?api_key=");
            url.push_str(&encode(key));
        }
        let page = http.get(&url).await.ok().filter(|p| p.status == 200)?;
        serde_json::from_slice(&page.body).ok()
    }
}

fn long(text: Result<String, String>, least: usize) -> Option<Opened> {
    let text = text.ok().filter(|t| t.chars().count() >= least)?;
    Some(Opened { text, whole: true })
}

fn places(work: &Value) -> impl Iterator<Item = &Value> {
    work["locations"].as_array().into_iter().flatten()
}

/// Such as `PMC12179260`.
fn pmc_id(work: &Value) -> Option<String> {
    places(work)
        .flat_map(|p| [&p["landing_page_url"], &p["pdf_url"]])
        .filter_map(Value::as_str)
        .filter(|url| url.contains("ncbi.nlm.nih.gov/"))
        .find_map(|url| {
            let (_, rest) = url.split_once("/articles/")?;
            let number = rest.strip_prefix("PMC").unwrap_or(rest);
            let number: String = number.chars().take_while(char::is_ascii_digit).collect();
            (!number.is_empty()).then(|| format!("PMC{number}"))
        })
}

/// Free PDFs of the paper on any site, and whether each is the published text.
/// Those come first.
fn copies(work: &Value) -> Vec<(String, bool)> {
    let mut found: Vec<(String, bool)> = Vec::new();
    for place in places(work) {
        if let Some(url) = place["pdf_url"].as_str()
            && !found.iter().any(|(u, _)| u == url)
        {
            let published = place["version"] != "submittedVersion";
            found.push((url.to_string(), published));
        }
    }
    found.sort_by_key(|(_, published)| !published);
    found.truncate(MAX_COPIES);
    found
}
