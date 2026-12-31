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
    // Generous ceiling so shared Windows CI runners do not flake while still catching quadratic regressions.
    assert!(start.elapsed().as_secs_f32() < 30.0);
}

/// The references each line cites, and the citations that fit none.
fn cited(body: &str, list: &str) -> Vec<(Vec<usize>, Vec<String>)> {
    let draft = parse_draft(&format!("{body}\n\nReferences\n{list}"));
    let lines = draft.lines.into_iter();
    lines.map(|l| (l.cites, l.unmatched)).collect()
}

const NUMBERED: &str = "1. Sharma (2024). One.\n2. Rao (2023). Two.\n3. Iyer (2022). Three.";

#[test]
fn raised_numbers_count_after_short_words_too() {
    for (text, want) in [
        ("The evidence supports it¹.", &[1][..]),
        ("The evidence supports it².", &[2]),
        ("The evidence supports it¹,².", &[1, 2]),
        ("The evidence supports it¹, ².", &[1, 2]),
        ("The evidence supports it¹⁻³.", &[1, 2, 3]),
        ("Teachers use AI¹⁻³.", &[1, 2, 3]),
        ("The evidence supports tutoring¹˓².", &[1, 2]),
        ("We tested vitamin D¹.", &[1]),
        // Powers and charges.
        ("The plot was 20 cm² wide.", &[]),
        ("The plot was 5 m² wide.", &[]),
        ("The fit was good (R² was high).", &[]),
        ("We added Ca²⁺ and calcium²⁺ to it.", &[]),
        ("The speed was 3 ms⁻¹ here.", &[]),
    ] {
        assert_eq!(cited(text, NUMBERED), [(want.to_vec(), vec![])], "{text}");
    }
}

#[test]
fn author_year_citations_are_read_in_every_usual_form() {
    let list = "Sharma, A. (2024a). First.\nSharma, A. (2024b). Second.\n\
        Rao, M. (2023). Third.\nIyer, K., Rao, M., & Das, P. (2022). Fourth.\n\
        Khan, A. (2021). Fifth.\nKhan, P. (2021). Sixth.\nPiaget, J. (1964). Seventh.\n\
        Rao, M. (2020). Eighth.";
    for (text, want) in [
        ("Both agree (Sharma, 2024a, b).", &[1, 2][..]),
        ("Both agree (Sharma, 2024a; 2024b).", &[1, 2]),
        ("Both agree (Sharma, 2024a, 2024b; Rao, 2023).", &[1, 2, 3]),
        ("Sharma (2024a, 2024b) found it.", &[1, 2]),
        ("Sharma (2024a; 2024b) found it.", &[1, 2]),
        ("It holds (Rao, 2020, 2023).", &[3, 8]),
        ("It holds (Iyer, Rao, & Das, 2022).", &[4]),
        ("Iyer, Rao and Das (2022) found it.", &[4]),
        ("In India, Iyer and Rao (2022) found it.", &[4]),
        ("One gained (A. Khan, 2021).", &[5]),
        ("The other failed (P. Khan, 2021, p. 5).", &[6]),
        ("Rao's (2023) trial worked.", &[3]),
        ("Rao’s (2023) trial worked.", &[3]),
        ("Iyer et al.'s (2022) trial worked.", &[4]),
        ("It is a classic (Piaget, 1964/2001).", &[7]),
        ("It is a classic (Piaget, 1936/1964).", &[7]),
    ] {
        assert_eq!(cited(text, list), [(want.to_vec(), vec![])], "{text}");
    }
    // What fits none, or more than one, is said and never guessed.
    for (text, want, open) in [
        ("One gained (Khan, 2021).", &[][..], "Khan, 2021"),
        ("One gained (B. Khan, 2021).", &[], "B. Khan, 2021"),
        (
            "It holds (Sharma, 2024a, c).",
            &[1],
            "Sharma, 2024a, c [2024c]",
        ),
        ("It holds (Rao, 2023; 2019).", &[3], "Rao, 2019"),
        (
            "It holds (Iyer, Das, & Rao, 2022).",
            &[],
            "Iyer, Das, & Rao, 2022",
        ),
    ] {
        let want = [(want.to_vec(), vec![open.to_string()])];
        assert_eq!(cited(text, list), want, "{text}");
    }
    let month = cited("It began then (June 2024).", list);
    assert_eq!(month, [(vec![], vec![])]);
}

