//! Splits a pasted draft into lines, citations and references, and matches
//! each citation to its reference and DOI without guessing.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

const C: char = '\u{e000}';
const INSIDE_MARK: char = '\u{0001}';
const SUPER: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftRef {
    pub n: usize,
    pub text: String,
    pub dois: Vec<String>,
    pub clash: bool,
    pub unchecked_reason: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftLine {
    pub text: String,
    pub cites: Vec<usize>,
    pub unchecked: Vec<usize>,
    /// Author-year citations, as written, that match no single reference.
    pub unmatched: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub refs: Vec<DraftRef>,
    pub lines: Vec<DraftLine>,
}

/// Strips invisible characters and normalizes hyphens, spaces and line breaks.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\u{2028}' | '\u{2029}' => out.push('\n'),
            '\u{200b}' | '\u{2060}' | '\u{feff}' | '\u{00ad}' => {}
            '\u{f0b7}' => out.push('•'),
            '\u{e000}'..='\u{f8ff}' => {}
            '\u{2010}' | '\u{2011}' | '\u{2212}' => out.push('-'),
            '\u{00a0}' | '\u{2007}' | '\u{202f}' => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

fn ascii_digits(s: &str) -> String {
    s.chars()
        .map(|c| {
            if ('०'..='९').contains(&c) {
                char::from_u32(('0' as u32) + (c as u32 - 0x966)).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

pub fn find_dois(text: &str) -> Vec<String> {
    static DOI_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"10\.\d{4,9}/[^\s"<>`*|।—“”]+"#).unwrap());
    static URL_TAIL_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:/(?:full|fulltext|abstract|e?pdf|html|meta))+$|\.pdf$").unwrap()
    });

    let t = clean(text)
        .replace("%2F", "/")
        .replace("%2f", "/")
        .replace("%28", "(")
        .replace("%29", ")");
    let mut out = Vec::new();
    for m in DOI_RE.find_iter(&t) {
        let mut doi = m.as_str().to_string();
        let prev_slash = m.start() > 0 && t.as_bytes()[m.start() - 1] == b'/';
        if prev_slash {
            if let Some(pos) = doi.find(['?', '#']) {
                doi.truncate(pos);
            }
            doi = URL_TAIL_RE.replace(&doi, "").into_owned();
        }
        doi = doi
            .trim_end_matches(['.', ',', ';', ':', '\'', '’', '_'])
            .to_string();
        for (open, close) in [('(', ')'), ('[', ']')] {
            let opened = doi.matches(open).count();
            let mut closed = doi.matches(close).count();
            while doi.ends_with(close) && closed > opened {
                doi.pop();
                closed -= 1;
                doi.truncate(doi.trim_end_matches(['.', ',', ';', ':', '_']).len());
            }
        }
        let doi = doi.to_lowercase();
        if !out.contains(&doi) {
            out.push(doi);
            if out.len() == 3 {
                break;
            }
        }
    }
    out
}

/// Matches `[1] `, `(1) `, `1. ` or `1) ` at the start of a row.
fn match_ref_prefix(row: &str) -> Option<(usize, usize, usize)> {
    static REF_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:[-•*]\s+)?[*_`]*((?:\[([\d०-९]{1,3})\]|\(([\d०-९]{1,3})\)|([\d०-९]{1,3})([.)]))[*_`]*)")
            .unwrap()
    });
    let caps = REF_RE.captures(row)?;
    let full = caps.get(0)?;
    let mut end = full.end();
    let (kind, num_str) = if let Some(m) = caps.get(2) {
        (1, m.as_str())
    } else if let Some(m) = caps.get(3) {
        (2, m.as_str())
    } else {
        let m = caps.get(4)?;
        let after = &row[end..];
        let ok = after.is_empty()
            || after.starts_with(|c: char| {
                c.is_whitespace() || matches!(c, '*' | '_' | '`') || c.is_uppercase()
            });
        if !ok {
            return None;
        }
        (3, m.as_str())
    };
    while let Some(ch) = row[end..].chars().next() {
        if ch.is_whitespace() {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    let n: usize = ascii_digits(num_str).parse().ok()?;
    Some((kind, n, end))
}

/// Heading names accepted in `is_heading` and `glued_heading`.
const HEADING_CORE: &str = r"(?:references(?: and notes| cited)?|referencias(?:\s+bibliográficas)?|referências|daftar\s+pustaka|referensi|bibliography|works cited|literature cited|reference list|संदर्भ(?: सूची)?|सन्दर्भ(?: सूची)?)";

fn is_heading(row: &str) -> bool {
    static HEADING_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"(?i)^[^\p{{L}}\d]*(?:(?:\d{{1,2}}(?:\.\d{{1,2}})*|[ivx]+)[.)]?\s+)?(?:{HEADING_CORE}|sources)[^\p{{L}}]*$"
        ))
        .unwrap()
    });
    HEADING_RE.is_match(row)
}

fn is_after_refs(row: &str) -> bool {
    static AFTER_REFS_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^[\s#*_]*(?:(?:foot|end)?notes|acknowledge?ments?|funding|figures|tables|परिशिष्ट|appendi(?:x|ces)(?:\s+[A-Z\d])?(?:\s*[:.–-].*)?)[\s*_:]*$").unwrap()
    });
    AFTER_REFS_RE.is_match(row)
}

fn split_inline_refs(row: &str) -> Vec<String> {
    static INLINE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\S)\s+(\[\d{1,3}\]\s*\p{L})").unwrap());
    let marked = INLINE_RE.replace_all(row, |caps: &regex::Captures| {
        format!("{}\n{}{}", &caps[1], INSIDE_MARK, &caps[2])
    });
    marked.split('\n').map(str::to_string).collect()
}

