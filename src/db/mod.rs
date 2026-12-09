use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Pool, Sqlite};
use std::path::Path;
use std::str::FromStr;
use tracing::info;

use crate::error::AppError;

mod migrations;

pub type DbPool = Pool<Sqlite>;

/// Opens the pool and brings the schema up to date.
pub async fn init_db(database_url: &str) -> Result<DbPool, AppError> {
    let pool = connect(database_url).await?;
    run_migrations(&pool).await?;
    Ok(pool)
}

/// Opens the pool without touching the schema.
async fn connect(database_url: &str) -> Result<DbPool, AppError> {
    // Ensure parent directory exists if using a file path
    if let Some(file_path) = database_url.strip_prefix("sqlite:") {
        let path = Path::new(file_path);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                tokio::fs::create_dir_all(parent).await.map_err(|err| {
                    AppError::Config(format!(
                        "DATABASE_URL '{database_url}': cannot create the directory '{}': {err}",
                        parent.display()
                    ))
                })?;
            }
        }
    }

    let connection_options = SqliteConnectOptions::from_str(database_url)
        .map_err(|err| {
            AppError::Config(format!("DATABASE_URL '{database_url}' is not valid: {err}"))
        })?
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .synchronous(sqlx::sqlite::SqliteSynchronous::Normal);

    // Every connection to `sqlite::memory:` is its own empty database, so a pool of several would make the schema
    // appear and disappear depending on which connection answers.
    let max_connections = if database_url.contains(":memory:") {
        1
    } else {
        5
    };
    let pool = SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect_with(connection_options)
        .await
        .map_err(|err| {
            AppError::Config(format!(
                "DATABASE_URL '{database_url}': cannot open the database: {err}"
            ))
        })?;

    info!("Connected to embedded SQLite database");
    Ok(pool)
}

