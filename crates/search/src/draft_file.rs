//! Reads Word (.docx) and PDF drafts into lines, citations and references.
//! Files are size-limited and treated as untrusted.

use std::io::Read;

use flate2::read::DeflateDecoder;
use roxmltree::Document;

use crate::draft::{Draft, parse_draft, parse_draft_with_notes};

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
    let text = std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&owned))
        .map_err(|_| "the PDF could not be read".to_string())?
        .map_err(|e| format!("the PDF could not be read: {e}"))?;
    if text.trim().is_empty() {
        return Err("the PDF holds no readable text".into());
    }
    Ok(text)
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
