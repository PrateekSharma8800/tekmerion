//! Reads Word (.docx) and PDF drafts into lines, citations and references.
//! Files are size-limited and treated as untrusted.

use std::collections::HashMap;
use std::io::Read;
use std::sync::LazyLock;

use flate2::read::DeflateDecoder;
use regex::Regex;
use roxmltree::Document;

use crate::draft::{Draft, find_dois, parse_draft, parse_draft_with_notes};

/// Maximum accepted draft file size (10 MB).
pub const MAX_DRAFT_BYTES: usize = 10 * 1024 * 1024;
/// Maximum uncompressed size of any single XML part inside a .docx archive (20 MB).
const MAX_DOCX_XML_BYTES: usize = 20 * 1024 * 1024;
/// Maximum number of ZIP entries scanned in a .docx archive.
const MAX_ZIP_ENTRIES: usize = 1024;

pub fn read_draft_bytes(ext: &str, bytes: &[u8]) -> Result<Draft, String> {
    match ext
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase()
        .as_str()
    {
        "pdf" => read_pdf_draft(bytes),
        "docx" => read_docx_draft(bytes),
        other => Err(format!(
            "unsupported draft file type: .{other} (expected .pdf or .docx)"
        )),
    }
}

pub fn read_pdf_text(bytes: &[u8]) -> Result<String, String> {
    check_size(bytes)?;
    if !bytes.starts_with(b"%PDF") {
        return Err("the file is not a valid PDF".into());
    }
    let owned = bytes.to_vec();
    let pages =
        std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem_by_pages(&owned))
            .map_err(|_| "the PDF could not be read".to_string())?
            .map_err(|e| format!("the PDF could not be read: {e}"))?;
    let text = if pages.is_empty() {
        let fallback = bytes.to_vec();
        std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&fallback))
            .map_err(|_| "the PDF could not be read".to_string())?
            .map_err(|e| format!("the PDF could not be read: {e}"))?
    } else {
        strip_page_furniture(&pages)
    };
    if text.trim().is_empty() {
        return Err("the PDF holds no readable text".into());
    }
    if text.split_whitespace().count() >= 20 && text_quality(&text) < 0.25 {
        return Err(
            "the PDF text looks garbled (broken font encoding); paste the text instead".into(),
        );
    }
    Ok(text)
}

/// Share (0..=1) of whitespace tokens that look like real words.
/// Adapted from Team Outliers' `ResearchOS` (`pdf/layout.py`) to flag PDFs
/// whose embedded fonts lack a valid Unicode mapping.
pub fn text_quality(text: &str) -> f32 {
    let mut total = 0u32;
    let mut good = 0u32;
    for tok in text.split_whitespace() {
        total += 1;
        let len = tok.chars().count();
        let letters = tok.chars().filter(|c| c.is_alphabetic()).count();
        let has_vowel = tok.chars().any(|c| {
            matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
                || ('\u{0900}'..='\u{097F}').contains(&c)
        });
        let has_word = letters >= 2 && letters * 10 >= len * 7 && has_vowel;
        if has_word {
            good += 1;
        }
    }
    if total == 0 {
        0.0
    } else {
        good as f32 / total as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageNumKind {
    Bare,
    PageWord,
    OfTotal(u32),
    PageOfTotal(u32),
}

/// One row of a page, and whether an empty row stood before it.
struct Row<'a> {
    text: &'a str,
    gap: bool,
}

fn page_rows(page: &str) -> Vec<Row<'_>> {
    let mut gap = false;
    let mut rows = Vec::new();
    for text in page.lines().map(str::trim) {
        if text.is_empty() {
            gap = true;
        } else {
            rows.push(Row { text, gap });
            gap = false;
        }
    }
    rows
}

