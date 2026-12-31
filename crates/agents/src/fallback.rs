//! OpenAI-compatible fallback providers with per-route cooldowns.
//!
//! Adapted from Team Outliers' `gitrewind` Rust backend so Tekmerion can fall
//! back to NVIDIA NIM, OpenRouter, or a local server (such as Ollama or
//! `ekido-inference`) when Gemini or Groq hits a rate limit or key outage.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::{Transport, setting};

const COOLDOWN_TRANSIENT: Duration = Duration::from_secs(60);
const COOLDOWN_HARD: Duration = Duration::from_secs(600);
const DEFAULT_NVIDIA_MODEL: &str = "nvidia/nemotron-3.5-super-vl-120b-a12b";
const DEFAULT_OPENROUTER_MODEL: &str = "meta-llama/llama-3.3-70b-instruct:free";

#[derive(Clone, Debug)]
pub struct Fallback {
    pub name: String,
    pub url: String,
    pub key: Option<String>,
    pub model: String,
    pub local: bool,
}

/// Optional fallback routes read from the environment / `.env`.
pub fn fallbacks_from_env() -> Vec<Fallback> {
    let mut routes = Vec::new();
    if let Some(key) = setting("NVIDIA_API_KEY") {
        routes.push(Fallback {
            name: "NVIDIA NIM".into(),
            url: "https://integrate.api.nvidia.com/v1/chat/completions".into(),
            key: Some(key),
            model: setting("NVIDIA_MODEL").unwrap_or_else(|| DEFAULT_NVIDIA_MODEL.into()),
            local: false,
        });
    }
    if let Some(key) = setting("OPENROUTER_API_KEY") {
        routes.push(Fallback {
            name: "OpenRouter".into(),
            url: "https://openrouter.ai/api/v1/chat/completions".into(),
            key: Some(key),
            model: setting("OPENROUTER_MODEL").unwrap_or_else(|| DEFAULT_OPENROUTER_MODEL.into()),
            local: false,
        });
    }
    if let Some(url) = setting("LOCAL_LLM_URL") {
        let local = is_loopback(&url);
        routes.push(Fallback {
            name: "Local LLM".into(),
            url,
            key: setting("LOCAL_LLM_KEY"),
            model: setting("LOCAL_LLM_MODEL").unwrap_or_else(|| "default".into()),
            local,
        });
    }
    routes
}

