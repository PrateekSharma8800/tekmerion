//! Work that happens away from any request: once a day, or by email.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use agents::Transport;
use search::{Fetch, MANY};
use server::{Store, Who, run as blocking};
use tekmerion_core::Notice;
use tokio::sync::mpsc::Receiver;

use crate::alerts::Alerts;
use crate::jobs::Jobs;
use crate::mail::{FORGOT, Mail, RETRACTED, write, write_reset};

/// It looks every hour if today's work is done, so a restart or a computer that
/// slept doesn't skip a day.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
const RECHECK: &str = "recheck";

pub async fn back_up_daily(store: Store, folder: PathBuf, alerts: Arc<Alerts>) {
    loop {
        let to = folder.clone();
        match blocking(store.clone(), move |s| s.back_up(&to)).await {
            Ok(Some(file)) => println!("Backup: {}", file.display()),
            Ok(None) => {}
            Err(e) => {
                eprintln!("{e}");
                alerts.send("the daily backup failed", "backup");
            }
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// How to reach the users: the mail server and the website's address.
pub struct Post<M> {
    pub mail: M,
    pub site: String,
}

pub async fn check_papers_daily<T, H, M>(
    jobs: Arc<Jobs<T, H>>,
    post: Option<Arc<Post<M>>>,
    alerts: Arc<Alerts>,
) where
    T: Transport + 'static,
    H: Fetch + 'static,
    M: Mail,
{
    loop {
        match check_papers(&jobs).await {
            Ok(true) => {}
            Ok(false) => alerts.send("the daily retraction check got no answers", "crossref"),
            Err(e) => {
                eprintln!("{e}");
                alerts.send("the daily retraction check failed", "database");
            }
        }
        // Every hour, so a letter that could not go out is tried again.
        if let Some(post) = &post
            && let Err(e) = send_letters(jobs.store(), post).await
        {
            // The details can name a user's address, so they stay in our own log.
            eprintln!("{e}");
            alerts.send("the emails about retractions could not be sent", "mail");
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Looks up every saved paper again, once a day. The rest of the day it looks up
/// only those that got no answer yet, because Crossref was down or the program
/// stopped. Answers `false` if Crossref could not be reached at all when the
/// daily check was due, and then it is still due.
pub async fn check_papers<T, H>(jobs: &Jobs<T, H>) -> server::Result<bool>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    let store = jobs.store();
    let due = blocking(store.clone(), |s| s.due(RECHECK)).await?
        || jobs
            .retry_papers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none();
    let mut watched = blocking(store.clone(), |s| s.watched()).await?;
    if !due {
        let retry = jobs.retry_papers.lock().unwrap_or_else(|e| e.into_inner());
        watched.retain(|one| {
            one.notice == Notice::NotChecked
                || retry
                    .as_ref()
                    .is_some_and(|failed| failed.contains(&one.doi))
        });
    }
    let mut retry = HashSet::new();
    let mut answers = 0;
    // Sorted by DOI, so a paper in many reports is asked about once.
    let papers: Vec<_> = watched.chunk_by(|a, b| a.doi == b.doi).collect();
    for some in papers.chunks(MANY) {
        let dois: Vec<String> = some.iter().map(|same| same[0].doi.clone()).collect();
        let found = jobs.check_many(&dois).await;
        for (same, found) in some.iter().zip(found) {
            if found == Notice::NotChecked {
                retry.insert(same[0].doi.clone());
                continue;
            }
            answers += 1;
            for one in same.iter() {
                // "Not in Crossref" says nothing new about a paper it had before.
                let new = found != one.notice
                    && (found != Notice::NotFound || one.notice == Notice::NotChecked);
                if !new {
                    continue;
                }
                let one = one.clone();
                let save = move |s: Store| {
                    let who = Who::Agent("Daily check");
                    match s.recheck_if_current(&one.report, &one.source, Some(&one.doi), found, who)
                    {
                        // Deleted while we asked.
                        Err(server::Error::Problem(_)) => Ok(()),
                        done => done,
                    }
                };
                blocking(store.clone(), save).await?;
            }
        }
    }
    if due {
        if answers == 0 && !watched.is_empty() {
            return Ok(false);
        }
        blocking(store.clone(), |s| s.done_today(RECHECK)).await?;
    }
    *jobs.retry_papers.lock().unwrap_or_else(|e| e.into_inner()) = Some(retry);
    Ok(true)
}

/// Sends each user one email with all their news. One that fails does not stop
/// the others, and is tried again later.
pub async fn send_letters<M: Mail>(store: &Store, post: &Post<M>) -> server::Result<()> {
    let mut failed = None;
    for letter in blocking(store.clone(), |s| s.letters()).await? {
        let off = format!("{}/api/mail/off?key={}", post.site, letter.key);
        let text = write(&letter, &post.site, &off);
        match post
            .mail
            .send(&letter.to.email, RETRACTED, text, Some(&off))
            .await
        {
            Ok(()) => blocking(store.clone(), move |s| s.mailed(&letter)).await?,
            Err(why) => failed = Some(why),
        }
    }
    match failed {
        Some(why) => Err(server::Error::Database(format!("mail: {why}"))),
        None => Ok(()),
    }
}

/// Sends a link to everyone who forgot their password. `asked` holds the emails
/// they typed. The answer they got was the same whether or not we know them.
pub async fn send_resets<M: Mail>(
    store: Store,
    post: Arc<Post<M>>,
    mut asked: Receiver<String>,
    alerts: Arc<Alerts>,
) {
    while let Some(email) = asked.recv().await {
        let sent = match blocking(store.clone(), move |s| s.start_reset(&email)).await {
            Ok(None) => continue,
            Ok(Some((user, key))) => {
                let text = write_reset(&post.site, &key);
                post.mail.send(&user.email, FORGOT, text, None).await
            }
            Err(e) => Err(e.to_string()),
        };
        if let Err(why) = sent {
            eprintln!("{why}");
            alerts.send("an email for a new password could not be sent", "mail");
        }
    }
}