pub fn parse_refs(text: &str) -> Vec<DraftRef> {
    static NAME_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"^["“‘'*_]*\p{L}"#).unwrap());
    static URL_START_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\W*(?:https?:|doi\b|www\.)").unwrap());
    static BROKEN_DOI_END_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"10\.\d{4,9}/\S*[-/_]$").unwrap());
    static CONT_START_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w(]").unwrap());

    struct Entry {
        n: usize,
        text: String,
        clash: bool,
    }

    let cleaned = clean(text);
    let mut entries: Vec<Entry> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut cur: Option<usize> = None;
    let mut discard = false;
    let mut last = 0usize;
    let mut kind = 0usize;

    for raw_row in cleaned.split('\n').flat_map(split_inline_refs) {
        let inside = raw_row.starts_with(INSIDE_MARK);
        let row = if inside {
            &raw_row[INSIDE_MARK.len_utf8()..]
        } else {
            &raw_row
        };
        if row.trim().is_empty() {
            continue;
        }
        if (cur.is_some() || discard) && is_after_refs(row) {
            break;
        }
        let parsed = match_ref_prefix(row);
        let (k, n, rest) = match parsed {
            Some((k, n, end)) => (k, n, &row[end..]),
            None => (0, 0, ""),
        };
        let name = NAME_RE.is_match(rest) && !URL_START_RE.is_match(rest);
        let starts = n > 0
            && ((cur.is_none() && !discard)
                || if inside {
                    kind == 1 && n == last + 1
                } else if n == last + 1 {
                    if k == kind {
                        !rest.starts_with([',', ';', ':', ')', '–', '-'])
                    } else {
                        name
                    }
                } else {
                    k == kind && (k == 1 || name)
                });
        if starts {
            if kind == 0 {
                kind = k;
            }
            last = n;
            if let Some(&idx) = index.get(&n) {
                entries[idx].clash = true;
                cur = None;
                discard = true;
            } else {
                let idx = entries.len();
                entries.push(Entry {
                    n,
                    text: rest.trim().to_string(),
                    clash: false,
                });
                index.insert(n, idx);
                cur = Some(idx);
                discard = false;
            }
        } else if let Some(idx) = cur {
            let more = row.trim();
            let cut =
                BROKEN_DOI_END_RE.is_match(&entries[idx].text) && CONT_START_RE.is_match(more);
            if !entries[idx].text.is_empty() && !cut {
                entries[idx].text.push(' ');
            }
            entries[idx].text.push_str(more);
            entries[idx].text = entries[idx].text.trim().to_string();
        }
    }

    entries
        .into_iter()
        .map(|e| {
            let dois = if e.clash {
                Vec::new()
            } else {
                find_dois(&e.text)
            };
            let unchecked_reason = if e.clash {
                Some("two references have this number")
            } else if dois.is_empty() {
                Some("no DOI found")
            } else {
                None
            };
            DraftRef {
                n: e.n,
                text: e.text,
                dois,
                clash: e.clash,
                unchecked_reason,
            }
        })
        .collect()
}

/// In a PDF with two columns, the heading can end up behind the last row of the
/// other column: "It works. References". Then the list must start right below.
fn glued_heading(rows: &[&str]) -> Option<(usize, usize)> {
    static GLUED_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r#"(?i)[.!?।)\]”"]\s+({HEADING_CORE})\s*:?\s*$"#)).unwrap()
    });
    (0..rows.len()).rev().find_map(|i| {
        let at = GLUED_RE.captures(rows[i])?.get(1)?.start();
        let next = rows[i + 1..].iter().find(|r| !r.trim().is_empty())?;
        let first = match_ref_prefix(next).is_some_and(|(_, n, _)| n == 1);
        (first || is_full_reference(next)).then_some((i, at))
    })
}

/// "Sharma, A. (2024). Title": a whole reference, and nothing a sentence in the
/// text starts with.
fn is_full_reference(row: &str) -> bool {
    static FULL_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"^\s*{NAME},\s*\p{{Lu}}\.[^()]{{0,200}}\(\s*{YEAR}\s*\)\.?\s+\S"
        ))
        .unwrap()
    });
    FULL_RE.is_match(row)
}

/// A list of author-year references at the end, without a heading.
fn unnamed_list(rows: &[&str]) -> Option<usize> {
    let mut first = None;
    let mut size = 0;
    for (i, row) in rows.iter().enumerate().rev() {
        if row.trim().is_empty() {
            continue;
        }
        if !is_full_reference(row) {
            break;
        }
        (first, size) = (Some(i), size + 1);
    }
    first.filter(|_| size >= 2)
}

// Some PDFs emit an entire page as one row, even joining the heading
// to the first surname. Require a second complete entry after an entry ending.
fn flattened_list(text: &str) -> Option<(String, String)> {
    static HEAD_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?:References|REFERENCES|Bibliography|BIBLIOGRAPHY|Works Cited|WORKS CITED|Referencias(?:\s+bibliográficas)?|REFERENCIAS(?:\s+BIBLIOGRÁFICAS)?|Referências|REFERÊNCIAS|Daftar\s+Pustaka|DAFTAR\s+PUSTAKA|Referensi|REFERENSI|संदर्भ(?:\s+सूची)?|सन्दर्भ(?:\s+सूची)?)",
        )
        .unwrap()
    });
    static GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]+").unwrap());
    let head = HEAD_RE.find_iter(text).last()?;
    let body = &text[..head.start()];
    let list = &text[head.end()..];
    if !body.ends_with(char::is_whitespace) || !is_full_reference(list) {
        return None;
    }
    let mut refs = String::new();
    let mut start = 0;
    for gap in GAP.find_iter(list) {
        let before = &list[..gap.start()];
        let end = before.ends_with(['.', ')'])
            || (gap.len() >= 2
                && before
                    .split_whitespace()
                    .next_back()
                    .is_some_and(|s| s.contains("://")));
        if end && is_full_reference(&list[gap.end()..]) {
            refs.push_str(&list[start..gap.start()]);
            refs.push('\n');
            start = gap.end();
        }
    }
    if start == 0 {
        return None;
    }
    refs.push_str(&list[start..]);
    Some((body.trim_end().to_string(), refs))
}

