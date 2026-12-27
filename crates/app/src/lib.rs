//! Puts the backend, the agents and the search together. The routes are in the
//! README in this folder.

mod added;
mod alerts;
mod check;
mod daily;
mod draft;
mod file;
mod google;
mod jobs;
mod limits;
mod mail;

use std::collections::HashMap;
use std::sync::Arc;

use agents::{Run, Transport};
use axum::body::Bytes;
use axum::extract::multipart::MultipartError;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use search::{Fetch, MAX_DRAFT_BYTES};
use serde::{Deserialize, Serialize};
use serde_json::json;
use server::{Body, Error, Job, News, Result, Store, User, run as blocking};
use tekmerion_core::{NewDraft, Problem, Report, Source};
use tokio::sync::mpsc::Sender;

pub use alerts::Alerts;
pub use daily::{Post, back_up_daily, check_papers, check_papers_daily, send_letters, send_resets};
pub use file::{MAX_FILE_MEMORY, READ_FILE, READ_PDF, read_file, read_pdf};
pub use google::Google;
pub use jobs::{Adding, Included, Jobs, LookedUp, MayBe, Setup};
pub use limits::Limits;
pub use mail::{Mail, Smtp};

/// `resets` takes the emails of people who forgot their password, for
/// [`send_resets`]. `None` if no mail server is set up. `google` is `None` if
/// signing in with Google is not set up.
pub fn router<T, H>(
    store: Store,
    https: bool,
    jobs: Arc<Jobs<T, H>>,
    resets: Option<Sender<String>>,
    google: Option<Arc<Google>>,
) -> Router
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    let more = Router::new()
        .route("/api/runs", get(list::<T, H>).post(ask::<T, H>))
        .route("/api/runs/{run}", get(show::<T, H>).delete(delete::<T, H>))
        .route("/api/runs/{run}/plan", put(approve::<T, H>))
        .route("/api/runs/{run}/resume", post(resume::<T, H>))
        .route("/api/runs/{run}/search-again", post(search_again::<T, H>))
        .route("/api/reports/{report}/repairs", post(repair::<T, H>))
        .route("/api/reports/{report}/check", post(check_draft::<T, H>))
        .route("/api/reports/{report}/second", post(second::<T, H>))
        .route("/api/reports/{report}/included", get(included::<T, H>))
        .route(
            "/api/reports/{report}/sources/{source}/lookup",
            get(look_up::<T, H>),
        )
        .route(
            "/api/reports/{report}/sources/{source}/doi",
            put(set_doi::<T, H>),
        )
        .route(
            "/api/reports/{report}/sources/{source}/pdf",
            post(add_pdf::<T, H>).layer(DefaultBodyLimit::max(MAX_DRAFT_BYTES + 10_000)),
        )
        .route("/api/drafts", post(save_draft::<T, H>))
        .route("/api/drafts/text", post(save_text::<T, H>))
        .route(
            "/api/drafts/file",
            // Some room for the other fields.
            post(save_file::<T, H>).layer(DefaultBodyLimit::max(MAX_DRAFT_BYTES + 10_000)),
        )
        .with_state(jobs)
        .merge(
            Router::new()
                .route("/api/news", get(news))
                .route("/api/mail", get(wants_mail).put(set_mail))
                .with_state(store.clone()),
        );
    // Whoever has the key from an email doesn't need to sign in.
    let open = Router::new()
        .route("/api/mail/off", get(ask_mail_off).post(mail_off))
        .with_state(store.clone())
        .merge(
            Router::new()
                .route("/api/account/forgot", post(forgot))
                .with_state(resets),
        )
        .merge(google::routes(store.clone(), https, google));
    server::app_with(store, https, more).merge(open)
}

type App<T, H> = State<Arc<Jobs<T, H>>>;
type Me = Extension<User>;
/// The work goes on after the answer.
type Started = Result<(StatusCode, Json<Job>)>;

#[derive(Serialize)]
struct Progress {
    #[serde(flatten)]
    job: Job,
    /// What the agents have so far. `null` for a repair.
    run: Option<Run>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    question: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    plan: Vec<String>,
}

