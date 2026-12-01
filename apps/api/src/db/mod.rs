//! The API's database (spec 030, ADR-0049): SQLite through `rusqlite`, one connection per process.
//!
//! [`Database`] owns the connection and its settings ([`DB_POLICY`]). The SQL stores
//! ([`SqlSessionStore`], [`SqlDeviceStore`]) are the only stores: tests run them on
//! [`Database::in_memory`], so nothing passes on a store production never uses (REQ-DB-001).
//!
//! Store calls are synchronous, so a transaction is a straight line of code. They never run on the
//! async executor: request code reaches them through [`off_runtime`] (tokio's blocking pool), via
//! [`crate::sessions::Sessions::blocking`] (REQ-DB-008). One connection is the single writer inside
//! a process: a call waits for its turn on it in order ([`gate`]); between processes SQLite's own
//! lock decides, and every write transaction takes it up front (`BEGIN IMMEDIATE`). Both waits
//! together last at most [`DbPolicy::busy_timeout_ms`], counted from when the work was asked for;
//! a call that runs out of it answers [`StoreError::Busy`] before any of its work starts.

pub mod device_store;
mod gate;
pub mod migrate;
pub mod prune;
pub mod session_store;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use rusqlite::{Connection, ErrorCode, OpenFlags, Transaction, TransactionBehavior};
use rust_core::feedback::SERVER_DEADLINE_MS;

use crate::error::ApiError;
use crate::secret::Secret;

pub use device_store::SqlDeviceStore;
pub use session_store::SqlSessionStore;

/// How the database is used: numbers with a test, not literals in code (REQ-DB-008).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DbPolicy {
    /// The longest a store call waits, from when it was asked for, for its turn on this process's
    /// connection and then for another process's lock, before it answers [`StoreError::Busy`]
    /// without doing anything. Below the request deadline, so a busy database answers `503` from
    /// the store, not from the deadline, and no work runs behind a request that gave up.
    pub busy_timeout_ms: u64,
    /// How often the server deletes expired rows ([`prune`]).
    pub prune_interval_seconds: u64,
    /// The most rows one prune transaction deletes. Each batch is its own short turn on the
    /// connection, so a large backlog never holds it for long.
    pub prune_batch_rows: u32,
}

/// The sample's settings. One connection per process: SQLite has one writer, so a pool would only
/// move the queue from this process's turns into SQLite's lock.
pub const DB_POLICY: DbPolicy = DbPolicy {
    busy_timeout_ms: 2_000,
    prune_interval_seconds: 60 * 60,
    prune_batch_rows: 1_000,
};

const _: () = assert!(DB_POLICY.busy_timeout_ms < SERVER_DEADLINE_MS);

impl DbPolicy {
    pub fn busy_timeout(&self) -> Duration {
        Duration::from_millis(self.busy_timeout_ms)
    }

    pub fn prune_interval(&self) -> Duration {
        Duration::from_secs(self.prune_interval_seconds)
    }
}

/// Where the database file is when `DATABASE_URL` is unset, relative to the working directory (the
/// repository root under `pnpm dev:api`).
pub const DEFAULT_DATABASE_PATH: &str = "data/api.sqlite3";

/// What `DATABASE_URL` names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// `sqlite::memory:`: gone when the process ends (tests, e2e).
    Memory,
    /// `sqlite:<path>` or `sqlite://<path>`, or [`DEFAULT_DATABASE_PATH`] when unset.
    File(PathBuf),
}

impl Location {
    /// Whether there is a database to open: always for memory, else whether the file exists.
    pub fn exists(&self) -> bool {
        match self {
            Self::Memory => true,
            Self::File(path) => path.exists(),
        }
    }

    /// Reads `DATABASE_URL`. The error never repeats the value: it may carry a password.
    pub fn parse(url: Option<&Secret>) -> Result<Self, String> {
        let Some(url) = url else {
            return Ok(Self::File(PathBuf::from(DEFAULT_DATABASE_PATH)));
        };
        let rest = url.expose().strip_prefix("sqlite:");
        match rest.map(|rest| rest.strip_prefix("//").unwrap_or(rest)) {
            Some(":memory:") => Ok(Self::Memory),
            Some(path) if !path.is_empty() => Ok(Self::File(PathBuf::from(path))),
            _ => {
                Err("DATABASE_URL must be sqlite:<path> or sqlite::memory: (spec 030)".to_string())
            }
        }
    }
}

