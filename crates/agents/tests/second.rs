//! A second paper before a line falls (#67), with a fake network and search.

use std::collections::VecDeque;
use std::sync::Mutex;

use agents::*;
use serde_json::{Value, json};
use server::{Store as Record, Who};
use tekmerion_core::State as Line_;

struct Fake(Mutex<VecDeque<Value>>);

impl Transport for Fake {
    async fn post(&self, _: &str, _: &[(&str, String)], _: &Value) -> Result<Reply, String> {
        let content = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .expect("no reply expected");
        Ok(Reply {
            status: 200,
            retry_after: None,
            body: json!({ "choices": [{ "finish_reason": "stop",
                    "message": { "content": content.to_string() } }] }),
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

/// Finds the same papers for every line, and keeps what it was asked.
struct Papers {
    found: Vec<(&'static str, bool)>,
    /// The title and the quote of every paper, in place of its own.
    title: Option<&'static str>,
    quote: Option<&'static str>,
    asked: Mutex<Vec<String>>,
}

fn papers(found: Vec<(&'static str, bool)>) -> Papers {
    Papers {
        found,
        title: None,
        quote: None,
        asked: Mutex::default(),
    }
}

impl Search for Papers {
    async fn find(&self, targets: &[String]) -> Result<(Vec<Source>, Vec<Claim>), Error> {
        self.asked.lock().unwrap().extend_from_slice(targets);
        let sources = self.found.iter().map(|(id, retracted)| Source {
            id: id.to_string(),
            title: self.title.unwrap_or(id).to_string(),
            doi: Some(format!("10.1000/{id}")),
            retracted: *retracted,
            ..Source::default()
        });
        let claims = self.found.iter().map(|(id, _)| {
            let mut claim = claim(id, id, None);
            if let Some(quote) = self.quote {
                claim.quote = quote.to_string();
            }
            claim
        });
        Ok((sources.collect(), claims.collect()))
    }
}

fn claim(id: &str, source: &str, verdict: Option<Verdict>) -> Claim {
    Claim {
        id: id.into(),
        text: format!("claim {id}"),
        quote: format!("quote {id}"),
        source_id: source.into(),
        review: verdict.map(|verdict| Review {
            verdict,
            origin: None,
            disputed_by: Vec::new(),
        }),
    }
}

/// `l1` has one paper, `l2` and `l3` share another that holds more, and `l4`
/// has two.
fn report(record: &Record) -> String {
    let mut run = Run::new("r", "Does it help?", vec!["p".into()]);
    run.sources = ["a", "b", "c"]
        .map(|id| Source {
            id: id.into(),
            title: id.into(),
            doi: Some(format!("10.1000/{id}")),
            ..Source::default()
        })
        .into();
    run.claims = ["a", "b", "c"]
        .map(|id| claim(id, id, Some(Verdict::Supported)))
        .into();
    let line = |id: &str, claims: &[&str]| agents::Line {
        id: id.into(),
        text: format!("line {id} [1]."),
        claims: claims.iter().map(|c| c.to_string()).collect(),
        ..agents::Line::default()
    };
    run.lines = vec![
        line("1", &["a"]),
        line("2", &["b"]),
        line("3", &["b"]),
        line("4", &["a", "c"]),
    ];
    run.state = agents::State::Done;
    publish(&run, record).unwrap()
}

fn reviews(n: usize) -> Value {
    let answer = |n| json!({ "n": n, "answer": { "verdict": "supported" } });
    json!({ "answers": (0..n).map(answer).collect::<Vec<_>>() })
}

fn stances(stances: &[&str]) -> Value {
    let answer = |(n, s): (usize, &&str)| json!({ "n": n, "answer": { "stance": s } });
    json!({ "answers": stances.iter().enumerate().map(answer).collect::<Vec<_>>() })
}

#[tokio::test]
async fn lines_on_the_heaviest_paper_come_first_and_nothing_is_linked() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    let before = record.get(&id).unwrap();
    let search = papers(vec![("d", false), ("e", false)]);
    // The new claims are reviewed once, then each line is asked about them.
    let m = models(vec![
        reviews(2),
        stances(&["backs", "against"]),
        stances(&["neither", "neither"]),
        stances(&["backs", "neither"]),
    ]);
    let out = find_second(&m, &search, &record, &id, false, &[])
        .await
        .unwrap();

    let order: Vec<&str> = out.lines.iter().map(|l| l.line.as_str()).collect();
    assert_eq!(order, ["l2", "l3", "l1"]);
    assert_eq!(
        search.asked.lock().unwrap()[0],
        "line 2.",
        "citations are not searched for"
    );
    assert_eq!(out.lines[0].backs, ["c4"]);
    assert_eq!(out.lines[0].against, ["c5"]);
    assert!(out.lines[1].backs.is_empty() && out.lines[1].against.is_empty());
    assert!(out.left.is_empty());
    // Both papers are in the record with their review, and every line is as it was.
    let after = record.get(&id).unwrap();
    assert_eq!(after.sources.len(), 5);
    let verdict = |id: &str| {
        let claim = after.claims.iter().find(|c| c.id == id).unwrap();
        claim.review.as_ref().unwrap().verdict
    };
    assert_eq!(verdict("c4"), tekmerion_core::Verdict::Supported);
    assert_eq!(verdict("c5"), tekmerion_core::Verdict::Supported);
    assert_eq!(after.lines, before.lines);
}

#[tokio::test]
async fn a_retracted_paper_and_the_lines_own_paper_are_not_offered() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    record.cross_out(&id, "s1", true, Who::User).unwrap();
    // `l1` fell and is for `find_proof`. `l4` has one paper left.
    assert_eq!(record.get(&id).unwrap().judge()[0].state, Line_::Falls);
    // The search finds only a retracted paper and `c`, which `l4` already has.
    let search = papers(vec![("x", true), ("c", false)]);
    // Only `l2` and `l3` are asked, about `c`. The retracted paper costs no
    // request, and `l4` has nothing left to ask about.
    let m = models(vec![stances(&["backs"]), stances(&["backs"])]);
    let out = find_second(&m, &search, &record, &id, false, &[])
        .await
        .unwrap();
    let l4 = out.lines.iter().find(|l| l.line == "l4").unwrap();
    assert!(l4.backs.is_empty() && l4.against.is_empty(), "{l4:?}");
    // `l2` is offered `c`, and never the retracted paper.
    assert_eq!(out.lines[0].backs, ["c3"]);
    assert!(out.lines.iter().all(|l| l.line != "l1"));
}

#[tokio::test]
async fn a_paper_that_says_nothing_about_the_line_is_not_saved() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    let before = record.get(&id).unwrap();
    let search = papers(vec![("d", false)]);
    // Nothing is saved, so each of the three lines checks the paper again.
    let mut replies = Vec::new();
    for _ in 0..3 {
        replies.extend([reviews(1), stances(&["neither"])]);
    }
    let out = find_second(&models(replies), &search, &record, &id, false, &[])
        .await
        .unwrap();
    assert!(
        out.lines
            .iter()
            .all(|l| l.backs.is_empty() && l.against.is_empty())
    );
    let after = record.get(&id).unwrap();
    assert_eq!(after.sources, before.sources);
    assert_eq!(after.claims, before.claims);
}

#[tokio::test]
async fn one_check_searches_only_a_few_lines() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    // One of `l4`'s papers goes, so four lines have one paper.
    record.cross_out(&id, "s3", true, Who::User).unwrap();
    let search = papers(Vec::new());
    let out = find_second(&models(Vec::new()), &search, &record, &id, false, &[])
        .await
        .unwrap();
    assert_eq!(out.lines.len(), SECOND_LINES);
    assert_eq!(out.left.len(), 1);
    assert_eq!(search.asked.lock().unwrap().len(), SECOND_LINES);
}

#[tokio::test]
async fn a_private_draft_is_not_searched_without_private_ai() {
    let record = Record::in_memory().unwrap();
    let id = record
        .create(tekmerion_core::Kind::Draft, "d", Who::User)
        .unwrap()
        .id;
    let search = papers(Vec::new());
    let out = find_second(&models(Vec::new()), &search, &record, &id, false, &[]).await;
    assert!(out.is_err());
    assert!(search.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_preprint_of_the_lines_own_paper_is_not_offered() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    // `l2` and `l3` rest on the paper titled `b`. Only `l1` may take this one.
    let search = Papers {
        title: Some("B."),
        ..papers(vec![("p", false)])
    };
    let m = models(vec![reviews(1), stances(&["backs"])]);
    let out = find_second(&m, &search, &record, &id, false, &[])
        .await
        .unwrap();
    let backed: Vec<&str> = out
        .lines
        .iter()
        .filter(|l| !l.backs.is_empty())
        .map(|l| l.line.as_str())
        .collect();
    assert_eq!(backed, ["l1"]);
}

#[tokio::test]
async fn a_paper_the_record_knows_is_retracted_is_not_offered() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    record
        .set_notice(
            &id,
            "s3",
            tekmerion_core::Notice::Retracted,
            None,
            Who::User,
        )
        .unwrap();
    // A new quote from it, and the search has not heard of the notice.
    let search = Papers {
        quote: Some("another quote"),
        ..papers(vec![("c", false)])
    };
    let before = record.get(&id).unwrap().claims.len();
    let out = find_second(&models(Vec::new()), &search, &record, &id, false, &[])
        .await
        .unwrap();
    assert!(out.lines.iter().all(|l| l.backs.is_empty()));
    assert_eq!(record.get(&id).unwrap().claims.len(), before);
}

#[tokio::test]
async fn a_paper_that_repeats_another_one_found_is_not_one_more() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    let search = papers(vec![("d", false), ("e", false)]);
    let supported = |n, origin: Option<&str>| json!({ "n": n, "answer": { "verdict": "supported", "origin": origin } });
    let m = models(vec![
        json!({ "answers": [supported(0, None), supported(1, Some("d"))] }),
        stances(&["backs", "backs"]),
        stances(&["neither", "neither"]),
        stances(&["neither", "neither"]),
    ]);
    let out = find_second(&m, &search, &record, &id, false, &[])
        .await
        .unwrap();
    assert_eq!(out.lines[0].backs, ["c4"]);
    // The record says whom the other one repeats.
    let after = record.get(&id).unwrap();
    let origin = after.claims[4].review.as_ref().unwrap().origin.clone();
    assert_eq!(origin, Some(after.claims[3].source_id.clone()));
}

#[tokio::test]
async fn two_papers_where_one_repeats_the_other_are_one() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    let search = papers(Vec::new());
    let before = find_second(&models(Vec::new()), &search, &record, &id, false, &[])
        .await
        .unwrap();
    assert!(before.lines.iter().all(|l| l.line != "l4"));
    // `c` turns out to repeat `a`, so `l4` has one leg too.
    let review = tekmerion_core::Review {
        verdict: tekmerion_core::Verdict::Supported,
        origin: Some("s1".into()),
        disputed_by: Vec::new(),
    };
    record.set_review(&id, "c3", review, Who::User).unwrap();
    let out = find_second(&models(Vec::new()), &search, &record, &id, false, &[])
        .await
        .unwrap();
    let searched: Vec<&str> = out.lines.iter().map(|l| l.line.as_str()).collect();
    assert!(
        searched.contains(&"l4") || out.left.iter().any(|l| l == "l4"),
        "{out:?}"
    );
}

