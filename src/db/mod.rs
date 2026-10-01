use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Pool, Sqlite};
use std::path::Path;
use std::str::FromStr;
use tracing::info;

use crate::error::AppError;

pub type DbPool = Pool<Sqlite>;

/// Initializes the embedded SQLite database pool and applies schemas.
pub async fn init_db(database_url: &str) -> Result<DbPool, AppError> {
    // Ensure parent directory exists if using a file path
    if let Some(file_path) = database_url.strip_prefix("sqlite:") {
        let path = Path::new(file_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }
    }

    let connection_options = SqliteConnectOptions::from_str(database_url)?
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .synchronous(sqlx::sqlite::SqliteSynchronous::Normal);

    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(connection_options)
        .await?;

    info!("Connected to embedded SQLite database");

    // Run basic migrations
    run_migrations(&pool).await?;

    Ok(pool)
}

/// Applies required database schemas and tables.
async fn run_migrations(pool: &DbPool) -> Result<(), AppError> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            username TEXT NOT NULL UNIQUE,
            password_hash TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'admin',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS servers (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            uuid TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            template_id TEXT NOT NULL,
            container_id TEXT,
            status TEXT NOT NULL DEFAULT 'created',
            port INTEGER NOT NULL,
            memory_mb INTEGER NOT NULL,
            cpu_shares INTEGER NOT NULL,
            environment TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        "#,
    )
    .execute(pool)
    .await?;

    info!("SQLite schema verified successfully");
    Ok(())
}
