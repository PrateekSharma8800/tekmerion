use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;
use search::{MAX_DRAFT_BYTES, parse_draft, read_docx_draft, read_draft_bytes, read_pdf_draft};

/// Builds a minimal valid stored/deflated ZIP archive in memory.
fn build_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for &(name, data, deflate) in entries {
        let local_offset = out.len() as u32;
        let (method, payload): (u16, Vec<u8>) = if deflate {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).unwrap();
            (8, enc.finish().unwrap())
        } else {
            (0, data.to_vec())
        };
        let name_bytes = name.as_bytes();
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&local_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Builds a minimal single-page PDF containing the given text lines.
fn build_pdf(lines: &[&str]) -> Vec<u8> {
    let mut stream = String::from("BT /F1 12 Tf ");
    for (i, line) in lines.iter().enumerate() {
        let y = 700 - (i * 20);
        stream += &format!("1 0 0 1 50 {y} Tm ({line}) Tj ");
    }
    stream += "ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut table = String::from("xref\n0 6\n0000000000 65535 f \n");
    for (n, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", n + 1);
    }
    let start = out.len();
    out += &table;
    out += &format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF");
    out.into_bytes()
}

#[test]
fn reads_docx_draft_with_footnotes_and_refs() {
    let doc_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>AI tutors improve learning [1].</w:t></w:r></w:p>
    <w:p><w:r><w:t>Plain chatbots can harm exam scores [2].</w:t></w:r></w:p>
    <w:p><w:r><w:t>References</w:t></w:r></w:p>
    <w:p><w:r><w:t>[1] Kestin et al. (2025). https://doi.org/10.1038/s41598-025-97652-6</w:t></w:r></w:p>
    <w:p><w:r><w:t>[2] Bastani et al. (2025). https://doi.org/10.1073/pnas.2422633122</w:t></w:r></w:p>
  </w:body>
</w:document>"#;
    let footnotes_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:footnote w:type="separator"><w:p><w:r><w:t>---</w:t></w:r></w:p></w:footnote>
  <w:footnote w:id="1"><w:p><w:r><w:t>See also [1].</w:t></w:r></w:p></w:footnote>
</w:footnotes>"#;
    let docx = build_zip(&[
        ("word/document.xml", doc_xml, true),
        ("word/footnotes.xml", footnotes_xml, true),
    ]);
    let draft = read_draft_bytes(".docx", &docx).unwrap();
    assert_eq!(draft.lines.len(), 3);
    assert_eq!(draft.lines[0].cites, vec![1]);
    assert_eq!(draft.lines[1].cites, vec![2]);
    assert_eq!(draft.lines[2].cites, vec![1]);
    assert_eq!(draft.refs.len(), 2);
    assert_eq!(draft.refs[0].dois, vec!["10.1038/s41598-025-97652-6"]);
    assert_eq!(draft.refs[1].dois, vec!["10.1073/pnas.2422633122"]);
}

#[test]
fn reads_pdf_draft_with_numbered_refs() {
    let pdf = build_pdf(&[
        "AI tutors help students learn [1].",
        "References",
        "[1] Kestin et al. (2025). https://doi.org/10.1038/s41598-025-97652-6",
    ]);
    let draft = read_draft_bytes("pdf", &pdf).unwrap();
    assert_eq!(draft.lines.len(), 1);
    assert_eq!(draft.lines[0].cites, vec![1]);
    assert_eq!(draft.refs.len(), 1);
    assert_eq!(draft.refs[0].dois, vec!["10.1038/s41598-025-97652-6"]);
}

#[test]
fn reads_author_year_citations() {
    let text = "\
Plain chatbots can harm exam performance (Bastani, 2025). Wang and Fan (2025) found positive effects. Combined evidence is mixed (Bastani et al., 2025; Kestin, 2025).

References
Bastani et al. (2025). Generative AI without guardrails can harm learning. https://doi.org/10.1073/pnas.2422633122
Wang and Fan (2025). The effect of ChatGPT on students. https://doi.org/10.1057/s41599-025-04787-y
Kestin et al. (2025). AI tutoring outperforms active learning. https://doi.org/10.1038/s41598-025-97652-6";
    let draft = parse_draft(text);
    assert_eq!(draft.refs.len(), 3);
    assert_eq!(draft.lines.len(), 3);
    assert_eq!(draft.lines[0].cites, vec![1]);
    assert_eq!(draft.lines[1].cites, vec![2]);
    assert_eq!(draft.lines[2].cites, vec![1, 3]);
}

