//! Keeps the claim record in SQLite. The rules live in `tekmerion-core`; this
//! loads a report, lets the rules change it, and saves what changed together
//! with a row in the log.

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tekmerion_core::{
    Changes, Claim, Counts, Kind, Line, LinkedBy, Links, NewClaim, NewDraft, NewLine, NewSource,
    Notice, Problem, Report, Review, Source, Suggestion, Verdict,
};

use crate::accounts::User;

/// Run in order, each one once. To change the tables, add a step at the end.
const STEPS: [&str; 13] = [
    include_str!("schema.sql"),
    "ALTER TABLE lines ADD COLUMN dropped INTEGER NOT NULL DEFAULT 0;",
    "ALTER TABLE reports ADD COLUMN saved_run TEXT;",
    include_str!("accounts.sql"),
    include_str!("jobs.sql"),
    include_str!("news.sql"),
    include_str!("resets.sql"),
    include_str!("space.sql"),
    "ALTER TABLE jobs ADD COLUMN found TEXT;",
    // The draft that this one is a new version of.
    "ALTER TABLE reports ADD COLUMN before TEXT REFERENCES reports (id) ON DELETE SET NULL;
     CREATE INDEX reports_by_before ON reports (before);",
    include_str!("shares.sql"),
    // Google's id for a user who signs in with it. Without a password of their
    // own, `password` is empty.
    "ALTER TABLE users ADD COLUMN google TEXT;
     CREATE UNIQUE INDEX users_by_google ON users (google);",
    "ALTER TABLE reports ADD COLUMN deleted_job_tokens INTEGER NOT NULL DEFAULT 0;",
];

#[derive(Debug)]
pub enum Error {
    /// The caller asked for something the record does not allow.
    Problem(Problem),
    NotSignedIn,
    WrongPassword,
    TooManyTries,
    /// Too many new accounts at once, whoever is making them.
    TooManyAccounts,
    /// Someone without a password must show in another way that it is them.
    SignInAgain,
    /// No mail server is set up.
    NoMail,
    /// Signing in with Google is not set up.
    NoGoogle,
    /// The database has reached the size it may have.
    Full,
    Database(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Problem(p) => write!(f, "{p}"),
            Error::NotSignedIn => write!(f, "sign in first"),
            Error::WrongPassword => write!(f, "the email or the password is wrong"),
            Error::TooManyTries => write!(f, "too many tries. Wait 15 minutes"),
            Error::TooManyAccounts => {
                write!(f, "too many new accounts right now. Try again in an hour")
            }
            Error::SignInAgain => write!(f, "sign in with Google again first"),
            Error::NoMail => write!(f, "we can't send emails yet"),
            Error::NoGoogle => write!(f, "signing in with Google is not set up"),
            Error::Full => write!(
                f,
                "there is no room for more right now. What is saved is safe"
            ),
            Error::Database(m) => write!(f, "database: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<Problem> for Error {
    fn from(p: Problem) -> Self {
        Error::Problem(p)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) {
            return Error::Full;
        }
        Error::Database(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Database(e.to_string())
    }
}

type Result<T> = std::result::Result<T, Error>;

/// Who made a change. An agent gives its name.
#[derive(Clone, Copy, Debug)]
pub enum Who<'a> {
    User,
    Agent(&'a str),
}

impl Who<'_> {
    fn name(&self) -> &str {
        match self {
            Who::User => "user",
            Who::Agent(name) => name,
        }
    }

    fn linked_by(&self) -> LinkedBy {
        match self {
            Who::User => LinkedBy::User,
            Who::Agent(_) => LinkedBy::Agent,
        }
    }
}

/// What was found in a paper for one citation of a draft.
#[derive(Debug)]
pub struct Checked {
    pub source: String,
    pub doi: Option<String>,
    pub claim: String,
    /// The paper's own words, or nothing.
    pub quote: String,
    pub verdict: Option<Verdict>,
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub created_at: String,
    pub saved_run: Option<String>,
    /// The earlier version of this draft, if there is one.
    pub before: Option<String>,
}

/// One of the user's reports, with how its lines stand now.
#[derive(Debug, Serialize)]
pub struct Overview {
    #[serde(flatten)]
    pub summary: Summary,
    pub lines: Counts,
    /// How many lines to look at first. See [`Report::need_attention`].
    pub attention: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub n: i64,
    pub at: String,
    pub who: String,
    pub action: String,
    pub target: String,
    /// The whole item after the change.
    pub detail: Value,
}

/// A report and everything that happened to it, as one file. It has no keys in
/// it, but it does have the user's text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedRun {
    /// Goes up when the shape of this file changes.
    pub version: u32,
    pub saved_at: String,
    pub report: Report,
    pub log: Vec<Entry>,
}

const SAVED_RUN_VERSION: u32 = 1;
const MAX_WHO: usize = 100;
/// The most lines and references in one draft. A thesis chapter has fewer.
const MAX_LINES: usize = 1_000;
const MAX_REFERENCES: usize = 300;
/// One user's reports, so nobody can fill the disk for everyone.
const MAX_REPORTS: i64 = 100;
/// In bytes, for all of one user's reports: two of the longest drafts, or about
/// 40 usual ones. Past it nothing new can be saved, but there is some more room
/// for work on what they have.
const MAX_SPACE: i64 = 5 * 1024 * 1024;
const MORE_SPACE: i64 = 1024 * 1024;

