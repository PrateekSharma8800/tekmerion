use std::collections::HashSet;
use std::time::Instant;

use search::{find_dois, parse_draft, parse_refs, read_lines};

fn cites(t: &str) -> Vec<Vec<usize>> {
    read_lines(t, &HashSet::new())
        .into_iter()
        .map(|l| l.cites)
        .collect()
}

fn texts(t: &str) -> Vec<String> {
    read_lines(t, &HashSet::new())
        .into_iter()
        .map(|l| l.text)
        .collect()
}

fn list(t: &str) -> Vec<(usize, Option<String>)> {
    parse_refs(t)
        .into_iter()
        .map(|r| (r.n, r.dois.into_iter().next()))
        .collect()
}

fn apart(t: &str) {
    assert_eq!(cites(t), vec![vec![1], vec![2]], "{t}");
}

#[test]
fn finds_dois_in_the_ways_people_write_them() {
    let one = |t: &str| find_dois(t).into_iter().next();
    assert_eq!(
        one("https://doi.org/10.1057/s41599-025-04787-y.").as_deref(),
        Some("10.1057/s41599-025-04787-y")
    );
    assert_eq!(
        one("Lancet (doi: 10.1016/S0140-6736(97)11096-0).").as_deref(),
        Some("10.1016/s0140-6736(97)11096-0")
    );
    for t in [
        "[doi:10.1000/ab]",
        "DOI:10.1000/AB",
        "`https://doi.org/10.1000/ab`",
        "**https://doi.org/10.1000/ab**",
        "<https://doi.org/10.1000/ab>",
        "[x](https://doi.org/10.1000/ab)",
        "doi.org/10.1000/ab?via=x",
        "https://doi.org/10.1000/ab#s1",
        "https://site.org/doi/10.1000/ab/full",
        "https://doi.org/10.1000%2Fab",
        "10.1000/ab\u{200b}",
        "10.1000/a\u{00ad}b",
        "10.1000/ab—accessed",
        "10.1000/ab।",
    ] {
        assert_eq!(one(t).as_deref(), Some("10.1000/ab"), "{t}");
    }
    assert!(find_dois("No identifier here, 2025").is_empty());
    assert_eq!(
        find_dois("Preprint 10.1000/a. Published 10.1000/b"),
        vec!["10.1000/a", "10.1000/b"]
    );
}

#[test]
fn reads_numbered_lists_in_every_common_shape() {
    let want = vec![(1, Some("10.1000/a".into())), (2, Some("10.1000/b".into()))];
    for t in [
        "[1] A 10.1000/a\n[2] B 10.1000/b",
        "1. A 10.1000/a\n2. B 10.1000/b",
        "(1) A 10.1000/a\n(2) B 10.1000/b",
        "[1]A 10.1000/a\n[2]B 10.1000/b",
        "[1]\nA 10.1000/a\n[2]\nB 10.1000/b",
        "[1] A 10.1000/a [2] B 10.1000/b",
        "**[1]** A 10.1000/a\n**[2]** B 10.1000/b",
        "- [1] A 10.1000/a\n- [2] B 10.1000/b",
        "[१] A 10.1000/a\n[२] B 10.1000/b",
        "[1] A\n   https://doi.org/10.1000/a\n\n[2] B 10.1000/b",
        "[1] A. Journal,\n45. https://doi.org/10.1000/a\n[2] B 10.1000/b",
        "1. A. Journal,\n45. https://doi.org/10.1000/a\n2. B 10.1000/b",
        "1. A 10.1000/a\n[2] B 10.1000/b",
    ] {
        assert_eq!(list(t), want, "{t}");
    }
    assert_eq!(
        list("1. A 10.1000/a\n2. B, a book\n4. D 10.1000/d"),
        vec![
            (1, Some("10.1000/a".into())),
            (2, None),
            (4, Some("10.1000/d".into())),
        ]
    );
    assert_eq!(
        list("[1] A 10.1057/s41599-\n025-1"),
        vec![(1, Some("10.1057/s41599-025-1".into()))]
    );
}

