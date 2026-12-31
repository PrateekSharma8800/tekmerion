//! Asks Crossref whether a paper was retracted. Plain code, no AI.
//!
//! The rules match `readNotice` in `prototype/draft.js`.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::{Instant, sleep, sleep_until};

use crate::http::{Fetch, encode};

/// Keeps under 5 requests a second.
const GAP: Duration = Duration::from_millis(220);
/// Crossref allows one search a second. Asking about many papers is a search.
pub(crate) const SEARCH_GAP: Duration = Duration::from_millis(1_100);
/// Papers in one search. 50 took as long as 10 did, about 4 seconds.
pub const MANY: usize = 50;
/// For fewer than this, one by one is quicker.
const FEW: usize = 4;
/// Longer ones are asked about alone, so an address doesn't get too long.
const MAX_IN_MANY: usize = 100;
const MAX_TRIES: u32 = 3;
const MAX_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Retracted,
    /// The record is a retraction notice, not the paper.
    Notice,
    /// An expression of concern, or a partial retraction.
    Concern,
    Corrected,
    /// Crossref lists nothing against it.
    Clear,
    NotChecked(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoDoi,
    NotInCrossref,
    Unreachable,
    BadReply,
}

#[derive(Default)]
pub struct Crossref {
    /// When the next request may go. Held during a request, so they go one at a time.
    next: Mutex<Option<Instant>>,
}

impl Crossref {
    pub async fn check(&self, http: &impl Fetch, doi: Option<&str>) -> Status {
        let Some(doi) = doi.map(str::trim).filter(|d| !d.is_empty()) else {
            return Status::NotChecked(Why::NoDoi);
        };
        let url = format!("https://api.crossref.org/works/{}", encode(doi));
        match self.ask(http, &url, GAP).await {
            Ok(body) => read(&body),
            Err(why) => Status::NotChecked(why),
        }
    }

    /// The same as [`Self::check`] for a list of papers, in the same order, with
    /// one request for up to 50. A paper that isn't in the answer is asked about
    /// alone, so nothing is decided by its absence.
    pub async fn check_many(&self, http: &impl Fetch, dois: &[String]) -> Vec<Status> {
        let mut known: HashMap<String, Status> = HashMap::new();
        let plain = |d: &&String| {
            // A comma ends a DOI in a search.
            !d.is_empty()
                && d.len() <= MAX_IN_MANY
                && !d.contains(|c: char| c == ',' || c.is_whitespace())
        };
        let together: Vec<&String> = dois.iter().filter(plain).collect();
        for some in together.chunks(MANY).filter(|some| some.len() >= FEW) {
            let asked: Vec<String> = some.iter().map(|d| format!("doi:{}", encode(d))).collect();
            let url = format!(
                "https://api.crossref.org/works?rows={MANY}&select=DOI,title,updated-by&filter={}",
                asked.join(",")
            );
            match self.ask(http, &url, SEARCH_GAP).await {
                Ok(body) => {
                    let reply: Value = serde_json::from_slice(&body).unwrap_or_default();
                    for work in reply["message"]["items"].as_array().into_iter().flatten() {
                        if let Some(doi) = work["DOI"].as_str() {
                            known.insert(doi.to_lowercase(), read_work(work));
                        }
                    }
                }
                // Asking for each one would only take longer to fail.
                Err(Why::Unreachable) => {
                    let down = Status::NotChecked(Why::Unreachable);
                    known.extend(some.iter().map(|d| (d.to_lowercase(), down)));
                }
                Err(_) => {}
            }
        }
        let mut found = Vec::with_capacity(dois.len());
        for doi in dois {
            found.push(match known.get(&doi.to_lowercase()) {
                Some(status) => *status,
                None => self.check(http, Some(doi)).await,
            });
        }
        found
    }