/// Removes repeated running headers/footers and ascending page numbers from the
/// top or bottom edges of extracted PDF pages. The empty rows within a page stay,
/// because they keep headings and paragraphs apart. A sentence that goes on over
/// a page break stays one line.
fn strip_page_furniture(pages: &[String]) -> String {
    let mut rows: Vec<Vec<Row>> = pages.iter().map(|p| page_rows(p)).collect();

    // Check up to two consecutive rows at each edge (e.g. a running header and
    // a page number stacked together, even when the header is kept on a 2-page PDF).
    for _ in 0..2 {
        let mut drop_top = vec![false; rows.len()];
        let mut drop_bot = vec![false; rows.len()];

        if rows.len() >= 3 {
            mark_repeated(&rows, true, &mut drop_top);
            mark_repeated(&rows, false, &mut drop_bot);
        }
        mark_page_numbers(&rows, true, 0, &mut drop_top);
        mark_page_numbers(&rows, false, 0, &mut drop_bot);

        let mut removed = false;
        for (i, page) in rows.iter_mut().enumerate() {
            if drop_top[i] && !page.is_empty() {
                page.remove(0);
                removed = true;
            }
            if drop_bot[i] && !page.is_empty() {
                page.pop();
                removed = true;
            }
        }
        if !removed {
            break;
        }
    }

    // Some PDF writers emit the header and page number together before the body;
    // when a 2-page PDF keeps its header at row 0, still drop an ascending page
    // number right behind it at row 1 (or right before a kept footer at len - 2).
    for top in [true, false] {
        let mut drop_inner = vec![false; rows.len()];
        mark_page_numbers(&rows, top, 1, &mut drop_inner);
        for (i, page) in rows.iter_mut().enumerate() {
            if drop_inner[i] && page.len() >= 3 {
                let idx = if top { 1 } else { page.len() - 2 };
                let gap = page.remove(idx).gap;
                page[idx].gap |= gap;
            }
        }
    }

    let mut text = String::new();
    for page in rows {
        for (i, row) in page.iter().enumerate() {
            let cont = i == 0 && goes_on(&text, row.text);
            let dehyphen = cont
                && row.text.starts_with(|c: char| c.is_lowercase())
                && text.ends_with('-')
                && text[..text.len() - 1]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphabetic);
            if dehyphen {
                // Rejoin a word split across a page break (matching quote::plain).
                text.pop();
                text.push_str(row.text);
                continue;
            }
            let apart = if i == 0 { !cont } else { row.gap };
            if !text.is_empty() {
                text.push_str(if apart { "\n\n" } else { "\n" });
            }
            text.push_str(row.text);
        }
    }
    text
}

/// Whether the first row of a page goes on with the sentence of the page before.
fn goes_on(before: &str, row: &str) -> bool {
    if before.is_empty() || before.ends_with(['.', '!', '?', ':']) {
        return false;
    }
    if row.starts_with(|c: char| c.is_lowercase() || c == '(' || c == '[') {
        return true;
    }
    let last_word = before
        .split_whitespace()
        .next_back()
        .unwrap_or("")
        .to_ascii_lowercase();
    let connector = before.ends_with(['-', '–', ','])
        || matches!(
            last_word.as_str(),
            "of" | "in"
                | "by"
                | "to"
                | "for"
                | "with"
                | "and"
                | "or"
                | "the"
                | "a"
                | "an"
                | "from"
                | "as"
                | "using"
        );
    if !connector {
        return false;
    }
    if row.starts_with(|c: char| c.is_ascii_digit()) {
        return true;
    }
    let first = row.split_whitespace().next().unwrap_or("");
    let letters: Vec<char> = first.chars().take_while(|c| c.is_alphabetic()).collect();
    letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase())
}

fn mark_repeated(rows: &[Vec<Row>], top: bool, drop: &mut [bool]) {
    let keys: Vec<Option<String>> = rows
        .iter()
        .map(|p| {
            let edge = if top { p.first() } else { p.last() }?;
            header_key(edge.text)
        })
        .collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for key in keys.iter().flatten() {
        *counts.entry(key.as_str()).or_insert(0) += 1;
    }
    for (i, key) in keys.iter().enumerate() {
        if let Some(k) = key
            && counts.get(k.as_str()).copied().unwrap_or(0) >= 3
        {
            drop[i] = true;
        }
    }
}

/// Marks ascending page numbers at the top or bottom edge of consecutive pages.
/// Skipped or image-only pages break `n ± 1` adjacency intentionally so real
/// numbers (such as list indices or table values) are never stripped by mistake.
fn mark_page_numbers(rows: &[Vec<Row>], top: bool, offset: usize, drop: &mut [bool]) {
    let nums: Vec<Option<(u32, PageNumKind)>> = rows
        .iter()
        .map(|p| {
            if offset > 0 && p.len() < 3 {
                return None;
            }
            let edge = if top {
                p.get(offset)
            } else {
                p.len().checked_sub(1 + offset).and_then(|i| p.get(i))
            }?;
            if is_protected(edge.text) {
                return None;
            }
            parse_page_number(edge.text)
        })
        .collect();
    for i in 0..nums.len() {
        let Some((n, kind)) = nums[i] else {
            continue;
        };
        let prev_ok = i > 0 && n > 1 && nums[i - 1].is_some_and(|(p, pk)| pk == kind && p == n - 1);
        let next_ok =
            i + 1 < nums.len() && nums[i + 1].is_some_and(|(nx, nk)| nk == kind && nx == n + 1);
        if prev_ok || next_ok {
            drop[i] = true;
        }
    }
}

