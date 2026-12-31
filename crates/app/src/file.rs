//! Reads a Word or PDF draft in a process of its own. A file can be made to use
//! up the memory or to crash whatever reads it, and that must not stop the
//! backend. The file is never written to the disk.

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use axum::body::Bytes;
use search::{MAX_DRAFT_BYTES, read_docx_draft, read_pdf_draft, read_pdf_text};
use server::User;
use tekmerion_core::{NewDraft, Problem};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Semaphore;
use tokio::time::timeout;

/// The option that makes the program read one draft file and stop.
pub const READ_FILE: &str = "--read-file";
/// The option that makes the program extract plain text from one PDF and stop.
pub const READ_PDF: &str = "--read-pdf";
/// What reading one file may use.
pub const MAX_FILE_MEMORY: usize = 300 * 1024 * 1024;
const MAX_TIME: Duration = Duration::from_secs(20);
/// Files read at the same time, by everyone together.
const AT_ONCE: usize = 2;

/// Runs in the new process: a file goes in, a draft or the reason why not comes
/// out.
pub fn read_file(from: impl Read, mut to: impl Write) -> io::Result<()> {
    let mut bytes = Vec::new();
    from.take(MAX_DRAFT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    // Its name can say anything, so the file itself tells what it is.
    let draft = if bytes.starts_with(b"%PDF") {
        read_pdf_draft(&bytes)
    } else if bytes.starts_with(b"PK\x03\x04") {
        read_docx_draft(&bytes)
    } else {
        Err("only Word (.docx) and PDF files can be read".to_string())
    };
    let draft: Result<NewDraft, String> =
        draft.and_then(|d| crate::draft::make(String::new(), d).map_err(|e| e.to_string()));
    to.write_all(&serde_json::to_vec(&draft)?)
}

/// Runs in the new process: a PDF goes in, plain text or the reason why not comes out.
pub fn read_pdf(from: impl Read, mut to: impl Write) -> io::Result<()> {
    let mut bytes = Vec::new();
    from.take(MAX_DRAFT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let text = read_pdf_text(&bytes);
    to.write_all(&serde_json::to_vec(&text)?)
}

pub(crate) struct Files {
    program: PathBuf,
    slots: Semaphore,
    /// Who has a file here now. One each, so nobody can keep the others waiting.
    busy: Mutex<HashSet<String>>,
}

impl Files {
    pub(crate) fn new(program: PathBuf) -> Self {
        Self {
            program,
            slots: Semaphore::new(AT_ONCE),
            busy: Mutex::default(),
        }
    }

    pub(crate) async fn read(&self, user: &User, file: Bytes) -> Result<NewDraft, Problem> {
        let out = self.run_isolated(user, READ_FILE, &file).await?;
        let read: Result<NewDraft, String> = serde_json::from_slice(&out).map_err(|_| {
            Problem::Invalid(
                "this file could not be read. Paste the text instead, or try one chapter at a time"
                    .into(),
            )
        })?;
        read.map_err(Problem::Invalid)
    }

    pub(crate) async fn read_pdf(&self, user: &User, file: Bytes) -> Result<String, Problem> {
        let out = self.run_isolated(user, READ_PDF, &file).await?;
        let read: Result<String, String> = serde_json::from_slice(&out)
            .map_err(|_| Problem::Invalid("this PDF could not be read".into()))?;
        read.map_err(Problem::Invalid)
    }

    async fn run_isolated(&self, user: &User, flag: &str, file: &[u8]) -> Result<Vec<u8>, Problem> {
        let _turn = Turn::take(&self.busy, &user.id).ok_or_else(|| {
            Problem::Invalid("another file of yours is still being read. Try again soon".into())
        })?;
        let failed = |why: &str| {
            if flag == READ_PDF {
                Problem::Invalid(why.to_string())
            } else {
                Problem::Invalid(format!(
                    "{why}. Paste the text instead, or try one chapter at a time"
                ))
            }
        };
        let timeout_msg = if flag == READ_PDF {
            "this PDF takes too long to read"
        } else {
            "this file takes too long to read"
        };
        let err_msg = if flag == READ_PDF {
            "this PDF could not be read"
        } else {
            "this file could not be read"
        };
        let read = timeout(MAX_TIME, async {
            let _slot = self
                .slots
                .acquire()
                .await
                .map_err(|_| io::Error::other("file reader closed"))?;
            self.start(flag, file).await
        })
        .await;
        let read = read.map_err(|_| failed(timeout_msg))?;
        read.map_err(|e| {
            eprintln!("cannot start the program that reads files: {e}");
            failed(err_msg)
        })
    }

    async fn start(&self, flag: &str, file: &[u8]) -> io::Result<Vec<u8>> {
        let mut child = Command::new(&self.program)
            .arg(flag)
            // It has no use for our keys.
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        if let Some(mut to) = child.stdin.take() {
            // If it crashed there is nobody to write to, and no answer either.
            let _ = to.write_all(file).await;
        }
        Ok(child.wait_with_output().await?.stdout)
    }
}

struct Turn<'a> {
    busy: &'a Mutex<HashSet<String>>,
    user: String,
}

impl<'a> Turn<'a> {
    fn take(busy: &'a Mutex<HashSet<String>>, user: &str) -> Option<Self> {
        let user = user.to_string();
        let free = busy.lock().ok()?.insert(user.clone());
        free.then_some(Self { busy, user })
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.busy.lock() {
            busy.remove(&self.user);
        }
    }
}