pub fn split_draft(text: &str) -> (String, String) {
    let cleaned = clean(text);
    let rows: Vec<&str> = cleaned.split('\n').collect();
    let from = |i: usize| rows[i..].join("\n");
    let cut = |i: usize, skip: usize| (rows[..i].join("\n"), from(i + skip));

    let heads: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| is_heading(r))
        .map(|(i, _)| i)
        .rev()
        .collect();
    if !heads.is_empty() {
        let pick = heads
            .iter()
            .copied()
            .find(|&i| {
                rows[i + 1..]
                    .iter()
                    .find(|r| !r.trim().is_empty())
                    .is_some_and(|r| match_ref_prefix(r).is_some())
            })
            .or_else(|| {
                let last = rows.iter().rposition(|r| !find_dois(r).is_empty())?;
                heads.iter().copied().find(|&i| i < last)
            })
            .unwrap_or(heads[0]);
        return cut(pick, 1);
    }

    if let Some((i, at)) = glued_heading(&rows) {
        let mut body = rows[..i].join("\n");
        body.push('\n');
        body.push_str(rows[i][..at].trim_end());
        return (body, from(i + 1));
    }
    if let Some(parts) = flattened_list(&cleaned) {
        return parts;
    }
    if let Some(i) = unnamed_list(&rows) {
        return cut(i, 0);
    }

    let mut ones: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match_ref_prefix(r).filter(|(_, n, _)| *n == 1).map(|_| i))
        .collect();
    if ones.len() > 20 {
        ones = ones.split_off(ones.len() - 20);
    }
    let mut best: Option<(usize, usize)> = None;
    for i in ones {
        let list: Vec<DraftRef> = parse_refs(&from(i))
            .into_iter()
            .filter(|r| !r.clash)
            .collect();
        if list.iter().any(|r| !r.dois.is_empty())
            && best.is_none_or(|(_, size)| list.len() >= size)
        {
            best = Some((i, list.len()));
        }
    }
    match best {
        Some((i, _)) => cut(i, 0),
        None => (rows.join("\n"), String::new()),
    }
}

fn add_range(nums: &mut Vec<usize>, a: usize, b: usize) {
    if b > a && b - a <= 50 {
        for n in a..=b {
            if !nums.contains(&n) {
                nums.push(n);
            }
        }
    } else {
        for n in [a, b] {
            if !nums.contains(&n) {
                nums.push(n);
            }
        }
    }
}

fn read_group(inside: &str) -> Option<Vec<usize>> {
    static SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[,;&]|\band\b").unwrap());
    static PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:see(?: also)?|e\.g\.|cf\.?|refs?\.?)(?:\s+|$)").unwrap()
    });
    static NUM_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(\d{1,3})(?:\s*(?:-{1,3}|–|—)\s*(\d{1,3}))?(?:(?:\s*:\s*|\s+pp?\.?\s*)[\w–-]+)?$",
        )
        .unwrap()
    });
    static LOCATOR_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:pp?\.?|pages?|sec\.?|section|ch\.?|chap\.?|chapter|figs?\.?|tables?|eqs?\.?|§)\s*[\w.–-]+$").unwrap()
    });

    let normalized = ascii_digits(inside).replace(['*', '_', '`'], "");
    let mut nums = Vec::new();
    for part in SPLIT_RE.split(&normalized) {
        let p = PREFIX_RE.replace(part.trim(), "");
        if let Some(caps) = NUM_RE.captures(&p) {
            let a: usize = caps[1].parse().ok()?;
            if a == 0 {
                return None;
            }
            let b: usize = caps
                .get(2)
                .and_then(|m| m.as_str().parse().ok())
                .unwrap_or(a);
            add_range(&mut nums, a, b);
        } else if !p.is_empty() && !(!nums.is_empty() && LOCATOR_RE.is_match(&p)) {
            return None;
        }
    }
    if nums.is_empty() { None } else { Some(nums) }
}

#[derive(Clone)]
struct CiteHit {
    at: usize,
    raw: String,
    nums: Vec<usize>,
    point: bool,
}

fn slice_before(s: &str, byte_idx: usize, max_chars: usize) -> &str {
    let mut count = 0;
    let mut start = byte_idx;
    for (idx, _) in s[..byte_idx].char_indices().rev() {
        start = idx;
        count += 1;
        if count >= max_chars {
            break;
        }
    }
    &s[start..byte_idx]
}

/// Whether raised numbers after a word are a power or a charge, as in "cm²",
/// "R²" or "Ca²⁺", and not citations. Nobody writes a power of 1, and several
/// numbers are never a power.
fn is_power(word: &str, nums: &[usize], after: &str, known: &HashSet<usize>) -> bool {
    const UNITS: [&str; 24] = [
        "m", "s", "cm", "mm", "km", "nm", "dm", "µm", "μm", "ft", "yd", "mi", "ms", "ha", "kg",
        "mg", "dl", "ml", "pa", "hz", "kj", "kw", "gb", "mb",
    ];
    if after.starts_with(['⁺', '⁻']) {
        return true;
    }
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    if !(1..=2).contains(&letters) || nums.len() > 1 {
        return false;
    }
    let unit = UNITS.contains(&word.to_lowercase().as_str());
    match nums[0] {
        1 => unit,
        n => unit || letters == 1 || !known.contains(&n),
    }
}