/// Why a store call failed. Neither variant carries SQL, a value or SQLite's own message, so
/// nothing a store says can leak a query into a response or a log (REQ-DB-008).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    /// Another connection held the lock for longer than [`DbPolicy::busy_timeout_ms`].
    #[error("the database is busy")]
    Busy,
    /// Anything else: an unreadable file, a missing table, a broken row.
    #[error("the database failed")]
    Failed,
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Self::Busy,
            _ => Self::Failed,
        }
    }
}

/// A store failure answers `503 server.unavailable`, retryable, with a fixed message.
impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        ApiError::Rejected {
            code: rust_core::feedback::ErrorCode::ServerUnavailable,
            message: format!("{error}; try again shortly"),
        }
    }
}

/// Runs `work` on tokio's blocking pool, so a store call never stalls the request runtime
/// (REQ-DB-008). Its store calls count their budget from now, so time spent queued in the pool is
/// part of it ([`gate`]). A panic inside it answers [`StoreError::Failed`].
pub async fn off_runtime<T, E>(work: impl FnOnce() -> Result<T, E> + Send + 'static) -> Result<T, E>
where
    T: Send + 'static,
    E: From<StoreError> + Send + 'static,
{
    let asked = Instant::now();
    tokio::task::spawn_blocking(move || {
        let _asked = gate::AskedAt::set(asked);
        work()
    })
    .await
    .unwrap_or_else(|_| Err(StoreError::Failed.into()))
}

/// A database connection with the settings of its [`DbPolicy`]. Cloning shares the connection and
/// its queue.
#[derive(Clone)]
pub struct Database {
    connection: Arc<Mutex<Connection>>,
    gate: Arc<gate::Gate>,
    policy: DbPolicy,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Database")
    }
}

