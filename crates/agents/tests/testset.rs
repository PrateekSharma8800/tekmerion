//! The marked test set (#30).

use std::collections::BTreeSet;

use agents::*;
use tekmerion_core::{Kind, NewClaim, NewLine, NewSource, Report, Review, Verdict};

const DRAFTS: &str = "# Set
## Draft 1: One
L1. A thing [1].
L2. So another [1][2].
L3. Advice.

References

[1] Ay (2001). First. https://doi.org/10.1000/a
[2] Bee (2002). Second. https://arxiv.org/abs/1
";

fn set(places: &[usize]) -> BTreeSet<usize> {
    places.iter().copied().collect()
}

#[test]
fn drafts_are_read_with_their_lines_and_references() {
    let drafts = read_drafts(DRAFTS).unwrap();
    let draft = &drafts[0];
    assert_eq!((draft.number, draft.title.as_str()), (1, "One"));
    assert_eq!(draft.lines.len(), 3);
    assert_eq!(draft.lines[1].cites, [0, 1]);
    assert!(draft.lines[2].cites.is_empty());
    assert_eq!(draft.references[0].doi.as_deref(), Some("10.1000/a"));
    assert_eq!(draft.references[1].doi, None);
    assert_eq!(
        draft.references[1].url.as_deref(),
        Some("https://arxiv.org/abs/1")
    );
}

#[test]
fn a_draft_that_cites_a_missing_reference_is_refused() {
    let bad = "## Draft 1: One\nL1. A thing [2].\nReferences\n[1] Ay. https://x.test\n";
    assert!(read_drafts(bad).is_err());
}

fn marks(sheets: &[&str]) -> Result<std::collections::HashMap<(u32, usize), Answer>, String> {
    let drafts = read_drafts(DRAFTS).unwrap();
    let mut answers = Default::default();
    for sheet in sheets {
        read_answers(sheet, &drafts, &mut answers)?;
    }
    Ok(answers)
}

#[test]
fn grouped_citations_and_a_second_row_are_read() {
    let text = "## Draft 1: One\nL1. A thing [1, 2] [sic]\nthat goes on [3-4].\n\n\
                L2. More [1–3].\n\nReferences\n\n[1] A. https://x.test/1\n\
                [2] B. https://x.test/2\n[3] C. https://x.test/3\n[4] D. https://x.test/4\n";
    let lines = &read_drafts(text).unwrap()[0].lines;
    assert_eq!(lines[0].cites, [0, 1, 2, 3]);
    assert_eq!(lines[1].cites, [0, 1, 2]);
    for bad in [
        "L1. See [1; 2].",
        "L1. See [p. 4].",
        "L1. See [1",
        "L1. A.\n\nloose words",
    ] {
        let text = format!("## Draft 1: One\n{bad}\nReferences\n[1] A. https://x.test\n");
        assert!(read_drafts(&text).is_err(), "{bad}");
    }
}

#[test]
fn only_fully_answered_lines_are_read_in_either_order() {
    let sheet = "### D1 L1\nBacked by: 1\nRests on lines: -\n\
                 ### D1 L2\nRests on lines: L1\nBacked by: 1, 2\n\
                 ### D1 L3\nBacked by: \nRests on lines: L2\n";
    let answers = marks(&[sheet]).unwrap();
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[&(1, 1)].backed, set(&[0, 1]));
    assert_eq!(answers[&(1, 1)].rests_on, set(&[0]));
}

#[test]
fn a_mark_the_draft_cannot_have_is_refused() {
    let one = |line: usize, backed: &str, rests: &str| {
        format!("### D1 L{line}\nBacked by: {backed}\nRests on lines: {rests}\n")
    };
    for bad in [
        one(1, "1 (2 is too weak)", "-"),
        one(1, "9", "-"),
        one(1, "0", "-"),
        one(1, "yes", "-"),
        one(1, "L1", "-"),
        one(1, "1", "L7"),
        one(2, "1", "L2"),
        one(9, "1", "-"),
        one(1, "1", "-") + "Backed by: 2\n",
    ] {
        let why = marks(&[&bad]).unwrap_err();
        assert!(why.starts_with("D1 L"), "{why}");
    }
    // The same line in two files.
    let sheet = one(1, "1", "-");
    assert!(marks(&[&sheet, &sheet]).is_err());
}

