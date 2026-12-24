//! One connection that writes and a few that read. SQLite blocks, so the async calls run on the
//! threads tokio keeps for that; no transaction is ever held across an `await`.

use std::fs::File;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use nutreek_domain::sealed::SecretBox;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};

use crate::migrate::{self, Manifest};
use crate::{Error, Result, secret};

/// How long a call waits for a connection or for SQLite's lock, as Go's `busy_timeout`.
pub(crate) const WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Synchronous {
    /// As Go: a power cut can lose the last writes, not damage the file.
    #[default]
    Normal,
    Full,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub synchronous: Synchronous,
    pub readers: usize,
    /// Where the backup made before each migration goes.
    pub backup_dir: PathBuf,
    /// Needed once, for the first migration of a file of the Go app.
    pub manifest: Option<Manifest>,
    /// `NUTREEK_SECRET_KEY`: needed when the database holds sealed secrets.
    pub secret: Option<SecretBox>,
    /// Start although the key does not open what is sealed: those authenticator apps and stores
    /// have to be set up again.
    pub allow_unreadable_sealed: bool,
}

impl Options {
    pub fn new(backup_dir: impl Into<PathBuf>) -> Self {
        Self {
            synchronous: Synchronous::default(),
            readers: 4,
            backup_dir: backup_dir.into(),
            manifest: None,
            secret: None,
            allow_unreadable_sealed: false,
        }
    }
}

/// Connections that wait to be used.
struct Slots {
    free: Mutex<Vec<Connection>>,
    returned: Condvar,
}

/// A connection in use; it goes back when dropped, after a panic too.
struct Lease<'a> {
    slots: &'a Slots,
    conn: Option<Connection>,
}

impl Slots {
    fn new(conns: Vec<Connection>) -> Self {
        Self {
            free: Mutex::new(conns),
            returned: Condvar::new(),
        }
    }

    fn take(&self) -> Result<Lease<'_>> {
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut free, _) = self
            .returned
            .wait_timeout_while(free, WAIT, |free| free.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        let conn = Some(free.pop().ok_or(Error::Busy)?);
        Ok(Lease { slots: self, conn })
    }
}

impl Lease<'_> {
    fn begin(&mut self, how: TransactionBehavior) -> Result<Transaction<'_>> {
        let conn = self.conn.as_mut().expect("held until dropped");
        Ok(conn.transaction_with_behavior(how)?)
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut free = self
            .slots
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        free.extend(self.conn.take());
        self.slots.returned.notify_one();
    }
}

struct Inner {
    // Dropped in this order: the last connection to close empties the WAL, and a reader cannot.
    readers: Slots,
    writer: Slots,
    unreadable_sealed: usize,
    _lock: File,
}

/// The database. Clones share the connections.
#[derive(Clone)]
pub struct Db(Arc<Inner>);

/// A transaction that may write. The functions that write ask for one, so that they cannot be
/// called on a connection that reads or outside a transaction.
pub struct Write<'a>(Transaction<'a>);

impl Deref for Write<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.0
    }
}

impl Db {
    /// Opens `path`, creating the database when there is none, and brings its schema up to date.
    /// A second process that opens the same file is refused, and so is a secret key that is not the
    /// one of the database.
    pub fn open(path: &Path, options: &Options) -> Result<Self> {
        let lock = lock(path)?;
        let writer = migrate::open(path, options)?;
        let unreadable_sealed = secret::check(&writer, options)?;
        let readers = (0..options.readers.max(1))
            .map(|_| connect(path, true, options.synchronous))
            .collect::<Result<_>>()?;
        Ok(Self(Arc::new(Inner {
            readers: Slots::new(readers),
            writer: Slots::new(vec![writer]),
            unreadable_sealed,
            _lock: lock,
        })))
    }

    /// How many sealed secrets the key did not open at the start: more than 0 only with
    /// [`Options::allow_unreadable_sealed`], or when some were sealed with an older key.
    pub fn unreadable_sealed(&self) -> usize {
        self.0.unreadable_sealed
    }

    /// Runs `f` on one state of the database. Blocks: from async code call [`Self::read`].
    pub fn read_blocking<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        f(&*self
            .0
            .readers
            .take()?
            .begin(TransactionBehavior::Deferred)?)
    }

    /// Runs `f` in one transaction, undone when it fails or panics. Blocks: from async code call
    /// [`Self::write`].
    pub fn write_blocking<T>(&self, f: impl FnOnce(&Write<'_>) -> Result<T>) -> Result<T> {
        let mut lease = self.0.writer.take()?;
        let tx = Write(lease.begin(TransactionBehavior::Immediate)?);
        let out = f(&tx)?;
        tx.0.commit()?;
        Ok(out)
    }

    pub async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.clone();
        off_thread(move || db.read_blocking(f)).await
    }

    pub async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Write<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let db = self.clone();
        off_thread(move || db.write_blocking(f)).await
    }

    /// Writes a checked copy of the database to `dest`. Readers and the writer go on.
    pub fn backup_blocking(&self, dest: &Path) -> Result<()> {
        let lease = self.0.readers.take()?;
        crate::backup::write(lease.conn.as_ref().expect("held until dropped"), dest)
    }
}

/// A panic of `f` goes on in the caller, as if `f` had run there.
async fn off_thread<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    match tokio::task::spawn_blocking(f).await {
        Ok(out) => out,
        Err(e) => match e.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // The runtime is stopping.
            Err(e) => Err(Error::Io(e.into())),
        },
    }
}

/// The lock of the process on the database, held while the file is open. The Go app takes none.
fn lock(path: &Path) -> Result<File> {
    // One name for the file, however it is written. A new one has only its directory.
    let mut name = match path.canonicalize() {
        Ok(path) => path.into_os_string(),
        Err(_) => {
            let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
            let dir = dir.unwrap_or(Path::new(".")).canonicalize()?;
            dir.join(path.file_name().unwrap_or_default()).into()
        }
    };
    name.push(".lock");
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(name)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::Refused(format!(
            "{} is in use by another process",
            path.display()
        ))),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

/// A connection with the settings of Go's DSN, checked. The file must exist.
pub(crate) fn connect(path: &Path, read_only: bool, sync: Synchronous) -> Result<Connection> {
    let mode = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let conn = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.busy_timeout(WAIT)?;
    configure(&conn, sync)?;
    Ok(conn)
}

pub(crate) fn configure(conn: &Connection, sync: Synchronous) -> Result<()> {
    conn.set_prepared_statement_cache_capacity(256);
    let sync = match sync {
        Synchronous::Normal => "NORMAL",
        Synchronous::Full => "FULL",
    };
    conn.pragma_update(None, "synchronous", sync)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    check(conn)
}

/// Refuses a SQLite that is not built as the app needs (09, section 1.1). The build options come
/// from `.cargo/config.toml`, which cargo reads only when it runs inside `rust/`.
fn check(conn: &Connection) -> Result<()> {
    let ok = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, bool>(0));
    for option in ["ENABLE_FTS5", "OMIT_LOAD_EXTENSION", "DQS=0"] {
        if !ok(&format!("SELECT sqlite_compileoption_used('{option}')"))? {
            let why = format!("this SQLite is not built with {option}");
            return Err(Error::Refused(why));
        }
    }
    if !ok("SELECT 'A' = 'a' COLLATE NOCASE AND foreign_keys FROM pragma_foreign_keys")? {
        let why = "this SQLite has no NOCASE order or no foreign keys";
        return Err(Error::Refused(why.into()));
    }
    Ok(())
}