fn find_cites(body: &str, known: &HashSet<usize>) -> Vec<CiteHit> {
    static SQUARE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[([^\[\]]{1,80})\]").unwrap());
    static ROUND_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([^()]{1,80})\)").unwrap());
    static LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:equations?|eqs?\.?|figs?\.?|figures?|tables?|step|phase|panel)\s*(?:\(\d+\)\s*(?:[-–,]|and|to|or)?\s*)*$").unwrap()
    });
    static PREV_CLOSE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\)\s*(?:[,;&]|and|or)?\s*$").unwrap());
    static POINT_BEFORE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:[:;,]|\b(?:and|or))\s*$").unwrap());
    static LINE_START_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\n)\s*$").unwrap());
    static POINT_ROW_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\s*\(([1-9][0-9]*)\)\s+\p{L}").unwrap());
    static AFTER_LETTER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s+\p{L}").unwrap());
    static RAISED_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(\p{L}[\p{L}\p{M}]*|[.,;:)”"’])([⁰¹²³⁴⁵⁶⁷⁸⁹]+(?:(?:[,˓˒]\s?|[⁻–-])[⁰¹²³⁴⁵⁶⁷⁸⁹]+)*)"#,
        )
        .unwrap()
    });
    static RANGE_ALL_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*(?:-{1,3}|–|—|to)\s*$").unwrap());
    static RANGE_ROUND_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:-{1,3}|–|—)$").unwrap());

    let square: Vec<CiteHit> = SQUARE_RE
        .captures_iter(body)
        .filter_map(|caps| {
            let m = caps.get(0)?;
            let nums = read_group(caps.get(1)?.as_str())?;
            Some(CiteHit {
                at: m.start(),
                raw: m.as_str().to_string(),
                nums,
                point: false,
            })
        })
        .collect();

    let points: HashSet<usize> = POINT_ROW_RE
        .captures_iter(body)
        .filter_map(|caps| caps[1].parse().ok())
        .collect();

    let mut round: Vec<CiteHit> = ROUND_RE
        .captures_iter(body)
        .filter_map(|caps| {
            let m = caps.get(0)?;
            let before = slice_before(body, m.start(), 60);
            if LABEL_RE.is_match(before) {
                return None;
            }
            let nums = read_group(caps.get(1)?.as_str())?;
            let after = &body[m.end()..];
            let point = nums.len() == 1
                && !PREV_CLOSE_RE.is_match(before)
                && (POINT_BEFORE_RE.is_match(before)
                    || (LINE_START_RE.is_match(before)
                        && AFTER_LETTER_RE.is_match(after)
                        && (points.contains(&(nums[0] - 1)) || points.contains(&(nums[0] + 1)))));
            Some(CiteHit {
                at: m.start(),
                raw: m.as_str().to_string(),
                nums,
                point,
            })
        })
        .collect();

    let mut filtered_round = Vec::with_capacity(round.len());
    for i in 0..round.len() {
        let next_is_point = round
            .get(i + 1)
            .is_some_and(|nxt| nxt.point && nxt.nums[0] == round[i].nums[0] + 1);
        if !round[i].point && !next_is_point {
            filtered_round.push(round[i].clone());
        }
    }
    round = filtered_round;

    let raised: Vec<CiteHit> = RAISED_RE
        .captures_iter(body)
        .filter_map(|caps| {
            let m1 = caps.get(1)?;
            let m2 = caps.get(2)?;
            let mapped: String = m2
                .as_str()
                .chars()
                .map(|c| {
                    if c == '⁻' {
                        '-'
                    } else if matches!(c, '˓' | '˒') {
                        ','
                    } else if let Some(idx) = SUPER.chars().position(|s| s == c) {
                        char::from_digit(idx as u32, 10).unwrap_or(c)
                    } else {
                        c
                    }
                })
                .collect();
            let nums = read_group(&mapped)?;
            if is_power(m1.as_str(), &nums, &body[m2.end()..], known) {
                return None;
            }
            Some(CiteHit {
                at: m1.end(),
                raw: m2.as_str().to_string(),
                nums,
                point: false,
            })
        })
        .collect();

    let styles = [square, round, raised];
    let pick_idx = styles
        .iter()
        .position(|s| s.iter().any(|h| h.nums.iter().any(|n| known.contains(n))))
        .or_else(|| styles.iter().position(|s| !s.is_empty()));
    let Some(idx) = pick_idx else {
        return Vec::new();
    };
    let is_round = idx == 1;
    let mut list = styles.into_iter().nth(idx).unwrap();
    let range_re = if is_round {
        &*RANGE_ROUND_RE
    } else {
        &*RANGE_ALL_RE
    };
    for i in 1..list.len() {
        let prev_end = list[i - 1].at + list[i - 1].raw.len();
        let between = &body[prev_end..list[i].at];
        if range_re.is_match(between) {
            let a = *list[i - 1].nums.last().unwrap();
            let b = list[i].nums[0];
            add_range(&mut list[i].nums, a, b);
        }
    }
    list
}

fn is_lower_word(s: &str) -> bool {
    static OPEN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"^["“‘'«(\[*_#`\s]+"#).unwrap());
    static NAME_PARTICLE_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?:de|del|della|di|da|dos|la|le|van|von|der|den|ter|ten|el|al|bin|ibn)[\s'’-]+)+\p{Lu}").unwrap()
    });
    let t = OPEN_RE.replace(s, "");
    let mut chars = t.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_lowercase() {
        return false;
    }
    let rest_after_lower = chars
        .as_str()
        .trim_start_matches(|c: char| c.is_lowercase());
    if rest_after_lower
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic())
    {
        return false;
    }
    !NAME_PARTICLE_RE.is_match(&t)
}

fn blocks(marked: &str) -> Vec<String> {
    static PARA_SPLIT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n\s*\n").unwrap());
    static BULLET_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\s*(?:[-•*]|[\d०-९]{1,2}[.)])\s+").unwrap());
    static OPEN_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"^["“‘'«(\[*_#`\s]+"#).unwrap());
    static HANGS_TEXT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\ue000[\s*_]*\p{L}").unwrap());
    static END_PUNCT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"[.!?।॥]["”’'»)*_`]*\s*$"#).unwrap());
    static UNCASED_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{Lo}").unwrap());
    static CITED_END_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\ue000["”’'»)*_`.]*\s*$"#).unwrap());
    static UNFINISHED_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:[,(–-]|\b(?:and|or|of|the|in|by|with|an?|to|for|on|that|from|as|at|is|are|but|than|between|et al\.))\s*$").unwrap()
    });
    static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

    let mut out = Vec::new();
    for para in PARA_SPLIT_RE.split(marked) {
        let rows: Vec<&str> = para.split('\n').filter(|r| !r.trim().is_empty()).collect();
        if rows.is_empty() {
            continue;
        }
        let wrapped = rows[1..].iter().any(|r| is_lower_word(r));
        let mut now = String::new();
        for (i, &row) in rows.iter().enumerate() {
            let prev = if i > 0 { rows[i - 1] } else { "" };
            let bullet = BULLET_RE.is_match(row);
            let start = OPEN_RE.replace(row, "");
            let first_start = OPEN_RE.replace(rows[0], "");
            let hangs = start.starts_with(C)
                && (!HANGS_TEXT_RE.is_match(&start)
                    || (END_PUNCT_RE.is_match(prev) && !first_start.starts_with(C)));
            let uncased = UNCASED_RE.is_match(&start);
            let cited = CITED_END_RE.is_match(prev);
            let apart = i > 0
                && (bullet
                    || (!hangs
                        && !is_lower_word(row)
                        && (cited || (!wrapped && !uncased && !UNFINISHED_RE.is_match(prev)))));
            if apart {
                out.push(now);
                now = String::new();
            }
            if !now.is_empty() {
                now.push(' ');
            }
            let body_row = if bullet {
                BULLET_RE.replace(row, "")
            } else {
                std::borrow::Cow::Borrowed(row)
            };
            now.push_str(body_row.trim());
        }
        if !now.trim().is_empty() {
            out.push(now);
        }
    }
    out.into_iter()
        .map(|b| WS_RE.replace_all(b.trim(), " ").into_owned())
        .filter(|b| !b.is_empty())
        .collect()
}