fn header_key(row: &str) -> Option<String> {
    if is_protected(row) || row.chars().count() > 120 {
        return None;
    }
    let mut out = String::with_capacity(row.len());
    let mut in_space = false;
    let mut in_digits = false;
    for c in row.chars() {
        if c.is_whitespace() {
            in_digits = false;
            if !out.is_empty() && !in_space {
                out.push(' ');
                in_space = true;
            }
        } else if c.is_ascii_digit() {
            in_space = false;
            if !in_digits {
                out.push('#');
                in_digits = true;
            }
        } else {
            in_space = false;
            in_digits = false;
            match c {
                '–' | '—' | '\u{2010}' | '\u{2011}' => out.push('-'),
                _ => out.extend(c.to_lowercase()),
            }
        }
    }
    let key = out.trim().to_string();
    key.chars().any(char::is_alphabetic).then_some(key)
}

fn parse_page_number(row: &str) -> Option<(u32, PageNumKind)> {
    static BARE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:[-–—]\s*)?(\d{1,5})(?:\s*[-–—])?$").unwrap());
    static PAGE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^page\s+(\d{1,5})$").unwrap());
    static PAGE_OF_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^page\s+(\d{1,5})\s*(?:of|/)\s*(\d{1,5})$").unwrap());
    static OF_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(\d{1,5})\s*(?:of|/)\s*(\d{1,5})$").unwrap());

    let trimmed = row.trim();
    if let Some(c) = PAGE_OF_RE.captures(trimmed) {
        let n: u32 = c[1].parse().ok()?;
        let m: u32 = c[2].parse().ok()?;
        return (n >= 1 && n <= m).then_some((n, PageNumKind::PageOfTotal(m)));
    }
    if let Some(c) = OF_RE.captures(trimmed) {
        let n: u32 = c[1].parse().ok()?;
        let m: u32 = c[2].parse().ok()?;
        return (n >= 1 && n <= m).then_some((n, PageNumKind::OfTotal(m)));
    }
    if let Some(c) = PAGE_RE.captures(trimmed) {
        let n: u32 = c[1].parse().ok()?;
        return (n >= 1).then_some((n, PageNumKind::PageWord));
    }
    if let Some(c) = BARE_RE.captures(trimmed) {
        let n: u32 = c[1].parse().ok()?;
        return (n >= 1).then_some((n, PageNumKind::Bare));
    }
    None
}

/// Rows that hold a citation, a DOI, or the start of a reference are never
/// stripped as page furniture.
fn is_protected(row: &str) -> bool {
    static REF_START_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:[-•*]\s+)?(?:\[\d{1,4}\]|\(\d{1,4}\)|\d{1,4}[.)])(?:\s|$)").unwrap()
    });
    static SQ_CITE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[\s*\d{1,3}(?:\s*[,;–—-]\s*\d{1,3})*\s*\]").unwrap());
    static PAREN_NUM_CITE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\(\s*\d{1,3}(?:\s*[,;–—-]\s*\d{1,3})*\s*\)").unwrap());
    static AY_PAREN_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\([^()]*\p{L}[^()]*\b(?:19|20)\d{2}[a-z]?\b[^()]*\)").unwrap()
    });
    static AY_NARR_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b\p{Lu}[\p{L}'’-]+(?:\s+et\s+al\.)?\s+\((?:19|20)\d{2}[a-z]?\)").unwrap()
    });
    static SUP_CITE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?:\p{L}|[.,;:)”"’])[⁰¹²³⁴⁵⁶⁷⁸⁹]"#).unwrap());

    !find_dois(row).is_empty()
        || REF_START_RE.is_match(row)
        || SQ_CITE_RE.is_match(row)
        || PAREN_NUM_CITE_RE.is_match(row)
        || AY_PAREN_RE.is_match(row)
        || AY_NARR_RE.is_match(row)
        || SUP_CITE_RE.is_match(row)
}

pub fn read_pdf_draft(bytes: &[u8]) -> Result<Draft, String> {
    Ok(parse_draft(&read_pdf_text(bytes)?))
}

