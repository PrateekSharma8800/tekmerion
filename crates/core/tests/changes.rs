//! What a new version of a draft changed.

use tekmerion_core::{
    Kind, LinkedBy, NewClaim, NewLine, NewSource, Report, Review, State, Verdict, Words,
};

/// Papers as (title, DOI), and lines as (words, places of the papers).
fn draft(papers: &[(&str, Option<&str>)], lines: &[(&str, &[usize])]) -> Report {
    let mut report = Report::new("r".into(), Kind::Draft, "Mine", "now").unwrap();
    for (title, doi) in papers {
        let new = NewSource {
            title: title.to_string(),
            doi: doi.map(String::from),
            ..NewSource::default()
        };
        report.add_source(new).unwrap();
    }
    for (text, cites) in lines {
        let claims = cites.iter().map(|n| {
            let claim = NewClaim {
                source_id: report.sources[*n].id.clone(),
                text: text.to_string(),
                quote: "words".into(),
            };
            report.add_claim(claim, "now").unwrap().id
        });
        let line = NewLine {
            text: text.to_string(),
            claims: claims.collect(),
            rests_on: Vec::new(),
        };
        report.add_line(line, LinkedBy::Agent).unwrap();
    }
    report
}

const A: (&str, Option<&str>) = ("Ada (2020). Tests.", Some("10.1/a"));
const B: (&str, Option<&str>) = ("Bo (2021). Sleep.", None);
const C: (&str, Option<&str>) = ("Cy (2022). Naps.", Some("10.1/c"));

#[test]
fn new_numbers_for_the_same_papers_are_no_change() {
    let old = draft(
        &[A, B],
        &[("Tests help [1].", &[0]), ("Sleep helps (2).", &[1])],
    );
    // The list is in another order, and one title is written another way.
    let new = draft(
        &[("Bo (2021) — sleep", None), A],
        &[("Tests help [2].", &[1]), ("Sleep  helps¹.", &[0])],
    );
    let changes = new.changes_since(&old);
    assert!(changes.lines.is_empty(), "{changes:?}");
    assert!(changes.lines_gone.is_empty() && changes.sources_gone.is_empty());
    assert!(changes.sources_new.is_empty());
}

#[test]
fn shows_new_changed_and_missing_lines_and_papers() {
    let old = draft(
        &[A, B],
        &[
            ("Tests help students remember what they read [1].", &[0]),
            ("Sleep helps (2).", &[1]),
            ("Nobody knows why.", &[]),
        ],
    );
    let new = draft(
        &[A, C],
        &[
            ("Short naps help too [2].", &[1]),
            (
                "Tests help most students remember what they read [1, 2].",
                &[0, 1],
            ),
            ("Nobody knows why.", &[]),
        ],
    );
    let changes = new.changes_since(&old);
    let [naps, tests] = changes.lines.as_slice() else {
        panic!("{changes:?}");
    };
    assert_eq!((naps.line.as_str(), naps.words), ("l1", Words::New));
    assert_eq!((&naps.was, naps.state_before), (&None, None));
    assert_eq!((tests.line.as_str(), tests.words), ("l2", Words::Changed));
    assert_eq!(tests.was.as_deref(), Some("l1"));
    assert_eq!(tests.sources_new, ["s2"]);
    assert!(tests.sources_gone.is_empty());
    assert_eq!(changes.lines_gone[0].text, "Sleep helps (2).");
    assert_eq!(changes.lines_gone.len(), 1);
    assert_eq!(changes.sources_new, ["s2"]);
    assert_eq!(changes.sources_gone[0].text, B.0);
}

#[test]
fn shows_a_line_that_stands_differently_now() {
    let old = draft(&[A], &[("Tests help [1].", &[0]), ("Again [1].", &[0])]);
    let mut new = old.clone();
    let review = Review {
        verdict: Verdict::Supported,
        origin: None,
        disputed_by: Vec::new(),
    };
    new.set_review("c1", review).unwrap();
    let changes = new.changes_since(&old);
    assert_eq!(changes.lines.len(), 1);
    let line = &changes.lines[0];
    assert_eq!((line.line.as_str(), line.words), ("l1", Words::Same));
    assert_eq!(line.state_before, Some(State::NotChecked));
    assert_eq!(line.state, State::Stands);
}

#[test]
fn a_line_written_twice_is_two_lines() {
    let old = draft(&[], &[("It helps.", &[]), ("It helps.", &[])]);
    let new = draft(&[], &[("It helps.", &[])]);
    let changes = new.changes_since(&old);
    assert!(changes.lines.is_empty());
    assert_eq!(changes.lines_gone.len(), 1);
    assert_eq!(changes.lines_gone[0].id, "l2");
}

#[test]
fn years_and_numbers_in_a_line_are_words() {
    let old = draft(&[], &[("It grew (2019) by 5%.", &[])]);
    let new = draft(&[], &[("It grew (2021) by 5%.", &[])]);
    let changes = new.changes_since(&old);
    assert_eq!(changes.lines[0].words, Words::Changed);
    // Brackets that never close, and none at all.
    for odd in ["[", "(", "[1", "a [1 b", "]", ""] {
        let odd = format!("Odd {odd}");
        let one = draft(&[], &[(&odd, &[])]);
        assert!(one.changes_since(&one).lines.is_empty(), "{odd}");
    }
}

#[test]
fn the_longest_drafts_are_compared_quickly() {
    // No line is the same, and most pairs share many words, so each line is
    // compared with each.
    let write = |step: usize| -> Report {
        let lines: Vec<String> = (0..1_000)
            .map(|n| {
                (0..60)
                    .map(|w| format!("w{} ", (n * step + w * w) % 90))
                    .collect()
            })
            .collect();
        let lines: Vec<(String, &[usize])> = (0..)
            .zip(lines)
            .map(|(n, l)| (format!("{l} v{step} {n}"), &[][..]))
            .collect();
        let lines: Vec<(&str, &[usize])> = lines.iter().map(|(l, c)| (l.as_str(), *c)).collect();
        draft(&[], &lines)
    };
    let (old, new) = (write(7), write(11));
    let start = std::time::Instant::now();
    let changes = new.changes_since(&old);
    let took = start.elapsed();
    assert!(changes.lines.iter().all(|l| l.words != Words::Same));
    assert_eq!(changes.lines.len(), 1_000);
    assert!(took.as_secs() < 10, "{took:?}");
    println!("{took:?}");
}