#[test]
fn never_guesses_which_paper_a_number_means() {
    assert!(
        list("Smith. Good.\nhttps://doi.org/10.1000/good\nWang. Bad.\nhttps://doi.org/10.1000/bad")
            .is_empty()
    );
    let twice = parse_refs("[1] A 10.1000/a\n[2] B, a book\n[1] C 10.1000/bad");
    assert_eq!(
        twice
            .iter()
            .map(|r| (r.n, r.dois.len()))
            .collect::<Vec<_>>(),
        vec![(1, 0), (2, 0)]
    );
    assert!(twice[0].clash);
    assert!(
        twice[0]
            .unchecked_reason
            .unwrap()
            .contains("two references")
    );
    assert_eq!(
        list("[1] A, a book\n\nFootnotes\n1. See 10.1000/bad"),
        vec![(1, None)]
    );
}

#[test]
fn finds_where_the_references_start() {
    for h in [
        "References",
        "7. References",
        "VII. REFERENCES",
        "**References**",
        "## References:",
        "References and notes",
        "### 📚 References",
        "संदर्भ",
    ] {
        let d = parse_draft(&format!(
            "It helps [1].\n\n{h}\n[1] No DOI here\n[2] B 10.1000/b"
        ));
        assert_eq!(d.refs.len(), 2, "{h}");
        assert_eq!(d.lines[0].unchecked, vec![1], "{h}");
    }
    assert_eq!(
        parse_draft("It helps [1].\n\n[1] A, a book\n[2] B 10.1000/b")
            .refs
            .len(),
        2
    );
    assert_eq!(
        parse_draft(
            "It helps [1].\n\nReferences\n[1] A 10.1000/a\n\nAppendix A\nSources\nOur own sheet."
        )
        .refs
        .len(),
        1
    );
    let listed = parse_draft(
        "1. Early study (10.1000/a) [1]\n2. Later study [2]\n\n[1] A 10.1000/a\n[2] B 10.1000/b",
    );
    assert_eq!((listed.lines.len(), listed.refs.len()), (2, 2));
}

#[test]
fn reads_citations_in_the_ways_people_write_them() {
    assert_eq!(cites("Shown [2, 3], [5–7].")[0], vec![2, 3, 5, 6, 7]);
    for t in [
        "Shown [1]–[3].",
        "Shown [1] - [3].",
        "Shown [1--3].",
        "Shown [1\u{2212}3].",
        "Shown [1\u{2011}3].",
        "Shown (1)–(3).",
        "Shown [1–2]–[3].",
    ] {
        assert_eq!(cites(t)[0], vec![1, 2, 3], "{t}");
    }
    assert_eq!(cites("Shown [1]–[2]–[4].")[0], vec![1, 2, 3, 4]);
    for t in [
        "Shown [1, p. 42].",
        "Shown [see 1].",
        "Shown (LLMs) - [1].",
        "Shown [१]।",
        "Shown¹.",
        "Shown.¹",
    ] {
        assert_eq!(cites(t)[0], vec![1], "{t}");
    }
    assert_eq!(cites("Shown [1 and 2].")[0], vec![1, 2]);
}

#[test]
fn leaves_numbers_alone_that_are_not_citations() {
    let known: HashSet<usize> = [1, 2, 3, 4].into_iter().collect();
    let body = |t: &str| -> Vec<Vec<usize>> {
        read_lines(t, &known).into_iter().map(|l| l.cites).collect()
    };
    assert_eq!(
        body("See Equation (1) here. It helped (2)."),
        vec![vec![], vec![2]]
    );
    assert_eq!(
        body("A range of [0, 1] was used. It helped (2)."),
        vec![vec![], vec![2]]
    );
    assert_eq!(
        body("It has three parts: (1) cost, (2) time and (3) care."),
        vec![Vec::<usize>::new()]
    );
    assert_eq!(body("Compare group (1) - (4) here."), vec![vec![1, 4]]);
    assert_eq!(
        body("An area of 10 m² and 10³ units."),
        vec![Vec::<usize>::new()]
    );
    assert_eq!(body("In 12 (12) classes it helped [1]."), vec![vec![1]]);
}

