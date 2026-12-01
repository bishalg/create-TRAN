//! What the `api` binary does, by its arguments (REQ-DB-003, REQ-DB-009, docs/PERSISTENCE.md):
//!
//! - no arguments: serve ([`crate::run_server`]);
//! - `migrate`: apply pending migrations and exit, creating the database when there is none (and
//!   saying so); `migrate --check`: exit 1 when any are pending, changing nothing;
//! - `prune`: delete expired rows once and exit;
//! - `send-test-push …`: ring one device by hand ([`crate::push::manual`]).
//!
//! `main.rs` only logs what these answer and exits with [`Failure::exit_code`].

use std::sync::Arc;

use crate::clock::SystemClock;
use crate::config::AppConfig;
use crate::db::migrate::MigrationError;
use crate::db::prune::{run_once, PruneReport};
use crate::db::{Database, DB_POLICY};
use crate::push::manual;
use crate::sessions::Sessions;

/// How to call the binary, for an error message.
pub const USAGE: &str =
    "usage: api [check-config | migrate [--check] | prune | send-test-push …] (no arguments: serve)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Serve,
    CheckConfig,
    Migrate { check: bool },
    Prune,
    SendTestPush,
}

/// Reads the arguments after the binary's name.
pub fn parse(args: &[String]) -> Result<Command, &'static str> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => Ok(Command::Serve),
        ["check-config"] => Ok(Command::CheckConfig),
        ["migrate"] => Ok(Command::Migrate { check: false }),
        ["migrate", "--check"] => Ok(Command::Migrate { check: true }),
        ["prune"] => Ok(Command::Prune),
        [first, ..] if *first == manual::COMMAND => Ok(Command::SendTestPush),
        _ => Err(USAGE),
    }
}

/// A command that did not succeed: what to say, and the process's exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// 1: `migrate --check` found pending migrations; 2: anything else.
    pub exit_code: i32,
    pub message: String,
}

impl Failure {
    fn new(message: impl Into<String>) -> Self {
        Self {
            exit_code: 2,
            message: message.into(),
        }
    }
}

impl From<MigrationError> for Failure {
    fn from(error: MigrationError) -> Self {
        Self::new(error.to_string())
    }
}

/// What a command says when the configured database does not exist. Names the variable, never
/// its value (it is a `Secret`).
pub const NO_DATABASE: &str = "there is no database where DATABASE_URL points (data/api.sqlite3 \
     when unset): check DATABASE_URL, or run `api migrate` to create it";

/// Opens the configured database, without migrating it. Only `create` makes a missing file; any
/// other caller gets [`NO_DATABASE`] and nothing is written. Also says whether the file is new.
pub fn open(config: &AppConfig, create: bool) -> Result<(Database, bool), Failure> {
    let location = config.database().map_err(Failure::new)?;
    let existed = location.exists();
    if !existed && !create {
        return Err(Failure::new(NO_DATABASE));
    }
    let opened = if create {
        Database::create(&location, &DB_POLICY)
    } else {
        Database::open(&location, &DB_POLICY)
    };
    opened
        .map(|db| (db, !existed))
        .map_err(|error| Failure::new(format!("could not open the database: {error}")))
}

/// Makes `db` ready to serve: applies pending migrations when `migrate` is set, otherwise
/// refuses while any are pending. Either way a changed, unknown or skipped migration refuses.
pub fn ready(db: &Database, migrate: bool) -> Result<(), Failure> {
    if migrate {
        db.migrate()?;
        return Ok(());
    }
    let status = db.migration_status()?;
    if status.pending > 0 {
        return Err(Failure::new(format!(
            "{} migration(s) pending; run `api migrate` before starting the server \
             (MIGRATE_ON_START is off outside development and test)",
            status.pending
        )));
    }
    Ok(())
}