fn cut_block(s: &str) -> Vec<String> {
    static SENT_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"([.!?।॥]+)(["”’'»)\]*_`⁰¹²³⁴⁵⁶⁷⁸⁹]*)((?:[\s*_]*\ue000[\s*_,;&–-]*)+[.।]?["”’'»*_`]*)?\s*"#).unwrap()
    });
    static SHORT_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[\s(])(?:[Ee]t al|[Ee]\.g|[Ii]\.e|[Cc]f|vs|[Ff]igs?|[Ee]qs?|[Aa]pprox|[DM]r|Mrs|Ms|Prof|No|[Vv]ol|pp?|St|Jr|ca|[Rr]esp|[Cc]h|[Ss]ec|[Ee]ds?)$").unwrap()
    });
    static CITED_LAST_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\ue000["”’'»)*_`\s]*$"#).unwrap());
    static INITIAL_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|[\s.(])\p{Lu}$").unwrap());
    static LOOSE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[*_]*\s").unwrap());
    static NEXT_LETTER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{L}").unwrap());
    static KEEP_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\d\ue000]").unwrap());

    let mut out = Vec::new();
    let mut start = 0usize;
    for caps in SENT_RE.captures_iter(s) {
        let m0 = caps.get(0).unwrap();
        let m1 = caps.get(1).unwrap();
        let m2 = caps.get(2).unwrap();
        let cites = caps.get(3).map_or("", |m| m.as_str());
        let before = &s[start..m0.start()];
        let end = m0.end();
        let next = &s[end..];
        if next.is_empty() || before.trim().is_empty() || SHORT_RE.is_match(before) {
            continue;
        }
        let cited_last = CITED_LAST_RE.is_match(before);
        if INITIAL_RE.is_match(before) && !before.contains(C) {
            continue;
        }
        let mut at = end;
        if !cites.is_empty() {
            if LOOSE_RE.is_match(cites) && (is_lower_word(next) || cited_last) {
                at = m2.end();
            } else if is_lower_word(next) {
                continue;
            }
        } else if !m1.as_str().contains(['।', '॥']) {
            if !m0.as_str().ends_with(char::is_whitespace)
                && !(cited_last && NEXT_LETTER_RE.is_match(next))
            {
                continue;
            }
            if !cited_last && is_lower_word(next) {
                continue;
            }
        }
        out.push(s[start..at].trim().to_string());
        start = at;
    }
    out.push(s[start..].trim().to_string());
    out.into_iter().filter(|x| KEEP_RE.is_match(x)).collect()
}

pub fn read_lines(body: &str, known: &HashSet<usize>) -> Vec<DraftLine> {
    read_lines_inner(body, known, true)
}

fn read_lines_inner(body: &str, known: &HashSet<usize>, numeric_cites: bool) -> Vec<DraftLine> {
    static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let body = clean(body);
    let hits = find_cites(&body, known);
    let mut marked = String::with_capacity(body.len());
    let mut at = 0;
    for h in &hits {
        marked.push_str(&body[at..h.at]);
        marked.push(C);
        at = h.at + h.raw.len();
    }
    marked.push_str(&body[at..]);

    let mut used = 0usize;
    blocks(&marked)
        .into_iter()
        .flat_map(|b| cut_block(&b))
        .map(|piece| {
            let mut cites = Vec::new();
            let mut unmatched = Vec::new();
            let mut text = String::with_capacity(piece.len());
            for ch in piece.chars() {
                if ch == C {
                    let h = &hits[used];
                    used += 1;
                    let raw = WS_RE.replace_all(&h.raw, " ").into_owned();
                    if numeric_cites {
                        for &n in &h.nums {
                            if !cites.contains(&n) {
                                cites.push(n);
                            }
                        }
                    } else if !unmatched.contains(&raw) {
                        unmatched.push(raw.clone());
                    }
                    text.push_str(&raw);
                } else {
                    text.push(ch);
                }
            }
            cites.sort_unstable();
            DraftLine {
                text,
                cites,
                unchecked: Vec::new(),
                unmatched,
            }
        })
        .collect()
}

pub fn parse_draft(text: &str) -> Draft {
    parse_draft_with_notes(text, &[])
}

fn is_numbered_list(refs: &[DraftRef], refs_text: &str) -> bool {
    // There can be a heading above the first number, but not a reference. A
    // number after one is the end of a page range that wrapped.
    !refs.is_empty()
        && refs_text
            .lines()
            .map(str::trim)
            .take_while(|row| reference_start(row).is_none())
            .find_map(match_ref_prefix)
            .is_some_and(|(_, n, _)| n <= 3)
}

