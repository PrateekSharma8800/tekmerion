#[allow(dead_code)]
mod common;

use common::Fake;
use search::{Crossref, ReportPaper, find_includes, is_review};

#[tokio::test(start_paused = true)]
async fn suggests_when_a_review_lists_another_paper_in_the_same_draft() {
    let http = Fake::default()
        .on(
            "works/10.1000%2Freview",
            200,
            "",
            r#"{"message": {
                "title": ["A systematic review of AI tutors in mathematics"],
                "reference": [
                    {"DOI": "10.1000/study"},
                    {"DOI": "10.1000/unrelated"}
                ]
            }}"#,
        )
        .on(
            "works/10.1000%2Fstudy",
            200,
            "",
            r#"{"message": {
                "title": ["Generative AI without guardrails can harm learning"],
                "reference": [{"DOI": "10.1000/earlier"}]
            }}"#,
        );

    let papers = vec![
        ReportPaper {
            id: "s1".into(),
            title: "A systematic review of AI tutors in mathematics".into(),
            doi: Some("10.1000/review".into()),
        },
        ReportPaper {
            id: "s2".into(),
            title: "Generative AI without guardrails can harm learning".into(),
            doi: Some("10.1000/study".into()),
        },
    ];

    let res = find_includes(&http, &Crossref::default(), &papers).await;
    assert!(res.unchecked.is_empty());
    assert_eq!(res.suggestions.len(), 1);
    assert_eq!(res.suggestions[0].source_id, "s1");
    assert_eq!(res.suggestions[0].includes_id, "s2");
    assert_eq!(res.suggestions[0].message, "may already count it");
}

#[tokio::test(start_paused = true)]
async fn paper_that_only_mentions_another_is_not_suggested_as_counting_it() {
    let http = Fake::default().on(
        "works/10.1000%2Fprimary",
        200,
        "",
        r#"{"message": {
            "title": ["Randomized trial of AI tutoring in physics"],
            "reference": [{"DOI": "10.1000/study"}]
        }}"#,
    );

    let papers = vec![
        ReportPaper {
            id: "s1".into(),
            title: "Randomized trial of AI tutoring in physics".into(),
            doi: Some("10.1000/primary".into()),
        },
        ReportPaper {
            id: "s2".into(),
            title: "Generative AI without guardrails can harm learning".into(),
            doi: Some("10.1000/study".into()),
        },
    ];

    let res = find_includes(&http, &Crossref::default(), &papers).await;
    assert!(res.suggestions.is_empty());
    assert!(res.unchecked.is_empty());
}

#[tokio::test(start_paused = true)]
async fn missing_reference_list_or_doi_on_review_is_couldnt_check_but_non_review_is_skipped() {
    let http = Fake::default().on(
        "works/10.1000%2Fnorefs",
        200,
        "",
        r#"{"message": {"title": ["A meta-analysis with closed refs"]}}"#,
    );

    let papers = vec![
        ReportPaper {
            id: "s1".into(),
            title: "A meta-analysis with closed refs".into(),
            doi: Some("10.1000/norefs".into()),
        },
        ReportPaper {
            id: "s2".into(),
            title: "Preprint without DOI".into(),
            doi: None,
        },
    ];

    let res = find_includes(&http, &Crossref::default(), &papers).await;
    assert!(res.suggestions.is_empty());
    assert_eq!(res.unchecked.len(), 1);
    assert_eq!(res.unchecked[0].source_id, "s1");
    assert_eq!(res.unchecked[0].status, "couldn't check");
}

