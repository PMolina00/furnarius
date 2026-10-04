//! Persistence of servers and their published port mappings.

use std::collections::BTreeSet;

use crate::db::DbPool;
use crate::error::AppError;
use crate::servers::ports::{PortProtocol, PublishedPort};
use crate::servers::status::{ExitCodeUpdate, StatusChange};

/// Values of a new `servers` row; the status starts as `created`.
pub struct NewServer<'a> {
    pub uuid: &'a str,
    pub name: &'a str,
    pub template_id: &'a str,
    pub container_id: &'a str,
    /// Primary host port (kept in `servers.port` for API compatibility).
    pub port: u16,
    pub memory_mb: u64,
    pub cpu_shares: u32,
    /// Environment as a JSON object string.
    pub environment: &'a str,
    /// RFC 3339 timestamp used for both `created_at` and `updated_at`.
    pub created_at: &'a str,
}

/// Rejects the bindings when any host port is already used by another server (checked before contacting Docker).
pub async fn ensure_host_ports_available(
    db: &DbPool,
    bindings: &[PublishedPort],
) -> Result<(), AppError> {
    ensure_host_ports_free(bindings, &used_host_ports(db).await?)
}

/// Inserts the server row and all its bindings in one transaction and returns the row id. The host ports are
/// checked again inside the transaction because another deploy may have claimed them while the container was being
/// created.
pub async fn insert_server(
    db: &DbPool,
    server: &NewServer<'_>,
    bindings: &[PublishedPort],
) -> Result<i64, AppError> {
    let memory_mb = i64::try_from(server.memory_mb)
        .map_err(|_| AppError::Internal("Memory limit out of range".into()))?;

    // `BEGIN IMMEDIATE` takes the write lock up front, so concurrent creates serialize here and the re-check below
    // sees the other deploy's ports and returns 409, instead of a deferred transaction failing with SQLITE_BUSY
    // (a 500) when it later tries to upgrade its read lock. Any early return drops the transaction, which rolls it
    // back.
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    ensure_host_ports_free(bindings, &used_host_ports(&mut *tx).await?)?;

    let server_id: i64 = sqlx::query_scalar(
        r#"
        INSERT INTO servers (uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, environment, created_at, updated_at)
        VALUES (?, ?, ?, ?, 'created', ?, ?, ?, ?, ?, ?)
        RETURNING id
        "#,
    )
    .bind(server.uuid)
    .bind(server.name)
    .bind(server.template_id)
    .bind(server.container_id)
    .bind(i64::from(server.port))
    .bind(memory_mb)
    .bind(i64::from(server.cpu_shares))
    .bind(server.environment)
    .bind(server.created_at)
    .bind(server.created_at)
    .fetch_one(&mut *tx)
    .await?;

    for binding in bindings {
        sqlx::query(
            "INSERT INTO server_ports (server_id, host_port, container_port, protocol) VALUES (?, ?, ?, ?)",
        )
        .bind(server_id)
        .bind(i64::from(binding.host_port))
        .bind(i64::from(binding.container_port))
        .bind(binding.protocol.as_str())
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(server_id)
}

/// Bindings of one server in template order; empty for servers deployed before mappings were stored.
pub async fn load_published_ports(
    db: &DbPool,
    server_id: i64,
) -> Result<Vec<PublishedPort>, AppError> {
    // Bindings are inserted in template order, so insertion (rowid) order is template order.
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT host_port, container_port, protocol FROM server_ports WHERE server_id = ? ORDER BY rowid",
    )
    .bind(server_id)
    .fetch_all(db)
    .await?;

    rows.into_iter()
        .map(|(host_port, container_port, protocol)| {
            Some(PublishedPort {
                host_port: u16::try_from(host_port).ok()?,
                container_port: u16::try_from(container_port).ok()?,
                protocol: PortProtocol::parse(&protocol)?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| AppError::Internal("Stored port mapping is invalid".into()))
}

/// Container ids of every server that has one (reconciliation input).
pub async fn container_ids(db: &DbPool) -> Result<Vec<String>, AppError> {
    Ok(sqlx::query_scalar(
        "SELECT container_id FROM servers WHERE container_id IS NOT NULL ORDER BY id",
    )
    .fetch_all(db)
    .await?)
}

/// Applies a status change to the server owning `container_id`; returns whether a row changed. Containers not
/// managed by Hornero and unchanged values are no-ops, so `updated_at` only moves on real changes.
pub async fn apply_status_change(
    db: &DbPool,
    container_id: &str,
    change: StatusChange,
    now: &str,
) -> Result<bool, AppError> {
    let status = change.status.as_str();
    let result = match change.exit_code {
        ExitCodeUpdate::Keep => {
            sqlx::query(
                "UPDATE servers SET status = ?1, updated_at = ?2 WHERE container_id = ?3 AND status IS NOT ?1",
            )
            .bind(status)
            .bind(now)
            .bind(container_id)
            .execute(db)
            .await?
        }
        ExitCodeUpdate::Set(exit_code) => {
            sqlx::query(
                "UPDATE servers SET status = ?1, exit_code = ?2, updated_at = ?3 \
                 WHERE container_id = ?4 AND (status IS NOT ?1 OR exit_code IS NOT ?2)",
            )
            .bind(status)
            .bind(exit_code)
            .bind(now)
            .bind(container_id)
            .execute(db)
            .await?
        }
    };
    Ok(result.rows_affected() > 0)
}

/// Host ports already claimed: every published port plus the primary port of servers created before mappings
/// were stored (their protocol is unknown).
async fn used_host_ports<'e, E>(executor: E) -> Result<BTreeSet<u16>, AppError>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let ports: Vec<i64> =
        sqlx::query_scalar("SELECT host_port FROM server_ports UNION SELECT port FROM servers")
            .fetch_all(executor)
            .await?;

    // Values outside the port range cannot collide with a valid binding, so they are skipped.
    Ok(ports
        .into_iter()
        .filter_map(|port| u16::try_from(port).ok())
        .collect())
}

/// Conservative on purpose: compares numbers regardless of protocol, because legacy rows have no protocol and the
/// UI shows one number per port.
fn ensure_host_ports_free(
    bindings: &[PublishedPort],
    used: &BTreeSet<u16>,
) -> Result<(), AppError> {
    match bindings
        .iter()
        .find(|binding| used.contains(&binding.host_port))
    {
        Some(binding) => Err(AppError::Conflict(format!(
            "Host port {} is already used by another server",
            binding.host_port
        ))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_db;
    use crate::server::test_support::insert_server_row;
    use crate::servers::ports::PortProtocol::{Tcp, Udp};
    use crate::servers::status::ServerStatus;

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

    fn pp(host_port: u16, container_port: u16, protocol: PortProtocol) -> PublishedPort {
        PublishedPort {
            host_port,
            container_port,
            protocol,
        }
    }

    fn new_server(uuid: &'static str, port: u16) -> NewServer<'static> {
        NewServer {
            uuid,
            name: "Test server",
            template_id: "valheim",
            container_id: "container-1",
            port,
            memory_mb: 4096,
            cpu_shares: 2048,
            environment: r#"{"SERVER_NAME":"x"}"#,
            created_at: "2026-10-03T12:00:00+00:00",
        }
    }

    fn used(ports: &[u16]) -> BTreeSet<u16> {
        ports.iter().copied().collect()
    }

    fn valheim_bindings() -> Vec<PublishedPort> {
        vec![pp(2466, 2456, Udp), pp(2467, 2457, Udp)]
    }

    fn conflict_message(result: Result<impl std::fmt::Debug, AppError>) -> String {
        match result {
            Err(AppError::Conflict(message)) => message,
            other => panic!("expected a conflict, got {other:?}"),
        }
    }

    async fn count(db: &DbPool, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
            .fetch_one(db)
            .await
            .unwrap()
    }

    #[test]
    fn free_host_ports_pass_and_used_ones_conflict() {
        let bindings = valheim_bindings();
        assert!(ensure_host_ports_free(&bindings, &used(&[])).is_ok());
        assert!(ensure_host_ports_free(&bindings, &used(&[2468])).is_ok());

        let message = conflict_message(ensure_host_ports_free(&bindings, &used(&[2467])));
        assert!(
            message.contains("Host port 2467 is already used by another server"),
            "{message}"
        );
    }

    #[test]
    fn first_conflicting_binding_in_template_order_is_reported() {
        let message = conflict_message(ensure_host_ports_free(
            &valheim_bindings(),
            &used(&[2466, 2467]),
        ));
        assert!(message.contains("Host port 2466 "), "{message}");
    }

    #[test]
    fn conflict_compares_numbers_regardless_of_protocol() {
        let bindings = [pp(28000, 27015, Tcp), pp(28000, 27015, Udp)];
        let message = conflict_message(ensure_host_ports_free(&bindings, &used(&[28000])));
        assert!(message.contains("Host port 28000 "), "{message}");
    }

    #[tokio::test]
    async fn insert_server_stores_the_row_and_bindings_in_insertion_order() {
        let db = init_db("sqlite::memory:").await.unwrap();
        let bindings = [pp(30000, 27015, Udp), pp(29990, 27005, Udp)];

        let id = insert_server(&db, &new_server("uuid-1", 30000), &bindings)
            .await
            .unwrap();

        let row: ServerRow = sqlx::query_as(
            "SELECT id, uuid, name, template_id, container_id, status, port, memory_mb, cpu_shares, environment, \
             created_at, updated_at FROM servers",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                id,
                "uuid-1".to_owned(),
                "Test server".to_owned(),
                "valheim".to_owned(),
                Some("container-1".to_owned()),
                "created".to_owned(),
                30000,
                4096,
                2048,
                r#"{"SERVER_NAME":"x"}"#.to_owned(),
                "2026-10-03T12:00:00+00:00".to_owned(),
                "2026-10-03T12:00:00+00:00".to_owned(),
            )
        );
        assert_eq!(load_published_ports(&db, id).await.unwrap(), bindings);
    }

    #[tokio::test]
    async fn insert_server_rechecks_host_ports_inside_the_transaction() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server(&db, &new_server("existing", 2456), &[pp(2457, 2457, Udp)])
            .await
            .unwrap();

        let result = insert_server(&db, &new_server("new", 2457), &[pp(2457, 2457, Tcp)]).await;

        let message = conflict_message(result);
        assert!(message.contains("Host port 2457"), "{message}");
        assert_eq!(count(&db, "servers").await, 1);
        assert_eq!(count(&db, "server_ports").await, 1);
    }

    #[tokio::test]
    async fn failed_binding_insert_rolls_back_the_server_row() {
        let db = init_db("sqlite::memory:").await.unwrap();
        let duplicated = [pp(5000, 5000, Udp), pp(5000, 5000, Udp)];

        let result = insert_server(&db, &new_server("dup", 5000), &duplicated).await;

        assert!(result.is_err(), "{result:?}");
        assert_eq!(count(&db, "servers").await, 0);
        assert_eq!(count(&db, "server_ports").await, 0);
    }

    /// Servers deployed before mappings were stored only have `servers.port`; that port must stay reserved.
    #[tokio::test]
    async fn legacy_primary_port_blocks_reuse() {
        let db = init_db("sqlite::memory:").await.unwrap();
        sqlx::query(
            "INSERT INTO servers (uuid, name, template_id, port, memory_mb, cpu_shares, created_at, updated_at) \
             VALUES ('legacy', 'Legacy', 'minecraft-paper', 25565, 2048, 1024, 'now', 'now')",
        )
        .execute(&db)
        .await
        .unwrap();

        let message =
            conflict_message(ensure_host_ports_available(&db, &[pp(25565, 25565, Tcp)]).await);
        assert!(message.contains("Host port 25565 "), "{message}");
        assert!(ensure_host_ports_available(&db, &[pp(25566, 25565, Tcp)])
            .await
            .is_ok());
    }

    type StoredStatus = (String, Option<i64>, String);

    async fn stored_status(db: &DbPool, container_id: &str) -> StoredStatus {
        sqlx::query_as("SELECT status, exit_code, updated_at FROM servers WHERE container_id = ?")
            .bind(container_id)
            .fetch_one(db)
            .await
            .unwrap()
    }

    fn stopped_with(code: i64) -> StatusChange {
        StatusChange {
            status: ServerStatus::Stopped,
            exit_code: ExitCodeUpdate::Set(Some(code)),
        }
    }

    #[tokio::test]
    async fn container_ids_come_in_row_order_without_servers_lacking_a_container() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-2"), "created").await;
        insert_server_row(&db, "u-2", None, "created").await;
        insert_server_row(&db, "u-3", Some("c-1"), "created").await;

        assert_eq!(container_ids(&db).await.unwrap(), vec!["c-2", "c-1"]);
    }

    #[tokio::test]
    async fn status_change_updates_status_exit_code_and_timestamp() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "running").await;

        let changed = apply_status_change(&db, "c-1", stopped_with(1), "t1")
            .await
            .unwrap();

        assert!(changed);
        assert_eq!(
            stored_status(&db, "c-1").await,
            ("stopped".to_owned(), Some(1), "t1".to_owned())
        );
    }

    #[tokio::test]
    async fn unchanged_status_change_is_a_no_op_and_keeps_the_timestamp() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "running").await;
        apply_status_change(&db, "c-1", stopped_with(1), "t1")
            .await
            .unwrap();

        let repeated = apply_status_change(&db, "c-1", stopped_with(1), "t2")
            .await
            .unwrap();
        let keep_same_status = StatusChange {
            status: ServerStatus::Stopped,
            exit_code: ExitCodeUpdate::Keep,
        };
        let repeated_keep = apply_status_change(&db, "c-1", keep_same_status, "t3")
            .await
            .unwrap();

        assert!(!repeated);
        assert!(!repeated_keep);
        assert_eq!(stored_status(&db, "c-1").await.2, "t1");
    }

    #[tokio::test]
    async fn keep_preserves_the_stored_exit_code() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "running").await;
        apply_status_change(&db, "c-1", stopped_with(1), "t1")
            .await
            .unwrap();

        let missing = StatusChange {
            status: ServerStatus::Missing,
            exit_code: ExitCodeUpdate::Keep,
        };
        assert!(apply_status_change(&db, "c-1", missing, "t2")
            .await
            .unwrap());

        assert_eq!(
            stored_status(&db, "c-1").await,
            ("missing".to_owned(), Some(1), "t2".to_owned())
        );
    }

    #[tokio::test]
    async fn status_change_for_an_unknown_container_touches_nothing() {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server_row(&db, "u-1", Some("c-1"), "running").await;

        let changed = apply_status_change(&db, "other", stopped_with(1), "t1")
            .await
            .unwrap();

        assert!(!changed);
        assert_eq!(
            stored_status(&db, "c-1").await,
            ("running".to_owned(), None, "created".to_owned())
        );
    }

    #[tokio::test]
    async fn server_without_mappings_has_no_published_ports() {
        let db = init_db("sqlite::memory:").await.unwrap();
        let id = insert_server(&db, &new_server("no-ports", 7777), &[])
            .await
            .unwrap();

        assert_eq!(load_published_ports(&db, id).await.unwrap(), vec![]);
    }

    #[tokio::test]
    async fn corrupt_stored_mapping_is_an_internal_error() {
        let db = init_db("sqlite::memory:").await.unwrap();
        let id = insert_server(&db, &new_server("corrupt", 8000), &[])
            .await
            .unwrap();
        {
            let mut conn = db.acquire().await.unwrap();
            sqlx::query("PRAGMA ignore_check_constraints = ON")
                .execute(&mut *conn)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO server_ports (server_id, host_port, container_port, protocol) \
                 VALUES (?, 8000, 8000, 'sctp')",
            )
            .bind(id)
            .execute(&mut *conn)
            .await
            .unwrap();
            // The connection goes back to the pool, so restore the default for whoever uses it next.
            sqlx::query("PRAGMA ignore_check_constraints = OFF")
                .execute(&mut *conn)
                .await
                .unwrap();
        }

        match load_published_ports(&db, id).await {
            Err(AppError::Internal(message)) => {
                assert_eq!(message, "Stored port mapping is invalid")
            }
            other => panic!("expected an internal error, got {other:?}"),
        }
    }

    /// Closes every connection of a file-backed pool and waits for SQLite to release the files. A connection
    /// returned to a closing pool is merely dropped and its worker thread closes the file later, which on Windows
    /// keeps the temp directory from being deleted.
    async fn close_file_pool(pool: &DbPool) {
        while pool.size() > 0 {
            pool.acquire().await.unwrap().close().await.unwrap();
        }
        pool.close().await;
    }

    /// Two deploys racing for the same host port must end in a clean 409 for the loser, never in a database
    /// "busy" error. A file database is needed: the race depends on SQLite's file locking and WAL snapshots.
    #[tokio::test]
    async fn concurrent_insert_waits_for_the_other_writer_and_reports_a_conflict() {
        use crate::server::test_support::TestDir;
        use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
        use std::time::Duration;

        let dir = TestDir::new();
        let path = dir.path().join("servers.db");
        let schema_pool = init_db(&format!("sqlite:{}", path.display()))
            .await
            .unwrap();
        close_file_pool(&schema_pool).await;
        // Long enough that the waiting insert never gives up while the other transaction is held below, short
        // enough that a lock regression fails the test quickly instead of after the 5 s default.
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .busy_timeout(Duration::from_secs(2));
        let db = SqlitePoolOptions::new()
            .max_connections(2)
            .connect_with(options)
            .await
            .unwrap();

        let mut holder = db.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let holder_id: i64 = sqlx::query_scalar(
            "INSERT INTO servers (uuid, name, template_id, port, memory_mb, cpu_shares, created_at, updated_at) \
             VALUES ('holder', 'Holder', 'valheim', 2456, 4096, 2048, 'now', 'now') RETURNING id",
        )
        .fetch_one(&mut *holder)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO server_ports (server_id, host_port, container_port, protocol) VALUES (?, 2457, 2457, 'udp')",
        )
        .bind(holder_id)
        .execute(&mut *holder)
        .await
        .unwrap();

        let contender = new_server("contender", 2457);
        let contender_bindings = [pp(2457, 2457, Udp)];
        let insert = insert_server(&db, &contender, &contender_bindings);
        tokio::pin!(insert);
        // Bounded wait, not synchronization by sleeping: it gives the contender time to reach the lock while the
        // holder's transaction is still open, and the insert must still be pending afterwards (blocked on the lock).
        let finished_early = tokio::time::timeout(Duration::from_millis(250), &mut insert)
            .await
            .ok();
        holder.commit().await.unwrap();
        let still_pending = finished_early.is_none();
        let result = match finished_early {
            Some(result) => result,
            None => insert.await,
        };
        let servers = count(&db, "servers").await;
        // Asserting only after the pool is closed lets the temp directory be removed even when the test fails.
        close_file_pool(&db).await;

        assert!(
            still_pending,
            "insert finished while another write transaction was open: {result:?}"
        );
        let message = conflict_message(result);
        assert!(message.contains("Host port 2457"), "{message}");
        assert_eq!(servers, 1);
    }
}