/// Applies every pending migration. Fails (and the daemon does not start) when the database was migrated by a
/// newer Furnarius or when a released migration was modified.
async fn run_migrations(pool: &DbPool) -> Result<(), AppError> {
    migrations::apply_migrations(pool, migrations::MIGRATIONS).await?;
    info!("Database schema is up to date");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use migrations::{apply_migrations, Migration};

    #[tokio::test]
    async fn an_unusable_database_path_error_names_the_variable_and_the_url() {
        let dir = crate::server::test_support::TestDir::new();
        let file = dir.path().join("not-a-dir");
        std::fs::write(&file, "x").unwrap();
        let url = format!("sqlite:{}/sub/x.db", file.display());

        let message = match init_db(&url).await {
            Err(AppError::Config(message)) => message,
            other => panic!(
                "expected a configuration error, got {:?}",
                other.map(|_| ())
            ),
        };
        assert!(message.contains("DATABASE_URL"), "{message}");
        assert!(message.contains(&url), "{message}");
    }

    /// A fresh schema must reject a user without an explicit role instead of defaulting it to administrator.
    #[tokio::test]
    async fn new_schema_has_no_default_role() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        let now = chrono::Utc::now().to_rfc3339();

        let result = sqlx::query(
            "INSERT INTO users (username, password_hash, created_at, updated_at) VALUES (?, ?, ?, ?)",
        )
        .bind("no-role")
        .bind("hash")
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await;

        assert!(result.is_err(), "insert without role must fail");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    /// The schema a database had before migrations were versioned, as very old databases still have it
    /// (including the former `DEFAULT 'admin'` on `users.role`).
    const LEGACY_SCHEMA: &str = r#"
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
    "#;

    type UserRow = (i64, String, String, String, String, String);
    type ServerRow = (
        i64,
        String,
        String,
        String,
        Option<String>,
        String,
        i64,
        i64,
        i64,
        String,
        String,
        String,
    );
    type AppliedRow = (i64, String, String, String);

    fn m(version: i64, name: &'static str, sql: &'static str) -> Migration {
        Migration { version, name, sql }
    }

    async fn table_names(pool: &DbPool) -> Vec<String> {
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    async fn applied_versions(pool: &DbPool) -> Vec<i64> {
        sqlx::query_scalar("SELECT version FROM schema_migrations ORDER BY version")
            .fetch_all(pool)
            .await
            .unwrap()
    }

    async fn applied_rows(pool: &DbPool) -> Vec<AppliedRow> {
        sqlx::query_as(
            "SELECT version, name, sql, applied_at FROM schema_migrations ORDER BY version",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    async fn user_rows(pool: &DbPool) -> Vec<UserRow> {
        sqlx::query_as(
            "SELECT id, username, password_hash, role, created_at, updated_at FROM users ORDER BY id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    async fn server_rows(pool: &DbPool) -> Vec<ServerRow> {
        sqlx::query_as(
            "SELECT id, uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, environment, \
             created_at, updated_at FROM servers ORDER BY id",
        )
        .fetch_all(pool)
        .await
        .unwrap()
    }

    fn expect_config_error(result: Result<(), AppError>, expected: &str) {
        match result {
            Err(AppError::Config(message)) => assert!(
                message.contains(expected),
                "message {message:?} does not contain {expected:?}"
            ),
            Err(other) => panic!("expected a configuration error, got {other:?}"),
            Ok(()) => panic!("expected a configuration error, got Ok"),
        }
    }

    /// A database created before migrations were versioned, holding one administrator and one server.
    async fn legacy_db_with_data() -> DbPool {
        let pool = connect("sqlite::memory:").await.unwrap();
        sqlx::raw_sql(LEGACY_SCHEMA).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO users (username, password_hash, role, created_at, updated_at) \
             VALUES ('admin', 'hash', 'admin', '2026-01-01T00:00:00+00:00', '2026-01-02T00:00:00+00:00')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO servers (uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, \
             environment, created_at, updated_at) VALUES ('legacy-uuid', 'Legacy', 'minecraft-paper', 'abc123', \
             'running', 25565, 2048, 1024, '{\"EULA\":\"TRUE\"}', '2026-01-01T00:00:00+00:00', \
             '2026-01-03T00:00:00+00:00')",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    async fn insert_server_row(pool: &DbPool, uuid: &str, port: i64) -> i64 {
        sqlx::query(
            "INSERT INTO servers (uuid, name, template_id, port, memory_mb, cpu_shares, created_at, updated_at) \
             VALUES (?, 'x', 'valheim', ?, 2048, 1024, 'now', 'now')",
        )
        .bind(uuid)
        .bind(port)
        .execute(pool)
        .await
        .unwrap()
        .last_insert_rowid()
    }

    async fn insert_port_row(
        pool: &DbPool,
        server_id: i64,
        host_port: i64,
        container_port: i64,
        protocol: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO server_ports (server_id, host_port, container_port, protocol) VALUES (?, ?, ?, ?)",
        )
        .bind(server_id)
        .bind(host_port)
        .bind(container_port)
        .bind(protocol)
        .execute(pool)
        .await
        .map(|_| ())
    }

    #[tokio::test]
    async fn fresh_database_gets_every_migration() {
        let pool = init_db("sqlite::memory:").await.unwrap();

        let tables = table_names(&pool).await;
        for table in ["users", "servers", "server_ports", "schema_migrations"] {
            assert!(
                tables.iter().any(|t| t == table),
                "missing table {table}: {tables:?}"
            );
        }
        assert_eq!(applied_versions(&pool).await, vec![1, 2, 3]);
        let names: Vec<String> = applied_rows(&pool).await.into_iter().map(|r| r.1).collect();
        assert_eq!(
            names,
            vec!["initial_schema", "server_ports", "server_exit_code"]
        );
    }

    /// Databases created before schema versioning must be adopted as they are, keeping every row.
    #[tokio::test]
    async fn pre_versioning_database_is_adopted_without_data_loss() {
        let pool = legacy_db_with_data().await;
        let users_before = user_rows(&pool).await;
        let servers_before = server_rows(&pool).await;
        assert_eq!(users_before.len(), 1);
        assert_eq!(servers_before.len(), 1);

        run_migrations(&pool).await.unwrap();

        assert_eq!(user_rows(&pool).await, users_before);
        assert_eq!(server_rows(&pool).await, servers_before);
        assert!(table_names(&pool).await.iter().any(|t| t == "server_ports"));
        assert_eq!(applied_versions(&pool).await, vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn fresh_database_has_a_nullable_exit_code_column() {
        let pool = init_db("sqlite::memory:").await.unwrap();

        // PRAGMA table_info columns: name at 1, `notnull` flag at 3.
        let columns: Vec<(String, i64)> =
            sqlx::query_as("SELECT name, \"notnull\" FROM pragma_table_info('servers')")
                .fetch_all(&pool)
                .await
                .unwrap();

        assert!(
            columns.contains(&("exit_code".to_owned(), 0)),
            "{columns:?}"
        );
    }

    #[tokio::test]
    async fn exit_code_migration_keeps_existing_servers_and_leaves_the_code_empty() {
        let pool = connect("sqlite::memory:").await.unwrap();
        apply_migrations(&pool, &migrations::MIGRATIONS[..2])
            .await
            .unwrap();
        insert_server_row(&pool, "before", 25565).await;
        let servers_before = server_rows(&pool).await;

        run_migrations(&pool).await.unwrap();

        assert_eq!(server_rows(&pool).await, servers_before);
        let exit_codes: Vec<Option<i64>> = sqlx::query_scalar("SELECT exit_code FROM servers")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(exit_codes, vec![None]);
        assert_eq!(applied_versions(&pool).await, vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn restarting_on_a_migrated_database_changes_nothing() {
        let pool = legacy_db_with_data().await;
        run_migrations(&pool).await.unwrap();
        let applied_before = applied_rows(&pool).await;
        let users_before = user_rows(&pool).await;
        let servers_before = server_rows(&pool).await;

        run_migrations(&pool).await.unwrap();

        assert_eq!(applied_rows(&pool).await, applied_before);
        assert_eq!(user_rows(&pool).await, users_before);
        assert_eq!(server_rows(&pool).await, servers_before);
    }

    #[tokio::test]
    async fn database_from_a_newer_build_is_refused() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sqlx::query(
            "INSERT INTO schema_migrations (version, name, sql, applied_at) \
             VALUES (9999, 'from_newer_release', 'SELECT 1', ?)",
        )
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&pool)
        .await
        .unwrap();

        expect_config_error(
            run_migrations(&pool).await,
            "Database schema version 9999 is newer than this Furnarius build supports",
        );
    }

    #[tokio::test]
    async fn edited_migration_is_refused() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sqlx::query("UPDATE schema_migrations SET sql = sql || ' -- edited' WHERE version = 1")
            .execute(&pool)
            .await
            .unwrap();

        expect_config_error(
            run_migrations(&pool).await,
            "Database migration 1 (initial_schema) was modified after it was applied",
        );
    }

    /// A checkout with CRLF line endings must never make an applied migration look edited.
    #[tokio::test]
    async fn line_endings_are_not_an_edit() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        sqlx::query(
            "UPDATE schema_migrations SET sql = replace(sql, char(10), char(13) || char(10))",
        )
        .execute(&pool)
        .await
        .unwrap();
        let crlf_rows: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM schema_migrations WHERE instr(sql, char(13)) > 0",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(crlf_rows, 3);

        run_migrations(&pool).await.unwrap();
        assert_eq!(applied_versions(&pool).await, vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn failing_migration_rolls_back_completely() {
        let pool = connect("sqlite::memory:").await.unwrap();
        let broken = [
            m(1, "ok", "CREATE TABLE a (x INTEGER);"),
            m(
                2,
                "broken",
                "CREATE TABLE b (x INTEGER); INSERT INTO missing_table VALUES (1);",
            ),
        ];

        let result = apply_migrations(&pool, &broken).await;

        expect_config_error(result, "Database migration 2 (broken) failed");
        let tables = table_names(&pool).await;
        assert!(tables.iter().any(|t| t == "a"), "{tables:?}");
        assert!(!tables.iter().any(|t| t == "b"), "{tables:?}");
        assert_eq!(applied_versions(&pool).await, vec![1]);

        let fixed = [
            m(1, "ok", "CREATE TABLE a (x INTEGER);"),
            m(2, "broken", "CREATE TABLE b (x INTEGER);"),
        ];
        apply_migrations(&pool, &fixed).await.unwrap();
        assert!(table_names(&pool).await.iter().any(|t| t == "b"));
        assert_eq!(applied_versions(&pool).await, vec![1, 2]);
    }

    #[tokio::test]
    async fn server_ports_constraints_are_enforced() {
        let pool = init_db("sqlite::memory:").await.unwrap();
        let first = insert_server_row(&pool, "first", 2456).await;
        let second = insert_server_row(&pool, "second", 3000).await;

        assert!(insert_port_row(&pool, first, 2456, 2456, "sctp")
            .await
            .is_err());
        assert!(insert_port_row(&pool, first, 0, 2456, "udp").await.is_err());
        assert!(insert_port_row(&pool, first, 65536, 2456, "udp")
            .await
            .is_err());
        assert!(insert_port_row(&pool, first, 2456, 0, "udp").await.is_err());

        insert_port_row(&pool, first, 2456, 2456, "udp")
            .await
            .unwrap();
        insert_port_row(&pool, first, 2457, 2457, "udp")
            .await
            .unwrap();
        assert!(insert_port_row(&pool, second, 2456, 3000, "udp")
            .await
            .is_err());
        insert_port_row(&pool, second, 2456, 3000, "tcp")
            .await
            .unwrap();
        assert!(insert_port_row(&pool, 9999, 4000, 4000, "udp")
            .await
            .is_err());

        sqlx::query("DELETE FROM servers WHERE id = ?")
            .bind(first)
            .execute(&pool)
            .await
            .unwrap();
        let remaining: Vec<(i64, i64)> =
            sqlx::query_as("SELECT server_id, host_port FROM server_ports ORDER BY rowid")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(remaining, vec![(second, 2456)]);
    }
}