/// Like [`parse_draft`], with footnotes and endnotes read as lines of their own
/// after the body, so nothing in a note can join the reference list.
pub(crate) fn parse_draft_with_notes(text: &str, notes: &[String]) -> Draft {
    let (body, refs_text) = split_draft(text);
    let mut refs = parse_refs(&refs_text);
    let mut authors = Vec::new();
    let mut author_year = false;
    if !refs_text.trim().is_empty() && !is_numbered_list(&refs, &refs_text) {
        let (ay_refs, ay_authors) = parse_author_year_refs(&refs_text);
        if !ay_refs.is_empty() {
            refs = ay_refs;
            authors = ay_authors;
            author_year = true;
        }
    }
    // Numbering the bibliography does not rule out author-year citations.
    // Keep the printed number, and require a clear author/year form so a date
    // in the title or journal details cannot falsely supply the year.
    if !author_year {
        for r in refs.iter().filter(|r| !r.clash) {
            let text = r.text.trim_start_matches('.').trim_start();
            if let Some((first, list, year)) = reference_start(text) {
                // A weaker candidate can make another entry ambiguous, but
                // must never win a match by itself.
                let mut entry = author_entry(r.n, &first, &list, &year, text);
                entry.eligible = numbered_author_entry_eligible(text, &year);
                authors.push(entry);
            }
        }
    }
    let known: HashSet<usize> = if author_year {
        HashSet::new()
    } else {
        refs.iter().map(|r| r.n).collect()
    };
    let mut lines = read_lines_inner(&body, &known, !author_year);
    for note in notes {
        lines.extend(read_lines_inner(note, &known, !author_year));
    }
    attach_author_year_cites(&mut lines, &authors);
    let checked: HashSet<usize> = refs
        .iter()
        .filter(|r| !r.clash && !r.dois.is_empty())
        .map(|r| r.n)
        .collect();
    for line in &mut lines {
        line.unchecked = line
            .cites
            .iter()
            .copied()
            .filter(|n| !checked.contains(n))
            .collect();
    }
    Draft { refs, lines }
}

/// A surname, with the particles that can come before it, as in "de Vries".
const NAME: &str = r"(?:(?:de|del|della|di|da|dos|du|la|le|van|von|der|den|ter|ten|el|bin|ibn)\s+)*\p{Lu}[\p{L}'’-]{1,40}";
const YEAR: &str = r"(?:19|20)\d{2}[a-z]?";

/// Who wrote a reference in an author-year list, and when.
struct Authors {
    n: usize,
    eligible: bool,
    first: String,
    /// The first letter of the first author's given name.
    initial: Option<char>,
    /// All parsed surnames in order (for disambiguating multi-author citations).
    all: Vec<String>,
    year: String,
}

fn name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('’', "'")
        .to_lowercase()
}

fn organization_re() -> &'static Regex {
    static ORG_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r#"^["“‘'*_\s]*(\p{{Lu}}[\p{{L}}&'’-]+(?:\s+(?:\p{{Lu}}[\p{{L}}&'’-]*|of|and|for|the|in|on)){{0,7}})\.?\s*\(\s*{YEAR}\s*\)"#
        ))
        .unwrap()
    });
    &ORG_RE
}

/// A row starts a reference only with a surname (or organization name)
/// followed by initials, a first name, a second author, "et al." or the year.
/// A wrapped row that merely holds a year does not.
fn reference_start(row: &str) -> Option<(String, String, String)> {
    static START_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r#"^["“‘'*_\s]*({NAME})(?:,\s*(?:\p{{Lu}}\.[\s-]*)+|,\s*\p{{Lu}}[\p{{L}}'’-]+\.?|\s+(?:and|&)\s|\s+et\s+al\b|\s*\(\s*{YEAR}|,\s*{YEAR})"#
        ))
        .unwrap()
    });
    static YEAR_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"\b({YEAR})\b")).unwrap());
    let first = START_RE
        .captures(row)
        .or_else(|| organization_re().captures(row))?
        .get(1)?
        .as_str()
        .to_string();
    let year = YEAR_RE.captures(row)?.get(1)?;
    if year.start() > 300 && !author_list_re().is_match(row) {
        return None;
    }
    let authors = row[..year.start()].to_string();
    Some((first, authors, year.as_str().to_lowercase()))
}

fn broken_doi_end(text: &str) -> bool {
    static BROKEN_DOI_END_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"10\.\d{4,9}/(?:\S*[-/_])?$").unwrap());
    BROKEN_DOI_END_RE.is_match(text)
}

fn cont_start(text: &str) -> bool {
    static CONT_START_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w(]").unwrap());
    CONT_START_RE.is_match(text)
}

fn ends_with_doi_or_link(row: &str) -> bool {
    static END_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:10\.\d{4,9}/\S+|https?://\S+|arxiv:\S+)\s*$").unwrap()
    });
    let trimmed = row.trim();
    END_RE.is_match(trimmed) && !trimmed.ends_with(['-', '/', '_', '.']) && !broken_doi_end(trimmed)
}

/// The surnames in an author list such as "Wang, X., & Fan, Y." or "Wang and Fan".
fn surnames(authors: &str) -> Vec<String> {
    static NAME_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^{NAME}$")).unwrap());
    static SPLIT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r",|&|\band\b|\bet\s+al\b\.?").unwrap());
    SPLIT_RE
        .split(authors.trim_end_matches(['(', ' ', '.', ',']))
        .map(|t| {
            t.trim()
                .trim_matches(['"', '“', '‘', '\'', '*', '_'])
                .trim()
        })
        .filter(|t| NAME_RE.is_match(t))
        .map(name_key)
        .collect()
}

fn author_entry(n: usize, first: &str, list: &str, year: &str, full_text: &str) -> Authors {
    let all = if full_author_list_re().is_match(full_text) && !author_list_re().is_match(full_text)
    {
        surnames_with_full_names(list)
    } else {
        surnames(list)
    };
    Authors {
        n,
        eligible: true,
        first: name_key(first),
        initial: initial_after(list, first),
        all,
        year: year.to_string(),
    }
}

/// Extracts surnames from `Surname, Given[, & Surname, Given]` author lists.
fn surnames_with_full_names(authors: &str) -> Vec<String> {
    static PAIR_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"({NAME}),\s*(?:\p{{Lu}}\.[\s-]*|\p{{Lu}}[\p{{L}}'’-]+\.?)"
        ))
        .unwrap()
    });
    let pairs: Vec<String> = PAIR_RE
        .captures_iter(authors)
        .map(|c| name_key(&c[1]))
        .collect();
    if pairs.is_empty() {
        surnames(authors)
    } else {
        pairs
    }
}

