use super::*;
use crate::db::init_db;
use crate::server::test_support::insert_server_row;
use crate::servers::model::ServerResources;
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
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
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

#[tokio::test]
async fn list_servers_returns_newest_first_with_every_column_and_ports_in_template_order() {
    let db = init_db("sqlite::memory:").await.unwrap();
    let bindings = [pp(30000, 27015, Udp), pp(29990, 27005, Udp)];
    let id = insert_server(&db, &new_server("uuid-1", 30000), &bindings)
        .await
        .unwrap();
    insert_server_row(&db, "legacy", None, "running").await;

    let servers = list_servers(&db).await.unwrap();

    let uuids: Vec<&str> = servers.iter().map(|server| server.uuid.as_str()).collect();
    assert_eq!(uuids, ["legacy", "uuid-1"]);
    assert!(servers[0].ports.is_empty());
    assert_eq!(servers[0].status, "running");
    assert_eq!(servers[0].container_id, None);
    let server = &servers[1];
    assert_eq!(server.id, id);
    assert_eq!(server.name, "Test server");
    assert_eq!(server.template_id, "valheim");
    assert_eq!(server.container_id.as_deref(), Some("container-1"));
    assert_eq!(server.status, "created");
    assert_eq!(server.exit_code, None);
    assert_eq!(server.port, 30000);
    assert_eq!(server.memory_mb, 4096);
    assert_eq!(server.cpu_shares, 2048);
    assert_eq!(server.environment, serde_json::json!({"SERVER_NAME": "x"}));
    assert_eq!(server.created_at, "2026-10-03T12:00:00+00:00");
    assert_eq!(server.updated_at, "2026-10-03T12:00:00+00:00");
    assert_eq!(server.ports, bindings);
}

#[tokio::test]
async fn find_server_returns_none_for_an_unknown_uuid_and_the_listed_server_otherwise() {
    let db = init_db("sqlite::memory:").await.unwrap();
    insert_server(&db, &new_server("uuid-1", 30000), &[pp(30000, 27015, Udp)])
        .await
        .unwrap();

    assert!(find_server(&db, "unknown").await.unwrap().is_none());

    let found = find_server(&db, "uuid-1").await.unwrap().unwrap();
    let listed = list_servers(&db).await.unwrap();
    assert_eq!(
        serde_json::to_value(&found).unwrap(),
        serde_json::to_value(&listed[0]).unwrap()
    );
}

#[tokio::test]
async fn stored_environment_that_is_not_json_becomes_null() {
    let db = init_db("sqlite::memory:").await.unwrap();
    insert_server(&db, &new_server("uuid-1", 30000), &[])
        .await
        .unwrap();
    sqlx::query("UPDATE servers SET environment = 'not json'")
        .execute(&db)
        .await
        .unwrap();

    let servers = list_servers(&db).await.unwrap();

    assert_eq!(servers[0].environment, serde_json::Value::Null);
}

// Regression: the numeric columns used to be cast with `as`, which wrapped out-of-range values silently.
#[tokio::test]
async fn out_of_range_numeric_columns_are_internal_errors_instead_of_wrapping() {
    for (column, value) in [
        ("port", "70000"),
        ("memory_mb", "-1"),
        ("cpu_shares", "4294967296"),
    ] {
        let db = init_db("sqlite::memory:").await.unwrap();
        insert_server(&db, &new_server("uuid-1", 30000), &[])
            .await
            .unwrap();
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE servers SET {column} = {value}"
        )))
        .execute(&db)
        .await
        .unwrap();

        for result in [
            list_servers(&db).await.map(|_| ()),
            find_server(&db, "uuid-1").await.map(|_| ()),
        ] {
            assert!(
                matches!(result, Err(AppError::Internal(ref m)) if m == "Stored server row is invalid"),
                "{column}: {result:?}"
            );
        }
    }
}

#[tokio::test]
async fn container_lookups_distinguish_unknown_servers_from_servers_without_a_container() {
    let db = init_db("sqlite::memory:").await.unwrap();
    insert_server_row(&db, "bare", None, "created").await;
    insert_server_row(&db, "with-container", Some("c-1"), "created").await;

    assert!(matches!(
        container_id_of(&db, "unknown").await,
        Err(AppError::NotFound(_))
    ));
    assert!(matches!(
        require_container_id(&db, "unknown").await,
        Err(AppError::NotFound(_))
    ));
    assert_eq!(container_id_of(&db, "bare").await.unwrap(), None);
    assert!(matches!(
        require_container_id(&db, "bare").await,
        Err(AppError::BadRequest(_))
    ));
    assert_eq!(
        container_id_of(&db, "with-container").await.unwrap(),
        Some("c-1".to_owned())
    );
    assert_eq!(
        require_container_id(&db, "with-container").await.unwrap(),
        "c-1"
    );
}

#[tokio::test]
async fn set_status_touches_only_that_server_and_delete_removes_its_ports() {
    let db = init_db("sqlite::memory:").await.unwrap();
    insert_server(&db, &new_server("a", 30000), &[pp(30000, 27015, Udp)])
        .await
        .unwrap();
    insert_server(&db, &new_server("b", 31000), &[pp(31000, 27015, Udp)])
        .await
        .unwrap();

    set_status(&db, "a", ServerStatus::Running, "t1")
        .await
        .unwrap();

    let stored = |uuid: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query_as::<_, (String, String)>(
                "SELECT status, updated_at FROM servers WHERE uuid = ?",
            )
            .bind(uuid)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(stored("a").await, ("running".to_owned(), "t1".to_owned()));
    assert_eq!(
        stored("b").await,
        ("created".to_owned(), "2026-10-03T12:00:00+00:00".to_owned())
    );

    delete_server(&db, "a").await.unwrap();

    assert!(find_server(&db, "a").await.unwrap().is_none());
    assert_eq!(count(&db, "servers").await, 1);
    assert_eq!(count(&db, "server_ports").await, 1);
}

#[tokio::test]
async fn update_resources_changes_only_memory_cpu_and_timestamp_of_that_server() {
    let db = init_db("sqlite::memory:").await.unwrap();
    insert_server(&db, &new_server("a", 30000), &[pp(30000, 27015, Udp)])
        .await
        .unwrap();
    insert_server(&db, &new_server("b", 31000), &[pp(31000, 27015, Udp)])
        .await
        .unwrap();
    let row = |uuid: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query_as::<_, (String, String, String, i64, i64, String, String)>(
                "SELECT name, status, container_id, memory_mb, cpu_shares, created_at, updated_at \
                 FROM servers WHERE uuid = ?",
            )
            .bind(uuid)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    let untouched_before = row("b").await;
    let (name, status, container, _, _, created_at, _) = row("a").await;

    let resources = ServerResources {
        memory_mb: 8192,
        cpu_shares: 256,
    };
    update_resources(&db, "a", resources, "t2").await.unwrap();

    assert_eq!(
        row("a").await,
        (
            name,
            status,
            container,
            8192,
            256,
            created_at,
            "t2".to_owned()
        )
    );
    assert_eq!(row("b").await, untouched_before);
    assert!(matches!(
        update_resources(&db, "missing", resources, "t3").await,
        Err(AppError::NotFound(_))
    ));
}