pub fn read_docx_draft(bytes: &[u8]) -> Result<Draft, String> {
    check_size(bytes)?;
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err("the file is not a valid Word (.docx) document".into());
    }
    let doc_xml = read_zip_entry(bytes, "word/document.xml")?
        .ok_or_else(|| "the Word document is missing word/document.xml".to_string())?;
    let doc_text = extract_word_xml(&doc_xml, false)?;
    let mut notes = Vec::new();
    for extra in ["word/footnotes.xml", "word/endnotes.xml"] {
        if let Some(xml) = read_zip_entry(bytes, extra)? {
            let note = extract_word_xml(&xml, true)?;
            if !note.trim().is_empty() {
                notes.push(note);
            }
        }
    }
    if doc_text.trim().is_empty() && notes.is_empty() {
        return Err("the Word document holds no readable text".into());
    }
    Ok(parse_draft_with_notes(&doc_text, &notes))
}

fn check_size(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() {
        return Err("the file is empty".into());
    }
    if bytes.len() > MAX_DRAFT_BYTES {
        return Err(format!(
            "the file is too large ({} bytes; limit is {} bytes)",
            bytes.len(),
            MAX_DRAFT_BYTES
        ));
    }
    Ok(())
}

fn to_superscript(s: &str) -> String {
    const SUPER: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    s.chars()
        .map(|c| match c {
            '0'..='9' => SUPER[(c as u8 - b'0') as usize],
            '-' | '–' => '⁻',
            _ => c,
        })
        .collect()
}

fn is_superscript_run(run: roxmltree::Node<'_, '_>) -> bool {
    run.children()
        .find(|c| c.tag_name().name() == "rPr")
        .and_then(|rpr| rpr.children().find(|c| c.tag_name().name() == "vertAlign"))
        .and_then(|va| va.attributes().find(|a| a.name() == "val"))
        .is_some_and(|a| a.value() == "superscript")
}

/// Extracts paragraph text from WordprocessingML XML.
/// `<w:footnoteReference>` and `<w:endnoteReference>` markers are intentionally
/// ignored so footnote numbers are never misread as inline superscript citations;
/// `word/footnotes.xml` and `word/endnotes.xml` are parsed separately afterwards.
fn extract_word_xml(xml_bytes: &[u8], skip_separators: bool) -> Result<String, String> {
    let xml = std::str::from_utf8(xml_bytes)
        .map_err(|_| "the Word document XML is not valid UTF-8".to_string())?;
    let doc = Document::parse(xml)
        .map_err(|e| format!("the Word document XML could not be parsed: {e}"))?;

    let mut paragraphs = Vec::new();
    for node in doc.descendants() {
        if node.tag_name().name() != "p" {
            continue;
        }
        if node.ancestors().any(|a| a.tag_name().name() == "Fallback") {
            continue;
        }
        if skip_separators
            && node.ancestors().any(|a| {
                matches!(a.tag_name().name(), "footnote" | "endnote")
                    && a.attributes()
                        .find(|attr| attr.name() == "type")
                        .is_some_and(|attr| {
                            matches!(attr.value(), "separator" | "continuationSeparator")
                        })
            })
        {
            continue;
        }
        let mut line = String::new();
        for child in node.descendants() {
            // Skip content inside nested paragraphs (e.g. text boxes) so it is only read once.
            if child.ancestors().find(|a| a.tag_name().name() == "p") != Some(node) {
                continue;
            }
            if child.tag_name().name() == "r" {
                let sup = is_superscript_run(child);
                for elem in child.children() {
                    match elem.tag_name().name() {
                        "t" => {
                            if let Some(t) = elem.text() {
                                if sup {
                                    line.push_str(&to_superscript(t));
                                } else {
                                    line.push_str(t);
                                }
                            }
                        }
                        "tab" => line.push(' '),
                        "br" | "cr" => line.push('\n'),
                        _ => {}
                    }
                }
            }
        }
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            paragraphs.push(trimmed.to_string());
        }
    }
    Ok(paragraphs.join("\n"))
}