fn full_author_list_re() -> &'static Regex {
    static LIST: LazyLock<Regex> = LazyLock::new(|| {
        let given = r"(?:\p{Lu}\.[\s-]*|\p{Lu}[\p{L}'’-]+\.?)";
        let author = format!(r"{NAME}(?:[ \t]+{NAME})?,\s*(?:{given}(?:[ \t]+{given})?)");
        Regex::new(&format!(
            r"(?m)^[ \t]*{author}(?:,?\s*(?:&\s*|(?:and|y)\s+)?{author})*,?\s*\(\s*{YEAR}\s*\)"
        ))
        .unwrap()
    });
    &LIST
}

fn numbered_author_entry_eligible(text: &str, year: &str) -> bool {
    static PAREN_YEAR_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"\(\s*{YEAR}\s*\)")).unwrap());
    static END_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s+(?:https?://\S+|doi:\S+|10\.\d{4,9}/\S+)\s*$").unwrap()
    });
    if author_list_re().is_match(text)
        || organization_re().is_match(text)
        || full_author_list_re().is_match(text)
    {
        return true;
    }
    if PAREN_YEAR_RE.is_match(text) {
        return false;
    }
    let without_link = END_LINK_RE.replace(text, "");
    let trimmed = without_link.trim_end().trim_end_matches('.');
    trimmed.to_lowercase().ends_with(year)
        && trimmed[..trimmed.len() - year.len()]
            .trim_end()
            .ends_with([',', '.', ';'])
}

fn is_access_note(row: &str) -> bool {
    static ACCESS_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^[\[(]?\s*(?:accessed|retrieved|available\s+(?:at|from)|viewed|last\s+modified|date\s+accessed)\b")
            .unwrap()
    });
    ACCESS_RE.is_match(row.trim())
}

// A column break can put the year beside the last author. Join only
// initialled author lists ending in a parenthesized year, before deciding
// which rows start entries. Otherwise the last author can get the citation.
fn author_list_re() -> &'static Regex {
    static LIST: LazyLock<Regex> = LazyLock::new(|| {
        let author = format!(r"{NAME}(?:[ \t]+{NAME})?,\s*(?:\p{{Lu}}\.[\s-]*)+");
        Regex::new(&format!(
            r"(?m)^[ \t]*{author}(?:,?\s*(?:&\s*|(?:and|y)\s+)?{author})*,?\s*\(\s*{YEAR}\s*\)"
        ))
        .unwrap()
    });
    &LIST
}

fn join_author_rows(text: &str) -> std::borrow::Cow<'_, str> {
    author_list_re().replace_all(text, |c: &regex::Captures| c[0].replace('\n', " "))
}

fn parse_author_year_refs(text: &str) -> (Vec<DraftRef>, Vec<Authors>) {
    let cleaned = clean(text);
    let cleaned = join_author_rows(&cleaned);
    let mut entries: Vec<String> = Vec::new();
    let mut prev_ended = false;
    for raw_row in cleaned.split('\n') {
        let row = raw_row.trim();
        if row.is_empty() {
            continue;
        }
        if !entries.is_empty() && is_after_refs(row) {
            break;
        }
        if prev_ended
            && is_access_note(row)
            && let Some(last) = entries.last_mut()
        {
            last.push(' ');
            last.push_str(row);
            // Keep prev_ended true so the next reference still starts a fresh entry.
            continue;
        }
        if prev_ended || reference_start(row).is_some() || entries.is_empty() {
            entries.push(row.to_string());
        } else if let Some(last) = entries.last_mut() {
            let cut = broken_doi_end(last) && cont_start(row);
            if !cut {
                last.push(' ');
            }
            last.push_str(row);
        }
        prev_ended = ends_with_doi_or_link(row);
    }

    let mut refs = Vec::with_capacity(entries.len());
    let mut authors = Vec::new();
    for (idx, text) in entries.into_iter().enumerate() {
        let n = idx + 1;
        let parsed = reference_start(&text);
        if let Some((first, list, year)) = &parsed {
            authors.push(author_entry(n, first, list, year, &text));
        }
        let dois = if parsed.is_some() {
            find_dois(&text)
        } else {
            Vec::new()
        };
        let unchecked_reason = dois.is_empty().then_some("no DOI found");
        refs.push(DraftRef {
            n,
            text,
            dois,
            clash: false,
            unchecked_reason,
        });
    }
    (refs, authors)
}

/// The "a" of "Sharma, A., & Rao, M.".
fn initial_after(authors: &str, first: &str) -> Option<char> {
    let after = &authors[authors.find(first)? + first.len()..];
    let given = after.trim_start().strip_prefix(',')?.trim_start();
    let letter = given.chars().next().filter(|c| c.is_uppercase())?;
    letter.to_lowercase().next()
}

/// The authors as a citation gives them: "A. Sharma", "Sharma and Rao",
/// "Sharma, Rao, & Iyer" or "Sharma et al.'s".
struct Cited {
    initial: Option<char>,
    names: Vec<String>,
}

impl Cited {
    fn new(written: &str) -> Self {
        static INITIALS_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^\s*(\p{Lu})\.(?:[\s-]*\p{Lu}\.)*\s*").unwrap());
        static GIVEN_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?:\p{Lu}\.[\s-]*)+").unwrap());
        static SPLIT_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r",|&|\band\b|\bet\s+al\b\.?").unwrap());
        let initial = INITIALS_RE
            .captures(written)
            .and_then(|c| c[1].to_lowercase().chars().next());
        let bare = GIVEN_RE.replace_all(written, "");
        let names = SPLIT_RE.split(&bare).map(|name| {
            let name = name_key(name);
            let name = name.strip_suffix("'s").unwrap_or(&name);
            name.trim_matches('\'').trim().to_string()
        });
        Self {
            initial,
            names: names.filter(|name| !name.is_empty()).collect(),
        }
    }

    /// The one reference it names, or nothing when none or several fit.
    fn resolve(&self, authors: &[Authors], year: &str) -> Option<usize> {
        let year = year.to_lowercase();
        let mut hits = authors.iter().filter(|a| {
            let same_initial = match (self.initial, a.initial) {
                (Some(cited), Some(listed)) => cited == listed,
                _ => true,
            };
            self.names.first() == Some(&a.first)
                && a.year == year
                && same_initial
                && self
                    .names
                    .iter()
                    .enumerate()
                    .skip(1)
                    .all(|(i, s)| a.all.get(i) == Some(s))
        });
        let hit = hits.next()?;
        (hit.eligible && hits.next().is_none()).then_some(hit.n)
    }
}

