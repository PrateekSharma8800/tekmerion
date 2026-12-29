//! A paper is retracted after the report was made. Crossref and the mail
//! server are fake.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agents::{Keys, Reply, Tier, Transport};
use app::{
    Alerts, Jobs, Limits, Mail, Post, Setup, check_papers, router, send_letters, send_resets,
};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use search::{Fetch, Page};
use serde_json::{Value, json};
use server::{Store, User, Who};
use tekmerion_core::{Kind, NewClaim, NewLine, NewSource, Notice, Review, State, Verdict};
use tower::ServiceExt;

struct NoAi;

impl Transport for NoAi {
    async fn post(&self, _: &str, _: &[(&str, String)], _: &Value) -> Result<Reply, String> {
        panic!("this needs no AI")
    }
}

/// What Crossref answers for each DOI. Anything else is down.
#[derive(Clone, Default)]
struct Crossref {
    edit: Arc<Mutex<Option<Store>>>,
    says: Arc<Mutex<HashMap<&'static str, &'static str>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Crossref {
    fn set(&self, doi: &'static str, says: &'static str) {
        self.says.lock().unwrap().insert(doi, says);
    }
}

impl Fetch for Crossref {
    async fn get(&self, url: &str) -> Result<Page, String> {
        self.asked.lock().unwrap().push(url.to_string());
        if url.ends_with("%2Fold")
            && let Some(store) = self.edit.lock().unwrap().take()
        {
            let one = store
                .watched()
                .unwrap()
                .into_iter()
                .find(|s| s.doi == "10.1/old")
                .unwrap();
            store
                .set_doi(&one.report, &one.source, Some("10.1/new".into()), Who::User)
                .unwrap();
        }
        let says = self.says.lock().unwrap();
        let found = says
            .iter()
            .find(|(doi, _)| url.ends_with(&doi.replace('/', "%2F")));
        let (_, says) = found.ok_or("no network")?;
        let message = match *says {
            "clear" => json!({}),
            "a review of 10.1000/good" => json!({
                "title": ["Tutors: a meta-analysis"],
                "reference": [{ "DOI": "10.1000/good" }, { "unstructured": "A book" }],
            }),
            "found by its name" => json!({ "items": [{
                "DOI": "10.1000/Tutors",
                "title": ["RETRACTED ARTICLE: Tutors at home help a little"],
                "author": [{ "family": "Rao" }],
                "issued": { "date-parts": [[2024]] },
                "updated-by": [{ "type": "retraction" }],
            }] }),
            kind => json!({ "updated-by": [{ "type": kind }] }),
        };
        Ok(Page {
            status: 200,
            content_type: String::new(),
            retry_after: None,
            body: json!({ "message": message }).to_string().into_bytes(),
        })
    }
}

#[derive(Default)]
struct Box {
    down: Mutex<bool>,
    letters: Mutex<Vec<(String, String, String)>>,
}

impl Mail for &Box {
    async fn send(&self, to: &str, _: &str, text: String, off: Option<&str>) -> Result<(), String> {
        if *self.down.lock().unwrap() {
            return Err("no answer".into());
        }
        let letter = (to.to_string(), text, off.unwrap_or_default().to_string());
        self.letters.lock().unwrap().push(letter);
        Ok(())
    }
}

type Program = (Store, Arc<Jobs<NoAi, Crossref>>, Router, Crossref);

fn program() -> Program {
    program_with(Store::in_memory().unwrap())
}

fn program_with(store: Store) -> Program {
    let web = Crossref::default();
    let setup = Setup {
        ai: NoAi,
        keys: Keys::default(),
        web: web.clone(),
        openalex_key: None,
        writer: Tier::Lite,
        limits: Limits::default(),
        private_ai: false,
        alerts: Arc::new(Alerts::new(None)),
        program: env!("CARGO_BIN_EXE_app").into(),
    };
    let jobs = Jobs::new(store.clone(), agents::Store::in_memory().unwrap(), setup);
    let router = router(store.clone(), false, jobs.clone(), None, None);
    (store, jobs, router, web)
}

/// Line 1 rests on both papers, line 2 only on the first, line 3 on line 2.
fn report(store: &Store, user: &User, kind: Kind) -> String {
    let id = store
        .create_for(user, kind, "Tutors", Who::User)
        .unwrap()
        .id;
    for (n, doi) in ["10.1/bad", "10.1/good"].iter().enumerate() {
        let new = NewSource {
            title: format!("Paper {n}"),
            doi: Some(doi.to_string()),
            ..NewSource::default()
        };
        let source_id = store.add_source(&id, new, Who::User).unwrap().id;
        let claim = NewClaim {
            source_id,
            text: "t".into(),
            quote: "q".into(),
        };
        let claim = store.add_claim(&id, claim, Who::User).unwrap().id;
        let review = Review {
            verdict: Verdict::Supported,
            origin: None,
            disputed_by: Vec::new(),
        };
        store.set_review(&id, &claim, review, Who::User).unwrap();
    }
    for (text, claims, rests_on) in [
        ("Both back this.", vec!["c1", "c2"], vec![]),
        ("Only one backs this.", vec!["c1"], vec![]),
        ("So this follows.", vec![], vec!["l2"]),
    ] {
        let owned = |ids: Vec<&str>| ids.into_iter().map(str::to_string).collect();
        let line = NewLine {
            text: text.into(),
            claims: owned(claims),
            rests_on: owned(rests_on),
        };
        store.add_line(&id, line, Who::User).unwrap();
    }
    id
}

fn post(mail: &Box) -> Post<&Box> {
    Post {
        mail,
        site: "https://site.example".into(),
    }
}

async fn send(
    router: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: &str,
) -> (StatusCode, String) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .body(Body::from(body.to_string()))
        .unwrap();
    let reply = router.clone().oneshot(request).await.unwrap();
    let status = reply.status();
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into())
}

