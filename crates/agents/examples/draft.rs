//! Checks a made-up draft against made-up papers with the real models.
//!
//! Run from the folder that has `.env`: `cargo run -p agents --example draft`

use agents::{DraftLine, Http, Keys, Models, Papers, Reference, check_draft};
use server::{Store, Who};
use tekmerion_core::Notice;

struct MadeUp;

impl Papers for MadeUp {
    async fn open(&self, paper: &Reference) -> Result<String, String> {
        match paper.title.as_str() {
            "Practice testing (made up)" => Ok("We studied 200 students. Students who took \
                short practice tests recalled more of the material one week later than \
                students who only reread it."
                .into()),
            "Sleep and study (made up)" => Ok("In our survey, students slept about seven \
                hours a night during exam weeks. We did not measure what they remembered."
                .into()),
            _ => Err("this paper is behind a paywall".into()),
        }
    }

    async fn notice(&self, _: &Reference) -> Notice {
        Notice::NoneFound
    }

    fn holds(&self, paper: &str, quote: &str) -> bool {
        search::Text::new(paper).holds(quote)
    }
}

fn reference(title: &str) -> Reference {
    Reference {
        title: title.into(),
        ..Reference::default()
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let references = [
        reference("Practice testing (made up)"),
        reference("Sleep and study (made up)"),
        reference("Closed paper (made up)"),
    ];
    let lines = [
        ("Practice tests help students recall material.", vec![0]),
        ("Sleeping more improves memory.", vec![1]),
        ("Group study raises marks.", vec![2]),
        ("So students should test themselves often.", vec![]),
    ]
    .map(|(text, cites)| DraftLine {
        text: text.into(),
        cites,
    });
    let models = Models::new(Http::default(), Keys::from_env());
    let record = Store::in_memory()?;
    // The text is made up, so it may go to any provider.
    let id = check_draft(
        &models,
        &MadeUp,
        &record,
        None,
        "Made-up draft",
        &lines,
        &references,
        true,
    )
    .await?;

    let show = |heading: &str| -> Result<(), server::Error> {
        let report = record.get(&id)?;
        println!("\n{heading}");
        for (line, now) in report.lines.iter().zip(report.judge()) {
            println!("{} {:?}: {}", line.id, now.state, line.text);
            for claim in report.claims.iter().filter(|c| line.claims.contains(&c.id)) {
                let verdict = claim.review.as_ref().map(|r| r.verdict);
                println!("   {} {:?}: \"{}\"", claim.source_id, verdict, claim.quote);
            }
        }
        Ok(())
    };
    show("Checked")?;
    let source = record.get(&id)?.sources[0].id.clone();
    record.cross_out(&id, &source, true, Who::User)?;
    show("The first paper crossed out")?;
    Ok(())
}