/// The database the server runs on: opened, then made [`ready`] as `MIGRATE_ON_START` says. Only
/// development and test create a missing database; anywhere else `api migrate` must have run.
pub fn database_for_serving(config: &AppConfig) -> Result<Database, Failure> {
    let migrate = config.migrate_on_start().map_err(Failure::new)?;
    let (db, _) = open(config, config.is_local())?;
    ready(&db, migrate)?;
    Ok(db)
}

/// `api migrate [--check]`: what to log on success. `--check` never creates the database.
pub fn migrate(config: &AppConfig, check: bool) -> Result<String, Failure> {
    let (db, created) = open(config, !check)?;
    if !check {
        let applied = db.migrate()?;
        let new = if created {
            "created a new, empty database where DATABASE_URL points; "
        } else {
            ""
        };
        return Ok(format!(
            "{new}{applied} migration(s) applied; the schema is current"
        ));
    }
    let status = db.migration_status()?;
    if status.pending > 0 {
        return Err(Failure {
            exit_code: 1,
            message: format!("{} migration(s) pending; run `api migrate`", status.pending),
        });
    }
    Ok(format!(
        "the schema is current: {} migration(s) applied",
        status.applied
    ))
}

/// `api prune`: deletes expired rows once, on the real clock, and logs the counts. Refuses while
/// migrations are pending.
pub async fn prune(config: &AppConfig) -> Result<PruneReport, Failure> {
    let (db, _) = open(config, false)?;
    ready(&db, false)?;
    run_once(&Sessions::sql(db, Arc::new(SystemClock)))
        .await
        .map_err(|error| Failure::new(error.to_string()))
}

/// `api check-config`: validates configuration for the given environment (REQ-DEP-003).
pub fn check_config(config: &AppConfig) -> Result<String, Failure> {
    crate::client_versions::ClientThresholds::from_settings(&config.client_versions)
        .map_err(|error| Failure::new(error.to_string()))?;

    crate::push::providers::PushProviders::from_settings(
        &config.push,
        crate::push::providers::Endpoints::real(),
        Arc::new(SystemClock),
    )
    .map_err(|error| Failure::new(error.to_string()))?;

    config.validate().map_err(Failure::new)?;

    config.migrate_on_start().map_err(Failure::new)?;

    if let Some(path) = &config.remote_config_path {
        crate::config_source::check_file(std::path::Path::new(path)).map_err(Failure::new)?;
    }

    if !config.is_local()
        && (config.cors_allowed_origins.is_none() || config.allowed_origins().is_empty())
    {
        return Err(Failure::new(
            "CORS_ALLOWED_ORIGINS must be set outside development",
        ));
    }

    // Opens an existing database without creating one. None yet is valid: a first deploy checks
    // the configuration before `api migrate` creates it (docs/DEPLOY.md).
    let location = config.database().map_err(Failure::new)?;
    let database = if location.exists() {
        open(config, false)?;
        ""
    } else {
        "; no database yet where DATABASE_URL points, so `api migrate` will create one"
    };

    Ok(format!(
        "configuration is valid for environment '{}'{database}",
        config.environment
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|arg| arg.to_string()).collect()
    }

    // Verifies: REQ-DB-003 REQ-DB-009 REQ-DEP-003
    #[test]
    fn arguments_name_one_command() {
        assert_eq!(parse(&args(&[])), Ok(Command::Serve));
        assert_eq!(parse(&args(&["check-config"])), Ok(Command::CheckConfig));
        assert_eq!(
            parse(&args(&["migrate"])),
            Ok(Command::Migrate { check: false })
        );
        assert_eq!(
            parse(&args(&["migrate", "--check"])),
            Ok(Command::Migrate { check: true })
        );
        assert_eq!(parse(&args(&["prune"])), Ok(Command::Prune));
        assert_eq!(
            parse(&args(&["send-test-push", "--platform", "ios"])),
            Ok(Command::SendTestPush)
        );
        for wrong in [&["serve"][..], &["migrate", "--force"], &["prune", "now"]] {
            assert_eq!(parse(&args(wrong)), Err(USAGE), "{wrong:?}");
        }
    }
}
