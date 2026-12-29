//! Measures the real token counts and estimated API cost of one full report (#135).
//!
//! Run from the top folder, which has `.env`:
//! `cargo run -p agents --example cost`
//! `cargo run -p agents --example cost -- --writer flash "Your question?"`
//!
//! Only public questions should be used while on free API tiers.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use agents::{
    Http, Keys, Models, Reply, Run, Store, Team, Tier, Transport, advance, plan, publish, setting,
};
use search::{Discovery, Researcher, Web};
use serde_json::Value;
use server::Store as Record;

const DEFAULT_QUESTION: &str = "Does using AI tools help students learn?";

/// Per-1M-token USD pricing used to estimate paid-tier cost.
/// Keep rates in sync with official provider pricing pages when re-running.
struct Rate {
    label: &'static str,
    input: f64,
    cached_input: f64,
    output: f64,
}

fn rates_for(model: &str) -> Vec<Rate> {
    match model {
        "gemini-3.5-flash-lite" => vec![Rate {
            label: "standard",
            input: 0.30,
            cached_input: 0.03,
            output: 2.50,
        }],
        "gemini-3.8-flash" => vec![
            Rate {
                label: "intro (through Dec 31, 2026)",
                input: 0.75,
                cached_input: 0.075,
                output: 3.75,
            },
            Rate {
                label: "standard (from Jan 1, 2027)",
                input: 1.50,
                cached_input: 0.15,
                output: 7.50,
            },
        ],
        "openai/gpt-oss-120b" => vec![Rate {
            label: "standard (Groq)",
            input: 0.33,
            cached_input: 0.17,
            output: 0.71,
        }],
        _ => Vec::new(),
    }
}

#[derive(Default)]
struct Usage {
    calls: u64,
    succeeded: u64,
    input: u64,
    cached: u64,
    thought: u64,
    output: u64,
    total: u64,
    ms: u128,
}

struct CallLog {
    n: usize,
    model: String,
    status: u16,
    ms: u128,
    input: u64,
    cached: u64,
    thought: u64,
    output: u64,
    total: u64,
    raw_usage: Value,
}

#[derive(Clone, Default)]
struct Meter {
    inner: Arc<Http>,
    calls: Arc<Mutex<Vec<CallLog>>>,
}

fn first_u64(usage: &Value, keys: &[&str]) -> u64 {
    keys.iter()
        .find_map(|k| usage.get(*k).and_then(Value::as_u64))
        .unwrap_or(0)
}

fn parse_usage(usage: &Value) -> (u64, u64, u64, u64, u64) {
    // Gemini Interactions API reports total_*_tokens; Groq reports prompt/completion_tokens.
    let input = first_u64(
        usage,
        &["total_input_tokens", "input_tokens", "prompt_tokens"],
    );
    let cached = usage
        .get("total_cached_tokens")
        .or_else(|| usage.get("cached_tokens"))
        .or_else(|| {
            usage
                .get("prompt_tokens_details")
                .and_then(|d| d.get("cached_tokens"))
        })
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let thought = usage
        .get("total_thought_tokens")
        .or_else(|| usage.get("thought_tokens"))
        .or_else(|| {
            usage
                .get("completion_tokens_details")
                .and_then(|d| d.get("reasoning_tokens"))
        })
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = first_u64(
        usage,
        &["total_output_tokens", "output_tokens", "completion_tokens"],
    );
    let total = first_u64(usage, &["total_tokens"]);
    (input, cached, thought, output, total)
}

impl Transport for Meter {
    async fn post(
        &self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
    ) -> Result<Reply, String> {
        let model = body["model"].as_str().unwrap_or("unknown").to_string();
        let started = Instant::now();
        let reply = self.inner.post(url, headers, body).await;
        let ms = started.elapsed().as_millis();
        let (status, raw_usage) = match &reply {
            Ok(r) => (
                r.status,
                r.body.get("usage").cloned().unwrap_or(Value::Null),
            ),
            Err(_) => (0, Value::Null),
        };
        let (input, cached, thought, output, total) = parse_usage(&raw_usage);
        let mut calls = self.calls.lock().unwrap();
        let n = calls.len() + 1;
        calls.push(CallLog {
            n,
            model,
            status,
            ms,
            input,
            cached,
            thought,
            output,
            total,
            raw_usage,
        });
        reply
    }
}

fn usd(tokens: u64, per_million: f64) -> f64 {
    (tokens as f64 / 1_000_000.0) * per_million
}