    /// Fetches Crossref `message` objects for up to `MANY` DOIs per search
    /// request (with `select`), falling back to single-DOI requests for any
    /// missing or unfilterable DOIs. Reuses [`Self::ask`] for rate limiting
    /// and 429/5xx retries.
    pub(crate) async fn fetch_works(
        &self,
        http: &impl Fetch,
        dois: &[String],
        select: &str,
    ) -> HashMap<String, Result<Value, Why>> {
        let mut out: HashMap<String, Result<Value, Why>> = HashMap::new();
        let plain = |d: &&String| {
            d.len() <= MAX_IN_MANY && !d.contains(|c: char| c == ',' || c.is_whitespace())
        };
        let mut unique: Vec<String> = Vec::new();
        for d in dois {
            let low = d.to_lowercase();
            if !unique.contains(&low) {
                unique.push(low);
            }
        }
        let together: Vec<&String> = unique.iter().filter(plain).collect();
        for some in together.chunks(MANY).filter(|some| some.len() >= FEW) {
            let asked: Vec<String> = some.iter().map(|d| format!("doi:{}", encode(d))).collect();
            let url = format!(
                "https://api.crossref.org/works?rows={MANY}&select={select}&filter={}",
                asked.join(",")
            );
            match self.ask(http, &url, SEARCH_GAP).await {
                Ok(body) => {
                    let reply: Value = serde_json::from_slice(&body).unwrap_or_default();
                    for work in reply["message"]["items"].as_array().into_iter().flatten() {
                        if let Some(doi) = work["DOI"].as_str() {
                            out.insert(doi.to_lowercase(), Ok(work.clone()));
                        }
                    }
                }
                Err(why @ Why::Unreachable) => {
                    for d in some {
                        out.insert((*d).clone(), Err(why));
                    }
                }
                Err(_) => {}
            }
        }
        for doi in &unique {
            if out.contains_key(doi) {
                continue;
            }
            let url = format!("https://api.crossref.org/works/{}", encode(doi));
            let res = match self.ask(http, &url, GAP).await {
                Ok(body) => match serde_json::from_slice::<Value>(&body) {
                    Ok(reply) if reply["message"].is_object() => Ok(reply["message"].clone()),
                    _ => Err(Why::BadReply),
                },
                Err(why) => Err(why),
            };
            out.insert(doi.clone(), res);
        }
        out
    }

    /// Waits for its turn, and tries again when Crossref is busy.
    pub(crate) async fn ask(
        &self,
        http: &impl Fetch,
        url: &str,
        gap: Duration,
    ) -> Result<Vec<u8>, Why> {
        let mut next = self.next.lock().await;
        let mut tries = 1;
        loop {
            if let Some(at) = *next {
                sleep_until(at).await;
            }
            let reply = http.get(url).await;
            *next = Some(Instant::now() + gap);
            let wait = match reply {
                Ok(page) if page.status == 200 => return Ok(page.body),
                Ok(page) if page.status == 404 => return Err(Why::NotInCrossref),
                Ok(page) if page.status == 429 || page.status >= 500 => page.retry_after,
                Ok(_) => return Err(Why::BadReply),
                Err(_) => None,
            };
            if tries == MAX_TRIES {
                return Err(Why::Unreachable);
            }
            let wait = wait.unwrap_or(Duration::from_secs(2 * u64::from(tries)));
            sleep(wait.min(MAX_WAIT)).await;
            tries += 1;
        }
    }
}

fn read(body: &[u8]) -> Status {
    let reply: Value = serde_json::from_slice(body).unwrap_or_default();
    read_work(&reply["message"])
}

pub(crate) fn read_work(work: &Value) -> Status {
    if !work.is_object() {
        return Status::NotChecked(Why::BadReply);
    }
    let types: Vec<String> = work["updated-by"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|u| u["type"].as_str())
        .map(str::to_lowercase)
        .collect();
    notice(&types, work["title"][0].as_str().unwrap_or("").trim())
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a fixed pattern")
}

// Crossref's data holds spelling slips such as "retration".
static RETRACTION: LazyLock<Regex> =
    LazyLock::new(|| pattern("retract|retrat|retrac|withdraw|remov"));
// Some publishers only change the title.
static RETRACTED_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^\W*(?:retracted|withdrawn|removed)(?:\s+(?:article|paper|chapter|study|manuscript))?\s*[:\])–—-]",
    )
});
static SHOUTED_TITLE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\W*RETRACTED\b"));
static NOTICE_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)^\W*(?:statement of |notice of )?(?:retraction|withdrawal)(?:\s+(?:notice|note|statement))?\s*(?:$|[:.\])–—-]|(?:to|of)\b)",
    )
});

fn notice(types: &[String], title: &str) -> Status {
    let any = |test: fn(&str) -> bool| types.iter().any(|t| test(t));
    if any(|t| RETRACTION.is_match(t) && !t.contains("partial"))
        || RETRACTED_TITLE.is_match(title)
        || SHOUTED_TITLE.is_match(title)
    {
        Status::Retracted
    } else if NOTICE_TITLE.is_match(title) {
        Status::Notice
    } else if any(|t| t.contains("concern") || t.contains("partial")) {
        Status::Concern
    } else if any(|t| t.contains("correct") || t.contains("corrig") || t.starts_with("err")) {
        Status::Corrected
    } else {
        Status::Clear
    }
}
