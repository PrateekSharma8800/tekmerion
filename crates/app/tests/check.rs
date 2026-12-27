//! A saved draft is checked against the papers it cites. The AI and the web
//! are fake.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agents::{Keys, Reply, Tier, Transport};
use app::{Alerts, Jobs, Limits, Setup, router};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::pdf;
use http_body_util::BodyExt;
use search::{Fetch, Page};
use serde_json::{Value, json};
use server::{Store, User, Who};
use tekmerion_core::{Kind, State};
use tower::ServiceExt;

const QUOTE: &str = "Students who used the tutor scored higher on the final test.";
const TOKENS: u64 = 100;

type Asked = Arc<Mutex<Vec<String>>>;

/// Copies the quote for a sentence about scores, if the paper has it. Says that
/// the last line rests on the first.
#[derive(Clone)]
struct Ai(Asked, Arc<Mutex<Option<(Store, String)>>>);

impl Transport for Ai {
    async fn post(&self, url: &str, _: &[(&str, String)], body: &Value) -> Result<Reply, String> {
        self.0.lock().unwrap().push(body.to_string());
        if let Some((store, id)) = self.1.lock().unwrap().take() {
            store
                .set_doi(&id, "s1", Some("10.1/closed".into()), Who::User)
                .unwrap();
        }
        let used = json!({ "total_tokens": TOKENS });
        let body = if url.contains("groq") {
            let prompt = body["messages"][0]["content"].as_str().unwrap();
            let answers: Vec<Value> = (0..prompt.matches("\"n\":").count())
                .map(|n| json!({ "n": n, "answer": { "verdict": "supported" } }))
                .collect();
            let text = json!({ "answers": answers }).to_string();
            json!({ "usage": used,
                    "choices": [{ "finish_reason": "stop", "message": { "content": text } }] })
        } else {
            let prompt = body["input"].as_str().unwrap();
            let text = match prompt.split_once("\n\nPAPER:\n") {
                Some((sentences, paper)) => {
                    let list = sentences.trim_start_matches("SENTENCES:\n");
                    let list: Vec<Value> = serde_json::from_str(list).unwrap();
                    let quote = |s: &Value| match s["sentence"].as_str().unwrap().contains("Scores")
                        && paper.contains(QUOTE)
                    {
                        true => QUOTE,
                        false => "",
                    };
                    let answers: Vec<Value> = list
                        .iter()
                        .map(|s| json!({ "n": s["n"], "quote": quote(s) }))
                        .collect();
                    json!({ "answers": answers })
                }
                None => {
                    let list: Vec<Value> = serde_json::from_str(prompt).unwrap();
                    let last = &list.last().unwrap()["id"];
                    json!({ "links": [{ "id": last, "rests_on": [list[0]["id"]] }] })
                }
            };
            json!({ "status": "completed", "usage": used,
                    "steps": [{ "type": "model_output",
                                "content": [{ "type": "text", "text": text.to_string() }] }] })
        };
        Ok(Reply {
            status: 200,
            retry_after: None,
            body,
        })
    }
}

/// `10.1/open...` is in PubMed Central, `10.1/part` has only an abstract, and
/// anything else is closed.
#[derive(Clone)]
struct Web(Asked);

impl Fetch for Web {
    async fn get(&self, url: &str) -> Result<Page, String> {
        self.0.lock().unwrap().push(url.to_string());
        let found = if url.contains("api.crossref.org") {
            json!({ "message": {} })
        } else if url.contains("doi:10.1%2Fopen") {
            let page = "https://pmc.ncbi.nlm.nih.gov/articles/PMC1/";
            json!({ "locations": [{ "landing_page_url": page }] })
        } else if url.contains("BioC_json/PMC1/") {
            let part = json!({ "infons": { "section_type": "RESULTS" },
                               "text": format!("A trial. {QUOTE} The end.") });
            json!([{ "documents": [{ "passages": [part] }] }])
        } else if url.contains("doi:10.1%2Fpart") {
            json!({ "abstract_inverted_index": { "A": [0], "trial.": [1] } })
        } else {
            Value::Null
        };
        Ok(Page {
            status: if found.is_null() { 403 } else { 200 },
            content_type: "application/json".into(),
            retry_after: None,
            body: found.to_string().into_bytes(),
        })
    }
}

