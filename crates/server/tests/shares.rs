//! Someone with the link can read one report and comment on it, and no more.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use server::{NewComment, Store, User, Who, app};
use tekmerion_core::{Kind, NewLine, NewSource};
use tower::ServiceExt;

async fn send(
    app: &Router,
    header: (&str, &str),
    method: &str,
    path: &str,
    body: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .header(header.0, header.1)
        .body(Body::from(body.to_string()))
        .unwrap();
    let reply = app.clone().oneshot(request).await.unwrap();
    let status = reply.status();
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn person(store: &Store, email: &str) -> (User, String) {
    let user = store.sign_up(email, "a long password").unwrap();
    let session = store.start_session(&user).unwrap();
    (user, format!("tekmerion_session={session}"))
}

fn report(store: &Store, owner: &User, title: &str) -> String {
    let id = store
        .create_for(owner, Kind::Draft, title, Who::User)
        .unwrap()
        .id;
    let source = NewSource {
        title: "A paper".into(),
        ..NewSource::default()
    };
    store.add_source(&id, source, Who::User).unwrap();
    let line = NewLine {
        text: "It helps.".into(),
        ..NewLine::default()
    };
    store.add_line(&id, line, Who::User).unwrap();
    id
}

fn comment(text: &str) -> Value {
    json!({ "line": "l1", "name": " Dr Rao ", "text": text })
}

#[tokio::test]
async fn a_supervisor_reads_and_comments_and_changes_nothing() {
    let store = Store::in_memory().unwrap();
    let app = app(store.clone(), false);
    let (me, cookie) = person(&store, "me@test.in");
    let (_, other) = person(&store, "other@test.in");
    let id = report(&store, &me, "Mine");
    let secret = report(&store, &me, "Not shared");
    let at = format!("/api/reports/{id}");
    let mine = ("cookie", cookie.as_str());

    let share = format!("{at}/share");
    let (_, none) = send(&app, mine, "GET", &share, Value::Null).await;
    assert!(none.is_null());
    let (status, link) = send(&app, mine, "PUT", &share, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    // Asking again gives the same link, so the one that was sent still works.
    for method in ["PUT", "GET"] {
        let (_, again) = send(&app, mine, method, &share, Value::Null).await;
        assert_eq!(again, link);
    }
    let bearer = format!("Bearer {}", link["key"].as_str().unwrap());
    let key = ("authorization", bearer.as_str());

    let before = store.save_run(&id).unwrap().log;
    let (status, seen) = send(&app, key, "GET", "/api/shared", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen["report"]["title"], "Mine");
    assert_eq!(seen["standing"][0]["state"], "no_source");
    assert_eq!(seen["comments"], json!([]));
    assert!(!seen.to_string().contains("me@test.in"));

    let write = "/api/shared/comments";
    let (status, made) = send(&app, key, "POST", write, comment("Which study?")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        (&made["name"], &made["line"]),
        (&json!("Dr Rao"), &json!("l1"))
    );
    let comments = format!("{at}/comments");
    let (_, list) = send(&app, mine, "GET", &comments, Value::Null).await;
    assert_eq!(list, json!([made]));

    // The key opens nothing else, and as a cookie it is not a session.
    let as_cookie = format!("tekmerion_session={}", link["key"].as_str().unwrap());
    for header in [key, ("cookie", as_cookie.as_str())] {
        for (method, path) in [
            ("GET", at.clone()),
            ("GET", format!("{at}/log")),
            ("PUT", format!("{at}/sources/s1/crossed-out")),
            ("DELETE", format!("{comments}/1")),
            ("GET", format!("/api/reports/{secret}")),
            ("GET", "/api/reports".into()),
        ] {
            let body = json!({ "crossed_out": true });
            let (status, _) = send(&app, header, method, &path, body).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }
    assert_eq!(store.save_run(&id).unwrap().log, before);

    // Only the owner takes a comment away.
    let one = format!("{comments}/{}", made["n"]);
    let theirs = ("cookie", other.as_str());
    let (status, _) = send(&app, theirs, "DELETE", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let elsewhere = format!("/api/reports/{secret}/comments/{}", made["n"]);
    let (status, _) = send(&app, mine, "DELETE", &elsewhere, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "it is on another report");
    let (status, _) = send(&app, mine, "DELETE", &one, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for gone in [one, format!("{comments}/x")] {
        let (status, _) = send(&app, mine, "DELETE", &gone, Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    // After it is stopped the old link is dead, also when there is a new one.
    send(&app, key, "POST", write, comment("Still here")).await;
    let (status, _) = send(&app, mine, "DELETE", &share, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, new) = send(&app, mine, "PUT", &share, Value::Null).await;
    assert_ne!(new["key"], link["key"]);
    let empty = ("authorization", "Bearer ");
    for dead in [key, empty, ("authorization", "Basic x"), ("x-other", "x")] {
        let (status, _) = send(&app, dead, "GET", "/api/shared", Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(&app, dead, "POST", write, comment("x")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (_, list) = send(&app, mine, "GET", &comments, Value::Null).await;
    assert_eq!(list[0]["text"], "Still here");

    // Deleting the report takes the link and the comments with it.
    store.delete(&id).unwrap();
    let bearer = format!("Bearer {}", new["key"].as_str().unwrap());
    let key = ("authorization", bearer.as_str());
    let (status, _) = send(&app, key, "GET", "/api/shared", Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(store.comments(&id).unwrap().is_empty());
}

#[test]
fn comments_have_limits() {
    let store = Store::in_memory().unwrap();
    let (me, _) = person(&store, "me@test.in");
    let id = report(&store, &me, "Mine");
    let key = store.share(&id).unwrap().key;
    let write = |line: &str, name: &str, text: &str| {
        let new = NewComment {
            line: line.into(),
            name: name.into(),
            text: text.into(),
        };
        store.add_comment(&key, new)
    };
    let long = "é".repeat(2_000);
    assert!(write("l1", "Rao", &long).is_ok());
    for (line, name, text) in [
        ("l1", "Rao", format!("{long}é")),
        ("l1", "Rao", " ".into()),
        ("l1", "", "Hi".into()),
        ("l1", &long[..202], "Hi".into()),
        ("l9", "Rao", "Hi".into()),
    ] {
        assert!(write(line, name, &text).is_err(), "{line} {name}");
    }
    for _ in 1..200 {
        write("l1", "Rao", "Hi").unwrap();
    }
    let why = write("l1", "Rao", "Hi").unwrap_err().to_string();
    assert!(why.contains("at most 200"), "{why}");
    // Taking one away makes room for one.
    let first = store.comments(&id).unwrap()[0].n;
    store.delete_comment(&id, first).unwrap();
    assert!(write("l1", "Rao", "Hi").is_ok());
}

#[test]
fn many_shared_reports_can_not_fill_the_disk() {
    let store = Store::in_memory().unwrap();
    let (me, _) = person(&store, "me@test.in");
    let long = "é".repeat(2_000);
    let mut written = 0;
    let reports: Vec<String> = (0..20).map(|_| report(&store, &me, "Mine")).collect();
    'all: for id in &reports {
        let key = store.share(id).unwrap().key;
        for _ in 0..200 {
            let new = NewComment {
                line: "l1".into(),
                name: "Rao".into(),
                text: long.clone(),
            };
            match store.add_comment(&key, new) {
                Ok(_) => written += 1,
                Err(e) => {
                    assert!(e.to_string().contains("no room for more comments"), "{e}");
                    break 'all;
                }
            }
        }
    }
    // 6 MB in all, at a little over 4 KB each.
    assert!((1_000..1_600).contains(&written), "{written}");
}
