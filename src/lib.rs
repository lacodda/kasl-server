//! kasl-server as a library.
//!
//! The binary is a thin wrapper: configuration, a pool, migrations, then
//! `app::router`. Everything else lives here so integration tests can drive
//! the real router and the real provisioning path instead of a copy that
//! drifts from what ships.

pub mod admin;
pub mod alerts;
pub mod app;
pub mod audit;
pub mod auth;
pub mod backup;
pub mod bi;
pub mod browser;
pub mod calendar;
pub mod config;
pub mod demo;
pub mod department;
pub mod employment;
pub mod error;
pub mod export;
pub mod guesses;
pub mod heartbeat;
pub mod heatmap;
pub mod history;
pub mod import;
pub mod ingest;
pub mod leaving;
pub mod login;
pub mod me;
pub mod metrics;
pub mod model;
pub mod notes;
pub mod notifications;
pub mod pay;
pub mod privacy;
pub mod provision;
pub mod read_token;
pub mod reports;
pub mod session;
pub mod signals;
pub mod team;
pub mod time;
pub mod timesheet;
pub mod web;
pub mod webhooks;

/// The embedded migrations, applied on startup and by the tests.
///
/// Declared here rather than at each call site so there is one answer to "what
/// schema does this build carry" - the binary and the test suite cannot end up
/// migrating differently.
pub fn migrator() -> sqlx::migrate::Migrator {
    sqlx::migrate!()
}
