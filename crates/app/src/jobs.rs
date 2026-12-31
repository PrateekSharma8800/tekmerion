//! Runs the agents for signed-in users, a few jobs at a time.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use agents::{
    Error, Models, Run, Second, SecondSearch, State, Team, Tier, Transport, advance, find_proof,
    find_second, plan, publish_for,
};
use axum::body::Bytes;
use search::{Discovery, Fetch, Library, MANY, ReportPaper, Researcher};
use serde::Serialize;
use serde_json::Value;
use server::{Job, JobKind, JobState, Store, User, Who, run as blocking};
use tekmerion_core::{Kind, NewDraft, Notice, Problem, Report, Source};
use tokio::sync::Semaphore;
use tokio::task::AbortHandle;

use crate::added::{Added, looks_like};
use crate::alerts::Alerts;
use crate::check::{can_add, check, check_added};
use crate::draft::is_open;
use crate::file::Files;
use crate::limits::{JOB, Limits, Metered};

/// The rest wait in the order they came. A user has one job at a time, so one
/// long report never holds up everyone.
const AT_ONCE: usize = 3;
const MAX_PARTS: usize = 5;
const MAX_PART: usize = 500;
const NOT_KEPT: &str = "the PDF was not kept, so add it again";

pub struct Setup<T, H> {
    pub ai: T,
    pub keys: agents::Keys,
    pub web: H,
    pub openalex_key: Option<String>,
    /// Which model writes. Flash is better, and has only 20 free requests a day.
    pub writer: Tier,
    pub limits: Limits,
    /// The AI providers don't train on what we send. Only then may a draft go
    /// to them.
    pub private_ai: bool,
    pub alerts: Arc<Alerts>,
    /// This program, which starts itself again to read a file.
    pub program: PathBuf,
}

/// Two citations can be one: a review that already counted the other paper.
#[derive(Debug, Default, Serialize)]
pub struct Included {
    /// For the user to confirm. Listing a paper doesn't prove that it counted.
    pub suggestions: Vec<MayInclude>,
    pub unchecked: Vec<Unchecked>,
}

#[derive(Debug, Serialize)]
pub struct MayInclude {
    pub source: String,
    pub includes: String,
}

#[derive(Debug, Serialize)]
pub struct Unchecked {
    pub source: String,
    pub why: String,
}

/// Papers that a reference may be, for the user to confirm.
#[derive(Debug, Default, Serialize)]
pub struct LookedUp {
    pub found: Vec<MayBe>,
    /// Why nobody could look. `null` with nothing found means that no paper has
    /// the same title, first author and year.
    pub why: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MayBe {
    pub doi: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub journal: Option<String>,
    pub notice: Notice,
}

pub struct Jobs<T: Transport, H> {
    store: Store,
    runs: agents::Store,
    team: Team<Metered<T>, Researcher<H, Metered<T>>>,
    library: Library,
    limits: Limits,
    private_ai: bool,
    alerts: Arc<Alerts>,
    files: Files,
    slots: Semaphore,
    /// Unanswered DOIs. None until the first full check after startup.
    pub(crate) retry_papers: Mutex<Option<HashSet<String>>>,
    going: Mutex<HashMap<String, AbortHandle>>,
    /// The PDFs of the jobs that are going, by the job's id.
    added: Mutex<HashMap<String, Added>>,
}

/// What came of a PDF that the user added.
pub enum Adding {
    Started(Job),
    /// It doesn't look like the cited paper. Nothing was sent or saved.
    NotSure,
}

impl<T: Transport + 'static, H: Fetch + 'static> Jobs<T, H> {
    /// `runs` is the same file as `store`.
    pub fn new(store: Store, runs: agents::Store, setup: Setup<T, H>) -> Arc<Self> {
        let ai = Metered {
            inner: setup.ai,
            store: store.clone(),
            limits: setup.limits,
        };
        let models = Arc::new(Models::new(ai, setup.keys));
        let library = Library::new(setup.openalex_key.clone());
        let discovery = Discovery::new(setup.openalex_key);
        Arc::new(Self {
            store,
            runs,
            team: Team {
                models: models.clone(),
                search: Researcher::new(setup.web, models, discovery),
                writer: setup.writer,
            },
            library,
            limits: setup.limits,
            private_ai: setup.private_ai,
            alerts: setup.alerts,
            files: Files::new(setup.program),
            slots: Semaphore::new(AT_ONCE),
            retry_papers: Mutex::default(),
            going: Mutex::default(),
            added: Mutex::default(),
        })
    }

