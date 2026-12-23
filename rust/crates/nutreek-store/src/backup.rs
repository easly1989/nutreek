//! Copies of the database: the scheduled ones and the one before each migration.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags};

use crate::row::file_stamp;
use crate::{Error, Result};

/// The name of a scheduled backup, as Go's. The order of the names is the order of time.
pub fn file_name(dir: &Path, now: Timestamp) -> PathBuf {
    dir.join(format!("nutreek-backup-{}.db", file_stamp(now)))
}

/// Writes a copy of the database to `dest`, replacing it. The copy is checked before it takes
/// its name; one that fails leaves nothing behind.
pub(crate) fn write(conn: &Connection, dest: &Path) -> Result<()> {
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let done = copy(conn, &part).and_then(|()| Ok(fs::rename(&part, dest)?));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done?;
    // The new name must survive a power cut too. Windows cannot open a directory.
    #[cfg(unix)]
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn copy(conn: &Connection, part: &Path) -> Result<()> {
    let mut file = File::options();
    file.write(true).create(true).truncate(true);
    // The copy holds health data and password hashes.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    let file = file.open(part)?;
    let name = part
        .to_str()
        .ok_or_else(|| Error::Refused("the backup path is not UTF-8".into()))?;
    conn.execute("VACUUM INTO ?", [name])?;
    file.sync_all()?;
    let copy = Connection::open_with_flags(part, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    integrity(&copy)
}

/// Fails when the file is damaged.
pub fn integrity(conn: &Connection) -> Result<()> {
    match conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? {
        ok if ok == "ok" => Ok(()),
        what => Err(Error::Refused(format!("the database is damaged: {what}"))),
    }
}

/// Deletes the oldest scheduled backups of `dir` until `keep` are left; 0 keeps all. The backups
/// made before a migration have another name and are never deleted. What is left of a copy that a stop
/// cut off goes too, after an hour: a copy that is being written changes all the time.
pub fn prune(dir: &Path, keep: usize) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("nutreek-backup-") && name.ends_with(".db") && !entry.path().is_dir() {
            files.push(entry.path());
        } else if name.starts_with("nutreek-") && name.ends_with(".db.part") {
            // Gone between the listing and here: a backup that just finished renamed it.
            let age = entry.metadata().and_then(|m| m.modified());
            if age.is_ok_and(|t| t.elapsed().is_ok_and(|a| a > Duration::from_secs(3600))) {
                match fs::remove_file(entry.path()) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
        }
    }
    if keep == 0 {
        return Ok(());
    }
    files.sort();
    for old in files.iter().take(files.len().saturating_sub(keep)) {
        match fs::remove_file(old) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}
