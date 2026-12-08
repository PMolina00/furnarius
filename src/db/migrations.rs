//! Forward-only schema migrations, applied at startup by a small runner instead of the sqlx `migrate` feature:
//! that feature drags MySQL/Postgres crates into the lockfile even though only SQLite is compiled.

use std::collections::BTreeMap;

use tracing::info;

use crate::db::DbPool;
use crate::error::AppError;

/// One forward-only schema change. Released migrations are never edited; a change is a new entry.
pub(crate) struct Migration {
    pub(crate) version: i64,
    pub(crate) name: &'static str,
    pub(crate) sql: &'static str,
}

/// Every migration in version order. A new migration is a new file in `migrations/` plus one entry here.
/// Released migrations are immutable (their SQL is compared with the applied copy on every start) and versions
/// are consecutive from 1.
pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial_schema",
        sql: include_str!("../../migrations/0001_initial_schema.sql"),
    },
    Migration {
        version: 2,
        name: "server_ports",
        sql: include_str!("../../migrations/0002_server_ports.sql"),
    },
    Migration {
        version: 3,
        name: "server_exit_code",
        sql: include_str!("../../migrations/0003_server_exit_code.sql"),
    },
];

/// A row of `schema_migrations`.
pub(crate) struct AppliedMigration {
    pub(crate) version: i64,
    pub(crate) name: String,
    pub(crate) sql: String,
}

/// Line endings depend on the checkout (Git may convert to CRLF on Windows), so they must never make a database
/// look as if a released migration had been edited.
fn normalize_sql(sql: &str) -> String {
    sql.replace("\r\n", "\n")
}

/// The migrations still to apply, in order. Refuses a database that has a version this build does not know
/// (migrated by a newer Furnarius) or whose applied SQL differs from the embedded one (a released migration was edited).
pub(crate) fn pending_migrations<'m>(
    known: &'m [Migration],
    applied: &[AppliedMigration],
) -> Result<Vec<&'m Migration>, AppError> {
    let known_by_version: BTreeMap<i64, &Migration> =
        known.iter().map(|m| (m.version, m)).collect();

    let mut applied_in_order: Vec<&AppliedMigration> = applied.iter().collect();
    applied_in_order.sort_by_key(|m| m.version);

    for applied_migration in &applied_in_order {
        let Some(known_migration) = known_by_version.get(&applied_migration.version) else {
            return Err(AppError::Config(format!(
                "Database schema version {} is newer than this Furnarius build supports; upgrade Furnarius or restore \
                 a backup of the data directory",
                applied_migration.version
            )));
        };
        // A renamed migration counts as edited too: the name is part of what was released.
        if applied_migration.name != known_migration.name
            || normalize_sql(&applied_migration.sql) != normalize_sql(known_migration.sql)
        {
            return Err(AppError::Config(format!(
                "Database migration {} ({}) was modified after it was applied; released migrations must never change",
                known_migration.version, known_migration.name
            )));
        }
    }

    Ok(known
        .iter()
        .filter(|m| !applied.iter().any(|a| a.version == m.version))
        .collect())
}

