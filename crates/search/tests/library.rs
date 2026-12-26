//! Opening a paper that a draft cites. The web is fake.

use std::collections::HashMap;
use std::sync::Mutex;

use search::{Fetch, Library, Page};
use serde_json::{Value, json};

#[derive(Default)]
struct Web {
    pages: HashMap<&'static str, (u16, String)>,
    asked: Mutex<Vec<String>>,
}

impl Web {
    /// A page for every address that holds `part`.
    fn with(mut self, part: &'static str, body: impl ToString) -> Self {
        self.pages.insert(part, (200, body.to_string()));
        self
    }
}

impl Fetch for Web {
    async fn get(&self, url: &str) -> Result<Page, String> {
        self.asked.lock().unwrap().push(url.to_string());
        let found = self.pages.iter().find(|(part, _)| url.contains(**part));
        let (status, body) = found.map_or((403, String::new()), |(_, page)| page.clone());
        Ok(Page {
            status,
            content_type: "text/plain".into(),
            retry_after: None,
            body: body.into_bytes(),
        })
    }
}

const DOI: Option<&str> = Some("10.1/A");

fn pmc(sections: &[(&str, &str)]) -> Value {
    let passages: Vec<Value> = sections
        .iter()
        .map(|(kind, text)| json!({ "infons": { "section_type": kind }, "text": text }))
        .collect();
    json!([{ "documents": [{ "passages": passages }] }])
}

/// What OpenAlex says about a paper that is in PubMed Central.
fn found() -> Value {
    let page = "https://pmc.ncbi.nlm.nih.gov/articles/PMC1/";
    json!({ "locations": [{ "pdf_url": null, "landing_page_url": page }],
            "abstract_inverted_index": { "Tutors": [0], "help.": [1] } })
}

fn copy(version: &str) -> Value {
    let copy = json!({ "pdf_url": "https://copy.example/a.pdf", "version": version });
    json!({ "locations": [{ "pdf_url": null }, copy] })
}

#[tokio::test(start_paused = true)]
async fn an_open_paper_comes_whole_and_without_its_reference_list() {
    let text = pmc(&[
        ("ABSTRACT", "Short."),
        ("RESULTS", "Scores rose."),
        ("REF", "Someone else's title"),
    ]);
    let web = Web::default()
        .with("api.openalex.org", found())
        .with("BioC_json/PMC1/", text);
    let paper = Library::default().open(&web, DOI, None).await.unwrap();
    assert_eq!(paper.text, "Short.\nScores rose.");
    assert!(paper.whole);
    assert!(web.asked.lock().unwrap()[0].ends_with("doi:10.1%2Fa"));
}

#[tokio::test(start_paused = true)]
async fn only_an_abstract_is_never_called_the_whole_paper() {
    // PubMed Central has no more than the abstract either.
    let web = Web::default()
        .with("api.openalex.org", found())
        .with("BioC_json", pmc(&[("ABSTRACT", "Short.")]));
    let paper = Library::default().open(&web, DOI, None).await.unwrap();
    assert_eq!((paper.text.as_str(), paper.whole), ("Tutors help.", false));

    // A page with a menu and an abstract.
    let web = Web::default().with("doi.org", "word ".repeat(200));
    let paper = Library::default().open(&web, DOI, None).await.unwrap();
    assert!(!paper.whole);
}

#[tokio::test(start_paused = true)]
async fn a_free_copy_elsewhere_is_used() {
    for (version, whole) in [("publishedVersion", true), ("submittedVersion", false)] {
        let web = Web::default()
            .with("api.openalex.org", copy(version))
            .with("copy.example", "word ".repeat(2000));
        let paper = Library::default().open(&web, DOI, None).await.unwrap();
        assert_eq!(paper.text.len(), 10_000);
        assert_eq!(paper.whole, whole, "{version}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_arxiv_paper_is_read_in_full_and_not_from_its_front_page() {
    let web = Web::default()
        .with("arxiv.org/abs/", "Only the abstract. ".repeat(100))
        .with("arxiv.org/pdf/2101.00001", "word ".repeat(2000));
    let link = Some("https://arxiv.org/abs/2101.00001v2");
    let paper = Library::default().open(&web, None, link).await.unwrap();
    assert!(paper.whole);
}

#[tokio::test(start_paused = true)]
async fn a_closed_paper_says_why() {
    let library = Library::default();
    let why = library.open(&Web::default(), DOI, None).await.unwrap_err();
    assert_eq!(why, "the page answered 403");
    let why = library.open(&Web::default(), None, None).await.unwrap_err();
    assert_eq!(why, "it has no DOI and no link");
    let web = Web::default().with("doi.org", "Please wait.");
    let why = library.open(&web, DOI, None).await.unwrap_err();
    assert_eq!(why, "the page holds almost no text");
}
