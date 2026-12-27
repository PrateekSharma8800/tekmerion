//! Signing in with Google. Google is fake here.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agents::{Http, Keys, Tier};
use app::{Alerts, Google, Jobs, Limits, Setup, router};
use axum::body::Body;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use http_body_util::BodyExt;
use search::{Fetch, Page};
use serde_json::{Value, json};
use server::Store;
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const SITE: &str = "https://tekmerion.test";

struct Offline;

impl Fetch for Offline {
    async fn get(&self, _: &str) -> Result<Page, String> {
        Err("offline".into())
    }
}

/// What the fake Google says, and what it was asked.
#[derive(Clone, Default)]
struct Fake {
    says: Arc<Mutex<Value>>,
    asked: Arc<Mutex<Vec<HashMap<String, String>>>>,
}

async fn token(
    State(fake): State<Fake>,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    fake.asked.lock().unwrap().push(form);
    let says = fake.says.lock().unwrap().clone();
    if says.is_null() {
        let why = json!({ "error": "invalid_grant" });
        return (StatusCode::BAD_REQUEST, Json(why));
    }
    let inside = BASE64_URL_SAFE_NO_PAD.encode(says.to_string());
    (
        StatusCode::OK,
        Json(json!({ "id_token": format!("head.{inside}.sign") })),
    )
}

fn person(sub: &str, email: &str) -> Value {
    json!({ "iss": "https://accounts.google.com", "aud": "our-id", "sub": sub,
            "email": email, "email_verified": true })
}

struct Program {
    router: Router,
    store: Store,
    fake: Fake,
}

async fn program(store: Store, set_up: bool) -> Program {
    let fake = Fake::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}/token", listener.local_addr().unwrap());
    let google = Router::new()
        .route("/token", post(token))
        .with_state(fake.clone());
    tokio::spawn(async move { axum::serve(listener, google).await });
    let setup = Setup {
        ai: Http::default(),
        keys: Keys::default(),
        web: Offline,
        openalex_key: None,
        writer: Tier::Lite,
        limits: Limits::default(),
        private_ai: false,
        alerts: Arc::new(Alerts::new(None)),
        program: "nothing".into(),
    };
    let jobs = Jobs::new(store.clone(), agents::Store::in_memory().unwrap(), setup);
    let google = Google::new("our-id".into(), "our-secret".into(), &format!("{SITE}/"));
    let google = set_up.then(|| Arc::new(google.unwrap().at(&at)));
    Program {
        router: router(store.clone(), true, jobs, None, google),
        store,
        fake,
    }
}

async fn send(
    p: &Program,
    cookie: &str,
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, HeaderMap, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("cookie", cookie)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let reply = p.router.clone().oneshot(request).await.unwrap();
    let (status, headers) = (reply.status(), reply.headers().clone());
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        serde_json::from_slice(&bytes).unwrap_or_default(),
    )
}

/// The cookie with this name, as the browser would send it back.
fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let all = headers.get_all("set-cookie").iter();
    let all = all.map(|c| c.to_str().unwrap());
    let found = all.filter_map(|c| {
        assert!(
            c.contains("HttpOnly; SameSite=Lax") && c.ends_with("; Secure"),
            "{c}"
        );
        c.split(';').next()
    });
    let mut found = found.filter(|c| c.starts_with(&format!("{name}=")) && !c.ends_with('='));
    found.next().map(str::to_string)
}

fn param(url: &str, name: &str) -> String {
    let url = reqwest::Url::parse(url).unwrap();
    let mut all = url.query_pairs();
    all.find(|(n, _)| n == name).unwrap().1.to_string()
}

/// Goes to Google. Answers with the cookie and the address there.
async fn leave(p: &Program) -> (String, String) {
    let (status, headers, _) = send(p, "", "GET", "/api/session/google", Value::Null).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let to = headers["location"].to_str().unwrap().to_string();
    (cookie(&headers, "tekmerion_google").unwrap(), to)
}