    pub fn set_fallbacks(&self, routes: Vec<agents::Fallback>) {
        self.team.models.set_fallbacks(routes);
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub(crate) fn files(&self) -> &Files {
        &self.files
    }

    /// Asks Crossref about these papers, and answers in the same order. Up to
    /// [`MANY`] of them take one request.
    pub async fn check_many(&self, dois: &[String]) -> Vec<Notice> {
        self.team.search.check_many(dois).await
    }

    /// Asks Crossref which papers the reviews in this report list. Changes
    /// nothing, and leaves out what the user has said already.
    pub async fn included(&self, report: String) -> server::Result<Included> {
        let report = blocking(self.store.clone(), move |s| s.get(&report)).await?;
        if report.sources.len() < 2 {
            return Ok(Included::default());
        }
        let papers: Vec<ReportPaper> = report
            .sources
            .iter()
            .map(|s| ReportPaper {
                id: s.id.clone(),
                title: s.title.clone(),
                doi: s.doi.clone(),
            })
            .collect();
        let found = self.team.search.includes(&papers).await;
        let known = |one: &str, two: &str| {
            let mut sources = report.sources.iter();
            sources.any(|s| s.id == one && s.includes.iter().any(|id| id == two))
        };
        Ok(Included {
            suggestions: found
                .suggestions
                .into_iter()
                .filter(|s| !known(&s.source_id, &s.includes_id))
                .map(|s| MayInclude {
                    source: s.source_id,
                    includes: s.includes_id,
                })
                .collect(),
            unchecked: found
                .unchecked
                .into_iter()
                .map(|u| Unchecked {
                    source: u.source_id,
                    why: u.why,
                })
                .collect(),
        })
    }

    /// Looks in Crossref for the paper behind a reference without a DOI. Changes
    /// nothing. Only the reference is sent, never a line of the draft.
    pub async fn look_up(&self, report: String, source: String) -> server::Result<LookedUp> {
        let report = blocking(self.store.clone(), move |s| s.get(&report)).await?;
        let known = report.sources.iter().find(|s| s.id == source);
        let source = known.ok_or(Problem::NotFound(source))?;
        let no = |why: &str| {
            Ok(LookedUp {
                why: Some(why.to_string()),
                ..LookedUp::default()
            })
        };
        if source.doi.is_some() {
            return no("this paper has a DOI already");
        }
        if is_open(&source.title) {
            return no("there is no reference to look for");
        }
        match self.team.search.look_up(&source.title).await {
            Ok(found) => Ok(LookedUp {
                found: found
                    .into_iter()
                    .map(|(one, notice)| MayBe {
                        doi: one.doi,
                        title: one.title,
                        authors: one.authors,
                        year: one.year,
                        journal: one.journal,
                        notice,
                    })
                    .collect(),
                why: None,
            }),
            Err(_) => no("Crossref couldn't be reached. Try again in a moment"),
        }
    }

    /// Saves the DOI that the user confirmed, and asks right away whether that
    /// paper was retracted. If nobody answers, the daily check asks again.
    pub async fn set_doi(
        &self,
        report: String,
        source: String,
        doi: Option<String>,
    ) -> server::Result<Source> {
        let (id, item) = (report.clone(), source.clone());
        let set = move |s: Store| s.set_doi(&id, &item, doi, Who::User);
        let saved = blocking(self.store.clone(), set).await?;
        let Some(doi) = saved.doi.as_deref() else {
            return Ok(saved);
        };
        let found = self.team.search.check(doi).await;
        if found == Notice::NotChecked {
            return Ok(saved);
        }
        let doi = doi.to_owned();
        let save = move |s: Store| s.save_lookup(&report, &source, &doi, found);
        blocking(self.store.clone(), save).await
    }

    /// Saves a pasted draft, and then looks its papers up in Crossref. That goes
    /// on after the answer. What it doesn't reach is done by the daily check.
    pub async fn save_draft(self: &Arc<Self>, user: User, new: NewDraft) -> server::Result<Report> {
        let save = move |s: Store| s.save_draft(&user, new);
        let report = blocking(self.store.clone(), save).await?;
        let (jobs, id) = (self.clone(), report.id.clone());
        let papers: Vec<(String, String)> = report
            .sources
            .iter()
            .filter_map(|s| Some((s.id.clone(), s.doi.clone()?)))
            .collect();
        tokio::spawn(async move {
            for some in papers.chunks(MANY) {
                let (sources, dois): (Vec<String>, Vec<String>) = some.iter().cloned().unzip();
                let found = jobs.check_many(&dois).await;
                let id = id.clone();
                let save = move |s: Store| {
                    for ((source, doi), found) in sources.iter().zip(&dois).zip(found) {
                        if found != Notice::NotChecked {
                            s.save_lookup(&id, source, doi, found)?;
                        }
                    }
                    Ok(())
                };
                if blocking(jobs.store.clone(), save).await.is_err() {
                    return; // deleted while we asked
                }
            }
        });
        Ok(report)
    }

    /// Carries on with what was going when the program stopped.
    pub fn recover(self: &Arc<Self>) -> server::Result<usize> {
        let jobs = self.store.unfinished_jobs()?;
        for job in &jobs {
            if job.kind == JobKind::Pdf {
                let why = Some("We restarted, and the PDF was not kept. Add it again.");
                self.store.set_job(&job.id, JobState::Failed, why)?;
                continue;
            }
            self.start(&job.id);
        }
        Ok(jobs.len())
    }

    pub async fn ask(self: &Arc<Self>, user: User, question: String) -> server::Result<Job> {
        let work = move |s: Store| s.start_job(&user, JobKind::Report, &question, None);
        let job = blocking(self.store.clone(), work).await?;
        self.start(&job.id);
        Ok(job)
    }

    pub async fn repair(self: &Arc<Self>, user: User, report: String) -> server::Result<Job> {
        let private_ai = self.private_ai;
        let work = move |s: Store| {
            let found = s.get(&report)?;
            if let Some(why) = refused(&found, JobKind::Repair, private_ai) {
                return Err(Problem::Invalid(why).into());
            }
            s.start_job(&user, JobKind::Repair, &found.title, Some(&report))
        };
        let job = blocking(self.store.clone(), work).await?;
        self.start(&job.id);
        Ok(job)
    }

    /// Checks each line of a saved draft against the papers it cites.
    pub async fn check_draft(self: &Arc<Self>, user: User, report: String) -> server::Result<Job> {
        let private_ai = self.private_ai;
        let work = move |s: Store| {
            let found = s.get(&report)?;
            let no = |why: &str| Err(Problem::Invalid(why.to_string()).into());
            if found.kind != Kind::Draft {
                return no("only a draft can be checked against its papers");
            }
            if found.saved_run.is_some() {
                return no("a saved run is a copy of the past, so it can't be checked again");
            }
            if let Some(why) = refused(&found, JobKind::Check, private_ai) {
                return Err(Problem::Invalid(why).into());
            }
            s.start_job(&user, JobKind::Check, &found.title, Some(&report))
        };
        let job = blocking(self.store.clone(), work).await?;
        self.start(&job.id);
        Ok(job)
    }

    /// Checks the lines that wait for one paper against the user's own PDF of
    /// it. `sure` means the user says that it is the right paper.
    pub async fn add_pdf(
        self: &Arc<Self>,
        user: User,
        report: String,
        source: String,
        file: Bytes,
        sure: bool,
    ) -> server::Result<Adding> {
        let draft = {
            let report = report.clone();
            blocking(self.store.clone(), move |s| s.get(&report)).await?
        };
        let no = |why: &str| Err(Problem::Invalid(why.to_string()).into());
        if draft.kind != Kind::Draft {
            return no("a PDF can be added only to a draft");
        }
        if draft.saved_run.is_some() {
            return no("a saved run is a copy of the past, so nothing can be added to it");
        }
        if let Some(why) = refused(&draft, JobKind::Pdf, self.private_ai) {
            return Err(Problem::Invalid(why).into());
        }
        can_add(&draft, &source)?;
        let text = self.files.read_pdf(&user, file).await?;
        let cited = draft.sources.iter().find(|s| s.id == source);
        if !sure && !cited.is_some_and(|cited| looks_like(&text, cited)) {
            return Ok(Adding::NotSure);
        }
        let title = draft.title;
        let work = move |s: Store| s.start_job(&user, JobKind::Pdf, &title, Some(&report));
        let job = blocking(self.store.clone(), work).await?;
        let mut added = Added::new(source, &text);
        added.doi = cited.and_then(|s| s.doi.clone());
        self.added().insert(job.id.clone(), added);
        self.start(&job.id);
        Ok(Adding::Started(job))
    }

    /// Looks for a second paper for the lines that have only one.
    pub async fn second(self: &Arc<Self>, user: User, report: String) -> server::Result<Job> {
        let private_ai = self.private_ai;
        let work = move |s: Store| {
            let found = s.get(&report)?;
            let no = |why: &str| Err(Problem::Invalid(why.to_string()).into());
            if found.saved_run.is_some() {
                return no("a saved run is a copy of the past, so nothing can be added to it");
            }
            if let Some(why) = refused(&found, JobKind::Second, private_ai) {
                return Err(Problem::Invalid(why).into());
            }
            s.start_job(&user, JobKind::Second, &found.title, Some(&report))
        };
        let job = blocking(self.store.clone(), work).await?;
        self.start(&job.id);
        Ok(job)
    }

    pub async fn list(&self, user: User) -> server::Result<Vec<Job>> {
        blocking(self.store.clone(), move |s| s.jobs_for(&user)).await
    }

    /// The job, and what the agents have so far.
    pub async fn show(&self, user: User, id: String) -> server::Result<(Job, Option<Run>)> {
        let job = {
            let id = id.clone();
            blocking(self.store.clone(), move |s| s.job_for(&user, &id)).await?
        };
        Ok((job, self.load(&id)?))
    }

    /// The user accepts the plan, or their own version of it.
    pub async fn approve(
        self: &Arc<Self>,
        user: User,
        id: String,
        plan: Vec<String>,
    ) -> server::Result<Job> {
        let plan: Vec<String> = plan.iter().map(|p| p.trim().to_string()).collect();
        let whole = |p: &String| !p.is_empty() && p.chars().count() <= MAX_PART;
        if !(1..=MAX_PARTS).contains(&plan.len()) || !plan.iter().all(whole) {
            let why =
                format!("a plan has 1 to {MAX_PARTS} parts, each up to {MAX_PART} characters");
            return Err(Problem::Invalid(why).into());
        }
        self.change(user, id, "there is no plan waiting for you", |run| {
            !run.plan.is_empty() && run.approve(plan)
        })
        .await
    }

    /// Searches again instead of repeating the step that failed.
    pub async fn search_again(self: &Arc<Self>, user: User, id: String) -> server::Result<Job> {
        self.change(
            user,
            id,
            "this run is not waiting for you",
            Run::search_again,
        )
        .await
    }

    /// Carries on after a limit, a failure or a question to the user.
    pub async fn resume(self: &Arc<Self>, user: User, id: String) -> server::Result<Job> {
        let (job, _) = self.show(user.clone(), id.clone()).await?;
        if job.state == JobState::NeedsUser {
            let why = "approve the plan first";
            return self.change(user, id, why, Run::retry).await;
        }
        if job.state == JobState::Done {
            return Err(Problem::Invalid("this run is done".to_string()).into());
        }
        if job.kind == JobKind::Pdf && !matches!(job.state, JobState::Queued | JobState::Working) {
            return Err(Problem::Invalid(NOT_KEPT.to_string()).into());
        }
        self.queue(user, id).await
    }

    pub async fn delete(&self, user: User, id: String) -> server::Result<()> {
        let store = self.store.clone();
        {
            let (user, id) = (user.clone(), id.clone());
            blocking(store.clone(), move |s| s.job_for(&user, &id)).await?;
        }
        let task = self.going().remove(&id);
        if let Some(task) = task {
            task.abort();
        }
        self.added().remove(&id);
        blocking(store, move |s| s.delete_job(&user, &id)).await
    }

    /// Changes a run that waits for the user, and puts it back in the queue.
    async fn change(
        self: &Arc<Self>,
        user: User,
        id: String,
        or: &str,
        change: impl FnOnce(&mut Run) -> bool,
    ) -> server::Result<Job> {
        let (job, run) = self.show(user.clone(), id.clone()).await?;
        let mut run = run.filter(|_| job.state == JobState::NeedsUser);
        if !run.as_mut().is_some_and(change) {
            return Err(Problem::Invalid(or.to_string()).into());
        }
        // Queued first. It fails if the user has something else going, and then
        // the run must stay as it was.
        let queued = {
            let id = id.clone();
            let user = user.clone();
            blocking(self.store.clone(), move |s| s.queue_job(&user, &id)).await?
        };
        if queued {
            if let Some(run) = &run
                && let Err(e) = self.runs.save(run)
            {
                let id = id.clone();
                let message = job.message.clone();
                let _ = blocking(self.store.clone(), move |s| {
                    s.set_job(&id, JobState::NeedsUser, message.as_deref())
                })
                .await;
                return Err(saving(e));
            }
            self.start(&id);
        }
        blocking(self.store.clone(), move |s| s.job_for(&user, &id)).await
    }

    async fn queue(self: &Arc<Self>, user: User, id: String) -> server::Result<Job> {
        let (job, started) = blocking(self.store.clone(), move |s| {
            let started = s.queue_job(&user, &id)?;
            Ok((s.job_for(&user, &id)?, started))
        })
        .await?;
        if started {
            self.start(&job.id);
        }
        Ok(job)
    }

    fn start(self: &Arc<Self>, id: &str) {
        let (jobs, id) = (self.clone(), id.to_string());
        // Held until the task is on the list, so it can't end before that.
        let mut going = self.going();
        let task = tokio::spawn({
            let id = id.clone();
            async move {
                let Ok(_slot) = jobs.slots.acquire().await else {
                    return;
                };
                let mut watch = Watch {
                    jobs: &jobs,
                    id: &id,
                    ended: false,
                };
                JOB.scope(id.clone(), jobs.work(&id)).await;
                watch.ended = true;
            }
        });
        going.insert(id, task.abort_handle());
    }

    async fn work(&self, id: &str) {
        let done = match self.store.set_job(id, JobState::Working, None) {
            Ok(()) => self.steps(id).await,
            Err(e) => Err(Error::Store(e.to_string())),
        };
        let (state, message) = match done {
            Ok(end) => end,
            Err(e) => {
                // It may have been deleted while it was going.
                if self.store.job(id).is_err() {
                    return;
                }
                let stopped = matches!(e, Error::LimitReached(_) | Error::MissingKey(_));
                let reached = self.limits.reached(&self.store, id).ok().flatten();
                self.alerts.send(kind(&e), id);
                match stopped {
                    true => (JobState::Paused, Some(reached.unwrap_or(e.to_string()))),
                    false => (JobState::Failed, Some(told(id, &e))),
                }
            }
        };
        if state != JobState::Done
            && let Err(e) = self.store.set_job(id, state, message.as_deref())
        {
            eprintln!("{e}");
            self.alerts.send("could not save the state of a job", id);
        }
    }

    async fn steps(&self, id: &str) -> Result<(JobState, Option<String>), Error> {
        let store = |e: server::Error| Error::Store(e.to_string());
        let job = self.store.job(id).map_err(store)?;
        // The setting may have changed since this job was queued.
        if !self.private_ai
            && let Some(report) = &job.report
            && let Some(why) = refused(
                &self.store.get(report).map_err(store)?,
                job.kind,
                self.private_ai,
            )
        {
            return Ok((JobState::Failed, Some(why)));
        }
        if let (JobKind::Repair, Some(report)) = (job.kind, &job.report) {
            let proof = find_proof(
                &self.team.models,
                self.team.writer,
                &self.team.search,
                &self.store,
                report,
            )
            .await?;
            let message = (!proof.left.is_empty()).then(|| {
                let lines = proof.left.join(", ");
                format!("Found no new proof for {lines}. You decide what to do with it.")
            });
            let message = message.as_deref();
            self.store.finish_job(id, report, message).map_err(store)?;
            return Ok((JobState::Done, None));
        }

        if let (JobKind::Check, Some(report)) = (job.kind, &job.report) {
            let (models, web) = (&self.team.models, self.team.search.web());
            let say = check(models, &self.library, web, &self.store, id, report).await?;
            self.store
                .finish_job(id, report, say.as_deref())
                .map_err(store)?;
            return Ok((JobState::Done, None));
        }

        if let (JobKind::Pdf, Some(report)) = (job.kind, &job.report) {
            let Some(added) = self.added().remove(id) else {
                return Err(Error::Api(NOT_KEPT.into()));
            };
            let (models, web) = (&self.team.models, self.team.search.web());
            let say = check_added(models, &self.library, web, &self.store, report, &added).await?;
            self.store
                .finish_job(id, report, Some(&say))
                .map_err(store)?;
            return Ok((JobState::Done, None));
        }

        if let (JobKind::Second, Some(report)) = (job.kind, &job.report) {
            let (models, search) = (&self.team.models, &self.team.search);
            let before = self
                .store
                .found_before(JobKind::Second, report)
                .map_err(store)?;
            let had = had_a_turn(&before);
            let found =
                find_second(models, search, &self.store, report, self.private_ai, &had).await?;
            let ids = serde_json::to_value(&found).map_err(|e| Error::Store(e.to_string()))?;
            self.store.set_found(id, &ids).map_err(store)?;
            let say = second_said(&found);
            self.store
                .finish_job(id, report, Some(&say))
                .map_err(store)?;
            return Ok((JobState::Done, None));
        }

        let mut run = match self.runs.load(id)? {
            Some(run) => run,
            None => Run::new(id, &job.title, Vec::new()),
        };
        if run.state == State::AwaitingApproval {
            if run.plan.is_empty() {
                run.plan = plan(&self.team.models, &run.question).await?;
                self.runs.save(&run)?;
            }
            return Ok((JobState::NeedsUser, None));
        }
        advance(&mut run, &self.team, &self.runs).await?;
        if let State::AskUser { problem, .. } = run.state {
            return Ok((JobState::NeedsUser, Some(problem)));
        }
        let owner = self.store.job_owner(id).map_err(store)?;
        let report = publish_for(&run, &self.store, &owner)?;
        self.store.finish_job(id, &report, None).map_err(store)?;
        Ok((JobState::Done, None))
    }

    fn load(&self, id: &str) -> server::Result<Option<Run>> {
        self.runs.load(id).map_err(saving)
    }
}

impl<T: Transport, H> Jobs<T, H> {
    fn going(&self) -> std::sync::MutexGuard<'_, HashMap<String, AbortHandle>> {
        self.going.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn added(&self) -> std::sync::MutexGuard<'_, HashMap<String, Added>> {
        self.added.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Takes a job off the list when its task ends, and marks it as failed if the
/// code under it panicked. Else it would say "working" until the next restart.
struct Watch<'a, T: Transport, H> {
    jobs: &'a Jobs<T, H>,
    id: &'a str,
    ended: bool,
}

impl<T: Transport, H> Drop for Watch<'_, T, H> {
    fn drop(&mut self) {
        self.jobs.going().remove(self.id);
        self.jobs.added().remove(self.id);
        // Not ended and no panic means the user deleted it.
        if self.ended || !std::thread::panicking() {
            return;
        }
        let why = Some("Something went wrong on our side. Try again.");
        let _ = self.jobs.store.set_job(self.id, JobState::Failed, why);
        self.jobs.alerts.send("a job crashed", self.id);
    }
}

/// The lines earlier searches looked at, the latest first.
fn had_a_turn(before: &[Value]) -> Vec<String> {
    let lines = before
        .iter()
        .filter_map(|found| found["lines"].as_array())
        .flat_map(|lines| lines.iter().rev());
    lines
        .filter_map(|l| Some(l["line"].as_str()?.to_string()))
        .collect()
}

/// What the search for a second paper found, in words.
fn second_said(found: &SecondSearch) -> String {
    let lines = |which: fn(&Second) -> bool| {
        let ids = found.lines.iter().filter(|l| which(l));
        ids.map(|l| l.line.as_str()).collect::<Vec<_>>().join(", ")
    };
    let mut say = Vec::new();
    for (lines, what) in [
        (lines(|l| !l.backs.is_empty()), "Found a paper that backs"),
        (
            lines(|l| !l.against.is_empty()),
            "Found a paper that disagrees with",
        ),
        (
            lines(|l| l.backs.is_empty() && l.against.is_empty()),
            "Found nothing for",
        ),
        (found.left.join(", "), "Ask again to search for"),
    ] {
        if !lines.is_empty() {
            say.push(format!("{what} {lines}."));
        }
    }
    match say.is_empty() {
        true => "No line that is still up has only one paper, so nothing was searched.".into(),
        false => say.join(" "),
    }
}

fn refused(report: &Report, kind: JobKind, private_ai: bool) -> Option<String> {
    if private_ai || report.kind != Kind::Draft {
        return None;
    }
    let reason = match kind {
        JobKind::Repair => "the agents can't look for new proof for it",
        JobKind::Check => "its lines can't be checked against the papers yet",
        JobKind::Pdf => "its lines can't be checked against a PDF yet",
        JobKind::Second => "the agents can't look for a second paper for it",
        JobKind::Report => return None,
    };
    Some(format!(
        "a private draft can't go to the free AI we use now, so {reason}"
    ))
}

fn saving(e: Error) -> server::Error {
    server::Error::Database(e.to_string())
}

/// What the user is told. The details of a database error are for us.
fn told(id: &str, error: &Error) -> String {
    if let Error::Store(details) = error {
        eprintln!("job {id}: {details}");
        return "Something went wrong on our side. Try again.".to_string();
    }
    error.to_string()
}

/// For our own log, which must not hold what the user or a model wrote.
fn kind(error: &Error) -> &'static str {
    match error {
        Error::MissingKey(_) => "a job stopped: an API key is missing",
        Error::LimitReached(_) => "a job stopped: an AI limit was reached",
        Error::Api(_) => "a job failed: a service did not answer",
        Error::BadReply(_) => "a job failed: an AI answer could not be used",
        Error::Store(_) => "a job failed: the database",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lines_searched_before_are_listed_from_the_latest() {
        let search = |lines: &[&str]| {
            let lines: Vec<Value> = lines.iter().map(|l| json!({ "line": l })).collect();
            json!({ "lines": lines, "left": [] })
        };
        // The newest search comes first, and its last line was the latest.
        let before = [search(&["l4", "l1"]), search(&["l1", "l2", "l3"])];
        assert_eq!(had_a_turn(&before), ["l1", "l4", "l3", "l2", "l1"]);
    }

    struct NoAi;
    impl Transport for NoAi {
        async fn post(
            &self,
            _: &str,
            _: &[(&str, String)],
            _: &Value,
        ) -> Result<agents::Reply, String> {
            Err("unused".into())
        }
    }

    struct NoWeb;
    impl Fetch for NoWeb {
        async fn get(&self, _: &str) -> Result<search::Page, String> {
            Err("unused".into())
        }
    }

    #[tokio::test]
    async fn deleting_a_queued_pdf_job_drops_its_added_text() {
        let store = Store::in_memory().unwrap();
        let owner = store.sign_up("me@example.com", "a long password").unwrap();
        let report = store
            .create_for(&owner, Kind::Draft, "Draft", Who::User)
            .unwrap();
        let job = store
            .start_job(&owner, JobKind::Pdf, "Draft", Some(&report.id))
            .unwrap();
        let runs = agents::Store::in_memory().unwrap();
        let jobs = Jobs::new(
            store,
            runs,
            Setup {
                ai: NoAi,
                web: NoWeb,
                keys: agents::Keys::default(),
                openalex_key: None,
                writer: Tier::Lite,
                limits: Limits::default(),
                alerts: Arc::new(Alerts::new(None)),
                private_ai: true,
                program: PathBuf::new(),
            },
        );
        jobs.added()
            .insert(job.id.clone(), Added::new("s1".into(), "paper text"));
        assert!(jobs.added().contains_key(&job.id));

        jobs.delete(owner, job.id.clone()).await.unwrap();
        assert!(!jobs.added().contains_key(&job.id));
    }
}