/// Applies every pending migration in `known`, each in its own transaction together with its bookkeeping row.
pub(crate) async fn apply_migrations(pool: &DbPool, known: &[Migration]) -> Result<(), AppError> {
    // Created by the runner rather than by a migration, because it must exist before any migration is checked.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            sql TEXT NOT NULL,
            applied_at TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;

    let applied: Vec<AppliedMigration> = sqlx::query_as::<_, (i64, String, String)>(
        "SELECT version, name, sql FROM schema_migrations ORDER BY version",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(version, name, sql)| AppliedMigration { version, name, sql })
    .collect();

    for migration in pending_migrations(known, &applied)? {
        // Dropping the transaction on any early return rolls back both the schema change (SQLite DDL is
        // transactional) and the bookkeeping row, so a failed migration leaves no trace.
        let mut tx = pool.begin().await?;
        sqlx::raw_sql(migration.sql)
            .execute(&mut *tx)
            .await
            .map_err(|err| {
                AppError::Config(format!(
                    "Database migration {} ({}) failed: {err}",
                    migration.version, migration.name
                ))
            })?;
        sqlx::query(
            "INSERT INTO schema_migrations (version, name, sql, applied_at) VALUES (?, ?, ?, ?)",
        )
        .bind(migration.version)
        .bind(migration.name)
        .bind(normalize_sql(migration.sql))
        .bind(chrono::Utc::now().to_rfc3339())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        info!(
            version = migration.version,
            name = migration.name,
            "Applied database migration"
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOWN: &[Migration] = &[
        Migration {
            version: 1,
            name: "first",
            sql: "CREATE TABLE a (x INTEGER);\nCREATE TABLE b (x INTEGER);",
        },
        Migration {
            version: 2,
            name: "second",
            sql: "CREATE TABLE c (x INTEGER);",
        },
        Migration {
            version: 3,
            name: "third",
            sql: "CREATE TABLE d (x INTEGER);",
        },
    ];

    /// The applied copy of a known migration, exactly as it was released.
    fn applied(version: i64) -> AppliedMigration {
        let known = KNOWN
            .iter()
            .find(|m| m.version == version)
            .expect("known version");
        applied_with_sql(version, known.sql)
    }

    fn applied_with_sql(version: i64, sql: &str) -> AppliedMigration {
        let name = KNOWN
            .iter()
            .find(|m| m.version == version)
            .map_or("unknown", |m| m.name);
        AppliedMigration {
            version,
            name: name.to_owned(),
            sql: sql.to_owned(),
        }
    }

    fn pending_versions(applied: &[AppliedMigration]) -> Vec<i64> {
        pending_migrations(KNOWN, applied)
            .unwrap()
            .into_iter()
            .map(|m| m.version)
            .collect()
    }

    fn config_error(applied: &[AppliedMigration]) -> String {
        match pending_migrations(KNOWN, applied) {
            Err(AppError::Config(message)) => message,
            Err(other) => panic!("expected a configuration error, got {other:?}"),
            Ok(pending) => panic!(
                "expected a configuration error, got {} pending migrations",
                pending.len()
            ),
        }
    }

    #[test]
    fn embedded_migrations_are_consecutive_named_and_non_empty() {
        let versions: Vec<i64> = MIGRATIONS.iter().map(|m| m.version).collect();
        let expected: Vec<i64> = (1..=i64::try_from(MIGRATIONS.len()).unwrap()).collect();
        assert_eq!(versions, expected);

        let mut names: Vec<&str> = MIGRATIONS.iter().map(|m| m.name).collect();
        assert!(names.iter().all(|name| !name.trim().is_empty()));
        names.sort_unstable();
        names.dedup();
        assert_eq!(
            names.len(),
            MIGRATIONS.len(),
            "migration names must be unique"
        );

        assert!(MIGRATIONS.iter().all(|m| !m.sql.trim().is_empty()));
    }

    #[test]
    fn pending_migrations_are_the_unapplied_ones_in_order() {
        assert_eq!(pending_versions(&[]), vec![1, 2, 3]);
        assert_eq!(pending_versions(&[applied(1)]), vec![2, 3]);
        assert_eq!(
            pending_versions(&[applied(1), applied(2), applied(3)]),
            Vec::<i64>::new()
        );
    }

    #[test]
    fn crlf_copy_of_an_applied_migration_is_not_an_edit() {
        let crlf = applied_with_sql(1, &KNOWN[0].sql.replace('\n', "\r\n"));
        assert!(crlf.sql.contains("\r\n"));
        assert_eq!(pending_versions(&[crlf]), vec![2, 3]);
    }

    #[test]
    fn unknown_applied_version_is_reported_as_newer() {
        let message = config_error(&[applied_with_sql(4, "SELECT 1")]);
        assert!(
            message
                .contains("Database schema version 4 is newer than this Furnarius build supports"),
            "{message}"
        );
    }

    #[test]
    fn first_problem_in_version_order_is_reported() {
        let edited = || applied_with_sql(1, "CREATE TABLE a (x TEXT);");
        let newer = || applied_with_sql(4, "SELECT 1");

        // Both input orders, because the version order decides which problem is reported first.
        for applied in [vec![edited(), newer()], vec![newer(), edited()]] {
            let message = config_error(&applied);
            assert!(
                message.contains("Database migration 1 (first) was modified after it was applied"),
                "{message}"
            );
        }
    }
}
