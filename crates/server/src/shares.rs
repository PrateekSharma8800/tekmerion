//! A link that lets someone without an account, such as a supervisor, read one
//! report and comment on its lines. They can't change anything in it.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use tekmerion_core::{Problem, Report, Standing};

use crate::accounts::secret_key;
use crate::store::{Store, load, now, room_for_comment};
use crate::{Body, Result, run};

const MAX_NAME: usize = 100;
const MAX_COMMENT: usize = 2_000;
/// On one report. The link can be passed on, so there has to be an end.
const MAX_COMMENTS: i64 = 200;

#[derive(Debug, PartialEq, Serialize)]
pub struct Share {
    pub key: String,
    pub made_at: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Comment {
    pub n: i64,
    pub line: String,
    /// What they typed. Nobody checked who they are.
    pub name: String,
    pub text: String,
    pub at: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewComment {
    pub line: String,
    pub name: String,
    pub text: String,
}

/// What someone with the link sees. Not the log, and not whose report it is.
#[derive(Debug, Serialize)]
pub struct Shared {
    pub report: Report,
    pub standing: Vec<Standing>,
    pub comments: Vec<Comment>,
}

impl Store {
    /// Makes a link, or gives the one there is.
    pub fn share(&self, report: &str) -> Result<Share> {
        let key = secret_key()?;
        self.write(|tx| {
            tx.execute(
                "INSERT INTO shares (report_id, key, made_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (report_id) DO NOTHING",
                params![report, key, now(tx)?],
            )?;
            find_share(tx, report)?
                .ok_or_else(|| Problem::NotFound(format!("report {report}")).into())
        })
    }

    pub fn shared(&self, report: &str) -> Result<Option<Share>> {
        find_share(&self.db().transaction()?, report)
    }

    /// The link stops working at once. The comments stay with the report.
    pub fn stop_sharing(&self, report: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM shares WHERE report_id = ?1", [report])?;
            Ok(())
        })?;
        self.empty_wal()
    }

    pub fn open_shared(&self, key: &str) -> Result<Shared> {
        let (report, comments) = {
            let mut db = self.db();
            let tx = db.transaction()?;
            let id = with_key(&tx, key)?;
            (load(&tx, &id)?, comments(&tx, &id)?)
        };
        Ok(Shared {
            standing: report.judge(),
            report,
            comments,
        })
    }

    pub fn add_comment(&self, key: &str, new: NewComment) -> Result<Comment> {
        let name = tidy("name", &new.name, MAX_NAME)?;
        let text = tidy("comment", &new.text, MAX_COMMENT)?;
        self.write(|tx| {
            let report = with_key(tx, key)?;
            let (there, have): (bool, i64) = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM lines WHERE report_id = ?1 AND id = ?2),
                        (SELECT count(*) FROM comments WHERE report_id = ?1)",
                [&report, &new.line],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if !there {
                return Err(Problem::NotFound(format!("line {}", new.line)).into());
            }
            if have >= MAX_COMMENTS {
                let why = format!("a report can have at most {MAX_COMMENTS} comments");
                return Err(Problem::Invalid(why).into());
            }
            let at = now(tx)?;
            tx.execute(
                "INSERT INTO comments (report_id, line_id, name, text, at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![report, new.line, name, text, at],
            )?;
            let n = tx.last_insert_rowid();
            room_for_comment(tx, &report)?;
            Ok(Comment {
                n,
                line: new.line,
                name,
                text,
                at,
            })
        })
    }

    /// Oldest first.
    pub fn comments(&self, report: &str) -> Result<Vec<Comment>> {
        comments(&self.db().transaction()?, report)
    }

    pub fn delete_comment(&self, report: &str, n: i64) -> Result<()> {
        self.write(|tx| {
            let sql = "DELETE FROM comments WHERE report_id = ?1 AND n = ?2";
            match tx.execute(sql, params![report, n])? {
                0 => Err(Problem::NotFound(format!("comment {n}")).into()),
                _ => Ok(()),
            }
        })?;
        self.empty_wal()
    }
}

fn find_share(tx: &Transaction, report: &str) -> Result<Option<Share>> {
    let sql = "SELECT key, made_at FROM shares WHERE report_id = ?1";
    let found = tx.query_row(sql, [report], |r| {
        Ok(Share {
            key: r.get(0)?,
            made_at: r.get(1)?,
        })
    });
    Ok(found.optional()?)
}

/// The report this key opens. A link that was stopped looks like one that never
/// was.
fn with_key(tx: &Transaction, key: &str) -> Result<String> {
    let sql = "SELECT report_id FROM shares WHERE key = ?1";
    let found = tx.query_row(sql, [key], |r| r.get(0)).optional()?;
    found.ok_or_else(|| Problem::NotFound("shared report with this link".to_string()).into())
}

fn comments(tx: &Transaction, report: &str) -> Result<Vec<Comment>> {
    let mut query = tx.prepare(
        "SELECT n, line_id, name, text, at FROM comments WHERE report_id = ?1 ORDER BY n",
    )?;
    let rows = query.query_map([report], |r| {
        Ok(Comment {
            n: r.get(0)?,
            line: r.get(1)?,
            name: r.get(2)?,
            text: r.get(3)?,
            at: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn tidy(what: &str, text: &str, most: usize) -> Result<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > most {
        let why = format!("a {what} needs 1 to {most} characters");
        return Err(Problem::Invalid(why).into());
    }
    Ok(text.to_string())
}

/// The key comes in a header, so it is in no address and in no server's log.
fn key(headers: &HeaderMap) -> String {
    let sent = headers.get(header::AUTHORIZATION);
    let sent = sent.and_then(|v| v.to_str().ok()).unwrap_or_default();
    sent.strip_prefix("Bearer ").unwrap_or_default().to_string()
}

pub(crate) async fn share(
    State(s): State<Store>,
    Path(report): Path<String>,
) -> Result<Json<Share>> {
    Ok(Json(run(s, move |s| s.share(&report)).await?))
}

/// `null` if it is not shared.
pub(crate) async fn get_share(
    State(s): State<Store>,
    Path(report): Path<String>,
) -> Result<Json<Option<Share>>> {
    Ok(Json(run(s, move |s| s.shared(&report)).await?))
}

pub(crate) async fn stop_sharing(
    State(s): State<Store>,
    Path(report): Path<String>,
) -> Result<StatusCode> {
    run(s, move |s| s.stop_sharing(&report)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn get_comments(
    State(s): State<Store>,
    Path(report): Path<String>,
) -> Result<Json<Vec<Comment>>> {
    Ok(Json(run(s, move |s| s.comments(&report)).await?))
}

pub(crate) async fn delete_comment(
    State(s): State<Store>,
    Path((report, item)): Path<(String, String)>,
) -> Result<StatusCode> {
    let n = item
        .parse()
        .map_err(|_| Problem::NotFound(format!("comment {item}")))?;
    run(s, move |s| s.delete_comment(&report, n)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn open_shared(
    State(s): State<Store>,
    headers: HeaderMap,
) -> Result<Json<Shared>> {
    let key = key(&headers);
    Ok(Json(run(s, move |s| s.open_shared(&key)).await?))
}

pub(crate) async fn add_comment(
    State(s): State<Store>,
    headers: HeaderMap,
    Body(new): Body<NewComment>,
) -> Result<(StatusCode, Json<Comment>)> {
    let key = key(&headers);
    let made = run(s, move |s| s.add_comment(&key, new)).await?;
    Ok((StatusCode::CREATED, Json(made)))
}