impl Database {
    /// Opens the database at `location`, which must exist, without migrating it: a missing file is
    /// [`StoreError::Failed`] and nothing is created. A file database runs with write-ahead logging,
    /// and every database enforces foreign keys.
    pub fn open(location: &Location, policy: &DbPolicy) -> Result<Self, StoreError> {
        let opened = match location {
            Location::Memory => Connection::open_in_memory(),
            Location::File(path) => Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_URI
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ),
        };
        let file = matches!(location, Location::File(_));
        opened
            .and_then(|connection| configure(connection, file, policy))
            .map(|connection| Self {
                connection: Arc::new(Mutex::new(connection)),
                gate: Arc::default(),
                policy: *policy,
            })
            .map_err(StoreError::from)
    }

    /// Opens the database at `location` as [`Database::open`] does, first creating a missing file
    /// and its folders: only `api migrate` and local development do. On Unix a folder it creates is
    /// `0700` and the file `0600` (SQLite gives its `-wal` and `-shm` files the same), because it
    /// holds push tokens and token digests.
    pub fn create(location: &Location, policy: &DbPolicy) -> Result<Self, StoreError> {
        match location {
            Location::File(path) if !path.exists() => create_file(path),
            _ => Ok(()),
        }
        .map_err(|_| StoreError::Failed)
        .and_then(|()| Self::open(location, policy))
    }

    /// A fresh, migrated in-memory database: what every test and [`crate::state::AppState::new`]
    /// run on.
    pub fn in_memory() -> Self {
        #[allow(
            clippy::expect_used,
            reason = "an in-memory database opens unless memory is exhausted, and the embedded \
                      migrations apply to an empty one (migrations_test proves it)"
        )]
        let database = Self::open(&Location::Memory, &DB_POLICY).expect("memory is available");
        #[allow(clippy::expect_used, reason = "as above")]
        database
            .migrate()
            .expect("the embedded migrations apply to an empty database");
        database
    }

    /// The policy this database was opened with.
    pub fn policy(&self) -> &DbPolicy {
        &self.policy
    }

    /// Runs `work` with the connection once it is this caller's turn ([`gate`]): the migration
    /// runner's own transactions, and a test that holds the connection. [`StoreError::Busy`],
    /// without running `work`, when the turn does not come within the budget; SQLite then waits for
    /// another process's lock only for what is left of it.
    pub fn with_connection<T>(
        &self,
        work: impl FnOnce(&mut Connection) -> T,
    ) -> Result<T, StoreError> {
        let deadline = gate::asked() + self.policy.busy_timeout();
        let _turn = self.gate.enter(deadline)?;
        let mut connection = self
            .connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        connection
            .busy_timeout(deadline.saturating_duration_since(Instant::now()))
            .map(|()| work(&mut connection))
            .map_err(StoreError::from)
    }

    /// Runs `work` on the connection, without a transaction: for reads.
    pub(crate) fn read<T>(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, StoreError> {
        self.with_connection(|connection| work(connection))
            .and_then(|result| result.map_err(StoreError::from))
    }

    /// Runs `work` in one transaction that holds the write lock from its first statement
    /// (`BEGIN IMMEDIATE`), and commits it; an error rolls everything back (REQ-DB-006).
    pub(crate) fn write<T>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> rusqlite::Result<T>,
    ) -> Result<T, StoreError> {
        self.with_connection(|connection| {
            connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .and_then(|transaction| {
                    work(&transaction).and_then(|value| transaction.commit().map(|()| value))
                })
        })
        .and_then(|result| result.map_err(StoreError::from))
    }

    /// Runs `batch` (which deletes at most the given number of rows and says how many it deleted)
    /// as one [`Database::write`] after another, each its own short turn, until one deletes
    /// nothing; returns the total (REQ-DB-009).
    pub(crate) fn delete_in_batches(
        &self,
        batch: impl Fn(&Transaction<'_>, u32) -> rusqlite::Result<usize>,
    ) -> Result<usize, StoreError> {
        let mut total = 0;
        loop {
            match self.write(|transaction| batch(transaction, self.policy.prune_batch_rows))? {
                0 => return Ok(total),
                removed => total += removed,
            }
        }
    }
}

/// Bounded lock waits and foreign keys everywhere; write-ahead logging for a file (REQ-DB-008).
fn configure(
    connection: Connection,
    file: bool,
    policy: &DbPolicy,
) -> rusqlite::Result<Connection> {
    connection
        .busy_timeout(policy.busy_timeout())
        .and_then(|()| connection.pragma_update(None, "foreign_keys", true))
        .and_then(|()| {
            if file {
                connection
                    .pragma_update(None, "journal_mode", "WAL")
                    .and_then(|()| connection.pragma_update(None, "synchronous", "NORMAL"))
            } else {
                Ok(())
            }
        })
        .map(|()| connection)
}

/// Every row `sql` answers, mapped by `map`.
pub(crate) fn rows<T>(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    map: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    connection.prepare(sql).and_then(|mut statement| {
        let all = statement
            .query_map(params, map)
            .and_then(|mapped| mapped.collect());
        all
    })
}

/// Creates the empty file at `path`, and its missing folders, readable by this user only.
fn create_file(path: &Path) -> std::io::Result<()> {
    let mut folders = std::fs::DirBuilder::new();
    let mut file = std::fs::OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        folders.mode(0o700);
        file.mode(0o600);
    }
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or(Ok(()), |parent| folders.recursive(true).create(parent))
        .and_then(|()| file.open(path))
        .map(drop)
}

/// An instant as stored: Unix microseconds, UTC.
pub(crate) fn micros(at: DateTime<Utc>) -> i64 {
    at.timestamp_micros()
}

/// A stored instant read back; out of range is a broken row.
pub(crate) fn instant(micros: i64) -> rusqlite::Result<DateTime<Utc>> {
    DateTime::from_timestamp_micros(micros)
        .ok_or(rusqlite::Error::IntegralValueOutOfRange(0, micros))
}