/// Forgets that today's check was done.
fn next_day(store: &Store, web: &Crossref) {
    web.asked.lock().unwrap().clear();
    store.forget_chores().unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_new_retraction_is_found_saved_and_mailed_once() {
    let (store, jobs, router, web) = program();
    let me = store.sign_up("me@example.com", "a long password").unwrap();
    let other = store
        .sign_up("other@example.com", "a long password")
        .unwrap();
    let mine = report(&store, &me, Kind::Question);
    let draft = report(&store, &other, Kind::Draft);
    let mail = Box::default();

    web.set("10.1/bad", "clear");
    web.set("10.1/good", "clear");
    assert!(check_papers(&jobs).await.unwrap());
    assert_eq!(
        web.asked.lock().unwrap().len(),
        2,
        "one request for each paper"
    );
    send_letters(&store, &post(&mail)).await.unwrap();
    assert!(mail.letters.lock().unwrap().is_empty());
    // Once a day.
    web.set("10.1/bad", "retraction");
    assert!(check_papers(&jobs).await.unwrap());
    assert_eq!(web.asked.lock().unwrap().len(), 2);

    next_day(&store, &web);
    assert!(check_papers(&jobs).await.unwrap());
    let found = store.get(&mine).unwrap();
    assert_eq!(found.sources[0].notice, Notice::Retracted);
    assert_eq!(found.sources[1].notice, Notice::NoneFound);
    assert_eq!(store.log(&mine).unwrap().last().unwrap().who, "Daily check");

    // The mail server is down at first. Nothing gets lost.
    *mail.down.lock().unwrap() = true;
    assert!(send_letters(&store, &post(&mail)).await.is_err());
    *mail.down.lock().unwrap() = false;
    for _ in 0..2 {
        send_letters(&store, &post(&mail)).await.unwrap();
    }
    {
        let letters = mail.letters.lock().unwrap();
        assert_eq!(letters.len(), 2, "one for each user, once");
        let text = |to: &str| &letters.iter().find(|l| l.0 == to).unwrap().1;
        let text_for_me = text("me@example.com");
        assert!(text_for_me.contains("Paper: Paper 0"));
        assert!(text_for_me.contains("- Line 2: Only one backs this."));
        assert!(text_for_me.contains("- Line 3: So this follows."));
        assert!(!text_for_me.contains("Line 1"), "it has another source");
        // A private draft's words stay out of the email.
        let text_for_other = text("other@example.com");
        assert!(text_for_other.contains("- Line 2\n- Line 3\n"));
        assert!(!text_for_other.contains("backs this"));
    }

    // Taken back and retracted again: still the same news.
    for says in ["clear", "retraction"] {
        web.set("10.1/bad", says);
        next_day(&store, &web);
        assert!(check_papers(&jobs).await.unwrap());
    }
    send_letters(&store, &post(&mail)).await.unwrap();
    assert_eq!(mail.letters.lock().unwrap().len(), 2);

    // It is on the website too, for its owner only, and goes with the report.
    let cookie = format!("tekmerion_session={}", store.start_session(&me).unwrap());
    let (_, news) = send(&router, "GET", "/api/news", &cookie, "").await;
    let news: Value = serde_json::from_str(&news).unwrap();
    assert_eq!(news.as_array().unwrap().len(), 1);
    assert_eq!(
        (&news[0]["report"], &news[0]["lines"]),
        (&json!(mine), &json!(["l2", "l3"]))
    );
    let (status, _) = send(&router, "GET", "/api/news", "", "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    store.delete(&mine).unwrap();
    assert!(store.news_for(&me).unwrap().is_empty());
    assert_eq!(store.news_for(&other).unwrap()[0].report, draft);
}

#[tokio::test(start_paused = true)]
async fn a_paper_that_got_no_answer_is_asked_about_again_the_same_day() {
    let (store, jobs, router, web) = program();
    assert!(check_papers(&jobs).await.unwrap(), "today's check is done");
    let user = store.sign_up("me@test.in", "a long password").unwrap();
    let cookie = format!("tekmerion_session={}", store.start_session(&user).unwrap());
    let text = "It helps [1]. It hurts [2].\n\n[1] A. 10.1000/good\n[2] B. 10.1000/bad";
    web.set("10.1000/good", "clear");
    let body = json!({ "title": "T", "text": text }).to_string();
    let (status, reply) = send(&router, "POST", "/api/drafts/text", &cookie, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let id = serde_json::from_str::<Value>(&reply).unwrap()["id"].clone();
    let id = id.as_str().unwrap();
    // It can say which draft it replaces, and that one must be there.
    let again = json!({ "title": "T", "text": text, "replaces": "nothing" }).to_string();
    let (status, _) = send(&router, "POST", "/api/drafts/text", &cookie, &again).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Crossref gives no answer about the second one, three times.
    let tries = |doi: &str| {
        let asked = web.asked.lock().unwrap();
        asked.iter().filter(|url| url.ends_with(doi)).count()
    };
    while tries("bad") < 3 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    assert_eq!(store.get(id).unwrap().sources[1].notice, Notice::NotChecked);

    web.set("10.1000/bad", "retraction");
    assert!(check_papers(&jobs).await.unwrap());
    let sources = store.get(id).unwrap().sources;
    assert_eq!(sources[0].notice, Notice::NoneFound);
    assert_eq!(sources[1].notice, Notice::Retracted);
    assert_eq!(tries("good"), 1, "it had its answer");
    // Whoever saw "not checked" hears about it.
    assert_eq!(store.news_for(&user).unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn with_crossref_down_nothing_changes_and_it_is_tried_again() {
    let (store, jobs, _, web) = program();
    let me = store.sign_up("me@example.com", "a long password").unwrap();
    let mine = report(&store, &me, Kind::Question);
    store
        .set_notice(&mine, "s2", Notice::NoneFound, None, Who::User)
        .unwrap();
    assert!(!check_papers(&jobs).await.unwrap());
    assert_eq!(
        store.get(&mine).unwrap().sources[1].notice,
        Notice::NoneFound
    );
    // Still due, so it works as soon as Crossref is back.
    web.set("10.1/bad", "retraction");
    assert!(check_papers(&jobs).await.unwrap());
    assert_eq!(store.news_for(&me).unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn one_click_turns_the_emails_off() {
    let (store, jobs, router, web) = program();
    let me = store.sign_up("me@example.com", "a long password").unwrap();
    report(&store, &me, Kind::Question);
    web.set("10.1/bad", "retraction");
    web.set("10.1/good", "clear");
    check_papers(&jobs).await.unwrap();
    let mail = Box::default();
    send_letters(&store, &post(&mail)).await.unwrap();
    let off = mail.letters.lock().unwrap()[0].2.clone();
    let off = off.strip_prefix("https://site.example").unwrap();

    // A mail program that opens the link to check it changes nothing.
    let (status, page) = send(&router, "GET", off, "", "").await;
    assert!(status.is_success() && page.contains("<button>"));
    assert!(store.wants_mail(&me).unwrap());
    let (status, _) = send(&router, "POST", "/api/mail/off?key=wrong", "", "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(store.wants_mail(&me).unwrap());
    let (status, _) = send(&router, "POST", off, "", "List-Unsubscribe=One-Click").await;
    assert_eq!(status, StatusCode::OK);
    assert!(!store.wants_mail(&me).unwrap());

    // News from now on is saved and not mailed, also not after turning it on.
    web.set("10.1/good", "retraction");
    next_day(&store, &web);
    check_papers(&jobs).await.unwrap();
    send_letters(&store, &post(&mail)).await.unwrap();
    let cookie = format!("tekmerion_session={}", store.start_session(&me).unwrap());
    let (_, setting) = send(&router, "PUT", "/api/mail", &cookie, r#"{"on":true}"#).await;
    assert_eq!(setting, r#"{"on":true}"#);
    send_letters(&store, &post(&mail)).await.unwrap();
    assert_eq!(mail.letters.lock().unwrap().len(), 1);
    assert_eq!(store.news_for(&me).unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_pasted_draft_is_saved_and_its_papers_are_looked_up() {
    let (store, jobs, router, web) = program();
    web.set("10.1/bad", "retraction");
    web.set("10.1/good", "clear");
    let user = store.sign_up("me@test.in", "a long password").unwrap();
    let cookie = format!("tekmerion_session={}", store.start_session(&user).unwrap());
    let draft = json!({
        "title": "Chapter 2",
        "lines": [
            { "text": "It helps [1].", "cites": [0] },
            { "text": "It helps a lot [1, 2, 3].", "cites": [0, 1, 2] },
            { "text": "A book says so [4].", "cites": [3] },
            { "text": "Teachers need time." },
        ],
        "references": [
            { "title": "Bad", "doi": "10.1/bad" },
            { "title": "Good", "doi": "10.1/good" },
            { "title": "Bad, listed again", "doi": "https://doi.org/10.1/BAD" },
            { "title": "A book" },
        ],
    });
    let body = draft.to_string();
    let (status, _) = send(&router, "POST", "/api/drafts", "", &body).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, reply) = send(&router, "POST", "/api/drafts", &cookie, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let id = serde_json::from_str::<Value>(&reply).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let report = store.get(&id).unwrap();
    let sources: Vec<_> = report.sources.iter().map(|s| &*s.title).collect();
    assert_eq!(sources, ["Bad", "Good", "A book"]);
    assert_eq!(report.lines[1].claims.len(), 2, "the paper listed twice");
    let states = |id: &str| -> Vec<State> {
        let report = store.get(id).unwrap();
        report.judge().iter().map(|s| s.state).collect()
    };
    let unsure = State::NotChecked;
    assert_eq!(states(&id), [unsure, unsure, unsure, State::NoSource]);

    // Crossref is asked after the answer.
    while store.get(&id).unwrap().sources[1].notice == Notice::NotChecked {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    let notices: Vec<_> = store.get(&id).unwrap().sources;
    let notices: Vec<_> = notices.iter().map(|s| s.notice).collect();
    use Notice::{NoneFound, NotChecked, Retracted};
    assert_eq!(notices, [Retracted, NoneFound, NotChecked]);
    assert_eq!(
        states(&id),
        [State::CheckAgain, unsure, unsure, State::NoSource]
    );
    // It was retracted before, so it isn't news.
    assert!(store.news_for(&user).unwrap().is_empty());
    assert_eq!(store.get(&id).unwrap().leaning()[0].source, "s1");

    // From now on it is watched like any other report, and its file opens again.
    web.set("10.1/good", "retraction");
    next_day(&store, &web);
    check_papers(&jobs).await.unwrap();
    assert_eq!(store.news_for(&user).unwrap().len(), 1);
    let file = store.save_run(&id).unwrap();
    assert!(store.open_run_for(&user, &file, Who::User).is_ok());
}

#[tokio::test(start_paused = true)]
async fn the_text_of_a_draft_is_enough_and_both_dois_of_a_paper_are_looked_up() {
    let (store, _, router, web) = program();
    web.set("10.1000/new", "clear");
    web.set("10.1000/preprint", "retraction");
    web.set("10.1000/good", "clear");
    let user = store.sign_up("me@test.in", "a long password").unwrap();
    let cookie = format!("tekmerion_session={}", store.start_session(&user).unwrap());
    let text = "It helps [1]. It helps a lot [1, 2]. Some disagree [9]. Time is short.\n\n\
        References\n[1] Bad. 10.1000/new (preprint: 10.1000/preprint)\n[2] Good. 10.1000/good";
    let body = json!({ "title": "Chapter 2", "text": text }).to_string();
    let path = "/api/drafts/text";
    let (status, _) = send(&router, "POST", path, "", &body).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, reply) = send(&router, "POST", path, &cookie, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let reply: Value = serde_json::from_str(&reply).unwrap();
    let id = reply["id"].as_str().unwrap();

    let waiting = || {
        let sources = store.get(id).unwrap().sources;
        let open = |s: &tekmerion_core::Source| s.doi.is_some() && s.notice == Notice::NotChecked;
        sources.iter().any(open)
    };
    while waiting() {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    let report = store.get(id).unwrap();
    assert_eq!(report.sources[2].title, "Reference 9 is not in the list");
    assert_eq!(report.sources[3].notice, Notice::Retracted);
    let states: Vec<_> = report.judge().iter().map(|s| s.state).collect();
    let unsure = State::NotChecked;
    // Only the preprint was retracted, and the first line still needs a look.
    assert_eq!(states, [State::CheckAgain, unsure, unsure, State::NoSource]);
    // Its file follows the rules, so it opens again.
    let file = store.save_run(id).unwrap();
    assert!(store.open_run_for(&user, &file, Who::User).is_ok());

    let body = json!({ "title": "T", "text": "Nothing is cited here." }).to_string();
    let (status, reply) = send(&router, "POST", path, &cookie, &body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reply.contains("such as [1]"), "{reply}");
}

#[tokio::test]
async fn a_bad_draft_saves_nothing() {
    let (store, _, router, _) = program();
    let user = store.sign_up("me@test.in", "a long password").unwrap();
    let cookie = format!("tekmerion_session={}", store.start_session(&user).unwrap());
    let one = json!([{ "title": "A" }]);
    for (lines, references) in [
        (json!([]), one.clone()),
        (json!([{ "text": "A line." }]), json!([])),
        (json!([{ "text": "A line.", "cites": [1] }]), one.clone()),
        (json!([{ "text": " ", "cites": [0] }]), one.clone()),
        (json!(vec![json!({ "text": "x" }); 1001]), one),
    ] {
        let body = json!({ "title": "T", "lines": lines, "references": references });
        let (status, _) = send(&router, "POST", "/api/drafts", &cookie, &body.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let other = |n: usize| json!({ "reference": n, "doi": "10.1/x" });
    for others in [vec![other(1)], vec![other(0); 601]] {
        let body = json!({ "title": "T", "lines": [{ "text": "A line." }],
            "references": [{ "title": "A" }], "other_dois": others });
        let (status, _) = send(&router, "POST", "/api/drafts", &cookie, &body.to_string()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert!(store.list().unwrap().is_empty());
}

#[tokio::test]
async fn a_forgotten_password_gets_a_link_and_a_stranger_gets_the_same_answer() {
    let (store, jobs, without_mail, _) = program();
    store.sign_up("me@test.in", "a long password").unwrap();
    let body = |email: &str| json!({ "email": email }).to_string();
    let path = "/api/account/forgot";
    let (status, _) = send(&without_mail, "POST", path, "", &body("me@test.in")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);

    let (ask, asked) = tokio::sync::mpsc::channel(10);
    let router = router(store.clone(), false, jobs, Some(ask), None);
    let mut answers = Vec::new();
    for email in ["nobody@test.in", "me@test.in"] {
        answers.push(send(&router, "POST", path, "", &body(email)).await);
    }
    assert_eq!(answers[0], (StatusCode::ACCEPTED, String::new()));
    assert_eq!(answers[0], answers[1]);

    // The queue closes with the router, so this ends when all are sent.
    drop(router);
    let mail: &'static Box = std::boxed::Box::leak(std::boxed::Box::default());
    send_resets(
        store.clone(),
        Arc::new(post(mail)),
        asked,
        Arc::new(Alerts::new(None)),
    )
    .await;
    let letters = mail.letters.lock().unwrap().clone();
    assert_eq!(letters.len(), 1);
    let (to, text, off) = &letters[0];
    assert_eq!((to.as_str(), off.as_str()), ("me@test.in", ""));
    let (_, rest) = text
        .split_once("https://site.example/new-password#")
        .unwrap();
    let key = rest.split_whitespace().next().unwrap();
    let body = json!({ "key": key, "new_password": "another password" }).to_string();
    let (status, _) = send(&without_mail, "POST", "/api/account/reset", "", &body).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn a_review_that_may_count_another_paper_is_suggested() {
    let (store, _, router, web) = program();
    web.set("10.1000/review", "a review of 10.1000/good");
    web.set("10.1000/good", "clear");
    web.set("10.1000/journal", "clear");
    let user = store.sign_up("a@test.in", "a long password").unwrap();
    let session = store.start_session(&user).unwrap();
    let cookie = format!("tekmerion_session={session}");
    let text = "It helps [1, 2, 3].\n\nReferences\n[1] Rao. Tutors: a meta-analysis. 10.1000/review\n\
        [2] Kestin. One class. 10.1000/good\n\
        [3] Sen. Reading. Review of Educational Research, 88(2). 10.1000/journal";
    let body = json!({ "title": "T", "text": text }).to_string();
    let (status, reply) = send(&router, "POST", "/api/drafts/text", &cookie, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let id = serde_json::from_str::<Value>(&reply).unwrap()["id"].clone();
    let at = format!("/api/reports/{}", id.as_str().unwrap());
    let path = format!("{at}/included");

    let (status, _) = send(&router, "GET", &path, "", "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let other = store.sign_up("b@test.in", "a long password").unwrap();
    let other = format!("tekmerion_session={}", store.start_session(&other).unwrap());
    let (status, _) = send(&router, "GET", &path, &other, "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let ask = || async {
        let (status, reply) = send(&router, "GET", &path, &cookie, "").await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        serde_json::from_str::<Value>(&reply).unwrap()
    };
    let found = ask().await;
    assert_eq!(
        found["suggestions"],
        json!([{ "source": "s1", "includes": "s2" }])
    );
    // The paper in a journal with "Review" in its name is not one.
    assert_eq!(
        found["unchecked"],
        json!([{ "source": "s1", "why": "1 of its 2 references have no DOI" }])
    );

    // Once the user has said yes it is not asked again.
    let yes = json!({ "includes": ["s2"] }).to_string();
    let includes = format!("{at}/sources/s1/includes");
    let (status, _) = send(&router, "PUT", &includes, &cookie, &yes).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ask().await["suggestions"], json!([]));
}

#[tokio::test(start_paused = true)]
async fn a_reference_without_a_doi_is_looked_up_and_the_user_confirms_it() {
    let (store, _, router, web) = program();
    web.set("HomeLearning", "found by its name");
    web.set("10.1000/tutors", "retraction");
    let user = store.sign_up("a@test.in", "a long password").unwrap();
    let cookie = format!("tekmerion_session={}", store.start_session(&user).unwrap());
    let text = "My own secret line [1]. Another one [2].\n\nReferences\n\
        [1] Rao A (2024). Tutors at home help a little. HomeLearning";
    let body = json!({ "title": "T", "text": text }).to_string();
    let (status, reply) = send(&router, "POST", "/api/drafts/text", &cookie, &body).await;
    assert_eq!(status, StatusCode::CREATED, "{reply}");
    let id = serde_json::from_str::<Value>(&reply).unwrap()["id"].clone();
    let at = |source: &str, what: &str| {
        format!(
            "/api/reports/{}/sources/{source}/{what}",
            id.as_str().unwrap()
        )
    };

    let other = store.sign_up("b@test.in", "a long password").unwrap();
    let other = format!("tekmerion_session={}", store.start_session(&other).unwrap());
    let doi = json!({ "doi": "https://doi.org/10.1000/Tutors" }).to_string();
    for (method, what, body) in [("GET", "lookup", ""), ("PUT", "doi", doi.as_str())] {
        for (who, code) in [
            ("", StatusCode::UNAUTHORIZED),
            (&other, StatusCode::NOT_FOUND),
        ] {
            let (status, _) = send(&router, method, &at("s1", what), who, body).await;
            assert_eq!(status, code, "{method} {what}");
        }
    }

    let ask = |method: &'static str, path: String, body: String| {
        let (router, cookie) = (&router, &cookie);
        async move {
            let (status, reply) = send(router, method, &path, cookie, &body).await;
            let reply = serde_json::from_str::<Value>(&reply).unwrap_or_default();
            (status, reply)
        }
    };
    web.asked.lock().unwrap().clear();
    let (status, reply) = ask("GET", at("s1", "lookup"), String::new()).await;
    assert_eq!(status, StatusCode::OK);
    let paper = json!({
        "doi": "10.1000/tutors", "title": "Tutors at home help a little", "authors": ["Rao"],
        "year": 2024, "journal": null, "notice": "retracted",
    });
    assert_eq!(reply, json!({ "found": [paper], "why": null }));
    let asked = web.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert!(!asked[0].contains("secret"), "{}", asked[0]);

    // Nothing is joined until the user says so, and a slip in the body isn't a yes.
    let report = store.get(id.as_str().unwrap()).unwrap();
    assert_eq!(report.sources[0].doi, None);
    let (status, _) = ask("PUT", at("s1", "doi"), "{}".into()).await;
    assert!(status.is_client_error());

    let (status, saved) = ask("PUT", at("s1", "doi"), doi.clone()).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["doi"], "10.1000/tutors");
    assert_eq!(saved["notice"], "retracted");
    let report = store.get(id.as_str().unwrap()).unwrap();
    assert_eq!(report.judge()[0].state, State::CheckAgain);

    // One of our own titles is not a reference, so nothing is asked about it.
    web.asked.lock().unwrap().clear();
    for (source, why) in [
        ("s1", "this paper has a DOI already"),
        ("s2", "there is no reference to look for"),
    ] {
        let (_, reply) = ask("GET", at(source, "lookup"), String::new()).await;
        assert_eq!(reply, json!({ "found": [], "why": why }));
    }
    assert_eq!(web.asked.lock().unwrap().len(), 0);
    let (status, _) = ask("GET", at("s9", "lookup"), String::new()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // It can be taken back. Without a network that is said, and not "nothing found".
    let (_, saved) = ask("PUT", at("s1", "doi"), r#"{ "doi": null }"#.into()).await;
    assert_eq!(
        (&saved["doi"], &saved["notice"]),
        (&Value::Null, &json!("not_checked"))
    );
    web.says.lock().unwrap().clear();
    let (_, reply) = ask("GET", at("s1", "lookup"), String::new()).await;
    assert_eq!(
        reply["why"],
        "Crossref couldn't be reached. Try again in a moment"
    );
    let (status, saved) = ask("PUT", at("s1", "doi"), doi).await;
    assert_eq!(
        (status, &saved["notice"]),
        (StatusCode::OK, &json!("not_checked"))
    );
}

#[tokio::test]
async fn draft_mail_omits_both_titles_and_line_text() {
    let s = Store::in_memory().unwrap();
    let u = s
        .sign_up("audit@example.invalid", "a long password")
        .unwrap();
    let id = report(&s, &u, Kind::Draft);
    s.recheck(&id, "s1", Notice::Retracted, Who::Agent("Daily check"))
        .unwrap();
    let mail = Box::default();
    send_letters(&s, &post(&mail)).await.unwrap();
    let sent = mail.letters.lock().unwrap();
    let body = &sent[0].1;
    assert!(body.contains("- Line 2"));
    assert!(!body.contains("Tutors"));
    assert!(!body.contains("Paper 0"));
    assert!(!body.contains("Only one backs this."));
}

#[tokio::test(start_paused = true)]
async fn a_notice_follows_the_doi_that_was_looked_up() {
    for lookup in ["daily", "manual", "initial"] {
        let (store, jobs, router, web) = program();
        let user = store.sign_up("me@test.in", "a long password").unwrap();
        web.set("10.1/old", "retraction");
        web.set("10.1/good", "clear");
        *web.edit.lock().unwrap() = Some(store.clone());
        let id = if lookup == "initial" {
            let cookie = format!("tekmerion_session={}", store.start_session(&user).unwrap());
            let body = json!({"title":"Draft","lines":[{"text":"Line","cites":[0,1]}],
                "references":[{"title":"Old","doi":"10.1/old"},{"title":"Good","doi":"10.1/good"}]});
            let (_, reply) = send(&router, "POST", "/api/drafts", &cookie, &body.to_string()).await;
            let id = serde_json::from_str::<Value>(&reply).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            // The second answer is saved after the first.
            tokio::time::timeout(std::time::Duration::from_secs(60), async {
                while store.get(&id).unwrap().sources[1].notice == Notice::NotChecked {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            })
            .await
            .unwrap();
            id
        } else {
            let id = store
                .create_for(&user, Kind::Draft, "Draft", Who::User)
                .unwrap()
                .id;
            store
                .add_source(
                    &id,
                    NewSource {
                        title: "Paper".into(),
                        doi: Some("10.1/old".into()),
                        ..Default::default()
                    },
                    Who::User,
                )
                .unwrap();
            if lookup == "daily" {
                assert!(check_papers(&jobs).await.unwrap());
            } else {
                jobs.set_doi(id.clone(), "s1".into(), Some("10.1/old".into()))
                    .await
                    .unwrap();
            }
            id
        };
        let paper = &store.get(&id).unwrap().sources[0];
        assert_eq!(paper.doi.as_deref(), Some("10.1/new"), "{lookup}");
        assert_eq!(paper.notice, Notice::NotChecked, "{lookup}");
        assert!(store.news_for(&user).unwrap().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_partial_failure_retries_only_the_unanswered_doi() {
    let (store, jobs, _, web) = program();
    let me = store.sign_up("me@example.com", "a long password").unwrap();
    let mine = report(&store, &me, Kind::Draft);
    web.set("10.1/bad", "clear");
    web.set("10.1/good", "clear");
    assert!(check_papers(&jobs).await.unwrap());

    next_day(&store, &web);
    web.says.lock().unwrap().remove("10.1/bad");
    assert!(check_papers(&jobs).await.unwrap());
    assert_eq!(
        store.get(&mine).unwrap().sources[0].notice,
        Notice::NoneFound
    );
    web.asked.lock().unwrap().clear();
    web.set("10.1/bad", "retraction");
    for _ in 0..2 {
        assert!(check_papers(&jobs).await.unwrap());
    }
    let asked = web.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].ends_with("%2Fbad"));
    assert_eq!(
        store.get(&mine).unwrap().sources[0].notice,
        Notice::Retracted
    );

    let (_, restarted, _, web) = program_with(store);
    web.set("10.1/bad", "clear");
    web.set("10.1/good", "clear");
    assert!(check_papers(&restarted).await.unwrap());
    assert_eq!(web.asked.lock().unwrap().len(), 2);
}
