//! A Word or PDF file becomes a draft, and a bad one stops nothing.

use std::path::Path;
use std::sync::Arc;

use agents::{Http, Keys, Tier};
use app::{Alerts, Jobs, Limits, Setup, router};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use search::{Fetch, Page};
use serde_json::Value;
use server::Store;
use tower::ServiceExt;

/// Nobody answers.
struct Offline;

impl Fetch for Offline {
    async fn get(&self, _: &str) -> Result<Page, String> {
        Err("offline".into())
    }
}

fn program(reader: &str) -> (Router, String) {
    let store = Store::in_memory().unwrap();
    let setup = Setup {
        ai: Http::default(),
        keys: Keys::default(),
        web: Offline,
        openalex_key: None,
        writer: Tier::Lite,
        limits: Limits::default(),
        private_ai: false,
        alerts: Arc::new(Alerts::new(None)),
        program: reader.into(),
    };
    let jobs = Jobs::new(store.clone(), agents::Store::in_memory().unwrap(), setup);
    let user = store.sign_up("a@test.in", "a long password").unwrap();
    let session = store.start_session(&user).unwrap();
    let cookie = format!("tekmerion_session={session}");
    (router(store, false, jobs, None), cookie)
}

const READER: &str = env!("CARGO_BIN_EXE_app");

async fn upload(
    router: &Router,
    cookie: &str,
    fields: &[(&str, &str)],
    file: Option<(&str, &[u8])>,
) -> (StatusCode, Value) {
    let mut body = Vec::new();
    for (name, value) in fields {
        let part =
            format!("--x\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n");
        body.extend(part.into_bytes());
    }
    if let Some((name, bytes)) = file {
        let head = format!(
            "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n"
        );
        body.extend(head.into_bytes());
        body.extend(bytes);
        body.extend(b"\r\n");
    }
    body.extend(b"--x--\r\n");
    let request = Request::post("/api/drafts/file")
        .header("content-type", "multipart/form-data; boundary=x")
        .header("cookie", cookie)
        .body(Body::from(body))
        .unwrap();
    let reply = router.clone().oneshot(request).await.unwrap();
    let status = reply.status();
    let bytes = reply.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// A page with these rows. `form` is drawn if the page asks for `/X Do`.
fn pdf(content: &str, form: &str) -> Vec<u8> {
    let stream =
        |head: &str, s: &str| format!("<< {head} /Length {} >>\nstream\n{s}\nendstream", s.len());
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources \
         << /Font << /F1 5 0 R >> /XObject << /X 6 0 R >> >> >>"
            .to_string(),
        stream("", content),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /XObject << /X 6 0 R >> >>",
            form,
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut table = String::from("xref\n0 7\n0000000000 65535 f \n");
    for (n, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
    }
    let start = out.len();
    out += &format!("{table}trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF");
    out.into_bytes()
}

fn draft() -> Vec<u8> {
    let rows = [
        "AI tutors help students learn [1].",
        "References",
        "[1] Kestin et al. (2025). https://doi.org/10.1000/a",
    ];
    let rows: String = (0..)
        .zip(rows)
        .map(|(n, row)| format!("1 0 0 1 50 {} Tm ({row}) Tj ", 700 - n * 20))
        .collect();
    pdf(&format!("BT /F1 12 Tf {rows} ET"), "")
}

#[tokio::test]
async fn a_file_becomes_a_draft() {
    let (router, cookie) = program(READER);
    let file = draft();
    let sent = Some(("Chapter 2.final.pdf", &*file));

    let (status, _) = upload(&router, "", &[], sent).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, old) = upload(&router, &cookie, &[], sent).await;
    assert_eq!(status, StatusCode::CREATED, "{old}");
    assert_eq!(old["title"], "Chapter 2.final");
    assert_eq!(
        old["lines"][0]["text"],
        "AI tutors help students learn [1]."
    );
    assert_eq!(old["sources"][0]["doi"], "10.1000/a");

    let fields = [("title", "New"), ("replaces", old["id"].as_str().unwrap())];
    let (status, new) = upload(&router, &cookie, &fields, sent).await;
    assert_eq!(
        (status, &new["title"]),
        (StatusCode::CREATED, &"New".into())
    );
    let (status, _) = upload(&router, &cookie, &[("replaces", "nothing")], sent).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_bad_file_gets_a_reason_and_stops_nothing() {
    let (router, cookie) = program(READER);
    let crash = pdf("/X Do", "/X Do");
    let big = [&draft()[..], &vec![b' '; 10 * 1024 * 1024]].concat();
    for (file, why) in [
        (&crash[..], "could not be read. Paste the text"),
        (&big, "larger than 10 MB"),
        (b"hello", "only Word (.docx) and PDF"),
        (b"", "only Word (.docx) and PDF"),
        (b"%PDF-1.4 broken", "PDF"),
        (b"PK\x03\x04 broken", "Word"),
    ] {
        let (status, reply) = upload(&router, &cookie, &[], Some(("a.pdf", file))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
        assert!(reply["error"].as_str().unwrap().contains(why), "{reply}");
    }
    let (status, reply) = upload(&router, &cookie, &[("title", "T")], None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
    let (status, reply) = upload(&router, &cookie, &[("name", "T")], None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
    // The next one is read as if nothing happened.
    let file = draft();
    let (status, _) = upload(&router, &cookie, &[], Some(("a.pdf", &file))).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn one_file_at_a_time_for_each_user() {
    let (router, cookie) = program(READER);
    let file = draft();
    let one = || upload(&router, &cookie, &[], Some(("a.pdf", &file)));
    let ((a, _), (b, reply)) = tokio::join!(one(), one());
    let mut both = [a, b];
    both.sort();
    assert_eq!(
        both,
        [StatusCode::CREATED, StatusCode::BAD_REQUEST],
        "{reply}"
    );
    assert_eq!(one().await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn a_reader_that_cannot_start_gives_a_reason_too() {
    let missing = Path::new(READER).with_file_name("nothing-here");
    let (router, cookie) = program(missing.to_str().unwrap());
    let file = draft();
    let (status, reply) = upload(&router, &cookie, &[], Some(("a.pdf", &file))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reply["error"].as_str().unwrap().contains("Paste the text"));
}

#[test]
fn read_pdf_extracts_paper_text_only_and_rejects_invalid_bytes() {
    let pdf = draft();
    let mut out = Vec::new();
    app::read_pdf(&pdf[..], &mut out).unwrap();
    let text: Result<String, String> = serde_json::from_slice(&out).unwrap();
    assert!(text.unwrap().contains("AI tutors help students learn"));

    let mut bad = Vec::new();
    app::read_pdf(&b"not a pdf"[..], &mut bad).unwrap();
    let err: Result<String, String> = serde_json::from_slice(&bad).unwrap();
    assert!(err.unwrap_err().contains("PDF"));
}