#[tokio::test(start_paused = true)]
async fn lab_paper_with_synthesis_in_title_is_not_treated_as_review() {
    assert!(!is_review("Green Synthesis of Silver Nanoparticles"));
    assert!(is_review("Evidence synthesis of tutoring interventions"));
    assert!(is_review("Research synthesis on formative feedback"));
    assert!(is_review("A systematic synthesis of classroom AI"));

    let http = Fake::default();
    let papers = vec![
        ReportPaper {
            id: "s1".into(),
            title: "Green Synthesis of Silver Nanoparticles".into(),
            doi: Some("10.1000/lab".into()),
        },
        ReportPaper {
            id: "s2".into(),
            title: "Catalytic activity of silver nanoparticles".into(),
            doi: Some("10.1000/cat".into()),
        },
    ];

    let res = find_includes(&http, &Crossref::default(), &papers).await;
    assert!(res.suggestions.is_empty());
    assert!(res.unchecked.is_empty());
    assert!(http.asked.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn meta_analysis_with_unicode_hyphen_and_meta_analytic_are_recognized() {
    assert!(is_review("A Meta\u{2010}Analysis of Inquiry Teaching"));
    assert!(is_review(
        "A Meta\u{2010}Analytic Review of Classroom Interventions"
    ));

    let http = Fake::default()
        .on(
            "works/10.1002%2Ftea.3660200503",
            200,
            "",
            r#"{"message": {
                "title": ["A meta\u2010analysis of science teaching"],
                "reference": [{"DOI": "10.1000/s1"}]
            }}"#,
        )
        .on(
            "works/10.1080%2F15228053.2020.1846480",
            200,
            "",
            r#"{"message": {
                "title": ["Meta\u2010Analytic Evidence on Instruction"],
                "reference": [{"DOI": "10.1000/s1"}]
            }}"#,
        );

    let papers = vec![
        ReportPaper {
            id: "r1".into(),
            title: "A meta\u{2010}analysis of science teaching".into(),
            doi: Some("10.1002/tea.3660200503".into()),
        },
        ReportPaper {
            id: "r2".into(),
            title: "Meta\u{2010}Analytic Evidence on Instruction".into(),
            doi: Some("10.1080/15228053.2020.1846480".into()),
        },
        ReportPaper {
            id: "s1".into(),
            title: "Primary science study".into(),
            doi: Some("10.1000/s1".into()),
        },
    ];

    let res = find_includes(&http, &Crossref::default(), &papers).await;
    assert_eq!(res.suggestions.len(), 2);
    assert!(res.unchecked.is_empty());
}

#[tokio::test(start_paused = true)]
async fn review_with_doi_less_references_matches_titles_and_reports_unchecked_when_missed() {
    let http = Fake::default().on(
        "works/10.1000%2Frev",
        200,
        "",
        r#"{"message": {
            "title": ["Systematic review of AI tutors"],
            "reference": [
                {"article-title": "AI tutoring outperforms in-class active learning"},
                {"unstructured": "Bastani et al. (2025). Generative AI without guardrails can harm learning."},
                {"unstructured": "Smith (2020). Some other paper without a DOI."}
            ]
        }}"#,
    );

    let papers = vec![
        ReportPaper {
            id: "rev".into(),
            title: "Systematic review of AI tutors".into(),
            doi: Some("10.1000/rev".into()),
        },
        ReportPaper {
            id: "s1".into(),
            title: "AI tutoring outperforms in-class active learning".into(),
            doi: Some("10.1000/s1".into()),
        },
        ReportPaper {
            id: "s2".into(),
            title: "Other report paper not in list".into(),
            doi: Some("10.1000/s2".into()),
        },
    ];

    let res = find_includes(&http, &Crossref::default(), &papers).await;
    assert_eq!(res.suggestions.len(), 1);
    assert_eq!(res.suggestions[0].includes_id, "s1");
    assert_eq!(res.unchecked.len(), 1);
    assert_eq!(res.unchecked[0].source_id, "rev");
    assert_eq!(res.unchecked[0].status, "couldn't check");
    assert_eq!(res.unchecked[0].why, "3 of its 3 references have no DOI");
}

#[tokio::test(start_paused = true)]
async fn crossref_429_is_retried_and_succeeds_on_200() {
    let http = Fake::default().on("works/10.1000%2Frev", 429, "", "").on(
        "works/10.1000%2Frev",
        200,
        "",
        r#"{"message": {
                "title": ["Systematic review of tutoring"],
                "reference": [{"DOI": "10.1000/study"}]
            }}"#,
    );

    let papers = vec![
        ReportPaper {
            id: "rev".into(),
            title: "Systematic review of tutoring".into(),
            doi: Some("10.1000/rev".into()),
        },
        ReportPaper {
            id: "s1".into(),
            title: "Primary study".into(),
            doi: Some("10.1000/study".into()),
        },
    ];

    let res = find_includes(&http, &Crossref::default(), &papers).await;
    assert!(res.unchecked.is_empty());
    assert_eq!(res.suggestions.len(), 1);
    assert_eq!(res.suggestions[0].includes_id, "s1");
    assert_eq!(http.asked.lock().unwrap().len(), 2);
}
