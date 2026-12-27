use tekmerion_core::{Kind, NewClaim, NewSource, Notice, Problem, Report};

#[test]
fn the_example_matches_the_types() {
    let text = include_str!("../example-report.json");
    let report: Report = serde_json::from_str(text).unwrap();
    // Reading drops fields it doesn't know, so compare what comes back out.
    let again: serde_json::Value = serde_json::to_value(&report).unwrap();
    assert_eq!(
        again,
        serde_json::from_str::<serde_json::Value>(text).unwrap()
    );
}

#[test]
fn one_paper_is_saved_once_however_its_doi_is_written() {
    let mut report = Report::new("r".into(), Kind::Draft, "t", "now").unwrap();
    let paper = |doi: &str| NewSource {
        title: "Paper".into(),
        doi: Some(doi.into()),
        ..NewSource::default()
    };
    let saved = report.add_source(paper("https://doi.org/10.1057/S41599-025-04787-Y"));
    assert_eq!(saved.unwrap().doi.unwrap(), "10.1057/s41599-025-04787-y");
    let again = report.add_source(paper("doi: 10.1057/s41599-025-04787-y"));
    assert_eq!(
        again,
        Err(Problem::Invalid("s1 already has this DOI".into()))
    );
    assert_eq!(report.sources.len(), 1);
}

#[test]
fn a_confirmed_doi_is_a_new_paper_for_the_retraction_check() {
    let mut report = Report::new("r".into(), Kind::Draft, "t", "now").unwrap();
    for doi in [None, Some("10.1000/other".to_string())] {
        let paper = NewSource {
            title: "Paper".into(),
            doi,
            ..NewSource::default()
        };
        report.add_source(paper).unwrap();
    }
    let given = |doi: &str| Some(doi.to_string());
    for (doi, why) in [
        ("https://doi.org/10.1000/OTHER", "s2 already has this DOI"),
        ("no doi", "no doi is not a DOI"),
    ] {
        let answer = report.set_doi("s1", given(doi));
        assert_eq!(answer, Err(Problem::Invalid(why.into())));
    }
    assert_eq!(
        report.set_doi("s9", None),
        Err(Problem::NotFound("s9".into()))
    );

    let saved = report.set_doi("s1", given("doi:10.1000/Wrong")).unwrap();
    assert_eq!(saved.doi.as_deref(), Some("10.1000/wrong"));
    let date = Some("2026-04-22".to_string());
    report.set_notice("s1", Notice::Retracted, date).unwrap();
    // The same one again keeps what the check found.
    let same = report.set_doi("s1", given("10.1000/wrong")).unwrap();
    assert_eq!(same.notice, Notice::Retracted);
    let right = report.set_doi("s1", given("10.1000/right")).unwrap();
    assert_eq!(
        (right.notice, right.notice_date),
        (Notice::NotChecked, None)
    );
    assert_eq!(report.set_doi("s1", None).unwrap().doi, None);

    // Words that were read stay with the paper they are from.
    for source_id in ["s1", "s2"] {
        let claim = NewClaim {
            source_id: source_id.into(),
            text: "t".into(),
            quote: "q".into(),
        };
        report.add_claim(claim, "now").unwrap();
    }
    assert!(report.set_doi("s1", given("10.1000/right")).is_ok());
    let why = "this paper was already read, so its DOI can't change";
    for doi in [None, given("10.1000/new")] {
        assert_eq!(report.set_doi("s2", doi), Err(Problem::Invalid(why.into())));
    }
}