fn parse_args() -> (Tier, String) {
    let mut writer = Tier::Lite;
    let mut parts = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--writer" {
            match args.next().as_deref() {
                Some("flash") => writer = Tier::Flash,
                Some("lite") => writer = Tier::Lite,
                other => {
                    eprintln!("--writer takes lite or flash, not {other:?}");
                    std::process::exit(2);
                }
            }
        } else {
            parts.push(arg);
        }
    }
    let question = if parts.is_empty() {
        DEFAULT_QUESTION.to_string()
    } else {
        parts.join(" ")
    };
    (writer, question)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (writer, question) = parse_args();
    let meter = Meter::default();
    let log = meter.calls.clone();
    let models = Arc::new(Models::new(meter, Keys::from_env()));
    let web = Web::new()?;
    let discovery = Discovery::new(setting("OPENALEX_API_KEY"));
    let team = Team {
        models: models.clone(),
        search: Researcher::new(web, models.clone(), discovery),
        writer,
    };

    let started = Instant::now();
    println!("Question: {question}");
    println!("Writer tier: {writer:?}");

    let tasks = plan(&team.models, &question).await?;
    println!("Plan ({} tasks): {:?}", tasks.len(), tasks);

    let runs = Store::in_memory()?;
    let mut run = Run::new("cost-check", &question, tasks.clone());
    run.approve(tasks);
    let outcome = advance(&mut run, &team, &runs).await;
    let total_time = started.elapsed();

    println!("\n=== RUN RESULT ===");
    println!("Elapsed: {:.1}s", total_time.as_secs_f64());
    println!("State: {:?}", run.state);
    println!(
        "Sources: {}, Claims: {}, Lines: {}",
        run.sources.len(),
        run.claims.len(),
        run.lines.len()
    );
    match outcome {
        Ok(()) => {
            let record = Record::in_memory()?;
            match publish(&run, &record) {
                Ok(id) => println!("Published to in-memory record: {id}"),
                Err(e) => println!("Publish skipped/error: {e}"),
            }
        }
        Err(e) => println!("Run stopped with error: {e}"),
    }

    println!("\n=== PER-CALL LOG ===");
    println!(
        "{:>3}  {:<22} {:>6} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}",
        "#", "model", "status", "ms", "in", "cached", "thought", "out", "total"
    );
    let mut by_model: BTreeMap<String, Usage> = BTreeMap::new();
    let calls = log.lock().unwrap();
    for c in calls.iter() {
        println!(
            "{:>3}  {:<22} {:>6} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}",
            c.n, c.model, c.status, c.ms, c.input, c.cached, c.thought, c.output, c.total
        );
        let entry = by_model.entry(c.model.clone()).or_default();
        entry.calls += 1;
        if c.status == 200 {
            entry.succeeded += 1;
        }
        entry.input += c.input;
        entry.cached += c.cached;
        entry.thought += c.thought;
        entry.output += c.output;
        entry.total += c.total;
        entry.ms += c.ms;
    }

    println!("\n=== RAW USAGE SAMPLE PER MODEL ===");
    for model in by_model.keys() {
        if let Some(sample) = calls.iter().find(|c| &c.model == model && c.status == 200) {
            println!("  {model}: {}", sample.raw_usage);
        }
    }

    println!("\n=== TOTALS & ESTIMATED COST BY MODEL ===");
    let (mut grand_in, mut grand_cached, mut grand_thought, mut grand_out, mut grand_total) =
        (0, 0, 0, 0, 0);
    let mut grand_calls = 0;
    let mut cost_by_label: BTreeMap<&str, f64> = BTreeMap::new();
    for (model, u) in &by_model {
        grand_calls += u.calls;
        grand_in += u.input;
        grand_cached += u.cached;
        grand_thought += u.thought;
        grand_out += u.output;
        grand_total += u.total;
        let billable_in = u.input.saturating_sub(u.cached);
        // Check whether provider total includes thought separately from output.
        let billable_out = if u.input + u.output == u.total || u.thought == 0 {
            u.output
        } else {
            u.output + u.thought
        };
        println!(
            "\n{model}: {} calls ({} ok), {:.1}s total API time",
            u.calls,
            u.succeeded,
            u.ms as f64 / 1000.0
        );
        println!(
            "  tokens: in={} (uncached={}, cached={}), thought={}, out={}, billable_out={}, total={}",
            u.input, billable_in, u.cached, u.thought, u.output, billable_out, u.total
        );
        let rates = rates_for(model);
        if rates.is_empty() {
            println!("  cost: unknown pricing for {model}");
        }
        for r in rates {
            let cost = usd(billable_in, r.input)
                + usd(u.cached, r.cached_input)
                + usd(billable_out, r.output);
            println!(
                "  cost [{label}]: ${cost:.6} (${:.2}/1M in, ${:.3}/1M cached, ${:.2}/1M out)",
                r.input,
                r.cached_input,
                r.output,
                label = r.label
            );
            let bucket = if r.label.contains("from Jan 1, 2027") {
                "from_jan_2027"
            } else {
                "current_dec_2026"
            };
            *cost_by_label.entry(bucket).or_default() += cost;
        }
    }
    // Models without dual pricing count toward both scenarios.
    let extra_2027: f64 = by_model
        .iter()
        .filter(|(m, _)| m.as_str() != "gemini-3.8-flash")
        .filter_map(|(m, u)| {
            let r = rates_for(m).into_iter().next()?;
            let billable_in = u.input.saturating_sub(u.cached);
            let billable_out = if u.input + u.output == u.total || u.thought == 0 {
                u.output
            } else {
                u.output + u.thought
            };
            Some(
                usd(billable_in, r.input)
                    + usd(u.cached, r.cached_input)
                    + usd(billable_out, r.output),
            )
        })
        .sum();
    println!("\n=== GRAND TOTAL ===");
    println!(
        "Calls: {grand_calls}, in: {grand_in}, cached: {grand_cached}, thought: {grand_thought}, out: {grand_out}, total: {grand_total}"
    );
    let total_now = cost_by_label
        .get("current_dec_2026")
        .copied()
        .unwrap_or(0.0);
    println!("Estimated cost (current rates, Dec 2026): ${total_now:.6}");
    if let Some(flash_2027) = cost_by_label.get("from_jan_2027") {
        println!(
            "Estimated cost (from Jan 1, 2027 rates): ${:.6}",
            flash_2027 + extra_2027
        );
    }
    Ok(())
}
