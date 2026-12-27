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

#[test]
fn inserting_at_the_top_is_not_a_move() {
    let old = draft(
        &[],
        &[("Line one.", &[]), ("Line two.", &[]), ("Line three.", &[])],
    );
    let new = draft(
        &[],
        &[
            ("Brand new intro.", &[]),
            ("Line one.", &[]),
            ("Line two.", &[]),
            ("Line three.", &[]),
        ],
    );
    let changes = new.changes_since(&old);
    assert_eq!(changes.lines.len(), 1);
    assert_eq!(changes.lines[0].line, "l1");
    assert_eq!(changes.lines[0].words, Words::New);
    assert!(!changes.lines[0].moved);
}

#[test]
fn moving_one_line_marks_only_that_line() {
    let old = draft(
        &[],
        &[
            ("Alpha line.", &[]),
            ("Beta line.", &[]),
            ("Gamma line.", &[]),
            ("Delta line.", &[]),
        ],
    );
    let new = draft(
        &[],
        &[
            ("Delta line.", &[]),
            ("Alpha line.", &[]),
            ("Beta line.", &[]),
            ("Gamma line.", &[]),
        ],
    );
    let changes = new.changes_since(&old);
    assert_eq!(changes.lines.len(), 1, "{changes:?}");
    let c = &changes.lines[0];
    assert_eq!(c.line, "l1");
    assert_eq!(c.was.as_deref(), Some("l4"));
    assert_eq!(c.words, Words::Same);
    assert!(c.moved);
    assert!(changes.lines_gone.is_empty());
}

#[test]
fn swapping_two_lines_names_only_one_move() {
    let old = draft(
        &[],
        &[
            ("Alpha line.", &[]),
            ("Beta line.", &[]),
            ("Gamma line.", &[]),
            ("Delta line.", &[]),
        ],
    );
    let new = draft(
        &[],
        &[
            ("Alpha line.", &[]),
            ("Gamma line.", &[]),
            ("Beta line.", &[]),
            ("Delta line.", &[]),
        ],
    );
    let changes = new.changes_since(&old);
    let moved: Vec<_> = changes.lines.iter().filter(|l| l.moved).collect();
    assert_eq!(moved.len(), 1, "{changes:?}");
    assert_eq!(moved[0].words, Words::Same);
    assert!(changes.lines_gone.is_empty());
}

#[test]
fn pairs_line_standing_between_the_same_neighbours() {
    let old = draft(
        &[],
        &[
            ("Introductory sentence stays identical.", &[]),
            ("Sleep helps memory consolidation.", &[]),
            ("Closing sentence stays identical.", &[]),
        ],
    );
    let new = draft(
        &[],
        &[
            ("Introductory sentence stays identical.", &[]),
            ("Overnight rest substantially strengthens recall.", &[]),
            ("Closing sentence stays identical.", &[]),
        ],
    );
    let changes = new.changes_since(&old);
    assert_eq!(changes.lines.len(), 1, "{changes:?}");
    assert_eq!(changes.lines[0].line, "l2");
    assert_eq!(changes.lines[0].was.as_deref(), Some("l2"));
    assert_eq!(changes.lines[0].words, Words::Changed);
    assert!(!changes.lines[0].moved);
    assert!(changes.lines_gone.is_empty());
}

#[test]
fn pairs_line_sharing_most_of_its_rarer_words() {
    // Filler words push plain Dice under 60%, but 4 of 5 rarer words match.
    let old = draft(
        &[],
        &[
            (
                "The study notes that introductory physics exam scores improve with tutoring.",
                &[],
            ),
            (
                "The study notes that biology lab attendance dropped in spring.",
                &[],
            ),
            (
                "The study notes that chemistry quizzes stayed flat overall.",
                &[],
            ),
        ],
    );
    let new = draft(
        &[],
        &[
            (
                "The study notes that chemistry quizzes stayed flat overall.",
                &[],
            ),
            (
                "In a new and much larger cohort, introductory physics exam scores appear to rise with tutoring.",
                &[],
            ),
            (
                "The study notes that biology lab attendance dropped in spring.",
                &[],
            ),
        ],
    );
    let changes = new.changes_since(&old);
    let paired = changes
        .lines
        .iter()
        .find(|l| l.line == "l2")
        .expect("rewritten line should be reported");
    assert_eq!(paired.words, Words::Changed, "{changes:?}");
    assert_eq!(paired.was.as_deref(), Some("l1"), "{changes:?}");
    assert!(changes.lines_gone.is_empty(), "{changes:?}");
}

#[test]
fn unclear_lines_stay_new_and_gone() {
    let old = draft(
        &[],
        &[
            ("AI tutoring improved scores.", &[]),
            ("Middle anchor stays unchanged.", &[]),
            ("Ending anchor stays unchanged.", &[]),
        ],
    );
    let new = draft(
        &[],
        &[
            (
                "AI tutoring is very expensive and hard to scale for rural districts in India.",
                &[],
            ),
            ("Middle anchor stays unchanged.", &[]),
            ("Ending anchor stays unchanged.", &[]),
        ],
    );
    let changes = new.changes_since(&old);
    assert_eq!(changes.lines.len(), 1);
    assert_eq!(changes.lines[0].words, Words::New);
    assert_eq!(changes.lines[0].was, None);
    assert_eq!(changes.lines_gone.len(), 1);
    assert_eq!(changes.lines_gone[0].id, "l1");
}

#[test]
fn two_thousand_lines_are_compared_under_one_second() {
    let make = |moved_and_edited: bool| -> Report {
        let mut texts: Vec<String> = (0..2_000)
            .map(|i| {
                format!(
                    "The study reports outcome term{i} measure{} across cohort group{}.",
                    i % 200,
                    i % 150
                )
            })
            .collect();
        if moved_and_edited {
            texts[10] = "The study revises outcome term10 measure10 with extra detail for group10."
                .to_string();
            let moved = texts.remove(1_990);
            texts.insert(5, moved);
        }
        let refs: Vec<(&str, &[usize])> = texts.iter().map(|s| (s.as_str(), &[][..])).collect();
        draft(&[], &refs)
    };
    let old = make(false);
    let new = make(true);
    let start = std::time::Instant::now();
    let changes = new.changes_since(&old);
    let took = start.elapsed();
    assert!(took.as_secs_f64() < 1.0, "took {took:?}");
    assert!(changes.lines.iter().any(|l| l.moved));
    assert!(changes.lines.iter().any(|l| l.words == Words::Changed));
    assert!(changes.lines_gone.is_empty());
}