fn started(job: Job) -> Started {
    Ok((StatusCode::ACCEPTED, Json(job)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Forgot {
    email: String,
}

/// Answers before anyone looks for the account, so neither the answer nor the
/// time it takes tells who has one.
async fn forgot(
    State(resets): State<Option<Sender<String>>>,
    Body(who): Body<Forgot>,
) -> Result<StatusCode> {
    let resets = resets.ok_or(Error::NoMail)?;
    // Full only if many people ask at once.
    resets
        .try_send(who.email)
        .map_err(|_| Error::TooManyTries)?;
    Ok(StatusCode::ACCEPTED)
}

async fn check_draft<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path(report): Path<String>,
) -> Started
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    started(jobs.check_draft(me, report).await?)
}

async fn second<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path(report): Path<String>,
) -> Started
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    started(jobs.second(me, report).await?)
}

async fn included<T, H>(
    State(jobs): App<T, H>,
    Path(report): Path<String>,
) -> Result<Json<Included>>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    Ok(Json(jobs.included(report).await?))
}

async fn look_up<T, H>(
    State(jobs): App<T, H>,
    Path((report, source)): Path<(String, String)>,
) -> Result<Json<LookedUp>>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    Ok(Json(jobs.look_up(report, source).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmed {
    /// `null` takes a wrong one away. Leaving it out is a mistake, not a `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    doi: Option<String>,
}

async fn set_doi<T, H>(
    State(jobs): App<T, H>,
    Path((report, source)): Path<(String, String)>,
    Body(b): Body<Confirmed>,
) -> Result<Json<Source>>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    Ok(Json(jobs.set_doi(report, source, b.doi).await?))
}

async fn save_draft<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Body(new): Body<NewDraft>,
) -> Result<(StatusCode, Json<Report>)>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    Ok((StatusCode::CREATED, Json(jobs.save_draft(me, new).await?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pasted {
    title: String,
    text: String,
    /// The id of the draft this is a new version of.
    #[serde(default)]
    replaces: Option<String>,
}

async fn save_text<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Body(new): Body<Pasted>,
) -> Result<(StatusCode, Json<Report>)>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    // A long draft takes a moment to read, so it runs where it holds nobody up.
    let read = blocking(jobs.store().clone(), move |_| {
        let mut read = draft::read(new.title, &new.text)?;
        read.replaces = new.replaces;
        Ok(read)
    });
    Ok((
        StatusCode::CREATED,
        Json(jobs.save_draft(me, read.await?).await?),
    ))
}

/// Reads a form with one `file` and some of the `known` text fields. Answers
/// with the text fields, the name of the file and what is in it.
async fn read_form(
    form: &mut Multipart,
    known: &[&str],
) -> Result<(HashMap<String, String>, String, Bytes)> {
    let too_large = || Problem::Invalid("the file is larger than 10 MB".into());
    let bad = |e: MultipartError| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return too_large();
        }
        Problem::Invalid("the form could not be read".into())
    };
    let (mut fields, mut file) = (HashMap::new(), None);
    while let Some(field) = form.next_field().await.map_err(bad)? {
        match field.name().map(str::to_string) {
            Some(name) if name == "file" => {
                let name = field.file_name().unwrap_or_default().to_string();
                file = Some((name, field.bytes().await.map_err(bad)?));
            }
            Some(name) if known.contains(&name.as_str()) => {
                fields.insert(name, field.text().await.map_err(bad)?);
            }
            other => {
                let why = format!("the form has a field we don't know: {other:?}");
                return Err(Problem::Invalid(why).into());
            }
        }
    }
    let (name, bytes) = file.ok_or(Problem::Invalid("the form has no `file`".into()))?;
    if bytes.len() > MAX_DRAFT_BYTES {
        return Err(too_large().into());
    }
    Ok((fields, name, bytes))
}

/// A form with the field `file`, and `sure` = `true` once the user has said that
/// it is the right paper.
async fn add_pdf<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path((report, source)): Path<(String, String)>,
    mut form: Multipart,
) -> Result<Response>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    let (fields, _, bytes) = read_form(&mut form, &["sure"]).await?;
    let sure = fields.get("sure").is_some_and(|s| s == "true");
    Ok(match jobs.add_pdf(me, report, source, bytes, sure).await? {
        Adding::Started(job) => started(job).into_response(),
        Adding::NotSure => {
            let why = "this PDF doesn't look like the paper you cite. Is it the right one?";
            (StatusCode::CONFLICT, Json(json!({ "error": why }))).into_response()
        }
    })
}

