//! A copy of the whole database for each day, and putting one back.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use tekmerion_core::Problem;

use crate::store::Store;
use crate::{Error, Result};

const START: &str = "tekmerion-";
const END: &str = ".db";

impl Store {
    /// Makes today's backup in `folder` and removes the ones past a week.
    /// Answers `None` if today already has one.
    pub fn back_up(&self, folder: &Path) -> Result<Option<PathBuf>> {
        let (day, cutoff): (String, String) =
            self.db()
                .query_row("SELECT date('now'), date('now', '-7 days')", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
        let file = folder.join(format!("{START}{day}{END}"));
        let made = !file.is_file();
        if made {
            self.make_backup(folder, &file)?;
        }

        // Today's copy is safely in place before we remove any older one.
        let mut error = None;
        for entry in std::fs::read_dir(folder).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name();
            let Some(date) = name
                .to_str()
                .and_then(|n| n.strip_prefix(START)?.strip_suffix(END))
            else {
                continue;
            };
            if date.len() != 10
                || date > cutoff.as_str()
                || !entry.file_type().map_err(failed)?.is_file()
            {
                continue;
            }
            // Round-trip through SQLite to reject impossible dates like February 30.
            let valid: bool =
                self.db()
                    .query_row("SELECT date(?1, '+0 days') IS ?1", [date], |r| r.get(0))?;
            if valid && let Err(e) = remove(&entry.path()) {
                error.get_or_insert(e);
            }
        }
        match error {
            Some(e) => Err(e),
            None => Ok(made.then_some(file)),
        }
    }

    fn make_backup(&self, folder: &Path, file: &Path) -> Result<()> {
        std::fs::create_dir_all(folder).map_err(failed)?;
        // Under another name until it is whole and was read back.
        let unfinished = folder.join("unfinished");
        remove(&unfinished)?;
        only_for_us(&unfinished)?;
        let path = unfinished
            .to_str()
            .ok_or_else(|| failed("the folder's name"))?;
        self.db().execute("VACUUM INTO ?1", [path])?;
        check(&unfinished)?;
        std::fs::rename(&unfinished, file).map_err(failed)
    }
}

/// Puts a backup in place of `database`. The program must not be running. What
/// was there is kept under a new name, which is returned.
pub fn restore(backup: &Path, database: &Path) -> Result<Option<PathBuf>> {
    check(backup)?;
    let beside = |end: &str| {
        let mut name = database.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    };
    let new = beside(".restoring");
    remove(&new)?;
    only_for_us(&new)?;
    std::fs::copy(backup, &new).map_err(failed)?;

    let mut kept = None;
    if database.exists() {
        let old = (1..)
            .map(|n| beside(&format!(".before-restore-{n}")))
            .find(|f| !f.exists())
            .expect("a free name");
        std::fs::rename(database, &old).map_err(failed)?;
        // The newest changes can still be in a second file, which goes along. It
        // is not opened here, because it may be damaged.
        for end in ["-wal", "-shm"] {
            let mut to = old.as_os_str().to_owned();
            to.push(end);
            match std::fs::rename(beside(end), to) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(e)),
                _ => {}
            }
        }
        kept = Some(old);
    }
    // Without a database, changes to the lost one can still lie around. They
    // must not end up in the new one.
    remove(&beside("-wal"))?;
    remove(&beside("-shm"))?;
    std::fs::rename(&new, database).map_err(failed)?;
    Ok(kept)
}

/// Whole, and a file of ours.
fn check(file: &Path) -> Result<()> {
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let not_ours = || Problem::Invalid(format!("{} is not a whole backup", file.display()));
    let found: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|_| not_ours())?;
    let reports = db.query_row("SELECT count(*) FROM reports", [], |r| r.get::<_, i64>(0));
    if found != "ok" || reports.is_err() {
        return Err(not_ours().into());
    }
    Ok(())
}

/// It holds everyone's drafts. Makes the empty file first, so there is no
/// moment in which others on this computer can read it.
fn only_for_us(file: &Path) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file).map_err(failed)?;
    Ok(())
}

fn remove(file: &Path) -> Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(e)),
        _ => Ok(()),
    }
}

fn failed(error: impl std::fmt::Display) -> Error {
    Error::Database(format!("backup: {error}"))
}
