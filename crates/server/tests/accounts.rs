//! Who can see what, and what is left after a report is deleted.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use server::{Store, Who, app};
use tekmerion_core::{
    CitedLine, Kind, NewClaim, NewDraft, NewLine, NewSource, Notice, Review, Suggestion, Verdict,
};
use tower::ServiceExt;

async fn send(
    app: &Router,
    cookie: &str,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, HeaderMap, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .body(Body::from(body.to_string()))
        .unwrap();
    let reply = app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (reply.status(), reply.headers().clone());
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, headers, body)
}

fn person(email: &str, password: &str) -> Value {
    json!({ "email": email, "password": password })
}

fn cookie(headers: &HeaderMap) -> String {
    let all = headers["set-cookie"].to_str().unwrap();
    all.split(';').next().unwrap().to_string()
}

async fn join(app: &Router, email: &str) -> String {
    let me = person(email, "a long password");
    let (status, headers, _) = send(app, "", "POST", "/api/account", me).await;
    assert_eq!(status, StatusCode::CREATED);
    cookie(&headers)
}

async fn new_report(app: &Router, cookie: &str) -> String {
    let new = json!({ "kind": "draft", "title": "Mine" });
    let (status, _, report) = send(app, cookie, "POST", "/api/reports", new).await;
    assert_eq!(status, StatusCode::CREATED);
    format!("/api/reports/{}", report["id"].as_str().unwrap())
}

/// Every route that names a report, with a body that would be accepted.
fn routes(at: &str) -> Vec<(&'static str, String, Value)> {
    let links = json!({ "claims": [], "rests_on": [] });
    [
        ("GET", "", Value::Null),
        ("GET", "?at=1", Value::Null),
        ("GET", "/log", Value::Null),
        ("GET", "/saved-run", Value::Null),
        ("GET", "/standing", Value::Null),
        ("GET", "/leaning", Value::Null),
        ("GET", "/changes", Value::Null),
        ("PUT", "/share", Value::Null),
        ("GET", "/share", Value::Null),
        ("DELETE", "/share", Value::Null),
        ("GET", "/comments", Value::Null),
        ("POST", "/sources", json!({ "title": "t" })),
        (
            "PUT",
            "/sources/s1/notice",
            json!({ "notice": "retracted" }),
        ),
        ("PUT", "/sources/s1/includes", json!({ "includes": [] })),
        (
            "PUT",
            "/sources/s1/crossed-out",
            json!({ "crossed_out": true }),
        ),
        ("POST", "/claims", json!({ "source_id": "s1", "text": "t" })),
        ("PUT", "/claims/c1/review", json!({ "verdict": "unclear" })),
        ("POST", "/lines", json!({ "text": "t" })),
        ("PUT", "/lines/l1/links", links),
        ("PUT", "/lines/l1/suggestion", json!({ "suggestion": null })),
        ("PUT", "/lines/l1/dropped", json!({ "dropped": true })),
        ("DELETE", "", Value::Null),
    ]
    .map(|(method, path, body)| (method, format!("{at}{path}"), body))
    .into()
}