#[test]
fn a_list_is_found_without_a_heading_of_its_own() {
    // Two columns: the heading ends up behind the last row of the text.
    let glued = "Early work found gains [1-3]. More\nrecent trials disagreed [1; 2]. References\n\n\
        [1] Kapoor (2023). A study on\nlearning.\n[2] Rao (2022). Another.\n[3] Das (2021). A third.";
    let draft = parse_draft(glued);
    let cites: Vec<_> = draft.lines.iter().map(|l| l.cites.clone()).collect();
    assert_eq!(
        (draft.refs.len(), cites),
        (3, vec![vec![1, 2, 3], vec![1, 2]])
    );

    let bare = "It gained (Sharma, 2024).\n\nSharma, A. (2024). One.\nRao, M. (2023). Two.";
    let draft = parse_draft(bare);
    assert_eq!((draft.refs.len(), draft.lines.len()), (2, 1));
    assert_eq!(draft.lines[0].cites, [1]);

    // Sentences that only look like it stay in the text.
    for text in [
        "Sharma and Rao (2024) found gains.\nIyer (2023) did not.",
        "It works. We list our\nReferences [1] in the end.",
        "He checked the references.\n1. First we read.\n2. Then we wrote.",
    ] {
        assert!(parse_draft(text).refs.is_empty(), "{text}");
    }
}

#[test]
fn finds_translated_and_decimal_reference_headings() {
    for heading in [
        "Referencias",
        "REFERENCIAS BIBLIOGRÁFICAS",
        "REFERÊNCIAS",
        "DAFTAR\tPUSTAKA",
        "Referensi",
        "7.0 References",
    ] {
        let draft = parse_draft(&format!(
            "It helps (Rao, 2024).\n{heading}\nRao, M. (2024). A study\nin two parts."
        ));
        assert_eq!(draft.refs.len(), 1, "{heading}");
        assert_eq!(draft.lines[0].cites, [1], "{heading}");
    }
}

#[test]
fn numbered_entries_can_be_cited_by_author_or_number() {
    let list = "[1]. Rao, M. (2024). First.\n[2]. Iyer, A., & Das, B. (2023). Second.";
    assert_eq!(
        cited("Rao (2024) agrees with [2] (Iyer & Das, 2023).", list),
        [(vec![1, 2], vec![])]
    );
    assert_eq!(
        cited(
            "Rao et al. (2024) agree.",
            "1. Rao, M., & Smith de Jong, A., (2024). First."
        ),
        [(vec![1], vec![])]
    );
    for list in [
        "1. Rao, M. (2024). First.\n2. Rao, S. (2024). Second.",
        "[1] Rao, M. (2024). First.\n[1] Das, S. (2023). Second.",
        "[1] Rao, M. A study of 2024 trends. (2025).",
        "[1] Rao, M. A retrospective (2024). Journal, 2025.",
        "[1] Rao, M. (2024). First.\n[2] Rao, S., 2024. Second.",
    ] {
        assert_eq!(
            cited("It holds (Rao, 2024).", list),
            [(vec![], vec!["Rao, 2024".into()])]
        );
    }
}

#[test]
fn keeps_wrapped_author_lists_with_the_first_author() {
    let draft = parse_draft(
        "Earlier (Das, 2022). Later (Rao et al., 2024). Unlisted (Roy, 2024).\n\
         References\nDas, K. (2022). First.\nRao, M., Ali, K.,\n\nChen, A., &\n\
         Roy, B. (2024). Second. 10.1000/b\nWang, J., & Fan, W.\n(2025). Third.",
    );
    assert_eq!(draft.refs.len(), 3);
    assert!(draft.refs[0].dois.is_empty());
    assert_eq!(draft.refs[1].dois, ["10.1000/b"]);
    assert_eq!(draft.lines[1].cites, [2]);
    assert_eq!(draft.lines[2].unmatched, ["Roy, 2024"]);
}

