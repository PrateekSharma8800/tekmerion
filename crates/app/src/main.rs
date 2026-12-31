use std::alloc::System;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agents::{Http, Keys, Tier, setting};
use app::{
    Alerts, Google, Jobs, Limits, MAX_FILE_MEMORY, Post, READ_FILE, READ_PDF, Setup, Smtp,
    back_up_daily, check_papers_daily, read_file, read_pdf, router, send_resets,
};
use search::Web;
use server::{Store, restore};
use tokio::process::{Child, Command};

/// Has a limit only while it reads a file.
#[global_allocator]
static MEMORY: cap::Cap<System> = cap::Cap::new(System, usize::MAX);

type Failed = Box<dyn std::error::Error>;

#[tokio::main]
async fn main() -> Result<(), Failed> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (web, backup) = match args[..] {
        [READ_FILE] => {
            MEMORY
                .set_limit(MAX_FILE_MEMORY)
                .map_err(|()| "already over the limit")?;
            return Ok(read_file(std::io::stdin(), std::io::stdout())?);
        }
        [READ_PDF] => {
            MEMORY
                .set_limit(MAX_FILE_MEMORY)
                .map_err(|()| "already over the limit")?;
            return Ok(read_pdf(std::io::stdin(), std::io::stdout())?);
        }
        [] => (false, None),
        ["--web"] => (true, None),
        ["--restore", file] => (false, Some(PathBuf::from(file))),
        _ => return Err("the options are --web, or --restore and a backup file".into()),
    };
    let var = |name: &str, or: &str| setting(name).unwrap_or_else(|| or.to_string());
    // Only this computer can reach it.
    let address = var("TEKMERION_ADDR", "127.0.0.1:4000");
    let file = var("TEKMERION_DB", "tekmerion.db");

    let https = var("TEKMERION_HTTPS", "") == "1";

    // First of all, because it fails if the program is running already.
    let listener = tokio::net::TcpListener::bind(&address)
        .await
        .map_err(|e| format!("cannot use {address}: {e}"))?;
    if let Some(backup) = backup {
        let kept = restore(&backup, Path::new(&file))?;
        println!("{file} is now the backup {}", backup.display());
        if let Some(kept) = kept {
            println!("What was there is in {}", kept.display());
        }
        return Ok(());
    }
    // The backend goes first, because it makes the table for the runs.
    let store = Store::open(&file)?;
    if let Some(mb) = setting("TEKMERION_DB_MB") {
        let mb = mb
            .parse()
            .map_err(|_| "TEKMERION_DB_MB is a whole number")?;
        store.limit_size(mb)?;
    }
    let runs = agents::Store::open(&file)?;
    let alerts = Arc::new(Alerts::new(setting("TEKMERION_ALERT_URL")));
    let usual = Limits::default();
    let setup = Setup {
        ai: Http::default(),
        keys: Keys::from_env(),
        web: Web::new()?,
        openalex_key: setting("OPENALEX_API_KEY"),
        writer: match var("TEKMERION_WRITER", "lite").as_str() {
            "lite" => Tier::Lite,
            "flash" => Tier::Flash,
            other => return Err(format!("TEKMERION_WRITER is lite or flash, not {other}").into()),
        },
        limits: Limits {
            report: var("TEKMERION_REPORT_TOKENS", &usual.report.to_string()).parse()?,
            day: var("TEKMERION_DAY_TOKENS", &usual.day.to_string()).parse()?,
        },
        private_ai: var("TEKMERION_PRIVATE_AI", "") == "1",
        alerts: alerts.clone(),
        program: std::env::current_exe()?,
    };
    let jobs = Jobs::new(store.clone(), runs, setup);
    jobs.set_fallbacks(agents::fallbacks_from_env());
    println!("Backend: http://{address}, saving to {file}");
    // Only now, so a second copy of the program doesn't do the work twice.
    match jobs.recover()? {
        0 => {}
        left => println!("Carrying on with {left} unfinished runs"),
    }

    let folder = PathBuf::from(var("TEKMERION_BACKUPS", "backups"));
    tokio::spawn(back_up_daily(store.clone(), folder, alerts.clone()));

    let post = match setting("TEKMERION_SMTP") {
        None => None,
        Some(smtp) => {
            let need = |name| setting(name).ok_or(format!("TEKMERION_SMTP also needs {name}"));
            Some(Arc::new(Post {
                mail: Smtp::new(&smtp, &need("TEKMERION_MAIL_FROM")?)?,
                site: need("TEKMERION_URL")?.trim_end_matches('/').to_string(),
            }))
        }
    };
    let resets = post.clone().map(|post| {
        let (ask, asked) = tokio::sync::mpsc::channel(100);
        tokio::spawn(send_resets(store.clone(), post, asked, alerts.clone()));
        ask
    });
    tokio::spawn(check_papers_daily(jobs.clone(), post, alerts.clone()));

    let google = match (
        setting("TEKMERION_GOOGLE_ID"),
        setting("TEKMERION_GOOGLE_SECRET"),
    ) {
        (Some(id), Some(secret)) => {
            let site =
                setting("TEKMERION_URL").ok_or("TEKMERION_GOOGLE_ID also needs TEKMERION_URL")?;
            Some(Arc::new(Google::new(id, secret, &site)?))
        }
        (None, None) => None,
        _ => return Err("TEKMERION_GOOGLE_ID and TEKMERION_GOOGLE_SECRET go together".into()),
    };

    let backend = axum::serve(listener, router(store, https, jobs, resets, google))
        .with_graceful_shutdown(asked_to_stop());
    if !web {
        return Ok(backend.await?);
    }
    let mut website = start_website(&address).await?;
    tokio::select! {
        done = backend => Ok(done?),
        ended = website.wait() => Err(format!("the website stopped: {}", ended?).into()),
    }
}

/// Ctrl+C, or the signal a host sends before it starts a new version. Requests
/// that are already here still get their answer.
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut stop) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = stop.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Starts the website in `web/`, and installs its packages the first time.
async fn start_website(address: &str) -> Result<Child, Failed> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
    if !folder.join("package.json").exists() {
        return Err("there is no website in web/ yet. Use `cargo run -p app`".into());
    }
    let npm = || {
        let mut command = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" });
        command.current_dir(&folder).kill_on_drop(true);
        command
    };
    let no_npm = |e| format!("cannot start npm: {e}. Install Node.js from https://nodejs.org");
    if !folder.join("node_modules").exists() {
        println!("Installing the website's packages, this one time");
        let done = npm().arg("ci").status().await.map_err(no_npm)?;
        if !done.success() {
            return Err("npm ci failed".into());
        }
    }
    // The website sends /api on to this address.
    let backend = format!("http://{address}");
    let mut dev = npm();
    // Next.js would let in everyone on the same Wi-Fi.
    dev.args(["run", "dev", "--", "--hostname", "127.0.0.1"])
        .env("TEKMERION_BACKEND", backend);
    Ok(dev.spawn().map_err(no_npm)?)
}
