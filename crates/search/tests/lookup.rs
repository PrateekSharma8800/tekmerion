#[allow(dead_code)]
mod common;

use common::Fake;
use search::{Crossref, Found, Status, Why};
use serde_json::{Value, json};

const KESTIN: &str = "Kestin G, Miller K, Klales A. AI tutoring outperforms in-class active \
                      learning: an RCT. Scientific Reports. 2025;15:17458.";

fn work(title: &str, family: &str, year: i32) -> Value {
    json!({
        "DOI": "10.1000/A",
        "title": [title],
        "author": [{ "family": family }],
        "issued": { "date-parts": [[year, 6]] },
        "container-title": ["Scientific Reports"]
    })
}

async fn found(reference: &str, works: &[Value]) -> Vec<Found> {
    let reply = json!({ "message": { "items": works } }).to_string();
    let http = Fake::default().on("query.bibliographic=", 200, "", &reply);
    let found = Crossref::default().look_up(&http, reference).await;
    found.unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_paper_with_the_same_title_author_and_year_is_suggested() {
    let title = "AI tutoring outperforms in-class active learning: an RCT";
    let one = &found(KESTIN, &[work(title, "Kestin", 2025)]).await[0];
    assert_eq!(one.doi, "10.1000/a");
    assert_eq!(one.title, title);
    assert_eq!(one.authors, ["Kestin"]);
    assert_eq!(one.year, Some(2025));
    assert_eq!(one.journal.as_deref(), Some("Scientific Reports"));
    assert_eq!(one.status, Status::Clear);

    // Online in the year before, tags in the title, and a line broken in a PDF.
    let tags = "<i>AI</i> tutoring outperforms in-class active learning: an RCT";
    assert_eq!(found(KESTIN, &[work(tags, "Kestin", 2024)]).await.len(), 1);
    let broken = KESTIN.replace("outperforms", "outper-\nforms");
    assert_eq!(
        found(&broken, &[work(title, "Kestin", 2025)]).await.len(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn a_paper_that_only_looks_alike_is_not_suggested() {
    let title = "AI tutoring outperforms in-class active learning: an RCT";
    for (why, other) in [
        ("another year", work(title, "Kestin", 2021)),
        ("another first author", work(title, "Klein", 2025)),
        ("a part of a name", work(title, "Kest", 2025)),
        (
            "a longer title",
            work(&format!("{title} in physics"), "Kestin", 2025),
        ),
        (
            "the start of the title",
            work("AI tutoring outperforms in-class", "Kestin", 2025),
        ),
        (
            "the end of the title",
            work("in-class active learning: an RCT", "Kestin", 2025),
        ),
        (
            "only the journal",
            work("Scientific Reports", "Kestin", 2025),
        ),
        ("a journal with a long name", {
            let mut one = work(
                "AI tutoring outperforms in-class active learning: an RCT",
                "Kestin",
                2025,
            );
            one["container-title"] = one["title"].clone();
            one
        }),
        ("a short title", work("AI tutoring", "Kestin", 2025)),
        ("no author", json!({ "DOI": "10.1000/a", "title": [title] })),
        ("nothing at all", json!({})),
    ] {
        assert_eq!(found(KESTIN, &[other]).await, [], "{why}");
    }
    // Someone who wrote the words of the title is not its author.
    let reference = "Miller K. Kestin on tutoring and what it means. 2025.";
    let other = work("Kestin on tutoring and what it means", "Kestin", 2025);
    assert_eq!(found(reference, &[other]).await, []);
}

#[tokio::test(start_paused = true)]
async fn a_retraction_shows_and_the_subtitle_counts() {
    let reference = "Wang, J., & Fan, W. (2025). The effect of ChatGPT on students’ learning \
                     performance: insights from a meta-analysis. Humanities, 12, 621.";
    let mut paper = work(
        "RETRACTED ARTICLE: The effect of ChatGPT on students' learning performance",
        "Wang",
        2025,
    );
    // Without its subtitle the title would end in the middle of the one here.
    assert_eq!(found(reference, &[paper.clone()]).await, []);
    paper["subtitle"] = json!(["insights from a meta-analysis"]);
    let one = &found(reference, &[paper]).await[0];
    assert_eq!(one.status, Status::Retracted);
    assert!(one.title.starts_with("The effect of ChatGPT"));
}

#[tokio::test(start_paused = true)]
async fn the_version_in_the_journal_that_was_named_comes_first() {
    let title = "AI tutoring outperforms in-class active learning: an RCT";
    let mut preprint = work(title, "Kestin", 2024);
    preprint["DOI"] = json!("10.21203/preprint");
    preprint["container-title"] = json!([]);
    let both = found(KESTIN, &[preprint, work(title, "Kestin", 2025)]).await;
    let dois: Vec<&str> = both.iter().map(|f| f.doi.as_str()).collect();
    assert_eq!(dois, ["10.1000/a", "10.21203/preprint"]);

    // Without a journal the year decides. In this style two lines end the title.
    let reference = "Kestin G. AI tutoring outperforms in-class active learning: an RCT // 2025.";
    let (mut old, mut new) = (work(title, "Kestin", 2024), work(title, "Kestin", 2025));
    old["DOI"] = json!("10.1000/old");
    new["DOI"] = json!("10.1000/new");
    assert_eq!(found(reference, &[old, new]).await[0].doi, "10.1000/new");
}

#[tokio::test(start_paused = true)]
async fn nothing_found_and_nobody_answered_are_not_the_same() {
    assert_eq!(found(KESTIN, &[]).await, []);
    for http in [
        Fake::default().down("crossref"),
        Fake::default().on("crossref", 503, "", ""),
    ] {
        let answer = Crossref::default().look_up(&http, KESTIN).await;
        assert_eq!(answer, Err(Why::Unreachable));
    }
    let http = Fake::default().on("crossref", 200, "", "<html>");
    let answer = Crossref::default().look_up(&http, KESTIN).await;
    assert_eq!(answer, Err(Why::BadReply));
    // Too little to look for, so nothing is sent.
    let http = Fake::default();
    assert_eq!(
        Crossref::default().look_up(&http, "Ibid.").await,
        Ok(vec![])
    );
}
