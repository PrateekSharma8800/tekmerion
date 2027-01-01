//! Checking a pasted draft (#32).

use std::collections::VecDeque;
use std::sync::Mutex;

use agents::*;
use serde_json::{Value, json};
use server::Store as Record;
use tekmerion_core::{Kind, Notice, State, Verdict};

struct Fake(Mutex<VecDeque<Value>>);

impl Transport for Fake {
    async fn post(&self, url: &str, _: &[(&str, String)], _: &Value) -> Result<Reply, String> {
        let content = self.0.lock().unwrap().pop_front().expect("a reply");
        let body = if url.contains("groq") {
            json!({ "choices": [{ "finish_reason": "stop",
                "message": { "content": content.to_string() } }] })
        } else {
            json!({ "status": "completed", "steps": [{ "type": "model_output",
                "content": [{ "type": "text", "text": content.to_string() }] }] })
        };
        Ok(Reply {
            status: 200,
            retry_after: None,
            body,
        })
    }
}

fn models(replies: Vec<Value>) -> Models<Fake> {
    let keys = Keys {
        gemini: Some("test".into()),
        groq: Some("test".into()),
    };
    Models::new(Fake(Mutex::new(replies.into())), keys)
}

/// A paper opens when its `url` is set, and the url is its text.
struct Shelf;

impl Papers for Shelf {
    async fn open(&self, paper: &Reference) -> Result<String, String> {
        paper.url.clone().ok_or_else(|| "no link".into())
    }

    async fn notice(&self, paper: &Reference) -> Notice {
        match paper.title.starts_with("Retracted") {
            true => Notice::Retracted,
            false => Notice::NoneFound,
        }
    }

    fn holds(&self, paper: &str, quote: &str) -> bool {
        !quote.is_empty() && paper.contains(quote)
    }
}

fn reference(title: &str, text: Option<&str>) -> Reference {
    Reference {
        title: title.into(),
        doi: None,
        url: text.map(|t| format!("https://x.test/{}", t.replace(' ', "_"))),
    }
}

fn line(text: &str, cites: &[usize]) -> DraftLine {
    DraftLine {
        text: text.into(),
        cites: cites.to_vec(),
    }
}

fn quoted(n: usize, quote: &str) -> Value {
    json!({ "answers": [{ "n": n, "quote": quote }] })
}

async fn check(
    replies: Vec<Value>,
    lines: &[DraftLine],
    references: &[Reference],
) -> (Record, Result<String, Error>) {
    let record = Record::in_memory().unwrap();
    let models = models(replies);
    let out = check_draft(
        &models, &Shelf, &record, None, "My draft", lines, references, true,
    )
    .await;
    (record, out)
}

#[tokio::test]
async fn a_line_shows_its_quote_and_falls_when_the_source_is_crossed_out() {
    let lines = [
        line("Tests help memory.", &[0]),
        line("So test often.", &[]),
    ];
    let references = [reference("A", Some("tests_help_memory"))];
    let replies = vec![
        quoted(0, "tests_help_memory"),
        json!({ "answers": [{ "n": 0, "answer": { "verdict": "supported" } }] }),
        json!({ "links": [{ "id": "l1", "rests_on": ["l0"] }] }),
    ];
    let (record, out) = check(replies, &lines, &references).await;
    let id = out.unwrap();
    let report = record.get(&id).unwrap();
    assert_eq!(report.kind, Kind::Draft);
    assert_eq!(report.claims[0].quote, "tests_help_memory");
    assert_eq!(report.lines[0].text, "Tests help memory.");
    assert_eq!(report.judge()[0].state, State::Stands);

    let source = report.sources[0].id.clone();
    record
        .cross_out(&id, &source, true, server::Who::User)
        .unwrap();
    let report = record.get(&id).unwrap();
    assert_eq!(report.judge()[0].state, State::Falls);
    assert_ne!(report.judge()[1].state, State::Stands);
    assert_eq!(report.lines[0].text, "Tests help memory.");
}

#[tokio::test]
async fn an_invented_quote_is_not_kept() {
    let lines = [line("Tests help memory.", &[0])];
    let references = [reference("A", Some("sleep_matters"))];
    let (record, out) = check(
        vec![quoted(0, "tests help memory a lot")],
        &lines,
        &references,
    )
    .await;
    let report = record.get(&out.unwrap()).unwrap();
    assert_eq!(report.claims[0].quote, "");
    let verdict = report.claims[0].review.as_ref().unwrap().verdict;
    assert_eq!(verdict, Verdict::Unclear);
    assert_ne!(report.judge()[0].state, State::Stands);
}

#[tokio::test]
async fn a_paper_that_will_not_open_is_shown_as_could_not_check() {
    let lines = [line("Tests help memory.", &[0])];
    let (record, out) = check(vec![], &lines, &[reference("A", None)]).await;
    let report = record.get(&out.unwrap()).unwrap();
    let verdict = report.claims[0].review.as_ref().unwrap().verdict;
    assert_eq!(verdict, Verdict::CouldNotOpen);
    assert_ne!(report.judge()[0].state, State::Stands);
}