fn is_loopback(url: &str) -> bool {
    let rest = url
        .split_once("://")
        .map_or(url, |(_, after)| after)
        .split('/')
        .next()
        .unwrap_or("");
    let host = if let Some(inner) = rest.strip_prefix('[') {
        inner.split(']').next().unwrap_or("")
    } else {
        rest.split(':').next().unwrap_or("")
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

#[derive(Default)]
pub(crate) struct Pool {
    routes: Mutex<Vec<Fallback>>,
    cooldowns: Mutex<HashMap<String, Instant>>,
}

impl Pool {
    pub(crate) fn set(&self, routes: Vec<Fallback>) {
        *self.routes.lock().unwrap_or_else(|e| e.into_inner()) = routes;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    pub(crate) async fn ask<T: Transport>(
        &self,
        transport: &T,
        system: Option<&str>,
        prompt: &str,
        schema: Option<&Value>,
        max_output: u64,
        json_mode: bool,
    ) -> Option<String> {
        let routes = self
            .routes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        for route in routes {
            if self.cooling(&route.name) {
                continue;
            }
            let mut messages = Vec::new();
            if let Some(sys) = system {
                messages.push(json!({ "role": "system", "content": sys }));
            }
            let user_text = match schema {
                Some(s) => {
                    format!("{prompt}\n\nReply with ONLY valid JSON matching this schema:\n{s}")
                }
                None => prompt.to_string(),
            };
            messages.push(json!({ "role": "user", "content": user_text }));

            let mut body = json!({
                "model": route.model,
                "messages": messages,
                "max_tokens": max_output,
            });
            if (json_mode || schema.is_some()) && !route.local {
                body["response_format"] = json!({ "type": "json_object" });
            }
            let mut headers = Vec::new();
            if let Some(key) = &route.key {
                headers.push(("Authorization", format!("Bearer {key}")));
            }
            match transport.post(&route.url, &headers, &body).await {
                Ok(reply) if reply.status == 200 => {
                    let content = reply.body["choices"][0]["message"]["content"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty());
                    if let Some(text) = content {
                        self.clear(&route.name);
                        return Some(text.to_string());
                    }
                    self.cool(&route.name, COOLDOWN_TRANSIENT);
                }
                Ok(reply) => {
                    let hard = matches!(reply.status, 401 | 403)
                        || reply.body["error"]["code"] == "quota_exceeded";
                    let wait = if hard {
                        COOLDOWN_HARD
                    } else {
                        COOLDOWN_TRANSIENT
                    };
                    eprintln!("fallback {} answered {}", route.name, reply.status);
                    self.cool(&route.name, wait);
                }
                Err(why) => {
                    eprintln!("fallback {} failed: {why}", route.name);
                    self.cool(&route.name, COOLDOWN_TRANSIENT);
                }
            }
        }
        None
    }

    fn cooling(&self, name: &str) -> bool {
        let mut map = self.cooldowns.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(name) {
            Some(&until) if Instant::now() < until => true,
            Some(_) => {
                map.remove(name);
                false
            }
            None => false,
        }
    }

    fn cool(&self, name: &str, for_time: Duration) {
        self.cooldowns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(name.to_string(), Instant::now() + for_time);
    }

    fn clear(&self, name: &str) {
        self.cooldowns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reply;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Sequence {
        first_calls: AtomicUsize,
        second_calls: AtomicUsize,
    }

    impl Transport for Sequence {
        async fn post(&self, url: &str, _: &[(&str, String)], _: &Value) -> Result<Reply, String> {
            if url.contains("first") {
                self.first_calls.fetch_add(1, Ordering::SeqCst);
                Ok(Reply {
                    status: 429,
                    retry_after: None,
                    body: json!({ "error": { "message": "rate limited" } }),
                })
            } else {
                self.second_calls.fetch_add(1, Ordering::SeqCst);
                Ok(Reply {
                    status: 200,
                    retry_after: None,
                    body: json!({
                        "choices": [{ "message": { "content": "{\"ok\":true}" } }]
                    }),
                })
            }
        }
    }

    #[test]
    fn recognizes_loopback_urls_for_local_servers() {
        assert!(is_loopback("http://127.0.0.1:8020/v1/chat/completions"));
        assert!(is_loopback("http://localhost:11434/v1/chat/completions"));
        assert!(is_loopback("http://[::1]:8080/v1/chat/completions"));
        assert!(!is_loopback(
            "https://integrate.api.nvidia.com/v1/chat/completions"
        ));
    }

    #[tokio::test]
    async fn cools_down_failing_route_and_uses_next_provider() {
        let pool = Pool::default();
        pool.set(vec![
            Fallback {
                name: "First".into(),
                url: "https://first.example/v1/chat/completions".into(),
                key: Some("k1".into()),
                model: "m1".into(),
                local: false,
            },
            Fallback {
                name: "Second".into(),
                url: "https://second.example/v1/chat/completions".into(),
                key: Some("k2".into()),
                model: "m2".into(),
                local: false,
            },
        ]);
        let transport = Sequence {
            first_calls: AtomicUsize::new(0),
            second_calls: AtomicUsize::new(0),
        };
        let a = pool.ask(&transport, None, "hi", None, 100, true).await;
        let b = pool.ask(&transport, None, "hi", None, 100, true).await;
        assert_eq!(a.as_deref(), Some("{\"ok\":true}"));
        assert_eq!(b.as_deref(), Some("{\"ok\":true}"));
        // First route entered cooldown after its 429, so the second call skipped it.
        assert_eq!(transport.first_calls.load(Ordering::SeqCst), 1);
        assert_eq!(transport.second_calls.load(Ordering::SeqCst), 2);
    }
}
