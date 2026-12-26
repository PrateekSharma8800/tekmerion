#[allow(dead_code)]
mod common;

use common::Fake;
use search::{ReportPaper, find_includes};

#[tokio::test]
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

    let res = find_includes(&http, &papers).await;
    assert!(res.unchecked.is_empty());
    assert_eq!(res.suggestions.len(), 1);
    assert_eq!(res.suggestions[0].source_id, "s1");
    assert_eq!(res.suggestions[0].includes_id, "s2");
    assert_eq!(res.suggestions[0].message, "may already count it");
}

#[tokio::test]
async fn paper_that_only_mentions_another_is_not_suggested_as_counting_it() {
    let http = Fake::default()
        .on(
            "works/10.1000%2Fprimary",
            200,
            "",
            r#"{"message": {
                "title": ["Randomized trial of AI tutoring in physics"],
                "reference": [{"DOI": "10.1000/study"}]
            }}"#,
        )
        .on(
            "works/10.1000%2Fstudy",
            200,
            "",
            r#"{"message": {
                "title": ["Generative AI without guardrails can harm learning"],
                "reference": [{"DOI": "10.1000/other"}]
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

    let res = find_includes(&http, &papers).await;
    assert!(res.suggestions.is_empty());
    assert!(res.unchecked.is_empty());
}

#[tokio::test]
async fn missing_reference_list_or_doi_is_reported_as_couldnt_check() {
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

    let res = find_includes(&http, &papers).await;
    assert!(res.suggestions.is_empty());
    assert_eq!(res.unchecked.len(), 2);
    assert!(res.unchecked.iter().all(|u| u.status == "couldn't check"));
}