/// "2024a, b" is 2024a and 2024b. "1998/2024" is one work, listed under either
/// year.
fn years(written: &str) -> Vec<Vec<String>> {
    static ONE_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r"({YEAR})\s*/\s*({YEAR})|({YEAR})|\b([a-z])\b")).unwrap()
    });
    let mut all: Vec<Vec<String>> = Vec::new();
    for c in ONE_RE.captures_iter(written) {
        if let (Some(old), Some(new)) = (c.get(1), c.get(2)) {
            all.push(vec![new.as_str().into(), old.as_str().into()]);
        } else if let Some(year) = c.get(3) {
            all.push(vec![year.as_str().into()]);
        } else if let (Some(letter), Some(last)) = (c.get(4), all.last()) {
            let year = format!("{}{}", &last[0][..4], letter.as_str());
            all.push(vec![year]);
        }
    }
    all
}

fn is_month_year(item: &str) -> bool {
    static MONTH_YEAR_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r"(?i)^(?:jan(?:uary)?|feb(?:ruary)?|mar(?:ch)?|apr(?:il)?|may|jun(?:e)?|jul(?:y)?|aug(?:ust)?|sep(?:t(?:ember)?)?|oct(?:ober)?|nov(?:ember)?|dec(?:ember)?)\.?,?\s+{YEAR}$"
        ))
        .unwrap()
    });
    MONTH_YEAR_RE.is_match(item.trim())
}

fn attach_author_year_cites(lines: &mut [DraftLine], authors: &[Authors]) {
    static PAREN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([^()]{4,160})\)").unwrap());
    static ORG_OR_NAME: &str =
        r"(?:\p{Lu}[\p{L}&'’-]+(?:\s+(?:\p{Lu}[\p{L}&'’-]*|of|and|for|the|in|on)){0,7})";
    static GIVEN: &str = r"(?:(?:\p{Lu}\.[\s-]*)+)?";
    // "2024", "2024a, b", "2023, 2024" or "1998/2024".
    static YEARS: LazyLock<String> = LazyLock::new(|| {
        format!(r"{YEAR}(?:\s*/\s*{YEAR})?(?:\s*(?:,|;|&|and)\s*(?:{YEAR}|[a-z]\b))*")
    });
    static AND: LazyLock<String> = LazyLock::new(|| {
        format!(r"(?:(?:,\s+{GIVEN}{NAME})*,?\s+(?:and|&)\s+{GIVEN}{NAME}|\s+et\s+al\.?)?")
    });
    static ITEM_RE: LazyLock<Regex> = LazyLock::new(|| {
        let (years, and) = (&*YEARS, &*AND);
        Regex::new(&format!(
            r"^\s*(?:(?:see(?:\s+also)?|e\.g\.|cf\.|also)[\s,]+)*({GIVEN}(?:{NAME}|{ORG_OR_NAME}){and}),?\s+({years})(?:\s*,\s*(?:pp?\.|ch\.|chapter)\s*[\d–-]+)?\s*$"
        ))
        .unwrap()
    });
    static ONLY_YEARS_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"^{}$", *YEARS)).unwrap());
    static ENDS_IN_YEAR_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"\p{{L}}.*\b{YEAR}$")).unwrap());
    static NARRATIVE_RE: LazyLock<Regex> = LazyLock::new(|| {
        let (years, and) = (&*YEARS, &*AND);
        Regex::new(&format!(
            r"\b({GIVEN}{NAME}{and})(?:['’]s?)?\s+\(({years})(?:\s*,\s*(?:pp?\.|ch\.|chapter)\s*[\d–-]+)?\)"
        ))
        .unwrap()
    });

    for line in lines {
        // The names, the years after them, and how the draft writes it all.
        let mut found: Vec<(Cited, String, String)> = Vec::new();
        for group in PAREN_RE.captures_iter(&line.text) {
            let mut names = None;
            for raw_item in group[1].split(';') {
                let written = raw_item.trim();
                if written.is_empty() || is_month_year(written) {
                    continue;
                }
                if let Some(c) = ITEM_RE.captures(written) {
                    names = Some(c[1].to_string());
                    found.push((Cited::new(&c[1]), c[2].to_string(), written.to_string()));
                } else if ONLY_YEARS_RE.is_match(written) {
                    // "Sharma, 2024a; 2024b". In "Sharma (2024a, b)" the names
                    // are outside, and that is read below.
                    if let Some(names) = &names {
                        let whole = format!("{names}, {written}");
                        found.push((Cited::new(names), written.to_string(), whole));
                    }
                } else if ENDS_IN_YEAR_RE.is_match(written)
                    && !line.unmatched.iter().any(|u| u == written)
                {
                    line.unmatched.push(written.to_string());
                }
            }
        }
        for c in NARRATIVE_RE.captures_iter(&line.text) {
            let mut cited = Cited::new(&c[1]);
            // "In India, Sharma and Rao (2024)" doesn't cite India.
            let listed = |name: &String| authors.iter().any(|a| a.first == *name);
            while cited.names.len() > 2 && !listed(&cited.names[0]) {
                cited.names.remove(0);
                cited.initial = None;
            }
            found.push((cited, c[2].to_string(), c[0].trim().to_string()));
        }
        for (cited, written_years, written) in found {
            let all = years(&written_years);
            for year in &all {
                let hit = year.iter().find_map(|y| cited.resolve(authors, y));
                // Of several years, say which one is missing.
                let written = match all.len() {
                    1 => written.clone(),
                    _ => format!("{} [{}]", written, year[0]),
                };
                match hit {
                    Some(n) if !line.cites.contains(&n) => line.cites.push(n),
                    Some(_) => {}
                    None if !line.unmatched.contains(&written) => line.unmatched.push(written),
                    None => {}
                }
            }
        }
        line.cites.sort_unstable();
    }
}