#[test]
fn rejects_oversized_empty_and_corrupt_files_with_clear_messages() {
    assert!(read_pdf_draft(&[]).unwrap_err().contains("empty"));
    assert!(read_docx_draft(b"not a zip").unwrap_err().contains("Word"));
    assert!(read_pdf_draft(b"not a pdf").unwrap_err().contains("PDF"));
    assert!(read_pdf_draft(b"%PDF-1.4 corrupt").is_err());
    assert!(
        read_draft_bytes("txt", b"hello")
            .unwrap_err()
            .contains("unsupported")
    );

    let big = vec![b'a'; MAX_DRAFT_BYTES + 1];
    assert!(read_pdf_draft(&big).unwrap_err().contains("too large"));
}

#[test]
fn author_year_never_guesses_and_tracks_unmatched() {
    let text = "\
Only Wang and Li (Wang and Li, 2025) is cited, plus an unknown paper (Smith, 2019), an ambiguous one (Wang, 2025), and a particle name (de Vries, 2020).

References
Wang and Fan (2025). First study. https://doi.org/10.1000/wf
Wang, Z. (2025). Second study. https://doi.org/10.1000/wz
de Vries, M. (2020). Third study. https://doi.org/10.1000/dv";
    let draft = parse_draft(text);
    assert_eq!(draft.lines[0].cites, vec![3]);
    assert!(
        draft.lines[0]
            .unmatched
            .iter()
            .any(|u| u.contains("Wang and Li"))
    );
    assert!(draft.lines[0].unmatched.iter().any(|u| u.contains("Smith")));
    assert!(
        draft.lines[0]
            .unmatched
            .iter()
            .any(|u| u.contains("Wang, 2025"))
    );
}

#[test]
fn docx_skips_deltext_reads_superscripts_and_isolates_footnotes() {
    let doc_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p>
      <w:r><w:t>Scores rose.</w:t></w:r>
      <w:del><w:r><w:delText>[1]</w:delText></w:r></w:del>
      <w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>2</w:t></w:r>
    </w:p>
    <w:p><w:r><w:t>References</w:t></w:r></w:p>
    <w:p><w:r><w:t>[1] Old study. https://doi.org/10.1000/old</w:t></w:r></w:p>
    <w:p><w:r><w:t>[2] New study. https://doi.org/10.1000/new</w:t></w:r></w:p>
  </w:body>
</w:document>"#;
    let footnotes_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:footnote w:id="1"><w:p><w:r><w:t>See also Wang, 10.1000/retracted [1].</w:t></w:r></w:p></w:footnote>
</w:footnotes>"#;
    let docx = build_zip(&[
        ("word/document.xml", doc_xml, true),
        ("word/footnotes.xml", footnotes_xml, true),
    ]);
    let draft = read_draft_bytes("docx", &docx).unwrap();
    assert_eq!(draft.lines[0].cites, vec![2]);
    assert_eq!(draft.refs.len(), 2);
    assert_eq!(draft.refs[1].dois, vec!["10.1000/new"]);
    assert_eq!(draft.lines[1].cites, vec![1]);
}

#[test]
fn wrapped_reference_with_year_on_second_line_stays_one_entry() {
    let text = "\
AI tutoring works (Kestin, 2025).

References
Kestin, G. (2025). AI tutoring outperforms
active learning. Scientific Reports, June 2025. https://doi.org/10.1038/s41598-025-97652-6";
    let draft = parse_draft(text);
    assert_eq!(draft.refs.len(), 1);
    assert_eq!(draft.refs[0].dois, vec!["10.1038/s41598-025-97652-6"]);
    assert_eq!(draft.lines[0].cites, vec![1]);
}

