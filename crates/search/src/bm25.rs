//! Okapi BM25 passage selection for long papers.
//!
//! Adapted from Team Outliers' `DocuLens` (`retriever.py`) so papers longer
//! than a single model window keep the paragraphs most relevant to the lines
//! being checked, in original reading order, instead of slicing at 60k chars.

use std::collections::{HashMap, HashSet};

const BM25_K1: f64 = 1.5;
const BM25_B: f64 = 0.75;
const CHUNK_CHARS: usize = 1_500;
const SEPARATOR: &str = "\n\n";

fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for low in ch.to_lowercase() {
                cur.push(low);
            }
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn split_chunks(text: &str) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut start = None;
    let mut cur_len = 0;
    let mut pos = 0;
    for part in text.split_inclusive('\n') {
        let trimmed = part.trim();
        let next_pos = pos + part.len();
        if trimmed.is_empty() {
            if let Some(s) = start.take() {
                let slice = text[s..pos].trim();
                if !slice.is_empty() {
                    chunks.push(slice);
                }
                cur_len = 0;
            }
        } else {
            let s = *start.get_or_insert(pos);
            cur_len += part.chars().count();
            if cur_len >= CHUNK_CHARS {
                let slice = text[s..next_pos].trim();
                if !slice.is_empty() {
                    chunks.push(slice);
                }
                start = None;
                cur_len = 0;
            }
        }
        pos = next_pos;
    }
    if let Some(s) = start {
        let slice = text[s..].trim();
        if !slice.is_empty() {
            chunks.push(slice);
        }
    }
    chunks
}

/// Returns `(text, trimmed)`. Papers that already fit in `max_chars` are
/// returned untouched with `trimmed = false`. Longer papers keep the highest
/// BM25-scoring chunks for `queries` in their original reading order.
pub fn select_passages(paper: &str, queries: &[String], max_chars: usize) -> (String, bool) {
    if paper.chars().count() <= max_chars || queries.is_empty() {
        return (paper.to_string(), false);
    }
    let chunks = split_chunks(paper);
    if chunks.len() <= 1 {
        return (paper.to_string(), false);
    }
    let mut counts: Vec<HashMap<String, usize>> = Vec::with_capacity(chunks.len());
    let mut lengths: Vec<usize> = Vec::with_capacity(chunks.len());
    let mut df: HashMap<String, usize> = HashMap::new();
    for chunk in &chunks {
        let tokens = tokenize(chunk);
        lengths.push(tokens.len());
        let mut tf: HashMap<String, usize> = HashMap::new();
        for tok in tokens {
            *tf.entry(tok).or_insert(0) += 1;
        }
        for term in tf.keys() {
            *df.entry(term.clone()).or_insert(0) += 1;
        }
        counts.push(tf);
    }
    let total = chunks.len() as f64;
    let avgdl = (lengths.iter().sum::<usize>() as f64 / total).max(1.0);
    let mut qterms = HashSet::new();
    for q in queries {
        for tok in tokenize(q) {
            qterms.insert(tok);
        }
    }
    let mut scores = vec![0.0f64; chunks.len()];
    for term in &qterms {
        let Some(&doc_freq) = df.get(term) else {
            continue;
        };
        let doc_freq = doc_freq as f64;
        let idf = (1.0 + (total - doc_freq + 0.5) / (doc_freq + 0.5)).ln();
        for (i, tf_map) in counts.iter().enumerate() {
            if let Some(&tf) = tf_map.get(term) {
                let tf = tf as f64;
                let norm = BM25_K1 * (1.0 - BM25_B + BM25_B * (lengths[i] as f64) / avgdl);
                scores[i] += idf * tf * (BM25_K1 + 1.0) / (tf + norm);
            }
        }
    }
    let mut order: Vec<usize> = (0..chunks.len()).collect();
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]).then(a.cmp(&b)));

    let mut chosen = Vec::new();
    let mut used = 0usize;
    for idx in order {
        let add = chunks[idx].chars().count()
            + if chosen.is_empty() {
                0
            } else {
                SEPARATOR.len()
            };
        if used + add > max_chars {
            continue;
        }
        chosen.push(idx);
        used += add;
    }
    if chosen.is_empty() {
        return (paper.chars().take(max_chars).collect(), true);
    }
    chosen.sort_unstable();
    let text = chosen
        .into_iter()
        .map(|i| chunks[i])
        .collect::<Vec<_>>()
        .join(SEPARATOR);
    (text, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_short_paper_untouched() {
        let text = "AI tutors improved test scores.";
        let (out, trimmed) = select_passages(text, &["tutors".into()], 200);
        assert_eq!(out, text);
        assert!(!trimmed);
    }

    #[test]
    fn picks_relevant_late_passage_in_reading_order() {
        let filler = "Background logistics and campus cafeteria menus were recorded across many weeks without mentioning pedagogy or examinations.\n\n";
        let needle = "Our randomized trial found that guided AI tutoring raised final physics exam scores by 0.65 standard deviations.";
        let mut paper = String::new();
        for _ in 0..8 {
            paper.push_str(filler);
        }
        paper.push_str(needle);
        paper.push_str("\n\n");
        for _ in 0..4 {
            paper.push_str(filler);
        }
        let (out, trimmed) =
            select_passages(&paper, &["AI tutoring physics exam scores".into()], 500);
        assert!(trimmed);
        assert!(out.contains("0.65 standard deviations"));
        assert!(out.chars().count() <= 500);
    }
}
