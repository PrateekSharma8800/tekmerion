//! A fake network. No keys, no real calls.

use agents::{Claim, Keys, Models, Reply, Transport, Verdict, review};
use serde_json::{Value, json};

struct Answers(Value);

impl Transport for Answers {
    async fn post(&self, _: &str, _: &[(&str, String)], _: &Value) -> Result<Reply, String> {
        let content = json!({ "answers": self.0 }).to_string();
        Ok(Reply {
            status: 200,
            retry_after: None,
            body: json!({ "choices": [{ "message": { "content": content } }] }),
        })
    }
}

fn claim(id: &str, quote: &str) -> Claim {
    Claim {
        id: id.into(),
        text: format!("claim {id}"),
        quote: quote.into(),
        source_id: format!("s-{id}"),
        review: None,
    }
}

#[tokio::test]
async fn keeps_only_what_points_into_the_record() {
    let keys = Keys {
        groq: Some("test".into()),
        ..Keys::default()
    };
    let models = Models::new(
        Answers(json!([
            { "n": 0, "answer": { "verdict": "supported", "origin": "s-b",
                                  "disputed_by": ["b", "a", "made-up"] } },
            { "n": 1, "answer": { "verdict": "unclear", "origin": "some famous paper" } },
            { "n": 2, "answer": { "verdict": "probably" } },
        ])),
        keys,
    );
    let mut claims = vec![
        claim("a", "q"),
        claim("b", "q"),
        claim("c", "q"),
        claim("d", "  "),
    ];
    review(&models, &mut claims).await.unwrap();

    let a = claims[0].review.as_ref().unwrap();
    assert_eq!(a.origin.as_deref(), Some("s-b"));
    assert_eq!(a.disputed_by, ["b"]);
    assert_eq!(claims[1].review.as_ref().unwrap().origin, None);
    assert!(claims[2].review.is_none());
    let d = claims[3].review.as_ref().unwrap();
    assert_eq!(d.verdict, Verdict::NotSupported);
}

/// Answers the first request, then hits the daily limit.
struct OneThenQuota(std::sync::atomic::AtomicBool);

impl Transport for OneThenQuota {
    async fn post(&self, _: &str, _: &[(&str, String)], _: &Value) -> Result<Reply, String> {
        let first = !self.0.swap(true, std::sync::atomic::Ordering::SeqCst);
        let answers: Vec<Value> = (0..10)
            .map(|n| json!({ "n": n, "answer": { "verdict": "supported" } }))
            .collect();
        let content = json!({ "answers": answers }).to_string();
        Ok(Reply {
            status: if first { 200 } else { 429 },
            retry_after: None,
            body: if first {
                json!({ "choices": [{ "message": { "content": content } }] })
            } else {
                json!({ "error": { "code": "quota_exceeded" } })
            },
        })
    }
}

#[tokio::test]
async fn finished_reviews_survive_a_limit() {
    let keys = Keys {
        groq: Some("test".into()),
        ..Keys::default()
    };
    let models = Models::new(OneThenQuota(Default::default()), keys);
    let mut claims: Vec<Claim> = (0..12).map(|n| claim(&n.to_string(), "q")).collect();
    review(&models, &mut claims).await.unwrap_err();
    assert_eq!(claims.iter().filter(|c| c.review.is_some()).count(), 10);
}

struct RecordingGroq {
    sent: std::sync::Mutex<Vec<Value>>,
}

impl Transport for RecordingGroq {
    async fn post(&self, _: &str, _: &[(&str, String)], body: &Value) -> Result<Reply, String> {
        self.sent.lock().unwrap().push(body.clone());
        let prompt = body["messages"][0]["content"].as_str().unwrap_or("");
        let items_json = prompt.split("ITEMS:\n").nth(1).unwrap_or("[]");
        let parsed: Vec<Value> = serde_json::from_str(items_json).unwrap_or_default();
        let answers: Vec<Value> = parsed
            .iter()
            .filter_map(|row| row["n"].as_u64())
            .map(|n| json!({ "n": n, "answer": { "verdict": "supported" } }))
            .collect();
        let content = json!({ "answers": answers }).to_string();
        Ok(Reply {
            status: 200,
            retry_after: None,
            body: json!({
                "choices": [{ "message": { "content": content }, "finish_reason": "stop" }],
                "usage": { "total_tokens": 500 },
            }),
        })
    }
}

#[tokio::test]
async fn max_size_record_stays_under_groq_tpm_limit() {
    let keys = Keys {
        groq: Some("test".into()),
        ..Keys::default()
    };
    let transport = std::sync::Arc::new(RecordingGroq {
        sent: std::sync::Mutex::new(Vec::new()),
    });
    struct Shared(std::sync::Arc<RecordingGroq>);
    impl Transport for Shared {
        async fn post(
            &self,
            url: &str,
            headers: &[(&str, String)],
            body: &Value,
        ) -> Result<Reply, String> {
            self.0.post(url, headers, body).await
        }
    }
    let models = Models::new(Shared(transport.clone()), keys);
    // 40 claims with 120-char text push skeptic's RECORD up to RECORD_MAX_CHARS (4,500).
    let mut claims: Vec<Claim> = (0..40)
        .map(|i| Claim {
            id: format!("c{i}"),
            text: "x".repeat(120),
            quote: "quoted evidence ".repeat(15),
            source_id: format!("s{i}"),
            review: None,
        })
        .collect();
    review(&models, &mut claims).await.unwrap();
    let sent = transport.sent.lock().unwrap();
    assert!(sent.len() >= 2, "expected batching across multiple calls");
    for req in sent.iter() {
        let prompt = req["messages"][0]["content"].as_str().unwrap();
        let max_out = req["max_completion_tokens"].as_u64().unwrap();
        let est = prompt.len() as u64 / 3 + 1 + max_out;
        assert!(est <= 8_000, "estimated {est} tokens exceeded 8,000 TPM");
    }
    assert!(claims.iter().all(|c| c.review.is_some()));
}