/// Comes back. Answers with where the browser is sent and the session.
async fn come_back(p: &Program, kept: &str, query: &str) -> (String, Option<String>) {
    let path = format!("/api/session/google/done?{query}");
    let (status, headers, _) = send(p, kept, "GET", &path, Value::Null).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["cache-control"], "no-store");
    let to = headers["location"].to_str().unwrap().to_string();
    (to, cookie(&headers, "tekmerion_session"))
}

async fn sign_in(p: &Program, who: Value) -> (String, Option<String>) {
    *p.fake.says.lock().unwrap() = who;
    let (kept, to) = leave(p).await;
    come_back(p, &kept, &format!("code=abc&state={}", param(&to, "state"))).await
}

#[tokio::test]
async fn someone_signs_in_with_google_and_comes_back_to_the_same_account() {
    let p = program(Store::in_memory().unwrap(), true).await;
    *p.fake.says.lock().unwrap() = person("g1", "Me@Test.in");
    let (kept, to) = leave(&p).await;
    assert!(to.starts_with("https://accounts.google.com/"));
    assert_eq!(param(&to, "scope"), "openid email");
    assert_eq!(
        param(&to, "redirect_uri"),
        format!("{SITE}/api/session/google/done")
    );
    assert!(!to.contains("our-secret"));
    let (home, session) = come_back(
        &p,
        &kept,
        &format!("code=abc&state={}", param(&to, "state")),
    )
    .await;
    assert_eq!(home, format!("{SITE}/"));
    let session = session.unwrap();

    // Google got our secret, and the word that only this browser had.
    let asked = p.fake.asked.lock().unwrap()[0].clone();
    assert_eq!(
        (&*asked["code"], &*asked["client_secret"]),
        ("abc", "our-secret")
    );
    let made = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&asked["code_verifier"]));
    assert_eq!(made, param(&to, "code_challenge"));
    assert!(!to.contains(&asked["code_verifier"]));

    let (_, _, me) = send(&p, &session, "GET", "/api/session", Value::Null).await;
    assert_eq!(me, json!({ "email": "me@test.in", "has_password": false }));
    let new = json!({ "kind": "draft", "title": "Mine" });
    send(&p, &session, "POST", "/api/reports", new).await;

    // Their email changed at Google. The id didn't.
    let (_, session) = sign_in(&p, person("g1", "new@test.in")).await;
    let (_, _, list) = send(&p, &session.unwrap(), "GET", "/api/reports", Value::Null).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (_, session) = sign_in(&p, person("g2", "new@test.in")).await;
    let (_, _, list) = send(&p, &session.unwrap(), "GET", "/api/reports", Value::Null).await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn an_account_with_a_password_is_not_joined_by_its_email() {
    let p = program(Store::in_memory().unwrap(), true).await;
    p.store.sign_up("me@test.in", "a long password").unwrap();
    let (to, session) = sign_in(&p, person("g1", "me@test.in")).await;
    assert_eq!(
        (to, session),
        (format!("{SITE}/sign-in?google=taken"), None)
    );

    // Nobody signs in to a Google account with a password, not even an empty one.
    sign_in(&p, person("g2", "other@test.in")).await;
    for password in ["", "nobody", "a long password"] {
        let who = json!({ "email": "other@test.in", "password": password });
        let (status, ..) = send(&p, "", "POST", "/api/session", who).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn a_wrong_way_back_signs_nobody_in() {
    let p = program(Store::in_memory().unwrap(), true).await;
    *p.fake.says.lock().unwrap() = person("g1", "me@test.in");
    let failed = (format!("{SITE}/sign-in?google=failed"), None);
    let (kept, to) = leave(&p).await;
    let good = format!("code=abc&state={}", param(&to, "state"));
    let (other, _) = leave(&p).await;
    // A link made by someone else: no cookie, or the one from another visit.
    for (kept, query) in [
        ("", &*good),
        (&*other, &*good),
        (&*kept, "code=abc&state=x"),
        (&*kept, "code=abc"),
        ("tekmerion_google=.", "code=abc&state="),
    ] {
        assert_eq!(come_back(&p, kept, query).await, failed, "{query}");
    }
    assert!(
        p.fake.asked.lock().unwrap().is_empty(),
        "Google isn't even asked"
    );
    let state = param(&to, "state");
    let (to, _) = come_back(&p, &kept, &format!("error=access_denied&state={state}")).await;
    assert_eq!(to, format!("{SITE}/sign-in?google=cancelled"));

    // A token for another site, from someone else, without a checked email or
    // without an id. And Google saying no.
    let change = |name: &str, to: Value| {
        let mut who = person("g9", "x@test.in");
        who[name] = to;
        who
    };
    for says in [
        change("aud", json!("another-id")),
        change("iss", json!("https://evil.test")),
        change("email_verified", json!(false)),
        change("sub", json!("")),
        change("email", Value::Null),
        Value::Null,
    ] {
        assert_eq!(sign_in(&p, says.clone()).await, failed, "{says}");
    }

    let p = program(Store::in_memory().unwrap(), false).await;
    for path in ["/api/session/google", "/api/session/google/done"] {
        let (status, ..) = send(&p, "", "GET", path, Value::Null).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }
}

#[tokio::test]
async fn someone_without_a_password_signs_in_again_before_a_big_change() {
    let file = std::env::temp_dir().join(format!("tekmerion-google-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let p = program(Store::open(&file).unwrap(), true).await;
    let (_, session) = sign_in(&p, person("g1", "me@test.in")).await;
    let old = session.unwrap();
    // It is a quarter of an hour later.
    let db = rusqlite::Connection::open(&file).unwrap();
    let sql = "UPDATE sessions SET expires_at = expires_at - 900";
    db.execute(sql, []).unwrap();
    let set = json!({ "new_password": "a long password" });
    let (status, _, why) = send(&p, &old, "PUT", "/api/account/password", set.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{why}");
    let (status, ..) = send(&p, &old, "DELETE", "/api/account", json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, session) = sign_in(&p, person("g1", "me@test.in")).await;
    let path = "/api/account/password";
    let (status, headers, _) = send(&p, &session.unwrap(), "PUT", path, set.clone()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let here = cookie(&headers, "tekmerion_session").unwrap();

    // Now there is a password, so that is what counts. Google still works too.
    let (status, ..) = send(&p, &here, "DELETE", "/api/account", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, session) = sign_in(&p, person("g1", "me@test.in")).await;
    let (_, _, me) = send(&p, &session.unwrap(), "GET", "/api/session", Value::Null).await;
    assert_eq!(me["has_password"], true);
    let bye = json!({ "password": "a long password" });
    let (status, ..) = send(&p, &here, "DELETE", "/api/account", bye).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Signing in again starts an empty account, and that one can go right away.
    let (_, session) = sign_in(&p, person("g1", "me@test.in")).await;
    let session = session.unwrap();
    let (status, ..) = send(&p, &session, "DELETE", "/api/account", json!({})).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let left: u32 = db
        .query_row("SELECT count(*) FROM users", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
    drop((db, p));
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", file.display()));
    }
}

#[tokio::test]
async fn google_makes_no_more_accounts_than_the_limit() {
    let p = program(Store::in_memory().unwrap(), true).await;
    for n in 0..60 {
        let user = p
            .store
            .google_user(&format!("g{n}"), &format!("{n}@test.in"));
        assert!(user.unwrap().is_some());
    }
    let (to, _) = sign_in(&p, person("one-more", "late@test.in")).await;
    assert_eq!(to, format!("{SITE}/sign-in?google=busy"));
    // Those who have one still get in.
    assert!(sign_in(&p, person("g7", "7@test.in")).await.1.is_some());
}