fn read_u16_le(b: &[u8], at: usize) -> Option<u16> {
    let slice: [u8; 2] = b.get(at..at + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

fn read_u32_le(b: &[u8], at: usize) -> Option<u32> {
    let slice: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

/// Reads a single entry from a ZIP archive via its End-of-Central-Directory record,
/// enforcing `MAX_DOCX_XML_BYTES` so compressed payloads cannot exhaust memory.
fn read_zip_entry(bytes: &[u8], target: &str) -> Result<Option<Vec<u8>>, String> {
    let min_eocd = 22usize;
    if bytes.len() < min_eocd {
        return Err("the Word document is truncated".into());
    }
    let search_start = bytes.len().saturating_sub(min_eocd + u16::MAX as usize);
    let eocd_pos = (search_start..=bytes.len() - min_eocd)
        .rev()
        .find(|&i| bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or_else(|| "the Word document ZIP directory could not be found".to_string())?;

    let entry_count = read_u16_le(bytes, eocd_pos + 10)
        .ok_or_else(|| "the Word document ZIP header is invalid".to_string())?
        as usize;
    if entry_count > MAX_ZIP_ENTRIES {
        return Err("the Word document has too many entries".into());
    }
    let cd_size = read_u32_le(bytes, eocd_pos + 12)
        .ok_or_else(|| "the Word document ZIP header is invalid".to_string())?
        as usize;
    let cd_offset = read_u32_le(bytes, eocd_pos + 16)
        .ok_or_else(|| "the Word document ZIP header is invalid".to_string())?
        as usize;
    if cd_offset.saturating_add(cd_size) > bytes.len() {
        return Err("the Word document ZIP directory is out of bounds".into());
    }

    let mut pos = cd_offset;
    for _ in 0..entry_count {
        if pos + 46 > bytes.len() || bytes[pos..pos + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return Err("the Word document ZIP entry is malformed".into());
        }
        let method = read_u16_le(bytes, pos + 10).unwrap_or(u16::MAX);
        let comp_size = read_u32_le(bytes, pos + 20).unwrap_or(0) as usize;
        let uncomp_size = read_u32_le(bytes, pos + 24).unwrap_or(0) as usize;
        let name_len = read_u16_le(bytes, pos + 28).unwrap_or(0) as usize;
        let extra_len = read_u16_le(bytes, pos + 30).unwrap_or(0) as usize;
        let comment_len = read_u16_le(bytes, pos + 32).unwrap_or(0) as usize;
        let local_offset = read_u32_le(bytes, pos + 42).unwrap_or(0) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > bytes.len() {
            return Err("the Word document ZIP entry name is out of bounds".into());
        }
        let name = std::str::from_utf8(&bytes[name_start..name_end]).unwrap_or("");
        if name == target {
            if uncomp_size > MAX_DOCX_XML_BYTES {
                return Err("the Word document XML part is too large".into());
            }
            if local_offset + 30 > bytes.len()
                || bytes[local_offset..local_offset + 4] != [0x50, 0x4b, 0x03, 0x04]
            {
                return Err("the Word document local file header is invalid".into());
            }
            let l_name_len = read_u16_le(bytes, local_offset + 26).unwrap_or(0) as usize;
            let l_extra_len = read_u16_le(bytes, local_offset + 28).unwrap_or(0) as usize;
            let data_start = local_offset + 30 + l_name_len + l_extra_len;
            let data_end = data_start.saturating_add(comp_size);
            if data_end > bytes.len() {
                return Err("the Word document entry data is truncated".into());
            }
            let compressed = &bytes[data_start..data_end];
            return match method {
                0 => {
                    if compressed.len() > MAX_DOCX_XML_BYTES {
                        return Err("the Word document XML part is too large".into());
                    }
                    Ok(Some(compressed.to_vec()))
                }
                8 => {
                    let mut out = Vec::new();
                    DeflateDecoder::new(compressed)
                        .take(MAX_DOCX_XML_BYTES as u64 + 1)
                        .read_to_end(&mut out)
                        .map_err(|e| format!("the Word document could not be decompressed: {e}"))?;
                    if out.len() > MAX_DOCX_XML_BYTES {
                        return Err("the Word document XML part exceeds size limit".into());
                    }
                    Ok(Some(out))
                }
                _ => Err("the Word document uses an unsupported compression method".into()),
            };
        }
        pos = next_pos;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::strip_page_furniture;

    #[test]
    fn the_empty_rows_within_a_page_stay() {
        let pages = [
            "A Study\n\n2 Methods\n\nWe asked 40 students\nin two groups.\n\n1",
            "A Study\n\n3 Results\n\nScores went up in\n\n2",
            "A Study\n\nboth groups [1].\n\n4 Limits\n\nIt was small.\n\n3",
        ]
        .map(String::from);
        assert_eq!(
            strip_page_furniture(&pages),
            "2 Methods\n\nWe asked 40 students\nin two groups.\n\n\
             3 Results\n\nScores went up in\nboth groups [1].\n\n\
             4 Limits\n\nIt was small."
        );
    }
}
