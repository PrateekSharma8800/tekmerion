//! Compares the draft check with the marked test set in `testset/` (#30).
//!
//! Run from the top folder, which has `.env`:
//! `cargo run -p agents --example score`

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use agents::{
    Answer, Error, Http, Keys, Models, Papers, Reference, Tally, TestResult, abstract_of,
    check_draft, compare, read_answers, read_drafts, setting,
};
use search::{Crossref, Status, Web};
use server::Store;
use tekmerion_core::Notice;

struct Online {
    web: Web,
    crossref: Crossref,
    openalex: reqwest::Client,
    /// Papers of which only the abstract could be read.
    abstracts: Mutex<Vec<String>>,
}

impl Online {
    /// What OpenAlex knows about a paper, for when its own page won't open.
    async fn work(&self, doi: &str) -> Result<serde_json::Value, String> {
        let mut url = format!("https://api.openalex.org/works/doi:{doi}");
        // Sent the way `crates/search` sends it. Errors drop the address.
        if let Some(key) = setting("OPENALEX_API_KEY") {
            url.push_str("?api_key=");
            url.push_str(&key);
        }
        let request = self.openalex.get(url);
        let reply = request.send().await.and_then(|r| r.error_for_status());
        let reply = reply.map_err(|e| e.without_url().to_string())?;
        reply.json().await.map_err(|e| e.without_url().to_string())
    }
}

impl Papers for Online {
    async fn open(&self, paper: &Reference) -> Result<String, String> {
        let url = paper.url.as_deref().ok_or("it has no link")?;
        let refused = match search::read(&self.web, url).await {
            Ok(text) => return Ok(text),
            Err(why) => why,
        };
        let Some(doi) = paper.doi.as_deref() else {
            return Err(refused);
        };
        let work = self.work(doi).await?;
        if let Some(pdf) = work["best_oa_location"]["pdf_url"].as_str()
            && let Ok(text) = search::read(&self.web, pdf).await
        {
            return Ok(text);
        }
        let text = abstract_of(&work).ok_or(refused)?;
        self.abstracts.lock().unwrap().push(doi.to_string());
        Ok(text)
    }

    async fn notice(&self, paper: &Reference) -> Notice {
        match self.crossref.check(&self.web, paper.doi.as_deref()).await {
            Status::Retracted => Notice::Retracted,
            Status::Concern => Notice::Concern,
            Status::Corrected => Notice::Corrected,
            Status::Clear => Notice::NoneFound,
            Status::Notice | Status::NotChecked(_) => Notice::NotChecked,
        }
    }

    fn holds(&self, paper: &str, quote: &str) -> bool {
        search::Text::new(paper).holds(quote)
    }
}

/// The text of every `.md` file in a folder, in name order.
fn files(folder: &Path) -> std::io::Result<Vec<String>> {
    let mut paths: Vec<_> = std::fs::read_dir(folder)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<_>>()?;
    paths.retain(|p| p.extension().is_some_and(|e| e == "md"));
    paths.sort();
    paths.iter().map(std::fs::read_to_string).collect()
}

fn share(value: Option<f64>) -> String {
    value.map_or("-".into(), |v| format!("{v:.2}"))
}

fn show(name: &str, tally: Tally) {
    println!(
        "  {name}: precision {} ({} of {}), recall {} ({} of {})",
        share(tally.precision()),
        tally.both,
        tally.tool,
        share(tally.recall()),
        tally.both,
        tally.person
    );
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let set = std::env::args().nth(1).unwrap_or_else(|| "testset".into());
    let set = Path::new(&set);
    let mut drafts = Vec::new();
    for text in files(&set.join("drafts"))? {
        drafts.extend(read_drafts(&text)?);
    }
    let mut numbers = HashSet::new();
    if let Some(twice) = drafts.iter().find(|d| !numbers.insert(d.number)) {
        return Err(format!("two drafts are number {}", twice.number).into());
    }
    let mut marked = HashMap::new();
    for text in files(&set.join("answers"))? {
        read_answers(&text, &drafts, &mut marked)?;
    }

    let papers = Online {
        web: Web::new()?,
        crossref: Crossref::default(),
        openalex: reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()?,
        abstracts: Mutex::default(),
    };
    let models = Models::new(Http::default(), Keys::from_env());
    let mut total = TestResult::default();
    let mut scored = 0;
    for draft in &drafts {
        let answers: Option<Vec<Answer>> = (0..draft.lines.len())
            .map(|line| marked.remove(&(draft.number, line)))
            .collect();
        let Some(answers) = answers else {
            println!(
                "Draft {}: not scored, some lines have no answer",
                draft.number
            );
            continue;
        };
        let record = Store::in_memory()?;
        // The set holds only public or made-up text, so any provider may see it.
        let checked = check_draft(
            &models,
            &papers,
            &record,
            None,
            &draft.title,
            &draft.lines,
            &draft.references,
            true,
        )
        .await;
        let id = match checked {
            Ok(id) => id,
            // Waiting would not help, so stop and show what there is.
            Err(e @ (Error::LimitReached(_) | Error::MissingKey(_))) => {
                println!("Stopped at draft {}: {e}", draft.number);
                break;
            }
            Err(e) => {
                println!("Draft {}: not scored, {e}", draft.number);
                continue;
            }
        };
        let result = compare(&record.get(&id)?, &draft.references, &answers);
        println!("Draft {}: {}", draft.number, draft.title);
        show("Backed by", result.backed);
        show("Rests on", result.rests_on);
        total.backed.add(result.backed);
        total.rests_on.add(result.rests_on);
        total.unopened += result.unopened;
        scored += 1;
    }
    println!("\nAll {scored} scored drafts of {}", drafts.len());
    show("Backed by", total.backed);
    show("Rests on", total.rests_on);
    println!(
        "  Left out, paper would not open: {} line and source pairs",
        total.unopened
    );
    println!(
        "  Papers checked from the abstract only: {}",
        papers.abstracts.lock().unwrap().len()
    );
    Ok(())
}