struct Program {
    router: Router,
    store: Store,
    jobs: Arc<Jobs<Ai, Web>>,
    ai: Asked,
    edit: Arc<Mutex<Option<(Store, String)>>>,
    web: Asked,
}

fn open(file: &Path, private_ai: bool, budget: i64) -> Program {
    let store = Store::open(file).unwrap();
    let (ai, web) = (Asked::default(), Asked::default());
    let edit = Arc::default();
    let setup = Setup {
        ai: Ai(ai.clone(), Arc::clone(&edit)),
        keys: Keys {
            gemini: Some("test".into()),
            groq: Some("test".into()),
        },
        web: Web(web.clone()),
        openalex_key: None,
        writer: Tier::Lite,
        limits: Limits {
            report: budget,
            ..Limits::default()
        },
        private_ai,
        alerts: Arc::new(Alerts::new(None)),
        program: env!("CARGO_BIN_EXE_app").into(),
    };
    let jobs = Jobs::new(store.clone(), agents::Store::open(file).unwrap(), setup);
    Program {
        router: router(store.clone(), false, jobs.clone(), None, None),
        store,
        jobs,
        ai,
        edit,
        web,
    }
}

struct File(std::path::PathBuf);

impl File {
    fn new(name: &str) -> Self {
        let file = std::env::temp_dir().join(format!("tekmerion-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&file);
        Self(file)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", self.0.display()));
        }
    }
}

fn person(store: &Store, email: &str) -> (User, String) {
    let user = store.sign_up(email, "a long password").unwrap();
    let session = store.start_session(&user).unwrap();
    (user, format!("tekmerion_session={session}"))
}

async fn send(
    p: &Program,
    cookie: &str,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("cookie", cookie)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let reply = p.router.clone().oneshot(request).await.unwrap();
    let status = reply.status();
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

async fn save(p: &Program, cookie: &str, lines: &[(&str, &[usize])], dois: &[String]) -> String {
    let lines: Vec<Value> = lines
        .iter()
        .map(|(text, cites)| json!({ "text": text, "cites": cites }))
        .collect();
    let papers: Vec<Value> = dois
        .iter()
        .map(|d| json!({ "title": d, "doi": d }))
        .collect();
    let draft = json!({ "title": "Mine", "lines": lines, "references": papers });
    let (status, report) = send(p, cookie, "POST", "/api/drafts", draft).await;
    assert_eq!(status, StatusCode::CREATED, "{report}");
    report["id"].as_str().unwrap().to_string()
}

async fn ended(p: &Program, cookie: &str, job: &Value) -> Value {
    let path = format!("/api/runs/{}", job["id"].as_str().unwrap());
    for _ in 0..600 {
        let (_, now) = send(p, cookie, "GET", &path, Value::Null).await;
        if !["queued", "working"].contains(&now["state"].as_str().unwrap()) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("it never ended");
}

fn states(p: &Program, report: &str) -> Vec<State> {
    let report = p.store.get(report).unwrap();
    report.judge().iter().map(|s| s.state).collect()
}

#[tokio::test]
async fn each_line_is_checked_against_its_papers() {
    let file = File::new("check");
    let p = open(&file.0, true, 1_000_000);
    let (me, cookie) = person(&p.store, "me@test.in");
    let lines: [(&str, &[usize]); 5] = [
        ("Scores went up [1].", &[0]),
        ("Everyone loved it [1].", &[0]),
        ("Everyone loved it [2].", &[1]),
        ("Everyone loved it [3].", &[2]),
        ("So schools should use it.", &[]),
    ];
    let dois = ["10.1/open", "10.1/part", "10.1/closed"].map(String::from);
    let id = save(&p, &cookie, &lines, &dois).await;
    let path = format!("/api/reports/{id}/check");
    let (_, stranger) = person(&p.store, "other@test.in");
    let (status, _) = send(&p, &stranger, "POST", &path, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, job) = send(&p, &cookie, "POST", &path, Value::Null).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    let job = ended(&p, &cookie, &job).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["message"], "Couldn't check 2 of 4 citations.");
    assert_eq!(job["report"], id.as_str());

    let report = p.store.get(&id).unwrap();
    assert_eq!(report.lines.len(), 5, "the same report, not a second one");
    assert_eq!(report.claims[0].quote, QUOTE);
    assert_eq!(report.lines[4].rests_on, ["l1"]);
    use State::{Falls, NotChecked, Stands};
    // Only the whole paper can say that it doesn't back a line.
    let want = [Stands, Falls, NotChecked, NotChecked, Stands];
    assert_eq!(states(&p, &id), want);
    p.store.cross_out(&id, "s1", true, Who::User).unwrap();
    assert_eq!(states(&p, &id)[4], State::CheckAgain);
    p.store.cross_out(&id, "s1", false, Who::User).unwrap();

    // The log leads to the same report.
    let saved = p.store.save_run(&id).unwrap();
    assert!(p.store.open_run_for(&me, &saved, Who::User).is_ok());

    // Again: only what is still open, and what the user did stays.
    p.store.drop_line(&id, "l4", true, Who::User).unwrap();
    p.web.lock().unwrap().clear();
    let (_, job) = send(&p, &cookie, "POST", &path, Value::Null).await;
    let job = ended(&p, &cookie, &job).await;
    assert_eq!(job["message"], "Couldn't check 1 of 3 citations.");
    // The retraction lookup from when the draft was saved may still be asking
    // Crossref. Only the papers that were opened count here.
    let mut web = p.web.lock().unwrap().clone();
    web.retain(|url| !url.contains("api.crossref.org"));
    let web = web.join(" ");
    assert!(
        web.contains("part") && !web.contains("2Fopen") && !web.contains("closed"),
        "{web}"
    );
    assert!(p.store.get(&id).unwrap().lines[3].dropped);
}

#[tokio::test]
async fn a_private_draft_never_reaches_a_free_ai() {
    let file = File::new("check-private");
    let p = open(&file.0, false, 1_000_000);
    let (me, cookie) = person(&p.store, "me@test.in");
    let id = save(
        &p,
        &cookie,
        &[("Scores went up [1].", &[0])],
        &["10.1/open".into()],
    )
    .await;
    let path = format!("/api/reports/{id}/check");
    let (status, why) = send(&p, &cookie, "POST", &path, Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(why["error"].as_str().unwrap().contains("private draft"));

    // A job from when it was allowed.
    p.store
        .start_job(&me, server::JobKind::Check, "Mine", Some(&id))
        .unwrap();
    assert_eq!(p.jobs.recover().unwrap(), 1);
    let (_, list) = send(&p, &cookie, "GET", "/api/runs", Value::Null).await;
    assert_eq!(ended(&p, &cookie, &list[0]).await["state"], "failed");
    assert!(p.ai.lock().unwrap().is_empty());

    let question = p
        .store
        .create_for(&me, Kind::Question, "Why?", Who::User)
        .unwrap()
        .id;
    let path = format!("/api/reports/{question}/check");
    let (status, _) = send(&p, &cookie, "POST", &path, Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn what_was_checked_before_a_limit_is_kept() {
    let file = File::new("check-limit");
    // Five papers are read and reviewed with this, and the sixth isn't.
    let p = open(&file.0, true, 7 * TOKENS as i64);
    let (_, cookie) = person(&p.store, "me@test.in");
    let dois: Vec<String> = (0..7).map(|n| format!("10.1/open{n}")).collect();
    let cites: Vec<[usize; 1]> = (0..7).map(|n| [n]).collect();
    let lines: Vec<(&str, &[usize])> = cites.iter().map(|c| ("Scores rose.", &c[..])).collect();
    let id = save(&p, &cookie, &lines, &dois).await;
    let path = format!("/api/reports/{id}/check");
    let (_, job) = send(&p, &cookie, "POST", &path, Value::Null).await;
    let job = ended(&p, &cookie, &job).await;
    assert_eq!(job["state"], "paused", "{job}");
    let stands = |p: &Program| {
        let all = states(p, &id);
        all.iter().filter(|s| **s == State::Stands).count()
    };
    assert_eq!(stands(&p), 5);

    let p = open(&file.0, true, 1_000_000);
    let resume = format!("/api/runs/{}/resume", job["id"].as_str().unwrap());
    let (_, job) = send(&p, &cookie, "POST", &resume, Value::Null).await;
    let job = ended(&p, &cookie, &job).await;
    assert_eq!(
        (&job["state"], &job["message"]),
        (&json!("done"), &Value::Null)
    );
    assert_eq!(stands(&p), 7);
    let web = p.web.lock().unwrap().join(" ");
    assert!(web.contains("open6") && !web.contains("open0"), "{web}");
}

/// A paper with these rows, one under the other.
fn paper(rows: &[&str]) -> Vec<u8> {
    let rows: String = (0..)
        .zip(rows)
        .map(|(n, row)| format!("1 0 0 1 50 {} Tm ({row}) Tj ", 700 - n * 20))
        .collect();
    pdf(&format!("BT /F1 12 Tf {rows} ET"), "")
}

/// Sends the form with the PDF, and `sure` if the user said so.
async fn add(
    p: &Program,
    cookie: &str,
    path: &str,
    file: &[u8],
    sure: bool,
) -> (StatusCode, Value) {
    let mut body = Vec::new();
    if sure {
        body.extend(b"--x\r\nContent-Disposition: form-data; name=\"sure\"\r\n\r\ntrue\r\n");
    }
    body.extend(
        b"--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.pdf\"\r\n\r\n",
    );
    body.extend(file);
    body.extend(b"\r\n--x--\r\n");
    let request = Request::post(path)
        .header("cookie", cookie)
        .header("content-type", "multipart/form-data; boundary=x")
        .body(Body::from(body))
        .unwrap();
    let reply = p.router.clone().oneshot(request).await.unwrap();
    let status = reply.status();
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn an_added_pdf_settles_the_lines_that_wait_for_it() {
    let file = File::new("check-pdf");
    let p = open(&file.0, true, 1_000_000);
    let (me, cookie) = person(&p.store, "me@test.in");
    let lines: [(&str, &[usize]); 3] = [
        ("Scores went up [1].", &[0]),
        ("Everyone loved it [1].", &[0]),
        ("Scores went up [2].", &[1]),
    ];
    let dois = ["10.1/closed", "10.1/shut"].map(String::from);
    let id = save(&p, &cookie, &lines, &dois).await;
    let check = format!("/api/reports/{id}/check");
    let (_, job) = send(&p, &cookie, "POST", &check, Value::Null).await;
    ended(&p, &cookie, &job).await;
    use State::{Falls, NotChecked, Stands};
    assert_eq!(states(&p, &id), [NotChecked; 3]);

    let path = format!("/api/reports/{id}/sources/s1/pdf");
    let whole = paper(&["doi:10.1/closed", QUOTE, "References", "1. A book"]);
    let (_, stranger) = person(&p.store, "other@test.in");
    let (status, _) = add(&p, &stranger, &path, &whole, true).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    p.ai.lock().unwrap().clear();
    p.web.lock().unwrap().clear();

    let (status, job) = add(&p, &cookie, &path, &whole, false).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    let job = ended(&p, &cookie, &job).await;
    assert_eq!(
        (&job["state"], &job["kind"]),
        (&json!("done"), &json!("pdf"))
    );
    assert_eq!(job["message"], "The PDF backs l1. The PDF doesn't back l2.");
    assert!(
        job["tokens"].as_i64().unwrap() > 0,
        "it counts as any other job"
    );
    assert_eq!(states(&p, &id), [Stands, Falls, NotChecked]);
    assert_eq!(p.store.get(&id).unwrap().claims[0].quote, QUOTE);
    let asked = p.ai.lock().unwrap().join(" ");
    assert!(!asked.contains("Scores went up [2]"), "only its own lines");
    // Only the lookup for retractions, from when the draft was saved, may still be going.
    let web = p.web.lock().unwrap().clone();
    let others: Vec<_> = web.iter().filter(|u| !u.contains("crossref")).collect();
    assert!(others.is_empty(), "no library is asked: {others:?}");

    // The log says where the words are from, and still leads to the report.
    let log = p.store.log(&id).unwrap();
    let from = log
        .iter()
        .position(|e| e.detail.to_string().contains("Added a PDF of s1"));
    let quote = log.iter().position(|e| e.action == "quote_added");
    assert!(from.is_some() && from < quote);
    let saved = p.store.save_run(&id).unwrap();
    assert!(p.store.open_run_for(&me, &saved, Who::User).is_ok());

    // Nothing is left to check, and a paper that isn't there can't be added.
    for (source, want) in [
        ("s1", StatusCode::BAD_REQUEST),
        ("s9", StatusCode::NOT_FOUND),
    ] {
        let path = format!("/api/reports/{id}/sources/{source}/pdf");
        assert_eq!(add(&p, &cookie, &path, &whole, true).await.0, want);
    }
}

#[tokio::test]
async fn a_pdf_that_may_be_wrong_or_cut_short_makes_no_line_fall() {
    let file = File::new("check-wrong-pdf");
    let p = open(&file.0, true, 1_000_000);
    let (me, cookie) = person(&p.store, "me@test.in");
    let lines: [(&str, &[usize]); 1] = [("Everyone loved it [1].", &[0])];
    let id = save(&p, &cookie, &lines, &["10.1/closed".into()]).await;
    let path = format!("/api/reports/{id}/sources/s1/pdf");

    // Another paper: the user is asked, and nothing is sent or saved.
    let other = paper(&["A paper about something else", QUOTE]);
    let before = p.store.get(&id).unwrap().claims;
    let (status, why) = add(&p, &cookie, &path, &other, false).await;
    assert_eq!(status, StatusCode::CONFLICT, "{why}");
    assert!(why["error"].as_str().unwrap().contains("right one"));
    assert!(p.ai.lock().unwrap().is_empty());
    assert!(p.store.jobs_for(&me).unwrap().is_empty());
    assert_eq!(p.store.get(&id).unwrap().claims, before);
    let log = p.store.log(&id).unwrap();
    // The lookup for retractions may add a row of its own meanwhile.
    let new: Vec<_> = log.iter().filter(|e| e.action == "step").collect();
    assert!(new.is_empty(), "{new:?}");

    // They say yes. It has no reference list, so it may be only some pages.
    let (status, job) = add(&p, &cookie, &path, &other, true).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    let job = ended(&p, &cookie, &job).await;
    assert_eq!(job["message"], "Still couldn't check l1.");
    assert_eq!(states(&p, &id), [State::NotChecked]);

    let (status, why) = add(&p, &cookie, &path, b"hello", true).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{why}");

    // A crossed out paper, and a report that isn't a draft.
    p.store.cross_out(&id, "s1", true, Who::User).unwrap();
    let (status, why) = add(&p, &cookie, &path, &other, true).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        why["error"].as_str().unwrap().contains("crossed out"),
        "{why}"
    );
    let question = p
        .store
        .create_for(&me, Kind::Question, "Why?", Who::User)
        .unwrap();
    let path = format!("/api/reports/{}/sources/s1/pdf", question.id);
    let (status, why) = add(&p, &cookie, &path, &other, true).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        why["error"].as_str().unwrap().contains("only to a draft"),
        "{why}"
    );
}

#[tokio::test]
async fn an_added_pdf_is_not_kept_for_later() {
    let file = File::new("check-pdf-later");
    // Enough to find the words, but not to review them.
    let p = open(&file.0, true, TOKENS as i64);
    let (me, cookie) = person(&p.store, "me@test.in");
    let lines: [(&str, &[usize]); 1] = [("Scores went up [1].", &[0])];
    let id = save(&p, &cookie, &lines, &["10.1/closed".into()]).await;
    let path = format!("/api/reports/{id}/sources/s1/pdf");
    let whole = paper(&["doi:10.1/closed", QUOTE, "References"]);
    let (_, job) = add(&p, &cookie, &path, &whole, false).await;
    let job = ended(&p, &cookie, &job).await;
    assert_eq!(job["state"], "paused", "{job}");
    let resume = format!("/api/runs/{}/resume", job["id"].as_str().unwrap());
    let (status, why) = send(&p, &cookie, "POST", &resume, Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        why["error"].as_str().unwrap().contains("add it again"),
        "{why}"
    );

    // The program stopped while one was waiting.
    let kind = server::JobKind::Pdf;
    let job = p.store.start_job(&me, kind, "Mine", Some(&id)).unwrap();
    p.jobs.recover().unwrap();
    let job = p.store.job(&job.id).unwrap();
    assert_eq!(job.state, server::JobState::Failed);
    assert!(job.message.unwrap().contains("Add it again"));

    // Without a paid AI nothing goes to one.
    let p = open(&file.0, false, 1_000_000);
    let (status, why) = add(&p, &cookie, &path, &whole, true).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        why["error"].as_str().unwrap().contains("private draft"),
        "{why}"
    );
    assert!(p.ai.lock().unwrap().is_empty());
}

#[tokio::test]
async fn recovered_repairs_respect_the_current_private_ai_setting() {
    let file = File::new("audit-recovery");
    let p = open(&file.0, true, 1_000_000);
    let (u, cookie) = person(&p.store, "audit@example.invalid");
    let id = save(
        &p,
        &cookie,
        &[("DRAFTMARKER evidence [1].", &[0])],
        &["10.1/open".into()],
    )
    .await;
    p.store.cross_out(&id, "s1", true, Who::User).unwrap();
    p.store
        .add_claim(
            &id,
            tekmerion_core::NewClaim {
                source_id: "s1".into(),
                text: "DRAFTMARKER evidence".into(),
                quote: "A trial".into(),
            },
            Who::User,
        )
        .unwrap();
    let j = p
        .store
        .start_job(&u, server::JobKind::Repair, "Mine", Some(&id))
        .unwrap();
    drop(p);
    let p = open(&file.0, false, 1_000_000);
    let (_, why) = send(
        &p,
        &cookie,
        "POST",
        &format!("/api/reports/{id}/repairs"),
        Value::Null,
    )
    .await;
    assert_eq!(p.jobs.recover().unwrap(), 1);
    let job = ended(&p, &cookie, &json!({"id":j.id})).await;
    assert!(p.ai.lock().unwrap().is_empty());
    assert!(p.web.lock().unwrap().is_empty());
    assert_eq!(job["state"], "failed");
    assert_eq!(job["message"], why["error"]);
}

#[tokio::test]
async fn changing_the_doi_during_a_check_discards_the_old_evidence() {
    for pdf in [false, true] {
        let file = File::new(if pdf { "changed-pdf" } else { "changed-paper" });
        let p = open(&file.0, true, 1_000_000);
        let (_, cookie) = person(&p.store, "me@test.in");
        let id = save(
            &p,
            &cookie,
            &[("Scores rose [1].", &[0])],
            &["10.1/open".into()],
        )
        .await;
        *p.edit.lock().unwrap() = Some((p.store.clone(), id.clone()));
        let path = format!("/api/reports/{id}");
        let (_, job) = if pdf {
            let whole = paper(&["doi:10.1/open", QUOTE, "References", "1. A book"]);
            add(&p, &cookie, &format!("{path}/sources/s1/pdf"), &whole, true).await
        } else {
            send(&p, &cookie, "POST", &format!("{path}/check"), Value::Null).await
        };
        let end = ended(&p, &cookie, &job).await;
        assert_eq!(end["state"], "done");
        let r = p.store.get(&id).unwrap();
        assert_eq!(r.sources[0].doi.as_deref(), Some("10.1/closed"));
        assert!(r.claims[0].quote.is_empty());
        assert_eq!(states(&p, &id), [State::NotChecked]);
        assert!(
            !end["message"]
                .as_str()
                .unwrap_or_default()
                .contains("PDF backs")
        );
    }
}