#[tokio::test]
async fn nobody_can_open_or_change_someone_elses_report() {
    let app = app(Store::in_memory().unwrap(), false);
    let asha = join(&app, "asha@example.com").await;
    let ravi = join(&app, "ravi@example.com").await;
    let at = new_report(&app, &asha).await;
    // One of each, so a request that got through would change something.
    for (path, body) in [
        ("sources", json!({ "title": "t" })),
        ("claims", json!({ "source_id": "s1", "text": "t" })),
        ("lines", json!({ "text": "t" })),
    ] {
        let path = format!("{at}/{path}");
        let (status, ..) = send(&app, &asha, "POST", &path, body).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let (_, _, before) = send(&app, &asha, "GET", &format!("{at}/saved-run"), Value::Null).await;

    let missing = at.rsplit_once('/').unwrap().0.to_string() + "/no-such-report";
    for ((method, path, body), (_, none, _)) in routes(&at).into_iter().zip(routes(&missing)) {
        let (status, _, theirs) = send(&app, &ravi, method, &path, body.clone()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
        // It looks just like a report that was never there.
        let (status, _, nothing) = send(&app, &ravi, method, &none, body.clone()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {none}");
        let id = at.rsplit_once('/').unwrap().1;
        assert_eq!(
            theirs.to_string().replace(id, "no-such-report"),
            nothing.to_string()
        );
        for bad in ["", "tekmerion_session=", "tekmerion_session=made-up"] {
            let (status, ..) = send(&app, bad, method, &path, body.clone()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }
    let (_, _, list) = send(&app, &ravi, "GET", "/api/reports", Value::Null).await;
    assert_eq!(list, json!([]));
    let (_, _, list) = send(&app, &asha, "GET", "/api/reports", Value::Null).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    let (_, _, after) = send(&app, &asha, "GET", &format!("{at}/saved-run"), Value::Null).await;
    assert_eq!(before["report"], after["report"]);
    assert_eq!(before["log"], after["log"]);
    // All of them do work for the owner.
    for (method, path, body) in routes(&at) {
        let (status, _, reply) = send(&app, &asha, method, &path, body).await;
        assert!(status.is_success(), "{method} {path}: {reply}");
    }
}

#[tokio::test]
async fn a_saved_run_opens_for_the_one_who_opened_it() {
    let app = app(Store::in_memory().unwrap(), false);
    let asha = join(&app, "asha@example.com").await;
    let ravi = join(&app, "ravi@example.com").await;
    let at = new_report(&app, &asha).await;
    let (_, _, run) = send(&app, &asha, "GET", &format!("{at}/saved-run"), Value::Null).await;
    let (status, ..) = send(&app, "", "POST", "/api/saved-runs", run.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, copy) = send(&app, &ravi, "POST", "/api/saved-runs", run).await;
    assert_eq!(status, StatusCode::CREATED);
    let copy = format!("/api/reports/{}", copy["id"].as_str().unwrap());
    let (status, ..) = send(&app, &ravi, "GET", &copy, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let (status, ..) = send(&app, &asha, "GET", &copy, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_report_with_no_owner_is_closed_to_everyone() {
    let store = Store::in_memory().unwrap();
    let report = store.create(Kind::Question, "Old", Who::User).unwrap();
    let app = app(store, false);
    let asha = join(&app, "asha@example.com").await;
    let path = format!("/api/reports/{}", report.id);
    let (status, ..) = send(&app, &asha, "GET", &path, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, _, list) = send(&app, &asha, "GET", "/api/reports", Value::Null).await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn signing_in_and_out() {
    let app = app(Store::in_memory().unwrap(), true);
    let first = join(&app, " Asha@Example.com ").await;
    let session = "/api/session";
    let (status, headers, me) = send(
        &app,
        "",
        "POST",
        session,
        person("ASHA@example.com", "a long password"),
    )
    .await;
    assert_eq!(
        (status, &me),
        (StatusCode::OK, &json!({ "email": "asha@example.com" }))
    );
    let whole = headers["set-cookie"].to_str().unwrap();
    for part in ["HttpOnly", "SameSite=Lax", "Secure", "Path=/"] {
        assert!(whole.contains(part), "{whole}");
    }
    let second = cookie(&headers);
    assert_ne!(first, second);

    let other = format!("theme=dark; {second}");
    let (status, _, me) = send(&app, &other, "GET", session, Value::Null).await;
    assert_eq!(
        (status, &me["email"]),
        (StatusCode::OK, &json!("asha@example.com"))
    );

    // Signing out ends that session on the server too, and only that one.
    let (status, ..) = send(&app, &second, "DELETE", session, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, ..) = send(&app, &second, "GET", session, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, ..) = send(&app, &first, "GET", session, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn bad_accounts_are_refused() {
    let app = app(Store::in_memory().unwrap(), false);
    join(&app, "asha@example.com").await;
    let long = "x".repeat(201);
    for (email, password) in [
        ("ASHA@example.com", "another password"),
        ("asha", "a long password"),
        ("@example.com", "a long password"),
        ("a b@example.com", "a long password"),
        ("new@example.com", "short"),
        ("new@example.com", &long),
    ] {
        let new = person(email, password);
        let (status, _, reply) = send(&app, "", "POST", "/api/account", new).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{email} {reply}");
    }
}

#[tokio::test]
async fn guessing_a_password_is_stopped() {
    let app = app(Store::in_memory().unwrap(), false);
    join(&app, "asha@example.com").await;
    join(&app, "ravi@example.com").await;
    let mut replies = Vec::new();
    for email in ["asha@example.com", "nobody@example.com"] {
        for _ in 0..10 {
            let guess = person(email, "a wrong password");
            let (status, _, reply) = send(&app, "", "POST", "/api/session", guess).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED);
            replies.push(reply);
        }
    }
    // The answer doesn't show who has an account.
    replies.dedup();
    assert_eq!(replies.len(), 1);
    // Now even the right password has to wait, but only for this email.
    let right = person("asha@example.com", "a long password");
    let (status, ..) = send(&app, "", "POST", "/api/session", right).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    let other = person("ravi@example.com", "a long password");
    let (status, ..) = send(&app, "", "POST", "/api/session", other).await;
    assert_eq!(status, StatusCode::OK);
}

#[test]
fn an_old_session_ends_and_no_secret_is_in_the_file() {
    let path = std::env::temp_dir().join(format!("tekmerion-users-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let store = Store::open(&path).unwrap();
    let user = store
        .sign_up("asha@example.com", "a long password")
        .unwrap();
    let secret = store.start_session(&user).unwrap();
    assert_eq!(store.session_user(&secret).unwrap(), Some(user));

    let db = rusqlite::Connection::open(&path).unwrap();
    let saved: String = db
        .query_row("SELECT password || secret FROM users, sessions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(saved.starts_with("$argon2id$"));
    assert!(!saved.contains("a long password") && !saved.contains(&secret));
    db.execute("UPDATE sessions SET expires_at = unixepoch() - 1", [])
        .unwrap();
    assert_eq!(store.session_user(&secret).unwrap(), None);
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_deleted_report_leaves_no_text_in_the_files() {
    let folder = std::env::temp_dir().join(format!("tekmerion-delete-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir(&folder).unwrap();
    let store = Store::open(folder.join("t.db")).unwrap();
    let user = store
        .sign_up("asha@example.com", "a long password")
        .unwrap();
    // Every text has a mark in it. Long ones spill over to pages of their own.
    let fill = |mark: &str| -> String { (0..60).map(|n| format!("{mark}-{n:04} ")).collect() };
    let make = |mark: &str| {
        let id = store
            .create_for(&user, Kind::Draft, mark, Who::User)
            .unwrap()
            .id;
        for _ in 0..20 {
            let new = NewSource {
                title: fill(mark)[..400].into(),
                ..Default::default()
            };
            let source_id = store.add_source(&id, new, Who::User).unwrap().id;
            let new = NewClaim {
                source_id,
                text: fill(mark),
                quote: fill(mark),
            };
            let claim = store.add_claim(&id, new, Who::User).unwrap().id;
            let review = Review {
                verdict: Verdict::Supported,
                origin: None,
                disputed_by: vec![],
            };
            store.set_review(&id, &claim, review, Who::User).unwrap();
            let new = NewLine {
                text: fill(mark),
                claims: vec![claim.clone()],
                rests_on: vec![],
            };
            let line = store.add_line(&id, new, Who::User).unwrap().id;
            let new = Suggestion {
                text: fill(mark),
                claims: vec![claim],
            };
            store.suggest(&id, &line, Some(new), Who::User).unwrap();
        }
        id
    };
    let count = |mark: &str| -> usize {
        std::fs::read_dir(&folder)
            .unwrap()
            .map(|file| std::fs::read(file.unwrap().path()).unwrap())
            .map(|bytes| {
                bytes
                    .windows(mark.len())
                    .filter(|w| *w == mark.as_bytes())
                    .count()
            })
            .sum()
    };
    let (gone, kept) = (make("GOINGAWAY"), make("STAYSHERE"));
    let before = store.save_run(&kept).unwrap();
    assert!(count("GOINGAWAY") > 0);

    // The database is still open, as it is on a running server.
    store.delete(&gone).unwrap();
    assert_eq!(count("GOINGAWAY"), 0);
    assert!(count("STAYSHERE") > 0);
    assert!(store.get(&gone).is_err() && store.log(&gone).is_err());
    assert!(store.delete(&gone).is_err());
    let after = store.save_run(&kept).unwrap();
    assert_eq!((before.report, before.log), (after.report, after.log));

    let db = rusqlite::Connection::open(folder.join("t.db")).unwrap();
    assert!(db.execute("DELETE FROM log", []).is_err());
    drop((db, store));
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test]
async fn nobody_can_make_endless_accounts() {
    let app = app(Store::in_memory().unwrap(), false);
    let sign_up = async |email: &str, password: &str| {
        let me = person(email, password);
        send(&app, "", "POST", "/api/account", me).await.0
    };
    // Mistakes in the form take nobody's place.
    for n in 0..70 {
        let short = sign_up(&format!("p{n}@test.in"), "short").await;
        let no_email = sign_up("nobody", "a long password").await;
        let both = [StatusCode::BAD_REQUEST; 2];
        assert_eq!([short, no_email], both);
    }
    let first = sign_up("me@test.in", "a long password").await;
    assert_eq!(first, StatusCode::CREATED);
    // Asking about an email that is taken does.
    for _ in 0..59 {
        let again = sign_up("me@test.in", "a long password").await;
        assert_eq!(again, StatusCode::BAD_REQUEST);
    }
    let late = sign_up("late@test.in", "a long password").await;
    assert_eq!(late, StatusCode::TOO_MANY_REQUESTS);
}

#[test]
fn a_user_has_a_limit_on_reports() {
    let store = Store::in_memory().unwrap();
    let me = store.sign_up("me@test.in", "a long password").unwrap();
    let other = store.sign_up("other@test.in", "a long password").unwrap();
    let mut last = String::new();
    for _ in 0..100 {
        let new = store.create_for(&me, Kind::Draft, "Mine", Who::User);
        last = new.unwrap().id;
    }
    let one_more = || store.create_for(&me, Kind::Draft, "Mine", Who::User);
    assert!(one_more().is_err());
    let ask = |kind| store.start_job(&me, kind, "Does it help?", None);
    assert!(ask(server::JobKind::Report).is_err());
    assert!(
        store
            .create_for(&other, Kind::Draft, "Theirs", Who::User)
            .is_ok()
    );
    store.delete(&last).unwrap();
    assert!(one_more().is_ok());
}

#[test]
fn a_user_has_a_limit_on_space() {
    let store = Store::in_memory().unwrap();
    let me = store.sign_up("me@test.in", "a long password").unwrap();
    let other = store.sign_up("other@test.in", "a long password").unwrap();
    let draft = || NewDraft {
        title: "Long".into(),
        lines: vec![
            CitedLine {
                text: "लंबी line ".repeat(20),
                cites: vec![0],
            };
            1000
        ],
        references: vec![NewSource {
            title: "A".into(),
            ..NewSource::default()
        }],
        ..NewDraft::default()
    };
    let small = NewDraft {
        lines: draft().lines[..1].to_vec(),
        ..draft()
    };
    let small = store.save_draft(&me, small).unwrap().id;
    let mut saved = 1;
    while store.save_draft(&me, draft()).is_ok() {
        saved += 1;
        assert!(saved < 20, "there is no limit");
    }
    assert_eq!(store.list_for(&me).unwrap().len(), saved, "half a draft");
    // The most a user can have is still listed in a moment.
    let start = std::time::Instant::now();
    assert_eq!(store.overview(&me).unwrap().len(), saved);
    let took = start.elapsed();
    assert!(took.as_secs() < 10, "{took:?}");
    println!("overview {took:?}");
    assert!(store.save_draft(&other, draft()).is_ok());

    // They can still work on what they have, but not for ever.
    let work = || {
        let new = NewLine {
            text: "long ".repeat(300),
            claims: vec![],
            rests_on: vec![],
        };
        store.add_line(&small, new, Who::User)
    };
    work().unwrap();
    assert!((0..2000).any(|_| work().is_err()), "there is no limit");
    assert!(
        store
            .start_job(&me, server::JobKind::Report, "Does it help?", None)
            .is_err()
    );
    // News about a paper still gets in.
    let news = Who::Agent("Daily check");
    store
        .recheck(&small, "s1", Notice::Retracted, news)
        .unwrap();
    assert_eq!(store.news_for(&me).unwrap().len(), 1);

    for report in store.list_for(&me).unwrap() {
        store.delete(&report.id).unwrap();
    }
    assert!(store.save_draft(&me, draft()).is_ok());
}

#[test]
fn a_full_database_keeps_what_it_has() {
    let store = Store::in_memory().unwrap();
    let kept = store.create(Kind::Draft, "Kept", Who::User).unwrap().id;
    store.limit_size(1).unwrap();
    let mut refused = None;
    for _ in 0..5000 {
        let new = NewSource {
            title: "Long ".repeat(90),
            authors: Vec::new(),
            year: None,
            doi: None,
            url: None,
        };
        if let Err(e) = store.add_source(&kept, new, Who::User) {
            refused = Some(e);
            break;
        }
    }
    assert!(matches!(refused, Some(server::Error::Full)), "{refused:?}");
    assert_eq!(store.get(&kept).unwrap().title, "Kept");
    store.delete(&kept).unwrap();
    assert!(store.create(Kind::Draft, "New", Who::User).is_ok());
}

#[tokio::test]
async fn an_account_can_be_deleted_with_everything_in_it() {
    let store = Store::in_memory().unwrap();
    let app = app(store.clone(), false);
    let (me, other) = (
        join(&app, "me@test.in").await,
        join(&app, "o@test.in").await,
    );
    let mine = new_report(&app, &me).await;
    let theirs = new_report(&app, &other).await;
    let user = store.check_password("me@test.in", "a long password");
    let user = user.unwrap().unwrap();
    store
        .start_job(&user, server::JobKind::Report, "Does it help?", None)
        .unwrap();
    let again = person("me@test.in", "a long password");
    let (_, headers, _) = send(&app, "", "POST", "/api/session", again.clone()).await;
    let elsewhere = cookie(&headers);

    let bye = async |cookie: &str, password: &str| {
        let body = json!({ "password": password });
        send(&app, cookie, "DELETE", "/api/account", body).await.0
    };
    assert_eq!(bye("", "a long password").await, StatusCode::UNAUTHORIZED);
    assert_eq!(bye(&me, "a wrong password").await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        send(&app, &me, "GET", &mine, Value::Null).await.0,
        StatusCode::OK
    );

    assert_eq!(bye(&me, "a long password").await, StatusCode::NO_CONTENT);
    for cookie in [&me, &elsewhere] {
        let (status, _, _) = send(&app, cookie, "GET", "/api/session", Value::Null).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _, _) = send(&app, "", "POST", "/api/session", again.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(store.list().unwrap().len(), 1);
    assert!(store.jobs_for(&user).unwrap().is_empty());
    let (status, _, _) = send(&app, &other, "GET", &theirs, Value::Null).await;
    assert_eq!(status, StatusCode::OK);

    // The email is free again, and the new account starts empty.
    let (status, headers, _) = send(&app, "", "POST", "/api/account", again).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, _, list) = send(&app, &cookie(&headers), "GET", "/api/reports", Value::Null).await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn a_changed_password_signs_out_everywhere_else() {
    let app = app(Store::in_memory().unwrap(), false);
    let here = join(&app, "me@test.in").await;
    let old = person("me@test.in", "a long password");
    let (_, headers, _) = send(&app, "", "POST", "/api/session", old.clone()).await;
    let elsewhere = cookie(&headers);
    let change = async |password: &str, new: &str| {
        let body = json!({ "password": password, "new_password": new });
        send(&app, &here, "PUT", "/api/account/password", body).await
    };
    let status = change("a wrong password", "another password").await.0;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let status = change("a long password", "short").await.0;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, headers, _) = change("a long password", "another password").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let now = async |cookie: &str| {
        let reply = send(&app, cookie, "GET", "/api/session", Value::Null).await;
        reply.0
    };
    assert_eq!(now(&cookie(&headers)).await, StatusCode::OK);
    assert_eq!(now(&here).await, StatusCode::UNAUTHORIZED);
    assert_eq!(now(&elsewhere).await, StatusCode::UNAUTHORIZED);
    let status = send(&app, "", "POST", "/api/session", old).await.0;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let new = person("me@test.in", "another password");
    let status = send(&app, "", "POST", "/api/session", new).await.0;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_reset_link_works_once_and_only_for_an_hour() {
    let folder = std::env::temp_dir().join(format!("tekmerion-reset-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("test.db");
    let store = Store::open(file.to_str().unwrap()).unwrap();
    let app = app(store.clone(), false);
    let before = join(&app, "me@test.in").await;
    let reset = async |key: &str, new: &str| {
        let body = json!({ "key": key, "new_password": new });
        send(&app, "", "POST", "/api/account/reset", body).await
    };
    assert!(store.start_reset("nobody@test.in").unwrap().is_none());
    let (_, late) = store.start_reset("me@test.in").unwrap().unwrap();
    let raw = rusqlite::Connection::open(&file).unwrap();
    raw.execute("UPDATE resets SET made_at = made_at - 3600", [])
        .unwrap();
    assert_eq!(
        reset(&late, "another password").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        reset("made up", "another password").await.0,
        StatusCode::BAD_REQUEST
    );

    let (_, key) = store.start_reset(" ME@test.in ").unwrap().unwrap();
    let (_, second) = store.start_reset("me@test.in").unwrap().unwrap();
    assert!(store.start_reset("me@test.in").unwrap().is_some());
    assert!(store.start_reset("me@test.in").unwrap().is_none(), "a 4th");
    let saved: String = raw
        .query_row("SELECT group_concat(secret) FROM resets", [], |r| r.get(0))
        .unwrap();
    assert!(!saved.contains(&key), "only the hash is saved");

    // A password that is too short doesn't use the link up.
    assert_eq!(reset(&key, "short").await.0, StatusCode::BAD_REQUEST);
    let (status, headers, user) = reset(&key, "another password").await;
    assert_eq!(
        (status, user),
        (StatusCode::OK, json!({ "email": "me@test.in" }))
    );
    let status = async |cookie: &str| {
        let reply = send(&app, cookie, "GET", "/api/session", Value::Null).await;
        reply.0
    };
    assert_eq!(status(&cookie(&headers)).await, StatusCode::OK);
    assert_eq!(status(&before).await, StatusCode::UNAUTHORIZED);
    for used in [&key, &second] {
        assert_eq!(
            reset(used, "a third password").await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let user = store.check_password("me@test.in", "another password");
    let user = user.unwrap().unwrap();
    store.start_reset("me@test.in").unwrap().unwrap();
    store.delete_account(&user).unwrap();
    // Windows keeps the file while the database is open.
    let _ = std::fs::remove_dir_all(folder);
}

fn version(title: &str, lines: &[&str], replaces: Option<&str>) -> NewDraft {
    let line = |text: &&str| CitedLine {
        text: text.to_string(),
        cites: vec![0],
    };
    NewDraft {
        title: title.into(),
        lines: lines.iter().map(line).collect(),
        references: vec![NewSource {
            title: "Ada (2020). Tests.".into(),
            ..NewSource::default()
        }],
        replaces: replaces.map(String::from),
        ..NewDraft::default()
    }
}

#[tokio::test]
async fn a_new_version_shows_what_changed() {
    let store = Store::in_memory().unwrap();
    let app = app(store.clone(), false);
    let cookie = join(&app, "me@test.in").await;
    let me = store
        .session_user(cookie.split_once('=').unwrap().1)
        .unwrap()
        .unwrap();
    let other = store.sign_up("other@test.in", "a long password").unwrap();

    let old = version("One", &["Tests help [1].", "Sleep helps [1]."], None);
    let old = store.save_draft(&me, old).unwrap().id;
    store.cross_out(&old, "s1", true, Who::User).unwrap();
    let lines = &["Tests help [1].", "Food helps [1]."];
    let new = store
        .save_draft(&me, version("Two", lines, Some(&old)))
        .unwrap()
        .id;

    let get = async |path: String| send(&app, &cookie, "GET", &path, Value::Null).await;
    let (_, _, list) = get("/api/reports".into()).await;
    assert_eq!(
        (&list[0]["id"], &list[0]["before"]),
        (&json!(new), &json!(old))
    );
    assert_eq!(list[0]["lines"]["not_checked"], 2);
    assert_eq!(list[1]["lines"]["falls"], 2);
    assert!(list[1]["before"].is_null());

    let (status, _, changes) = get(format!("/api/reports/{new}/changes")).await;
    assert_eq!(status, StatusCode::OK);
    let line = |n: usize| &changes["lines"][n];
    // The first line has the same words, and it stands differently.
    assert_eq!(
        (&line(0)["was"], &line(0)["words"], &line(0)["state_before"]),
        (&json!("l1"), &json!("same"), &json!("falls"))
    );
    assert_eq!(
        (&line(1)["line"], &line(1)["words"]),
        (&json!("l2"), &json!("new"))
    );
    assert_eq!(changes["lines_gone"][0]["text"], "Sleep helps [1].");
    assert_eq!(changes["sources_gone"], json!([]));

    // Only the user's own drafts can be replaced.
    let question = store
        .create_for(&me, Kind::Question, "Why?", Who::User)
        .unwrap()
        .id;
    let copy = store.save_run(&old).unwrap();
    let copy = store.open_run_for(&me, &copy, Who::User).unwrap().id;
    let theirs = store
        .save_draft(&other, version("T", lines, None))
        .unwrap()
        .id;
    let have = store.list_for(&me).unwrap().len();
    for wrong in ["nothing", &question, &copy, &theirs] {
        let draft = version("Two", lines, Some(wrong));
        assert!(store.save_draft(&me, draft).is_err(), "{wrong}");
    }
    assert_eq!(store.list_for(&me).unwrap().len(), have);

    // Without the earlier version there is nothing to compare with.
    store.delete(&old).unwrap();
    let (status, _, changes) = get(format!("/api/reports/{new}/changes")).await;
    assert_eq!((status, changes), (StatusCode::OK, Value::Null));
    let (_, _, list) = get("/api/reports".into()).await;
    let kept = list
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(new));
    assert!(kept.unwrap()["before"].is_null());
}

#[test]
fn deleting_a_run_keeps_its_cost_on_the_report_and_the_day() {
    let store = Store::in_memory().unwrap();
    let owner = store.sign_up("me@example.com", "a long password").unwrap();
    let id = store
        .create_for(&owner, Kind::Draft, "Mine", Who::User)
        .unwrap()
        .id;
    let start = || {
        store
            .start_job(&owner, server::JobKind::Check, "Mine", Some(&id))
            .unwrap()
    };
    let first = start();
    store.spend(&first.id, 1_000_000).unwrap();
    store.finish_job(&first.id, &id, None).unwrap();
    let next = start();
    assert_eq!(store.spent(&next.id).unwrap(), (1_000_000, 1_000_000));
    store.delete_job(&owner, &first.id).unwrap();
    assert!(store.delete_job(&owner, &first.id).is_err());
    assert_eq!(store.spent(&next.id).unwrap(), (1_000_000, 1_000_000));
    store.spend(&next.id, 12).unwrap();
    store.finish_job(&next.id, &id, None).unwrap();
    store.delete_job(&owner, &next.id).unwrap();
    assert_eq!(store.spent(&start().id).unwrap(), (1_000_012, 1_000_012));
    store.delete(&id).unwrap();
    let other = store
        .start_job(&owner, server::JobKind::Report, "Another", None)
        .unwrap();
    assert_eq!(store.spent(&other.id).unwrap(), (0, 1_000_012));
}

#[test]
fn password_and_google_sign_ups_share_one_hourly_limit() {
    let store = Store::in_memory().unwrap();
    for n in 0..30 {
        store
            .sign_up(&format!("pw{n}@example.com"), "a long password")
            .unwrap();
    }
    for n in 0..30 {
        store
            .google_user(&format!("g-{n}"), &format!("g{n}@example.com"))
            .unwrap()
            .unwrap();
    }
    assert!(matches!(
        store.sign_up("pw-extra@example.com", "a long password"),
        Err(server::Error::TooManyAccounts)
    ));
    assert!(matches!(
        store.google_user("g-extra", "g-extra@example.com"),
        Err(server::Error::TooManyAccounts)
    ));
    // An existing Google user can still sign in when new sign-ups are paused.
    assert!(
        store
            .google_user("g-0", "g0@example.com")
            .unwrap()
            .is_some()
    );
}