#[test]
fn long_author_lists_and_compound_coauthors_stay_together() {
    let list = format!(
        "Rao, M., Al Karim, J.,\nDas, A., & Lee,\nS. (2024). First.\n\
         Roy, A., {}& Smith, J. (2025). Second. 10.1000/b",
        "Chen, A.,\n".repeat(35)
    );
    let draft = parse_draft(&format!(
        "Both agree (Rao et al., 2024; Roy et al., 2025).\nReferences\n{list}"
    ));
    assert_eq!(draft.lines[0].cites, [1, 2]);
    assert_eq!(draft.refs[1].dois, ["10.1000/b"]);
}

#[test]
fn flattened_pages_need_multiple_reference_starts() {
    let text = "The trials agree (Rao, 2024; Chen, 2023).\n\
        Journal 12 (2026)  ReferencesRao, M. (2024). First.  Chen, S. (2023). Second.";
    let draft = parse_draft(text);
    assert_eq!(draft.refs.len(), 2);
    assert_eq!(draft.lines[0].cites, [1, 2]);
    assert!(
        parse_draft("See ReferencesRao, M. (2024). First.")
            .refs
            .is_empty()
    );
}

#[test]
fn flattened_entries_can_follow_page_numbers_or_links() {
    let draft = parse_draft(
        "Earlier (Rao, 2024).\nReferencesRao, M. (2024). Journal, 125. Chen, S. (2023). \
         Second. https://example.org/item  Roy, A. (2022). Third.",
    );
    assert_eq!(draft.refs.len(), 3);
    assert_eq!(draft.refs[0].text, "Rao, M. (2024). Journal, 125.");
}

#[test]
fn multilingual_glued_and_flattened_headings_are_found() {
    let glued = "Los estudios coinciden [1]. Referencias\n\n\
        [1] Rao, M. (2024). Un estudio. 10.1000/es";
    let d1 = parse_draft(glued);
    assert_eq!(d1.refs.len(), 1);
    assert_eq!(d1.lines[0].cites, [1]);

    let flattened = "Agreed (Rao, 2024; Chen, 2023).\n\
        Journal 12 (2026)  ReferenciasRao, M. (2024). First.  Chen, S. (2023). Second.";
    let d2 = parse_draft(flattened);
    assert_eq!(d2.refs.len(), 2);
    assert_eq!(d2.lines[0].cites, [1, 2]);
}

#[test]
fn numbered_entries_accept_full_given_names_and_year_at_end() {
    let full = "[1] Rao, Meera, & Das, Arjun (2024). First study. 10.1000/a\n\
                [2] Iyer, Kavita (2023). Second study. 10.1000/b";
    assert_eq!(
        cited("Agreed (Rao & Das, 2024; Iyer, 2023).", full),
        [(vec![1, 2], vec![])]
    );

    let year_end = "[1] Rao, M. Title of the paper. Journal Name, 2024. https://doi.org/10.1000/a\n\
                    [2] Iyer, K. Another paper. Science, 2023.";
    assert_eq!(
        cited("Agreed (Rao, 2024; Iyer, 2023).", year_end),
        [(vec![1, 2], vec![])]
    );
}

#[test]
fn trailing_access_note_stays_attached_to_previous_reference() {
    let list = "Rao, M. (2024). Report. https://example.org/report\n\
                [Accessed 12 Jan 2025]\n\
                Chen, S. (2023). Second. https://doi.org/10.1000/b";
    let draft = parse_draft(&format!(
        "Agreed (Rao, 2024; Chen, 2023).\n\nReferences\n{list}"
    ));
    assert_eq!(draft.refs.len(), 2);
    assert!(draft.refs[0].text.contains("Accessed 12 Jan 2025"));
    assert_eq!(draft.refs[1].dois, ["10.1000/b"]);
}

#[test]
fn multi_author_citations_disambiguate_beyond_second_author() {
    let list = "Iyer, K., Rao, M., & Das, P. (2022). First.\n\
                Iyer, K., Rao, M., & Gupta, S. (2022). Second.";
    assert_eq!(
        cited("It holds (Iyer, Rao, & Das, 2022).", list),
        [(vec![1], vec![])]
    );
    assert_eq!(
        cited("It holds (Iyer, Rao, & Gupta, 2022).", list),
        [(vec![2], vec![])]
    );
}