/// A form with the fields `file`, and if the user wants `title` and `replaces`.
async fn save_file<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    mut form: Multipart,
) -> Result<(StatusCode, Json<Report>)>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    let (mut fields, name, bytes) = read_form(&mut form, &["title", "replaces"]).await?;
    let mut new = jobs.files().read(&me, bytes).await?;
    new.title = fields
        .remove("title")
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| name.rsplit_once('.').map_or(&*name, |(n, _)| n).to_string());
    new.replaces = fields.remove("replaces").filter(|id| !id.is_empty());
    Ok((StatusCode::CREATED, Json(jobs.save_draft(me, new).await?)))
}

async fn list<T, H>(State(jobs): App<T, H>, Extension(me): Me) -> Result<Json<Vec<Job>>>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    Ok(Json(jobs.list(me).await?))
}

async fn ask<T, H>(State(jobs): App<T, H>, Extension(me): Me, Body(new): Body<Ask>) -> Started
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    started(jobs.ask(me, new.question).await?)
}

async fn show<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path(id): Path<String>,
) -> Result<Json<Progress>>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    let (job, run) = jobs.show(me, id).await?;
    Ok(Json(Progress { job, run }))
}

async fn delete<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path(id): Path<String>,
) -> Result<StatusCode>
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    jobs.delete(me, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn approve<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path(id): Path<String>,
    Body(new): Body<Plan>,
) -> Started
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    started(jobs.approve(me, id, new.plan).await?)
}

async fn resume<T, H>(State(jobs): App<T, H>, Extension(me): Me, Path(id): Path<String>) -> Started
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    started(jobs.resume(me, id).await?)
}

async fn search_again<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path(id): Path<String>,
) -> Started
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    started(jobs.search_again(me, id).await?)
}

async fn repair<T, H>(
    State(jobs): App<T, H>,
    Extension(me): Me,
    Path(report): Path<String>,
) -> Started
where
    T: Transport + 'static,
    H: Fetch + 'static,
{
    started(jobs.repair(me, report).await?)
}

/// Retractions found after the user's reports were made.
async fn news(State(s): State<Store>, Extension(me): Me) -> Result<Json<Vec<News>>> {
    Ok(Json(blocking(s, move |s| s.news_for(&me)).await?))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MailSetting {
    on: bool,
}

async fn wants_mail(State(s): State<Store>, Extension(me): Me) -> Result<Json<MailSetting>> {
    let on = blocking(s, move |s| s.wants_mail(&me)).await?;
    Ok(Json(MailSetting { on }))
}

async fn set_mail(
    State(s): State<Store>,
    Extension(me): Me,
    Body(new): Body<MailSetting>,
) -> Result<Json<MailSetting>> {
    let on = new.on;
    blocking(s, move |s| s.set_mail(&me, on)).await?;
    Ok(Json(new))
}

#[derive(Deserialize)]
struct MailKey {
    key: String,
}

fn page(inside: &str) -> Html<String> {
    Html(format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <title>Tekmerion emails</title>{inside}</html>"
    ))
}

/// Only a page with a button. Mail programs open links by themselves to check
/// them, and that must not turn anything off.
async fn ask_mail_off() -> Html<String> {
    page(
        "<p>Stop emails about retracted papers in your reports?</p>\
         <form method=\"post\"><button>Stop the emails</button></form>",
    )
}

async fn mail_off(
    State(s): State<Store>,
    Query(MailKey { key }): Query<MailKey>,
) -> Result<(StatusCode, Html<String>)> {
    Ok(match blocking(s, move |s| s.mail_off(&key)).await? {
        true => (
            StatusCode::OK,
            page("<p>Done. You won't get these emails any more.</p>"),
        ),
        false => (
            StatusCode::NOT_FOUND,
            page("<p>This link doesn't work. Sign in to change your emails.</p>"),
        ),
    })
}
