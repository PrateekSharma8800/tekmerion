//! A backup is made, kept for a week, and put back.

use std::path::{Path, PathBuf};

use server::{Store, Who, restore};
use tekmerion_core::Kind;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("tekmerion-backup-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join(folder))
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn titles(file: &Path) -> Vec<String> {
    let store = Store::open(file).unwrap();
    store.list().unwrap().into_iter().map(|r| r.title).collect()
}

#[test]
fn a_backup_can_be_put_back() {
    let folder = Folder::new("restore");
    let (running, backups) = (folder.0.join("running.db"), folder.0.join("backups"));
    let store = Store::open(&running).unwrap();
    store.create(Kind::Draft, "Before", Who::User).unwrap();
    let backup = store.back_up(&backups).unwrap().expect("a new backup");
    assert_eq!(store.back_up(&backups).unwrap(), None, "one a day");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&backup).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "others can read everyone's drafts");
    }

    store.create(Kind::Draft, "After", Who::User).unwrap();
    // As if the program was killed: its last changes are only in the second file.
    // These are copies, because Windows doesn't let an open file be renamed.
    let file = folder.0.join("live.db");
    std::fs::copy(&running, &file).unwrap();
    std::fs::copy(
        folder.0.join("running.db-wal"),
        folder.0.join("live.db-wal"),
    )
    .unwrap();
    drop(store);
    let kept = restore(&backup, &file).unwrap().expect("the old file");
    assert_eq!(titles(&file), ["Before"]);
    assert_eq!(titles(&kept), ["After", "Before"]);

    // A damaged database is the reason to restore, so it must not stop it.
    std::fs::write(&file, "broken").unwrap();
    restore(&backup, &file).unwrap().expect("the old file");
    assert_eq!(titles(&file), ["Before"]);

    // The backup itself is untouched, and a second restore keeps both old files.
    let again = restore(&backup, &file).unwrap().expect("the old file");
    assert_ne!(kept, again);
    // It also works when the database is gone.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(restore(&backup, &file).unwrap(), None);
    assert_eq!(titles(&file), ["Before"]);
}

#[test]
fn a_damaged_or_wrong_file_is_refused_and_changes_nothing() {
    let folder = Folder::new("damaged");
    let file = folder.0.join("live.db");
    let store = Store::open(&file).unwrap();
    for n in 0..200 {
        let title = format!("Report {n}");
        store.create(Kind::Draft, &title, Who::User).unwrap();
    }
    let backup = store.back_up(&folder.0.join("backups")).unwrap().unwrap();
    drop(store);
    let whole = std::fs::read(&backup).unwrap();
    let mut holed = whole.clone();
    let middle = whole.len() / 2;
    holed[middle..middle + 8192].fill(7);
    for bad in [&whole[..middle], &holed, b"not a database", b""] {
        std::fs::write(&backup, bad).unwrap();
        assert!(restore(&backup, &file).is_err());
        assert_eq!(titles(&file).len(), 200);
    }
    assert!(restore(&folder.0.join("missing.db"), &file).is_err());
    assert_eq!(titles(&file).len(), 200);
}

#[test]
fn only_a_week_is_kept_and_other_files_are_left_alone() {
    let folder = Folder::new("week");
    let backups = folder.0.join("backups");
    std::fs::create_dir(&backups).unwrap();
    let clock = rusqlite::Connection::open_in_memory().unwrap();
    let name = |offset: i32| {
        clock
            .query_row(
                "SELECT 'tekmerion-' || date('now', ?1) || '.db'",
                [format!("{offset} days")],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let mut expected: Vec<_> = (-6..=0).map(name).collect();
    expected.extend([
        name(1),
        "notes.txt".into(),
        "tekmerion-keep-me.db".into(),
        "tekmerion-2026-99-99.db".into(),
        "tekmerion-2020-02-30.db".into(),
    ]);
    let today = name(0);
    for other in &expected {
        if *other != today {
            std::fs::write(backups.join(other), "").unwrap();
        }
    }

    std::fs::write(backups.join(name(-7)), "").unwrap();
    std::fs::write(backups.join("unfinished"), "").unwrap();
    let store = Store::open(folder.0.join("live.db")).unwrap();
    store.back_up(&backups).unwrap().unwrap();
    expected.sort();
    assert_eq!(folder.names("backups"), expected);

    // After a gap, even a single expired copy must go on the hourly retry.
    let old = backups.join("tekmerion-2020-01-01.db");
    std::fs::copy(backups.join(name(0)), &old).unwrap();
    assert_eq!(store.back_up(&backups).unwrap(), None);
    assert_eq!(folder.names("backups"), expected);
}

#[cfg(windows)]
#[test]
fn a_locked_backup_does_not_stop_cleanup() {
    use std::os::windows::fs::OpenOptionsExt;

    let folder = Folder::new("locked");
    let store = Store::in_memory().unwrap();
    let today = store.back_up(&folder.0).unwrap().unwrap();
    let locked = folder.0.join("tekmerion-2020-01-02.db");
    std::fs::copy(&today, &locked).unwrap();
    let handle = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&locked)
        .unwrap();
    let others = ["tekmerion-2020-01-01.db", "tekmerion-2020-01-03.db"].map(|n| folder.0.join(n));
    for file in &others {
        std::fs::copy(&today, file).unwrap();
    }
    assert!(store.back_up(&folder.0).is_err());
    assert!(others.iter().all(|f| !f.exists()));
    drop(handle);
    assert_eq!(store.back_up(&folder.0).unwrap(), None);
    assert!(!locked.exists());
    assert!(today.exists());
}