#[derive(Clone)]
pub struct Store(Arc<Mutex<Connection>>);

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::setup(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::setup(Connection::open_in_memory()?)
    }

    fn setup(mut db: Connection) -> Result<Self> {
        db.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;
             PRAGMA secure_delete = ON;",
        )?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done: u32 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let Some(left) = STEPS.get(done as usize..) else {
            return Err(Error::Database(format!(
                "this file has version {done}, and this program knows only {}",
                STEPS.len()
            )));
        };
        for step in left {
            tx.execute_batch(step)?;
        }
        tx.pragma_update(None, "user_version", STEPS.len() as u32)?;
        tx.commit()?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    /// How big the file may get, in MB. A change that needs more is refused with
    /// [`Error::Full`], and reading and deleting still work. Without this the
    /// disk could fill up, and then the backups fail too.
    pub fn limit_size(&self, mb: u32) -> Result<()> {
        let db = self.db();
        let page: i64 = db.query_row("PRAGMA page_size", [], |r| r.get(0))?;
        db.query_row(
            &format!(
                "PRAGMA max_page_count = {}",
                (i64::from(mb) * 1024 * 1024 / page).max(1)
            ),
            [],
            |_| Ok(()),
        )?;
        Ok(())
    }

    /// A report with no owner, which nobody can open over HTTP.
    pub fn create(&self, kind: Kind, title: &str, who: Who) -> Result<Report> {
        self.create_owned(None, kind, title, who)
    }

    pub fn create_for(&self, owner: &User, kind: Kind, title: &str, who: Who) -> Result<Report> {
        self.create_owned(Some(owner), kind, title, who)
    }

    fn create_owned(
        &self,
        owner: Option<&User>,
        kind: Kind,
        title: &str,
        who: Who,
    ) -> Result<Report> {
        self.write(|tx| {
            let id = uuid::Uuid::new_v4().to_string();
            let report = Report::new(id, kind, title, &now(tx)?)?;
            insert_report(tx, &report, owner)?;
            log(tx, &report.id, who, "report_created", &report.id, &report)?;
            fits(tx, &report.id, who, MAX_SPACE)?;
            Ok(report)
        })
    }

    /// Saves a pasted draft: its papers, its lines, and which line cites which
    /// paper. Nobody has checked yet that a paper says what its line says, so
    /// the lines start as "not checked". A paper listed twice is one source.
    pub fn save_draft(&self, owner: &User, new: NewDraft) -> Result<Report> {
        for (what, have, most) in [
            ("lines", new.lines.len(), MAX_LINES),
            ("references", new.references.len(), MAX_REFERENCES),
        ] {
            if have == 0 || have > most {
                let why = format!("a draft needs 1 to {most} {what}, and this has {have}");
                return Err(Problem::Invalid(why).into());
            }
        }
        if new.other_dois.len() > 2 * MAX_REFERENCES {
            let why = format!("a draft can have at most {} other DOIs", 2 * MAX_REFERENCES);
            return Err(Problem::Invalid(why).into());
        }
        self.write(|tx| {
            let id = uuid::Uuid::new_v4().to_string();
            let now = now(tx)?;
            let mut report = Report::new(id.clone(), Kind::Draft, &new.title, &now)?;
            insert_report(tx, &report, Some(owner))?;
            if let Some(before) = &new.replaces {
                let set = tx.execute(
                    "UPDATE reports SET before = ?2 WHERE id = ?1 AND EXISTS (
                         SELECT 1 FROM reports
                         WHERE id = ?2 AND owner = ?3 AND kind = ?4 AND saved_run IS NULL)",
                    params![id, before, owner.id, word(&Kind::Draft)?],
                )?;
                if set == 0 {
                    return Err(Problem::NotFound(format!("draft {before}")).into());
                }
            }
            log(tx, &id, Who::User, "report_created", &id, &report)?;

            let mut sources = Vec::with_capacity(new.references.len());
            for reference in new.references {
                let same = reference.doi.as_deref().and_then(|d| report.with_doi(d));
                if let Some(same) = same {
                    sources.push(same.id.clone());
                    continue;
                }
                let source = report.add_source(reference)?;
                add(tx, &id, "source_added", &source)?;
                sources.push(source.id);
            }
            // The user wrote the draft, but a program read what it cites.
            let reader = Who::Agent("Draft reader");
            for other in new.other_dois {
                let missing =
                    || Problem::Invalid("a DOI is for a reference that isn't there".into());
                let paper = sources.get(other.reference).ok_or_else(missing)?;
                let second = match report.with_doi(&other.doi) {
                    Some(same) => same.id.clone(),
                    None => {
                        let title = report.sources.iter().find(|s| s.id == *paper);
                        let source = report.add_source(NewSource {
                            title: title.ok_or_else(missing)?.title.clone(),
                            doi: Some(other.doi),
                            ..NewSource::default()
                        })?;
                        add(tx, &id, "source_added", &source)?;
                        source.id
                    }
                };
                // One paper under two DOIs, so neither is proof next to the other.
                for (one, two) in [(paper, &second), (&second, paper)] {
                    let mut includes = match report.sources.iter().find(|s| s.id == *one) {
                        Some(source) if one != two => source.includes.clone(),
                        _ => continue,
                    };
                    if !includes.contains(two) {
                        includes.push(two.clone());
                        let source = report.set_includes(one, includes)?;
                        source.save(tx, &id)?;
                        log(tx, &id, reader, "includes_set", &source.id, &source)?;
                    }
                }
            }
            for line in new.lines {
                let mut cited: Vec<&String> = Vec::new();
                for &n in &line.cites {
                    let source = sources.get(n).ok_or_else(|| {
                        Problem::Invalid(format!("a line cites reference {n}, which isn't there"))
                    })?;
                    if !cited.contains(&source) {
                        cited.push(source);
                    }
                }
                let mut claims = Vec::with_capacity(cited.len());
                for source in cited {
                    let claim = NewClaim {
                        source_id: source.clone(),
                        text: line.text.clone(),
                        quote: String::new(),
                    };
                    let claim = report.add_claim(claim, &now)?;
                    add(tx, &id, "claim_added", &claim)?;
                    claims.push(claim.id);
                }
                let line = NewLine {
                    text: line.text,
                    claims,
                    rests_on: Vec::new(),
                };
                // An agent's link, so the agents may still add what it rests on.
                let line = report.add_line(line, reader.linked_by())?;
                line.save(tx, &id)?;
                log(tx, &id, reader, "line_added", &line.id, &line)?;
            }
            fits(tx, &id, Who::User, MAX_SPACE)?;
            Ok(report)
        })
    }

    /// Saves the words that were found for a draft's citations, and whether they
    /// back the line. One that got its words in the meantime is left alone.
    pub fn save_check(
        &self,
        report: &str,
        found: &[Checked],
        mut note: Option<&str>,
    ) -> Result<bool> {
        self.write(|tx| {
            let mut loaded = load(tx, report)?;
            let mut saved = false;
            for one in found {
                if !loaded
                    .sources
                    .iter()
                    .any(|s| s.id == one.source && s.doi == one.doi)
                {
                    continue;
                }
                let claim = loaded.claims.iter().find(|c| c.id == one.claim);
                if claim.is_none_or(|c| c.source_id != one.source || !c.quote.trim().is_empty()) {
                    continue;
                }
                if let Some(what) = note.take() {
                    log(tx, report, Who::User, "step", report, &what)?;
                }
                saved = true;
                if !one.quote.trim().is_empty() {
                    let claim = loaded.set_quote(&one.claim, &one.quote)?;
                    claim.save(tx, report)?;
                    let who = Who::Agent("Extractor");
                    log(tx, report, who, "quote_added", &claim.id, &claim)?;
                }
                if let Some(verdict) = one.verdict {
                    let review = Review {
                        verdict,
                        origin: None,
                        disputed_by: Vec::new(),
                    };
                    let claim = loaded.set_review(&one.claim, review)?;
                    claim.save(tx, report)?;
                    let who = Who::Agent("Skeptic");
                    log(tx, report, who, "claim_checked", &claim.id, &claim)?;
                }
            }
            Ok(saved)
        })
    }

    /// Saves which earlier lines each line rests on. A link that the user set
    /// stays, and so does what a line cites.
    pub fn save_links(&self, report: &str, links: Vec<(String, Vec<String>)>) -> Result<()> {
        self.write(|tx| {
            let mut loaded = load(tx, report)?;
            for (id, rests_on) in links {
                let Some(line) = loaded.lines.iter().find(|l| l.id == id) else {
                    continue;
                };
                if line.linked_by == LinkedBy::User || line.rests_on == rests_on {
                    continue;
                }
                let links = Links {
                    claims: line.claims.clone(),
                    rests_on,
                };
                let line = loaded.set_links(&id, links, LinkedBy::Agent)?;
                line.save(tx, report)?;
                let who = Who::Agent("Analyst");
                log(tx, report, who, "links_set", &line.id, &line)?;
            }
            Ok(())
        })
    }

    /// Every report, whoever owns it. Newest first.
    pub fn list(&self) -> Result<Vec<Summary>> {
        self.summaries("1 = 1", [])
    }

    pub fn list_for(&self, owner: &User) -> Result<Vec<Summary>> {
        self.summaries("owner = ?1", [&owner.id])
    }

    /// The user's reports, newest first, with how their lines stand.
    pub fn overview(&self, owner: &User) -> Result<Vec<Overview>> {
        let mut all = Vec::new();
        for summary in self.list_for(owner)? {
            // One at a time, so a long list doesn't hold everyone else up.
            let report = match self.get(&summary.id) {
                Err(Error::Problem(Problem::NotFound(_))) => continue, // just deleted
                report => report?,
            };
            let lines = report.counts();
            let attention = report.need_attention();
            all.push(Overview {
                summary,
                lines,
                attention,
            });
        }
        Ok(all)
    }

    /// What this draft changed since the version before it, if there is one.
    pub fn changes(&self, id: &str) -> Result<Option<Changes>> {
        let (report, old) = {
            let mut db = self.db();
            let tx = db.transaction()?;
            let report = load(&tx, id)?;
            let sql = "SELECT before FROM reports WHERE id = ?1";
            let before: Option<String> = tx.query_row(sql, [id], |r| r.get(0))?;
            let Some(before) = before else {
                return Ok(None);
            };
            (report, load(&tx, &before)?)
        };
        Ok(Some(report.changes_since(&old)))
    }

    pub fn owns(&self, user: &User, report: &str) -> Result<bool> {
        Ok(self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM reports WHERE id = ?1 AND owner = ?2)",
            [report, &user.id],
            |r| r.get(0),
        )?)
    }

    /// Takes away the report and everything saved about it: the draft, the
    /// quotes and the log. The space is overwritten, so the text is not left in
    /// the file.
    pub fn delete(&self, report: &str) -> Result<()> {
        self.write(|tx| {
            if !erase(tx, report)? {
                return Err(Problem::NotFound(format!("report {report}")).into());
            }
            Ok(())
        })?;
        self.empty_wal()
    }

    /// Recent changes also sit in a second file, next to the database.
    pub(crate) fn empty_wal(&self) -> Result<()> {
        self.db()
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    fn summaries(&self, which: &str, values: impl rusqlite::Params) -> Result<Vec<Summary>> {
        let db = self.db();
        let mut query = db.prepare(&format!(
            "SELECT id, kind, title, created_at, saved_run, before FROM reports
             WHERE {which} ORDER BY rowid DESC"
        ))?;
        let rows = query.query_map(values, |r| {
            Ok(Summary {
                id: r.get(0)?,
                kind: unword(r, 1)?,
                title: r.get(2)?,
                created_at: r.get(3)?,
                saved_run: r.get(4)?,
                before: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get(&self, id: &str) -> Result<Report> {
        // One transaction, so a change in between can't mix two versions.
        load(&self.db().transaction()?, id)
    }

    pub fn log(&self, id: &str) -> Result<Vec<Entry>> {
        let mut db = self.db();
        let tx = db.transaction()?;
        load(&tx, id)?;
        entries(&tx, id)
    }

    /// The report as it was after row `n` of its log.
    pub fn get_at(&self, id: &str, n: i64) -> Result<Report> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let now = load(&tx, id)?;
        let mut log = entries(&tx, id)?;
        let missing = || Problem::NotFound(format!("log row {n}"));
        let at = log.iter().position(|e| e.n == n).ok_or_else(missing)?;
        log.truncate(at + 1);
        let mut then = replay(&log)?.ok_or_else(missing)?;
        // The first rows of a saved run are from before it was opened here. It
        // must still never look like a live run.
        then.id = now.id;
        then.saved_run = now.saved_run;
        Ok(then)
    }

    /// Adds a row about something an agent did that changed nothing, such as a
    /// search.
    pub fn note(&self, report: &str, who: Who, what: &str) -> Result<()> {
        self.write(|tx| {
            load(tx, report)?;
            log(tx, report, who, "step", report, &what)
        })
    }

    pub fn save_run(&self, id: &str) -> Result<SavedRun> {
        let mut db = self.db();
        let tx = db.transaction()?;
        Ok(SavedRun {
            version: SAVED_RUN_VERSION,
            saved_at: now(&tx)?,
            report: load(&tx, id)?,
            log: entries(&tx, id)?,
        })
    }

    /// Opens a saved run as a new report, marked as saved. Needs no network.
    pub fn open_run(&self, run: &SavedRun, who: Who) -> Result<Report> {
        self.open_run_owned(None, run, who)
    }

    pub fn open_run_for(&self, owner: &User, run: &SavedRun, who: Who) -> Result<Report> {
        self.open_run_owned(Some(owner), run, who)
    }

    fn open_run_owned(&self, owner: Option<&User>, run: &SavedRun, who: Who) -> Result<Report> {
        if run.version != SAVED_RUN_VERSION {
            let why = format!("this program can't open version {} files", run.version);
            return Err(Problem::Invalid(why).into());
        }
        self.write(|tx| {
            if !is_time(tx, &run.saved_at) {
                return Err(Problem::Invalid("saved_at is not a time".to_string()).into());
            }
            let (mut report, log_rows) = rerun(tx, &run.log)?;
            if report != run.report {
                let why = "the log in this file does not lead to its report".to_string();
                return Err(Problem::Invalid(why).into());
            }
            report.id = uuid::Uuid::new_v4().to_string();
            report.saved_run = Some(run.saved_at.clone());
            insert_report(tx, &report, owner)?;
            for s in &report.sources {
                s.save(tx, &report.id)?;
            }
            for c in &report.claims {
                c.save(tx, &report.id)?;
            }
            for l in &report.lines {
                l.save(tx, &report.id)?;
            }
            for e in &log_rows {
                add_row(tx, &report.id, e)?;
            }
            log(
                tx,
                &report.id,
                who,
                "saved_run_opened",
                &report.id,
                &run.saved_at,
            )?;
            fits(tx, &report.id, who, MAX_SPACE)?;
            Ok(report)
        })
    }

    pub fn add_source(&self, report: &str, new: NewSource, who: Who) -> Result<Source> {
        self.change(report, who, "source_added", |r, _| r.add_source(new))
    }

    /// `None` takes the DOI away.
    pub fn set_doi(
        &self,
        report: &str,
        source: &str,
        doi: Option<String>,
        who: Who,
    ) -> Result<Source> {
        self.change(report, who, "doi_set", |r, _| r.set_doi(source, doi))
    }

    /// The first lookup of a reference, before any daily news about it.
    pub fn save_lookup(
        &self,
        report: &str,
        source: &str,
        doi: &str,
        notice: Notice,
    ) -> Result<Source> {
        self.write(|tx| {
            let mut loaded = load(tx, report)?;
            let current = loaded
                .sources
                .iter()
                .find(|s| s.id == source)
                .ok_or_else(|| Problem::NotFound(format!("source {source}")))?;
            if current.doi.as_deref() != Some(doi) {
                return Ok(current.clone());
            }
            let item = loaded.set_notice(source, notice, None)?;
            let who = Who::Agent("Retraction check");
            item.save(tx, report)?;
            log(tx, report, who, "source_checked", source, &item)?;
            fits(tx, report, who, MAX_SPACE + MORE_SPACE)?;
            Ok(item)
        })
    }

    pub fn set_notice(
        &self,
        report: &str,
        source: &str,
        notice: Notice,
        date: Option<String>,
        who: Who,
    ) -> Result<Source> {
        self.change(report, who, "source_checked", |r, _| {
            r.set_notice(source, notice, date)
        })
    }

    pub fn set_includes(
        &self,
        report: &str,
        source: &str,
        includes: Vec<String>,
        who: Who,
    ) -> Result<Source> {
        self.change(report, who, "includes_set", |r, _| {
            r.set_includes(source, includes)
        })
    }

    pub fn cross_out(&self, report: &str, source: &str, on: bool, who: Who) -> Result<Source> {
        let action = if on { "crossed_out" } else { "put_back" };
        self.change(report, who, action, |r, _| r.cross_out(source, on))
    }

    pub fn add_claim(&self, report: &str, new: NewClaim, who: Who) -> Result<Claim> {
        self.change(report, who, "claim_added", |r, now| r.add_claim(new, now))
    }

    pub fn set_review(&self, report: &str, claim: &str, review: Review, who: Who) -> Result<Claim> {
        self.change(report, who, "claim_checked", |r, _| {
            r.set_review(claim, review)
        })
    }

    pub fn add_line(&self, report: &str, new: NewLine, who: Who) -> Result<Line> {
        self.change(report, who, "line_added", |r, _| {
            r.add_line(new, who.linked_by())
        })
    }

    pub fn set_links(&self, report: &str, line: &str, links: Links, who: Who) -> Result<Line> {
        self.change(report, who, "links_set", |r, _| {
            r.set_links(line, links, who.linked_by())
        })
    }

    pub fn suggest(
        &self,
        report: &str,
        line: &str,
        suggestion: Option<Suggestion>,
        who: Who,
    ) -> Result<Line> {
        self.change(report, who, "suggestion_set", |r, _| {
            r.suggest(line, suggestion)
        })
    }

    pub fn drop_line(&self, report: &str, line: &str, on: bool, who: Who) -> Result<Line> {
        let action = if on { "line_dropped" } else { "line_put_back" };
        self.change(report, who, action, |r, _| r.drop_line(line, on))
    }

    /// Loads the report, changes one item in it, and saves that item and a log
    /// row together, or nothing at all.
    fn change<T: Item + Serialize>(
        &self,
        report: &str,
        who: Who,
        action: &str,
        change: impl FnOnce(&mut Report, &str) -> std::result::Result<T, Problem>,
    ) -> Result<T> {
        self.write(|tx| {
            let mut loaded = load(tx, report)?;
            let item = change(&mut loaded, &now(tx)?)?;
            item.save(tx, report)?;
            log(tx, report, who, action, item.id(), &item)?;
            fits(tx, report, who, MAX_SPACE + MORE_SPACE)?;
            Ok(item)
        })
    }

    pub(crate) fn write<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut db = self.db();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let done = work(&tx)?;
        tx.commit()?;
        Ok(done)
    }

    pub(crate) fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        // A panic elsewhere rolled its transaction back, so the data is fine.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Something saved in its own row.
pub(crate) trait Item {
    fn id(&self) -> &str;
    fn save(&self, tx: &Transaction, report: &str) -> Result<()>;
}

impl Item for Source {
    fn id(&self) -> &str {
        &self.id
    }

    fn save(&self, tx: &Transaction, report: &str) -> Result<()> {
        tx.execute(
            "INSERT INTO sources (report_id, id, title, authors, year, doi, url, notice,
                                  notice_date, includes, crossed_out)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT (report_id, id) DO UPDATE SET
                 doi = excluded.doi, notice = excluded.notice, notice_date = excluded.notice_date,
                 includes = excluded.includes, crossed_out = excluded.crossed_out",
            params![
                report,
                self.id,
                self.title,
                serde_json::to_string(&self.authors)?,
                self.year,
                self.doi,
                self.url,
                word(&self.notice)?,
                self.notice_date,
                serde_json::to_string(&self.includes)?,
                self.crossed_out,
            ],
        )?;
        Ok(())
    }
}

impl Item for Claim {
    fn id(&self) -> &str {
        &self.id
    }

    fn save(&self, tx: &Transaction, report: &str) -> Result<()> {
        let review = self
            .review
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        tx.execute(
            "INSERT INTO claims (report_id, id, source_id, text, quote, found_at, review)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (report_id, id) DO UPDATE SET
                 quote = excluded.quote, review = excluded.review",
            params![
                report,
                self.id,
                self.source_id,
                self.text,
                self.quote,
                self.found_at,
                review
            ],
        )?;
        Ok(())
    }
}

impl Item for Line {
    fn id(&self) -> &str {
        &self.id
    }

    fn save(&self, tx: &Transaction, report: &str) -> Result<()> {
        let suggestion = self
            .suggestion
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        tx.execute(
            "INSERT INTO lines (report_id, id, text, linked_by, suggestion, dropped)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (report_id, id) DO UPDATE SET
                 linked_by = excluded.linked_by, suggestion = excluded.suggestion,
                 dropped = excluded.dropped",
            params![
                report,
                self.id,
                self.text,
                word(&self.linked_by)?,
                suggestion,
                self.dropped
            ],
        )?;
        for (table, column, ids) in [
            ("line_claims", "claim_id", &self.claims),
            ("line_rests_on", "other_id", &self.rests_on),
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE report_id = ?1 AND line_id = ?2"),
                [report, &self.id],
            )?;
            for id in ids {
                tx.execute(
                    &format!(
                        "INSERT INTO {table} (report_id, line_id, {column}) VALUES (?1, ?2, ?3)"
                    ),
                    [report, &self.id, id],
                )?;
            }
        }
        Ok(())
    }
}

pub(crate) fn load(tx: &Transaction, id: &str) -> Result<Report> {
    let mut report = tx
        .query_row(
            "SELECT kind, title, created_at, saved_run FROM reports WHERE id = ?1",
            [id],
            |r| {
                Ok(Report {
                    id: id.to_string(),
                    kind: unword(r, 0)?,
                    title: r.get(1)?,
                    created_at: r.get(2)?,
                    saved_run: r.get(3)?,
                    sources: Vec::new(),
                    claims: Vec::new(),
                    lines: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or_else(|| Problem::NotFound(format!("report {id}")))?;

    report.sources = tx
        .prepare_cached(
            "SELECT id, title, authors, year, doi, url, notice, notice_date, includes, crossed_out
             FROM sources WHERE report_id = ?1 ORDER BY rowid",
        )?
        .query_map([id], |r| {
            Ok(Source {
                id: r.get(0)?,
                title: r.get(1)?,
                authors: json(r, 2)?,
                year: r.get(3)?,
                doi: r.get(4)?,
                url: r.get(5)?,
                notice: unword(r, 6)?,
                notice_date: r.get(7)?,
                includes: json(r, 8)?,
                crossed_out: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    report.claims = tx
        .prepare_cached(
            "SELECT id, source_id, text, quote, found_at, review
             FROM claims WHERE report_id = ?1 ORDER BY rowid",
        )?
        .query_map([id], |r| {
            Ok(Claim {
                id: r.get(0)?,
                source_id: r.get(1)?,
                text: r.get(2)?,
                quote: r.get(3)?,
                found_at: r.get(4)?,
                review: optional_json(r, 5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let claims = links(tx, id, "line_claims", "claim_id")?;
    let rests_on = links(tx, id, "line_rests_on", "other_id")?;
    let of = |all: &[(String, String)], line: &str| -> Vec<String> {
        all.iter()
            .filter(|(from, _)| from == line)
            .map(|(_, to)| to.clone())
            .collect()
    };
    report.lines = tx
        .prepare_cached(
            "SELECT id, text, linked_by, suggestion, dropped
             FROM lines WHERE report_id = ?1 ORDER BY rowid",
        )?
        .query_map([id], |r| {
            let line: String = r.get(0)?;
            Ok(Line {
                claims: of(&claims, &line),
                rests_on: of(&rests_on, &line),
                id: line,
                text: r.get(1)?,
                linked_by: unword(r, 2)?,
                suggestion: optional_json(r, 3)?,
                dropped: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(report)
}

fn links(tx: &Transaction, id: &str, table: &str, column: &str) -> Result<Vec<(String, String)>> {
    let pairs = tx
        .prepare_cached(&format!(
            "SELECT line_id, {column} FROM {table} WHERE report_id = ?1 ORDER BY rowid"
        ))?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(pairs)
}

/// Saves one new item and its log row.
fn add<T: Item + Serialize>(tx: &Transaction, report: &str, action: &str, item: &T) -> Result<()> {
    item.save(tx, report)?;
    log(tx, report, Who::User, action, item.id(), item)
}

pub(crate) fn log(
    tx: &Transaction,
    report: &str,
    who: Who,
    action: &str,
    target: &str,
    detail: &impl Serialize,
) -> Result<()> {
    let entry = Entry {
        n: 0,
        at: now(tx)?,
        who: who.name().to_string(),
        action: action.to_string(),
        target: target.to_string(),
        detail: serde_json::to_value(detail)?,
    };
    add_row(tx, report, &entry)
}

/// The row gets its own number, whatever `entry.n` says.
fn add_row(tx: &Transaction, report: &str, entry: &Entry) -> Result<()> {
    tx.execute(
        "INSERT INTO log (report_id, at, who, action, target, detail)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            report,
            entry.at,
            entry.who,
            entry.action,
            entry.target,
            entry.detail.to_string()
        ],
    )?;
    Ok(())
}

/// Answers `false` if there is no such report.
pub(crate) fn erase(tx: &Transaction, report: &str) -> Result<bool> {
    // The report goes first, because its log can't go while it is here.
    tx.pragma_update(None, "defer_foreign_keys", true)?;
    if tx.execute("DELETE FROM reports WHERE id = ?1", [report])? == 0 {
        return Ok(false);
    }
    for table in [
        "shares",
        "comments",
        "line_rests_on",
        "line_claims",
        "lines",
        "claims",
        "news",
        "sources",
        "log",
        "jobs",
    ] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE report_id = ?1"),
            [report],
        )?;
    }
    Ok(true)
}

/// Asked before a run starts too, so its work isn't lost at the end.
pub(crate) fn room_for_one(tx: &Transaction, owner: &User) -> Result<()> {
    let have: i64 = tx.query_row(
        "SELECT count(*) FROM reports WHERE owner = ?1",
        [&owner.id],
        |r| r.get(0),
    )?;
    if have >= MAX_REPORTS {
        let why = format!("you have {MAX_REPORTS} reports, which is the most. Delete one first");
        return Err(Problem::Invalid(why).into());
    }
    if space(tx, &owner.id)? > MAX_SPACE {
        return Err(no_space());
    }
    Ok(())
}

/// Called after a change, in the same step, so one that doesn't fit is undone.
/// Agents are never stopped: what they found must not get lost.
fn fits(tx: &Transaction, report: &str, who: Who, most: i64) -> Result<()> {
    if !matches!(who, Who::User) {
        return Ok(());
    }
    let owner: Option<String> =
        tx.query_row("SELECT owner FROM reports WHERE id = ?1", [report], |r| {
            r.get(0)
        })?;
    match owner {
        Some(owner) if space(tx, &owner)? > most => Err(no_space()),
        _ => Ok(()),
    }
}

/// Whoever writes a comment can't make room, so they aren't told to.
pub(crate) fn room_for_comment(tx: &Transaction, report: &str) -> Result<()> {
    fits(tx, report, Who::User, MAX_SPACE + MORE_SPACE).map_err(|e| match e {
        Error::Problem(Problem::Invalid(_)) => {
            Problem::Invalid("this report has no room for more comments".to_string()).into()
        }
        e => e,
    })
}

fn space(tx: &Transaction, owner: &str) -> Result<i64> {
    let sql = "SELECT coalesce(sum(size), 0) FROM reports WHERE owner = ?1";
    Ok(tx.query_row(sql, [owner], |r| r.get(0))?)
}

fn no_space() -> Error {
    let why = "your reports have no room for more. Delete one first";
    Problem::Invalid(why.to_string()).into()
}

fn insert_report(tx: &Transaction, report: &Report, owner: Option<&User>) -> Result<()> {
    if let Some(owner) = owner {
        room_for_one(tx, owner)?;
    }
    tx.execute(
        "INSERT INTO reports (id, kind, title, created_at, saved_run, owner)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            report.id,
            word(&report.kind)?,
            report.title,
            report.created_at,
            report.saved_run,
            owner.map(|user| &user.id)
        ],
    )?;
    Ok(())
}

fn entries(tx: &Transaction, id: &str) -> Result<Vec<Entry>> {
    let mut query = tx.prepare(
        "SELECT n, at, who, action, target, detail FROM log WHERE report_id = ?1 ORDER BY n",
    )?;
    let rows = query.query_map([id], |r| {
        Ok(Entry {
            n: r.get(0)?,
            at: r.get(1)?,
            who: r.get(2)?,
            action: r.get(3)?,
            target: r.get(4)?,
            detail: json(r, 5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Makes the report again from its log. `None` if the log has no first row.
fn replay(log: &[Entry]) -> Result<Option<Report>> {
    fn put<T: Item + DeserializeOwned>(items: &mut Vec<T>, detail: &Value) -> Result<()> {
        let new = T::deserialize(detail)?;
        match items.iter_mut().find(|old| old.id() == new.id()) {
            Some(old) => *old = new,
            None => items.push(new),
        }
        Ok(())
    }
    let mut report: Option<Report> = None;
    for entry in log {
        match (entry.action.as_str(), &mut report) {
            ("report_created", None) => report = Some(Report::deserialize(&entry.detail)?),
            ("step" | "saved_run_opened", _) => {}
            (_, Some(r)) => match entry.target.get(..1) {
                Some("s") => put(&mut r.sources, &entry.detail)?,
                Some("c") => put(&mut r.claims, &entry.detail)?,
                Some("l") => put(&mut r.lines, &entry.detail)?,
                _ => {}
            },
            (_, None) => {}
        }
    }
    Ok(report)
}

/// Runs the log of a file through the rules again. Every row must say exactly
/// what the rules make of it. Returns the report it leads to and the rows to
/// keep.
fn rerun(tx: &Transaction, log: &[Entry]) -> Result<(Report, Vec<Entry>)> {
    let mut report = None;
    let mut rows: Vec<Entry> = Vec::new();
    for (i, entry) in log.iter().enumerate() {
        let in_order = rows.last().is_none_or(|last| last.n < entry.n);
        let named = !entry.who.trim().is_empty() && entry.who.chars().count() <= MAX_WHO;
        let detail = if in_order && named && is_time(tx, &entry.at) {
            redo(tx, &mut report, entry)
        } else {
            Err(Problem::Invalid("its n, who or at is wrong".to_string()))
        };
        let detail =
            detail.map_err(|e| Problem::Invalid(format!("row {} of the log: {e}", i + 1)))?;
        rows.push(Entry {
            detail,
            ..entry.clone()
        });
    }
    let report = report.ok_or_else(|| Problem::Invalid("the log is empty".to_string()))?;
    Ok((report, rows))
}

/// Makes the change of one row again and returns its `detail`.
fn redo(
    tx: &Transaction,
    report: &mut Option<Report>,
    entry: &Entry,
) -> std::result::Result<Value, Problem> {
    let wrong = || Problem::Invalid("the rules lead to something else".to_string());
    let target = entry.target.as_str();
    let Some(r) = report else {
        let said: Report = read(&entry.detail)?;
        let made = Report::new(said.id.clone(), said.kind, &said.title, &said.created_at)?;
        if entry.action != "report_created"
            || made != said
            || made.id != target
            || !is_time(tx, &made.created_at)
        {
            return Err(wrong());
        }
        let detail = value(&made)?;
        *report = Some(made);
        return Ok(detail);
    };
    let linked_by = if entry.who == Who::User.name() {
        LinkedBy::User
    } else {
        LinkedBy::Agent
    };
    match entry.action.as_str() {
        "step" => {
            let said: String = read(&entry.detail)?;
            if r.id != target {
                return Err(wrong());
            }
            value(&said)
        }
        "saved_run_opened" => {
            let saved_at: String = read(&entry.detail)?;
            if !is_time(tx, &saved_at) {
                return Err(wrong());
            }
            r.id = target.to_string();
            r.saved_run = Some(saved_at.clone());
            value(&saved_at)
        }
        "source_added" => same(entry, |s: Source| {
            r.add_source(NewSource {
                title: s.title,
                authors: s.authors,
                year: s.year,
                doi: s.doi,
                url: s.url,
            })
        }),
        "doi_set" => same(entry, |s: Source| r.set_doi(target, s.doi)),
        "source_checked" => same(entry, |s: Source| {
            r.set_notice(target, s.notice, s.notice_date)
        }),
        "includes_set" => same(entry, |s: Source| r.set_includes(target, s.includes)),
        "crossed_out" => same(entry, |_: Source| r.cross_out(target, true)),
        "put_back" => same(entry, |_: Source| r.cross_out(target, false)),
        "claim_added" => same(entry, |c: Claim| {
            if !is_time(tx, &c.found_at) {
                return Err(wrong());
            }
            let new = NewClaim {
                source_id: c.source_id,
                text: c.text,
                quote: c.quote,
            };
            r.add_claim(new, &c.found_at)
        }),
        "quote_added" => same(entry, |c: Claim| r.set_quote(target, &c.quote)),
        "claim_checked" => same(entry, |c: Claim| {
            r.set_review(target, c.review.ok_or_else(wrong)?)
        }),
        "line_added" => same(entry, |l: Line| {
            let new = NewLine {
                text: l.text,
                claims: l.claims,
                rests_on: l.rests_on,
            };
            r.add_line(new, linked_by)
        }),
        "links_set" => same(entry, |l: Line| {
            let links = Links {
                claims: l.claims,
                rests_on: l.rests_on,
            };
            r.set_links(target, links, linked_by)
        }),
        "suggestion_set" => same(entry, |l: Line| r.suggest(target, l.suggestion)),
        "line_dropped" => same(entry, |_: Line| r.drop_line(target, true)),
        "line_put_back" => same(entry, |_: Line| r.drop_line(target, false)),
        other => Err(Problem::Invalid(format!("there is no action {other}"))),
    }
}

/// Makes an item again from what the row says, and checks that it comes out the
/// same.
fn same<T: Item + Clone + PartialEq + Serialize + DeserializeOwned>(
    entry: &Entry,
    again: impl FnOnce(T) -> std::result::Result<T, Problem>,
) -> std::result::Result<Value, Problem> {
    let said: T = read(&entry.detail)?;
    let made = again(said.clone())?;
    if made != said || made.id() != entry.target {
        let why = format!("the rules make a different {}", made.id());
        return Err(Problem::Invalid(why));
    }
    value(&made)
}

fn read<T: DeserializeOwned>(detail: &Value) -> std::result::Result<T, Problem> {
    T::deserialize(detail).map_err(|e| Problem::Invalid(e.to_string()))
}

fn value(made: &impl Serialize) -> std::result::Result<Value, Problem> {
    serde_json::to_value(made).map_err(|e| Problem::Invalid(e.to_string()))
}

/// Whether this is a real time, written the way `now` writes it.
fn is_time(tx: &Transaction, text: &str) -> bool {
    tx.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1) IS ?1",
        [text],
        |r| r.get(0),
    )
    .unwrap_or(false)
}

pub(crate) fn now(tx: &Transaction) -> Result<String> {
    Ok(
        tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |r| {
            r.get(0)
        })?,
    )
}

/// The name an enum has in the JSON, such as `not_checked`.
pub(crate) fn word(value: &impl Serialize) -> Result<String> {
    match serde_json::to_value(value)? {
        Value::String(s) => Ok(s),
        other => Err(Error::Database(format!("{other} is not a word"))),
    }
}

pub(crate) fn unword<T: DeserializeOwned>(row: &Row, at: usize) -> rusqlite::Result<T> {
    serde_json::from_value(Value::String(row.get(at)?)).map_err(|e| broken(at, e))
}

pub(crate) fn json<T: DeserializeOwned>(row: &Row, at: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(at)?).map_err(|e| broken(at, e))
}

fn optional_json<T: DeserializeOwned>(row: &Row, at: usize) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<String>>(at)?
        .map(|s| serde_json::from_str(&s).map_err(|e| broken(at, e)))
        .transpose()
}

fn broken(at: usize, e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(at, rusqlite::types::Type::Text, Box::new(e))
}

#[test]
fn version_12_keeps_existing_reports_and_spending() {
    let db = Connection::open_in_memory().unwrap();
    for step in &STEPS[..12] {
        db.execute_batch(step).unwrap();
    }
    db.execute_batch(
        "PRAGMA user_version = 12;
         INSERT INTO users (id, email, password, created_at) VALUES ('u', 'me@example.com', '', 'then');
         INSERT INTO reports (id, kind, title, created_at, owner) VALUES ('r', 'draft', 'Old', 'then', 'u');
         INSERT INTO jobs (id, owner, kind, state, title, report_id, tokens, created_at)
            VALUES ('j', 'u', 'check', 'done', 'Old', 'r', 123, 'then');
         INSERT INTO spending VALUES (date('now'), 456);"
    ).unwrap();
    let store = Store::setup(db).unwrap();
    assert_eq!(store.get("r").unwrap().title, "Old");
    assert_eq!(store.job("j").unwrap().tokens, 123);
    assert_eq!(store.spent("j").unwrap(), (123, 456));
    let owner = User {
        id: "u".into(),
        email: "me@example.com".into(),
    };
    store.delete_job(&owner, "j").unwrap();
    let next = store
        .start_job(&owner, crate::JobKind::Check, "Old", Some("r"))
        .unwrap();
    assert_eq!(store.spent(&next.id).unwrap(), (123, 456));
}