#[test]
fn links_are_counted_and_an_unopened_paper_is_left_out() {
    let mut report = Report::new("r".into(), Kind::Draft, "t", "now").unwrap();
    let source = |report: &mut Report, title: &str| {
        let new = NewSource {
            title: title.into(),
            ..NewSource::default()
        };
        report.add_source(new).unwrap().id
    };
    let (a, b) = (source(&mut report, "a"), source(&mut report, "b"));
    let claim = |report: &mut Report, source_id: &str, verdict| {
        let new = NewClaim {
            source_id: source_id.into(),
            text: "t".into(),
            quote: "q".into(),
        };
        let id = report.add_claim(new, "now").unwrap().id;
        let review = Review {
            verdict,
            origin: None,
            disputed_by: Vec::new(),
        };
        report.set_review(&id, review).unwrap();
        id
    };
    let backed = claim(&mut report, &a, Verdict::Supported);
    let closed = claim(&mut report, &b, Verdict::CouldNotOpen);
    let line = |report: &mut Report, claims: Vec<String>, rests_on: Vec<String>| {
        let new = NewLine {
            text: "l".into(),
            claims,
            rests_on,
        };
        report
            .add_line(new, tekmerion_core::LinkedBy::Agent)
            .unwrap()
            .id
    };
    let first = line(&mut report, vec![backed, closed], Vec::new());
    line(&mut report, Vec::new(), vec![first]);
    let answers = [
        Answer {
            backed: set(&[0, 1]),
            rests_on: set(&[]),
        },
        Answer {
            backed: set(&[]),
            rests_on: set(&[0]),
        },
    ];
    let paper = |n: u32| Reference {
        title: n.to_string(),
        url: Some(format!("https://x.test/{n}")),
        ..Reference::default()
    };
    // The third entry is the first paper listed again.
    let mut answers = answers;
    answers[0].backed = set(&[1, 2]);
    let result = compare(&report, &[paper(1), paper(2), paper(1)], &answers);
    let one = Tally {
        tool: 1,
        person: 1,
        both: 1,
    };
    assert_eq!(result.backed, one);
    assert_eq!(result.rests_on, one);
    assert_eq!(result.unopened, 1);
    assert_eq!(Tally::default().precision(), None);
}

#[test]
fn an_abstract_is_put_back_in_order() {
    let work = serde_json::json!({ "abstract_inverted_index": { "tests": [1], "Practice": [0], "help": [2] } });
    assert_eq!(abstract_of(&work).as_deref(), Some("Practice tests help"));
    assert_eq!(abstract_of(&serde_json::json!({})), None);
}

#[test]
fn a_filled_copy_of_the_committed_sheet_is_read_whole() {
    let drafts = read_drafts(include_str!("../../../testset/drafts/d01-05.md")).unwrap();
    let filled = include_str!("../../../testset/sheet-01-05.md")
        .lines()
        .map(|row| match row.trim_end() {
            "Backed by:" => "Backed by: -",
            "Rests on lines:" => "Rests on lines: -",
            other => other,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut answers = Default::default();
    read_answers(&filled, &drafts, &mut answers).unwrap();
    let lines: usize = drafts.iter().map(|d| d.lines.len()).sum();
    assert_eq!((answers.len(), lines), (29, 29));
}

#[test]
fn drafts_6_to_13_and_empty_sheet_parse_cleanly() {
    let text = include_str!("../../../testset/drafts/d06-13.md");
    let drafts = read_drafts(text).unwrap();
    let numbers: Vec<u32> = drafts.iter().map(|d| d.number).collect();
    assert_eq!(numbers, vec![6, 7, 8, 9, 10, 11, 12, 13]);

    let sheet = include_str!("../../../testset/sheet-06-13.md");
    let mut answers = Default::default();
    read_answers(sheet, &drafts, &mut answers).unwrap();
}