#[test]
fn keeps_two_sentences_apart() {
    for t in [
        "AI helps [1]. Tutors differ [2].",
        "AI helps.[1] Tutors differ.[2]",
        "AI helps. [1] Tutors differ. [2]",
        "AI helps.(1) Tutors differ.(2)",
        "AI helps. **[1]** Tutors differ [2].",
        "AI helps [1]. **Tutors differ [2].**",
        "AI helps [1]. 'Tutors differ' [2].",
        "AI helps [1]. iPads differ [2].",
        "AI helps [1]. de Vries differs [2].",
        "AI helps [1]. [2024] surveys differ [2].",
        "A study [1] in the U.S. Tutors differ [2].",
        "It tested vitamin A [1] and B. Tutors differ [2].",
        "Others agree [1]. [2] reports a gain.",
        "यह मदद करता है [1]। दूसरा अलग था [2]।",
        "यह मदद करता है [1]. दूसरा अलग था [2].",
    ] {
        apart(t);
    }
}

#[test]
fn keeps_notes_apart_when_each_row_is_one_point() {
    for t in [
        "AI helps [1]\nTutors differ [2]",
        "AI helps [1]\n30% differ [2]",
        "AI helps [1]\nchatGPT differs [2]",
        "AI helps [1]\n**Tutors** differ [2]",
        "1. AI helps [1]\n2. Tutors differ [2]",
        "- AI helps [1]\n- tutors differ [2]",
        "यह मदद करता है [1]\nदूसरा अलग था [2]",
        "[1] AI helps\n[2] Tutors differ",
    ] {
        apart(t);
    }
}

#[test]
fn does_not_cut_a_sentence_in_the_middle() {
    for t in [
        "Kestin et al. found gains [2].",
        "Dr. Rao tested 3.5 hours vs. none, see Fig. 2, in the U.S. and beyond [2].",
        "Work by J. K. Lee [2] agrees.",
        "A tutor\nhelped students [2].",
    ] {
        assert_eq!(texts(t).len(), 1, "{t}");
    }
    assert_eq!(
        texts("The answer is no. Fine."),
        vec!["The answer is no.", "Fine."]
    );
    assert_eq!(
        cites("Gains were large in physics.\n(1) de Vries saw large gains. (2)"),
        vec![vec![1], vec![2]]
    );
}

#[test]
fn sample_draft_parses_as_intended() {
    let sample = "ChatGPT has a large positive effect on learning [1]. AI tutors can help students learn physics [1, 2]. Students can do worse on exams once a plain chatbot is taken away [3]. A review of 37 maths studies also found a positive effect [4]. Teachers will need time to adapt.\n\nReferences\n[1] Wang and Fan (2025). The effect of ChatGPT on students' learning performance, learning perception, and higher-order thinking. https://doi.org/10.1057/s41599-025-04787-y\n[2] Kestin et al. (2025). AI tutoring outperforms in-class active learning. https://doi.org/10.1038/s41598-025-97652-6\n[3] Bastani et al. (2025). Generative AI without guardrails can harm learning. https://doi.org/10.1073/pnas.2422633122\n[4] LLAMA LIMA (2026). arXiv:2601.18685";
    let d = parse_draft(sample);
    assert_eq!(
        d.lines.iter().map(|l| l.cites.clone()).collect::<Vec<_>>(),
        vec![vec![1], vec![1, 2], vec![3], vec![4], vec![]]
    );
    assert_eq!(
        d.refs.iter().map(|r| r.dois.len()).collect::<Vec<_>>(),
        vec![1, 1, 1, 0]
    );
    assert_eq!(d.lines[3].unchecked, vec![4]);
}

#[test]
fn very_large_paste_stays_quick() {
    let start = Instant::now();
    for t in [
        "Tutors help [1]. ".repeat(12000),
        "[".repeat(60000),
        "1. ".repeat(40000),
        "[1] ".repeat(30000),
        "group (1) ".repeat(8000),
        // Each of these once took time that grew with the square of its length.
        format!("[1] 10.1000/{}", ")".repeat(200_000)),
        "\n(1) a".repeat(30_000),
        "References\n".repeat(15_000),
    ] {
        parse_draft(&t);
    }
    assert!(start.elapsed().as_secs_f32() < 10.0);
}