#[test]
fn wrapped_page_number_org_refs_and_unmatched_citations() {
    let text = "\
Tutors help (Kestin, 2025). Teachers matter (World Health Organization, 2020). It harms results.² Other notes (cited in Rao, 2018) and (Kestin 2025, 2026) stay unchecked, while (May 2020) is ignored.

References
Bastani, H. (2025). Generative AI. Journal of Statistical Software, 80(1), 1-
28. https://doi.org/10.1000/a
Kestin, G. (2025). Fourth. https://doi.org/10.1000/d
World Health Organization. (2020). Seventh. https://doi.org/10.1000/g";
    let draft = parse_draft(text);
    assert_eq!(draft.refs.len(), 3);
    assert_eq!(draft.refs[0].dois, vec!["10.1000/a"]);
    assert_eq!(draft.refs[1].dois, vec!["10.1000/d"]);
    assert_eq!(draft.refs[2].dois, vec!["10.1000/g"]);
    assert_eq!(draft.lines[0].cites, vec![2]);
    assert_eq!(draft.lines[1].cites, vec![3]);
    assert!(draft.lines[2].cites.is_empty());
    assert!(draft.lines[2].unmatched.iter().any(|u| u == "²"));
    assert!(
        draft.lines[3]
            .unmatched
            .iter()
            .any(|u| u.contains("Rao, 2018"))
    );
    assert!(
        draft.lines[3]
            .unmatched
            .iter()
            .any(|u| u.contains("Kestin 2025, 2026"))
    );
    assert!(
        !draft.lines[3]
            .unmatched
            .iter()
            .any(|u| u.contains("May 2020"))
    );
}

#[test]
fn numbered_list_with_long_wrapped_reference_stays_numbered() {
    let text = "\
Tutors help [1].

References
[1] Kestin, G., Miller, K., Klales, A.,
Milbourne, T.
and Ponti, G. AI tutoring outperforms
in-class
active learning: an RCT introducing a
novel
research-based design. Scientific
Reports, 2025.
https://doi.org/10.1000/a";
    let draft = parse_draft(text);
    assert_eq!(draft.refs.len(), 1);
    assert_eq!(draft.refs[0].n, 1);
    assert_eq!(draft.refs[0].dois, vec!["10.1000/a"]);
    assert_eq!(draft.lines[0].cites, vec![1]);
    assert!(draft.lines[0].unmatched.is_empty());
}

#[test]
fn wrapped_doi_in_author_year_list_stays_one_reference() {
    let text = "\
AI tutoring works (Kestin, 2025).

References
Kestin, G. (2025). AI tutoring outperforms active learning. https://doi.org/10.1038/s41598-
025-97652-6";
    let draft = parse_draft(text);
    assert_eq!(draft.refs.len(), 1);
    assert_eq!(draft.refs[0].dois, vec!["10.1038/s41598-025-97652-6"]);
    assert_eq!(draft.lines[0].cites, vec![1]);
}

#[test]
fn a_heading_above_a_numbered_list_changes_nothing() {
    let list = "[1] Kestin, G. (2025). Tutors. 10.1000/a\n[2] Bastani, H. (2025). AI. 10.1000/b";
    for heading in ["", "Books and papers\n", "Page 12\n\n"] {
        let draft = parse_draft(&format!("It helps [1, 2].\n\nReferences\n{heading}{list}"));
        assert_eq!(draft.lines[0].cites, vec![1, 2], "{heading:?}");
        assert_eq!(draft.refs.len(), 2);
    }
}

#[test]
fn a_doi_that_wraps_after_its_slash_is_whole() {
    let draft = parse_draft(
        "It hurts (Bastani, 2025).\n\nReferences\nBastani, H. (2025). AI. \
         https://doi.org/10.1073/\npnas.2422633122\nKestin, G. (2025). Tutors. 10.1000/a",
    );
    assert_eq!(draft.refs.len(), 2);
    assert_eq!(draft.refs[0].dois, vec!["10.1073/pnas.2422633122"]);
}