#[tokio::test]
async fn a_line_that_was_searched_waits_for_the_others() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    let search = papers(Vec::new());
    for (searched, order) in [
        (vec![], ["l2", "l3", "l1"]),
        (vec!["l3", "l2"], ["l1", "l2", "l3"]),
        // All had a turn, so the one that waited longest goes first.
        (vec!["l1", "l3", "l2"], ["l2", "l3", "l1"]),
        (vec!["l2", "l1", "l3", "l2"], ["l3", "l1", "l2"]),
    ] {
        let searched: Vec<String> = searched.into_iter().map(String::from).collect();
        let m = models(Vec::new());
        let out = find_second(&m, &search, &record, &id, false, &searched);
        let lines = out.await.unwrap().lines;
        let lines: Vec<&str> = lines.iter().map(|l| l.line.as_str()).collect();
        assert_eq!(lines, order, "{searched:?}");
    }
}

#[tokio::test]
async fn a_copy_of_a_retracted_paper_is_not_offered() {
    let record = Record::in_memory().unwrap();
    let id = report(&record);
    // The journal's paper has the notice, and the preprint has none.
    let search = Papers {
        title: Some("Tests help memory"),
        ..papers(vec![("journal", true), ("preprint", false)])
    };
    let before = record.get(&id).unwrap().claims.len();
    let out = find_second(&models(Vec::new()), &search, &record, &id, false, &[])
        .await
        .unwrap();
    assert!(out.lines.iter().all(|l| l.backs.is_empty()), "{out:?}");
    assert_eq!(record.get(&id).unwrap().claims.len(), before);
}