#[tokio::test]
async fn a_line_resting_on_a_retracted_paper_does_not_stand() {
    let lines = [line("Tests help memory.", &[0])];
    let references = [reference("Retracted: A", Some("tests_help_memory"))];
    let replies = vec![
        quoted(0, "tests_help_memory"),
        json!({ "answers": [{ "n": 0, "answer": { "verdict": "supported" } }] }),
    ];
    let (record, out) = check(replies, &lines, &references).await;
    let report = record.get(&out.unwrap()).unwrap();
    assert_eq!(report.judge()[0].state, State::CheckAgain);
}

#[tokio::test]
async fn a_draft_goes_nowhere_without_leave_to_send_it() {
    let record = Record::in_memory().unwrap();
    // No replies, so asking a model at all would panic.
    let out = check_draft(
        &models(vec![]),
        &Shelf,
        &record,
        None,
        "My draft",
        &[line("Tests help memory.", &[])],
        &[],
        false,
    )
    .await;
    assert!(out.is_err());
    assert!(record.list().unwrap().is_empty());
}

#[tokio::test]
async fn a_bad_draft_is_refused_before_anything_is_sent() {
    for bad in [line(" ", &[]), line("A line.", &[3])] {
        let (record, out) = check(vec![], &[bad], &[]).await;
        assert!(out.is_err());
        assert!(record.list().unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_paper_listed_twice_is_one_source() {
    let lines = [line("Tests help memory.", &[0, 1])];
    let mut first = reference("A", Some("tests_help_memory"));
    let mut again = first.clone();
    first.doi = Some("10.1000/ab".into());
    again.doi = Some("https://doi.org/10.1000/AB".into());
    let replies = vec![
        quoted(0, "tests_help_memory"),
        json!({ "answers": [{ "n": 0, "answer": { "verdict": "supported" } }] }),
    ];
    let (record, out) = check(replies, &lines, &[first, again]).await;
    let id = out.unwrap();
    let report = record.get(&id).unwrap();
    assert_eq!((report.sources.len(), report.claims.len()), (1, 1));
    let source = report.sources[0].id.clone();
    record
        .cross_out(&id, &source, true, server::Who::User)
        .unwrap();
    assert_eq!(record.get(&id).unwrap().judge()[0].state, State::Falls);
}

#[tokio::test]
async fn a_blank_doi_does_not_make_two_papers_one() {
    let lines = [line("Tests help memory.", &[0, 1])];
    let mut references = [
        reference("A", Some("tests_help_memory")),
        reference("B", Some("memory_is_helped")),
    ];
    for r in &mut references {
        r.doi = Some(" ".into());
    }
    let supported = json!({ "verdict": "supported" });
    let replies = vec![
        quoted(0, "tests_help_memory"),
        quoted(0, "memory_is_helped"),
        json!({ "answers": [
            { "n": 0, "answer": supported },
            { "n": 1, "answer": supported },
        ] }),
    ];
    let (record, out) = check(replies, &lines, &references).await;
    let report = record.get(&out.unwrap()).unwrap();
    assert_eq!(report.sources.len(), 2);
}

#[tokio::test]
async fn only_an_empty_quote_says_the_paper_does_not_have_it() {
    let lines = [line("Tests help memory.", &[0])];
    let references = [reference("A", Some("sleep_matters"))];
    let (record, out) = check(vec![quoted(0, "")], &lines, &references).await;
    let report = record.get(&out.unwrap()).unwrap();
    let verdict = report.claims[0].review.as_ref().unwrap().verdict;
    assert_eq!(verdict, Verdict::NotSupported);
}

#[tokio::test]
async fn a_link_named_twice_does_not_lose_the_check() {
    let lines = [line("Tests help memory.", &[]), line("So test often.", &[])];
    let replies = vec![json!({ "links": [{ "id": "l1", "rests_on": ["l0", "l0"] }] })];
    let (record, out) = check(replies, &lines, &[]).await;
    let report = record.get(&out.unwrap()).unwrap();
    assert_eq!(report.lines[1].rests_on.len(), 1);
}

#[tokio::test]
async fn no_origin_is_saved_for_a_draft() {
    let lines = [line("Tests help memory.", &[0, 1])];
    let references = [
        reference("A", Some("tests_help_memory")),
        reference("B", Some("memory_is_helped")),
    ];
    let supported = json!({ "verdict": "supported", "origin": "r0" });
    let replies = vec![
        quoted(0, "tests_help_memory"),
        quoted(0, "memory_is_helped"),
        json!({ "answers": [{ "n": 0, "answer": supported }, { "n": 1, "answer": supported }] }),
    ];
    let (record, out) = check(replies, &lines, &references).await;
    let id = out.unwrap();
    let report = record.get(&id).unwrap();
    let source = report.sources[0].id.clone();
    record
        .cross_out(&id, &source, true, server::Who::User)
        .unwrap();
    assert_eq!(record.get(&id).unwrap().judge()[0].state, State::Stands);
}

#[tokio::test]
async fn check_draft_without_links_skips_the_analyst() {
    let lines = [line("Tests help memory.", &[]), line("So test often.", &[])];
    let record = Record::in_memory().unwrap();
    // No Gemini link reply queued: calling `link` would panic.
    let id = check_draft_without_links(
        &models(Vec::new()),
        &Shelf,
        &record,
        None,
        "Draft",
        &lines,
        &[],
        true,
    )
    .await
    .unwrap();
    let report = record.get(&id).unwrap();
    assert_eq!(report.lines.len(), 2);
    assert!(report.lines[0].rests_on.is_empty());
    assert!(report.lines[1].rests_on.is_empty());
}