/// One of `options` by its stored name; anything else is a broken row.
pub(crate) fn decode<T: Copy>(stored: &str, options: &[(&str, T)]) -> rusqlite::Result<T> {
    options
        .iter()
        .find(|(name, _)| *name == stored)
        .map(|(_, value)| *value)
        .ok_or(rusqlite::Error::InvalidQuery)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::devices::{
        DevicePlatform, InstallationId, PushEnvironment, PushToken, Registration,
    };
    use crate::session_store::{PairDigests, SessionId, SessionUser, StoredSession, Transport};
    use rust_core::UserRole;

    pub(crate) fn t(seconds: i64) -> DateTime<Utc> {
        DateTime::<Utc>::UNIX_EPOCH + chrono::Duration::seconds(seconds)
    }

    /// Pair `n`: access digest `[n; 32]` until 900 s, refresh digest `[n + 100; 32]` until 2 000 s.
    pub(crate) fn pair(n: u8) -> PairDigests {
        PairDigests {
            access: [n; 32],
            access_expires_at: t(900),
            refresh: [n + 100; 32],
            refresh_expires_at: t(2_000),
        }
    }

    pub(crate) fn user(user_id: &str, transport: Transport) -> StoredSession {
        StoredSession {
            user: SessionUser {
                user_id: user_id.into(),
                role: UserRole::CitizenVoter,
            },
            transport,
        }
    }

    /// Installation `n` (1–9) of `user_id`, made in session `session`, holding token `token`.
    pub(crate) fn registration(
        n: u8,
        user_id: &str,
        session: SessionId,
        token: char,
    ) -> Registration {
        Registration {
            installation: InstallationId::parse(&format!("2f1c7a5e-8b0d-4c3e-9f6a-1d2e3f4a5b6{n}"))
                .unwrap(),
            user_id: user_id.into(),
            session,
            platform: DevicePlatform::Ios,
            environment: PushEnvironment::Production,
            token: PushToken::parse(DevicePlatform::Ios, &token.to_string().repeat(64)).unwrap(),
            locale: "en".into(),
            app_version: "1.0.0".into(),
            marketing: false,
            refreshed_at: t(0),
        }
    }

    /// Runs `sql` on the database's own connection: a test's way to break or inspect it.
    pub(crate) fn exec(db: &Database, sql: &str) {
        db.with_connection(|c| c.execute_batch(sql))
            .unwrap()
            .unwrap();
    }

    pub(crate) fn count(db: &Database, table: &str) -> i64 {
        db.read(|c| c.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)))
            .unwrap()
    }

    // Verifies: REQ-DB-008
    #[test]
    fn the_policy_bounds_every_wait_below_the_request_deadline() {
        assert_eq!(DB_POLICY.busy_timeout(), Duration::from_secs(2));
        assert_eq!(DB_POLICY.prune_interval(), Duration::from_secs(3_600));
        assert_eq!(DB_POLICY.prune_batch_rows, 1_000);
        assert_eq!(Database::in_memory().policy(), &DB_POLICY);
    }

    // Verifies: REQ-DB-008 — a store call that cannot have the connection within its budget
    // answers busy before doing anything, and its budget counts from when it was asked for.
    #[test]
    fn a_call_that_cannot_have_the_connection_in_time_is_busy_and_does_nothing() {
        let policy = DbPolicy {
            busy_timeout_ms: 50,
            ..DB_POLICY
        };
        let db = Database::open(&Location::Memory, &policy).unwrap();
        db.migrate().unwrap();
        let insert = |db: &Database| {
            db.write(|tx| {
                tx.execute(
                    "INSERT INTO sessions (user_id, role, transport) \
                     VALUES ('u', 'citizen_voter', 'body')",
                    [],
                )
            })
        };
        let (held, release) = (
            std::sync::mpsc::channel::<()>(),
            std::sync::mpsc::channel::<()>(),
        );
        let holder = {
            let (db, held, release) = (db.clone(), held.0, release.1);
            std::thread::spawn(move || {
                db.with_connection(|_| {
                    held.send(()).unwrap();
                    release.recv().unwrap();
                })
            })
        };
        held.1.recv().unwrap();
        let started = std::time::Instant::now();
        assert_eq!(insert(&db), Err(StoreError::Busy));
        let sessions =
            |c: &Connection| c.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0));
        assert_eq!(db.read(sessions), Err::<i64, _>(StoreError::Busy));
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(100), "{waited:?}");
        assert!(waited < Duration::from_secs(2), "{waited:?}");
        release.0.send(()).unwrap();
        holder.join().unwrap().unwrap();
        assert_eq!(db.read(sessions), Ok(0), "nothing ran after giving up");

        let queued_too_long = std::time::Instant::now()
            .checked_sub(Duration::from_millis(60))
            .unwrap();
        {
            let _asked = gate::AskedAt::set(queued_too_long);
            assert_eq!(insert(&db), Err(StoreError::Busy));
        }
        assert_eq!(count(&db, "sessions"), 0, "it never started");
        assert_eq!(insert(&db), Ok(1));
    }

    // Verifies: REQ-DB-001
    #[test]
    fn database_url_names_a_file_or_memory_and_is_never_echoed() {
        let parse = |raw: &str| Location::parse(Some(&Secret::new(raw)));
        assert_eq!(
            Location::parse(None),
            Ok(Location::File(PathBuf::from("data/api.sqlite3")))
        );
        assert_eq!(parse("sqlite::memory:"), Ok(Location::Memory));
        assert_eq!(parse("sqlite://:memory:"), Ok(Location::Memory));
        assert_eq!(
            parse("sqlite:/srv/api.db"),
            Ok(Location::File("/srv/api.db".into()))
        );
        assert_eq!(
            parse("sqlite://var/api.db"),
            Ok(Location::File("var/api.db".into()))
        );
        for wrong in [
            "postgres://u:SENTINEL@h/db",
            "sqlite:",
            "sqlite://",
            "api.db",
        ] {
            let error = parse(wrong).unwrap_err();
            assert!(
                error.contains("DATABASE_URL") && !error.contains("SENTINEL"),
                "{error}"
            );
        }
    }

    // Verifies: REQ-DB-008
    #[test]
    fn store_errors_say_busy_or_failed_and_nothing_else() {
        let busy = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            Some("SELECT secret FROM t".into()),
        );
        assert_eq!(StoreError::from(busy), StoreError::Busy);
        let locked = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_LOCKED),
            None,
        );
        assert_eq!(StoreError::from(locked), StoreError::Busy);
        assert_eq!(
            StoreError::from(rusqlite::Error::InvalidQuery),
            StoreError::Failed
        );
        let failure = ApiError::from(StoreError::Busy).failure();
        assert_eq!(failure.code.as_str(), "server.unavailable");
        assert_eq!(failure.message, "the database is busy; try again shortly");
    }

    // Verifies: REQ-DB-008
    #[tokio::test]
    async fn work_off_the_runtime_returns_its_value_and_a_panic_is_a_failure() {
        let value: Result<u8, StoreError> = off_runtime(|| Ok(7)).await;
        assert_eq!(value, Ok(7));
        let before = std::time::Instant::now();
        let asked: Result<std::time::Instant, StoreError> = off_runtime(|| Ok(gate::asked())).await;
        let asked = asked.unwrap();
        assert!(asked >= before && asked <= std::time::Instant::now());
        let panicked: Result<u8, StoreError> = off_runtime(|| panic!("in a store")).await;
        assert_eq!(panicked, Err(StoreError::Failed));
    }

    // Verifies: REQ-DB-008
    #[test]
    fn a_file_database_logs_ahead_and_every_database_enforces_foreign_keys() {
        let dir = std::env::temp_dir().join(format!("tran-db-unit-{}", uuid::Uuid::new_v4()));
        let file =
            Database::create(&Location::File(dir.join("nested/api.sqlite3")), &DB_POLICY).unwrap();
        let pragma = |db: &Database, name: &str| -> String {
            db.read(|c| {
                c.query_row(&format!("PRAGMA {name}"), [], |r| {
                    r.get::<_, rusqlite::types::Value>(0)
                })
            })
            .map(|value| format!("{value:?}"))
            .unwrap()
        };
        assert_eq!(pragma(&file, "journal_mode"), "Text(\"wal\")");
        assert_eq!(pragma(&file, "foreign_keys"), "Integer(1)");
        let busy: i64 = file
            .read(|c| c.query_row("PRAGMA busy_timeout", [], |r| r.get(0)))
            .unwrap();
        assert!(
            (1_900..=2_000).contains(&busy),
            "what is left of 2 s: {busy}"
        );
        let memory = Database::in_memory();
        assert_eq!(pragma(&memory, "foreign_keys"), "Integer(1)");
        let orphan = memory.write(|tx| {
            tx.execute(
                "INSERT INTO access_tokens VALUES (zeroblob(32), 404, 0)",
                [],
            )
        });
        assert_eq!(orphan, Err(StoreError::Failed), "a token needs its session");
        drop(file);
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Verifies: REQ-DB-003 — opening never creates a database; creating one keeps it private.
    #[test]
    fn only_create_makes_a_file_and_it_is_readable_by_its_owner_only() {
        let dir = std::env::temp_dir().join(format!("tran-db-create-{}", uuid::Uuid::new_v4()));
        let path = dir.join("a/b/api.sqlite3");
        let location = Location::File(path.clone());
        assert!(!location.exists());
        assert_eq!(
            Database::open(&location, &DB_POLICY).err(),
            Some(StoreError::Failed)
        );
        assert!(!dir.exists(), "open created nothing");

        let created = Database::create(&location, &DB_POLICY).unwrap();
        assert!(location.exists() && Location::Memory.exists());
        created.migrate().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(&dir.join("a/b")), 0o700);
            assert_eq!(mode(&dir.join("a")), 0o700);
            let wal = PathBuf::from(format!("{}-wal", path.display()));
            assert_eq!(mode(&wal), 0o600, "SQLite's own files follow the database");
        }
        drop(created);
        let again = Database::create(&location, &DB_POLICY).unwrap();
        assert_eq!(
            again.migration_status().unwrap().pending,
            0,
            "kept as it was"
        );
        drop(again);

        let here = PathBuf::from(format!("tran-{}.sqlite3", uuid::Uuid::new_v4()));
        Database::create(&Location::File(here.clone()), &DB_POLICY).unwrap();
        std::fs::remove_file(here).unwrap();
        let under_a_file = Location::File(PathBuf::from("/dev/null/api.sqlite3"));
        assert_eq!(
            Database::create(&under_a_file, &DB_POLICY).err(),
            Some(StoreError::Failed)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    // Verifies: REQ-DB-009 — deleting in batches, each its own transaction, until one deletes
    // nothing.
    #[test]
    fn deleting_in_batches_reports_the_total_and_stops_on_failure() {
        let db = Database::open(
            &Location::Memory,
            &DbPolicy {
                prune_batch_rows: 2,
                ..DB_POLICY
            },
        )
        .unwrap();
        exec(
            &db,
            "CREATE TABLE t (n INTEGER PRIMARY KEY); INSERT INTO t VALUES (1), (2), (3), (4), (5);",
        );
        let removed = db.delete_in_batches(|tx, limit| {
            tx.execute(
                "DELETE FROM t WHERE n IN (SELECT n FROM t LIMIT ?1)",
                [limit],
            )
        });
        assert_eq!(removed, Ok(5));
        let failing = db.delete_in_batches(|tx, _| tx.execute("DELETE FROM missing", []));
        assert_eq!(failing, Err(StoreError::Failed));
    }

    #[test]
    fn stored_values_decode_or_fail() {
        assert_eq!(decode("b", &[("a", 1), ("b", 2)]), Ok(2));
        assert!(decode("c", &[("a", 1)]).is_err());
        let at = DateTime::<Utc>::from_timestamp(1_800_000_000, 5_000).unwrap();
        assert_eq!(instant(micros(at)), Ok(at));
        assert!(instant(i64::MAX).is_err());
        assert_eq!(format!("{:?}", Database::in_memory()), "Database");
    }
}
