//! Persistence of servers and their published port mappings.

use std::collections::{BTreeSet, HashMap};

use crate::db::DbPool;
use crate::error::AppError;
use crate::servers::model::{GameServer, ServerResources};
use crate::servers::ports::{PortProtocol, PublishedPort};
use crate::servers::status::{ExitCodeUpdate, ServerStatus, StatusChange};

/// Columns of a full `servers` row. A macro rather than a constant so every query stays a string literal, which
/// sqlx accepts as audited SQL (no runtime formatting).
macro_rules! server_columns {
    () => {
        "id, uuid, name, template_id, container_id, status, exit_code, port, memory_mb, \
         cpu_shares, environment, created_at, updated_at"
    };
}

/// A `servers` row as stored: SQLite integers are `i64`, so the numeric columns are checked before they become
/// the API types.
#[derive(sqlx::FromRow)]
struct ServerRow {
    id: i64,
    uuid: String,
    name: String,
    template_id: String,
    container_id: Option<String>,
    status: String,
    exit_code: Option<i64>,
    port: i64,
    memory_mb: i64,
    cpu_shares: i64,
    environment: String,
    created_at: String,
    updated_at: String,
}

impl ServerRow {
    fn into_server(self, ports: Vec<PublishedPort>) -> Result<GameServer, AppError> {
        let invalid = || AppError::Internal("Stored server row is invalid".into());
        Ok(GameServer {
            id: self.id,
            uuid: self.uuid,
            name: self.name,
            template_id: self.template_id,
            container_id: self.container_id,
            status: self.status,
            exit_code: self.exit_code,
            port: u16::try_from(self.port).map_err(|_| invalid())?,
            ports,
            memory_mb: u64::try_from(self.memory_mb).map_err(|_| invalid())?,
            cpu_shares: u32::try_from(self.cpu_shares).map_err(|_| invalid())?,
            environment: serde_json::from_str(&self.environment).unwrap_or(serde_json::Value::Null),
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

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

/// Every server, newest first, with its published ports.
pub async fn list_servers(db: &DbPool) -> Result<Vec<GameServer>, AppError> {
    let rows: Vec<ServerRow> = sqlx::query_as(concat!(
        "SELECT ",
        server_columns!(),
        " FROM servers ORDER BY id DESC"
    ))
    .fetch_all(db)
    .await?;

    // Bindings are inserted in template order, so insertion (rowid) order is template order.
    let port_rows: Vec<(i64, i64, i64, String)> = sqlx::query_as(
        "SELECT server_id, host_port, container_port, protocol FROM server_ports ORDER BY server_id, rowid",
    )
    .fetch_all(db)
    .await?;
    let mut ports_by_server: HashMap<i64, Vec<PublishedPort>> = HashMap::new();
    for (server_id, host_port, container_port, protocol) in port_rows {
        let port = published_port_from_row(host_port, container_port, &protocol)?;
        ports_by_server.entry(server_id).or_default().push(port);
    }

    rows.into_iter()
        .map(|row| {
            let ports = ports_by_server.remove(&row.id).unwrap_or_default();
            row.into_server(ports)
        })
        .collect()
}

/// The server with this uuid, with its published ports.
pub async fn find_server(db: &DbPool, uuid: &str) -> Result<Option<GameServer>, AppError> {
    let row: Option<ServerRow> = sqlx::query_as(concat!(
        "SELECT ",
        server_columns!(),
        " FROM servers WHERE uuid = ?"
    ))
    .bind(uuid)
    .fetch_optional(db)
    .await?;
    match row {
        Some(row) => {
            let ports = load_published_ports(db, row.id).await?;
            Ok(Some(row.into_server(ports)?))
        }
        None => Ok(None),
    }
}

/// Bindings of one server in template order; empty for servers deployed before mappings were stored.
pub async fn load_published_ports(
    db: &DbPool,
    server_id: i64,
) -> Result<Vec<PublishedPort>, AppError> {
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT host_port, container_port, protocol FROM server_ports WHERE server_id = ? ORDER BY rowid",
    )
    .bind(server_id)
    .fetch_all(db)
    .await?;

    rows.into_iter()
        .map(|(host_port, container_port, protocol)| {
            published_port_from_row(host_port, container_port, &protocol)
        })
        .collect()
}

fn published_port_from_row(
    host_port: i64,
    container_port: i64,
    protocol: &str,
) -> Result<PublishedPort, AppError> {
    let port = || -> Option<PublishedPort> {
        Some(PublishedPort {
            host_port: u16::try_from(host_port).ok()?,
            container_port: u16::try_from(container_port).ok()?,
            protocol: PortProtocol::parse(protocol)?,
        })
    };
    port().ok_or_else(|| AppError::Internal("Stored port mapping is invalid".into()))
}

/// Container of a server, `None` when it has none; 404 when the server does not exist.
pub async fn container_id_of(db: &DbPool, uuid: &str) -> Result<Option<String>, AppError> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT container_id FROM servers WHERE uuid = ?")
            .bind(uuid)
            .fetch_optional(db)
            .await?;
    row.map(|(container_id,)| container_id)
        .ok_or_else(|| server_not_found(uuid))
}

/// Container of a server; 404 when the server does not exist, 400 when it has no container.
pub async fn require_container_id(db: &DbPool, uuid: &str) -> Result<String, AppError> {
    container_id_of(db, uuid)
        .await?
        .ok_or_else(|| AppError::BadRequest("Server has no allocated container".into()))
}

/// Records the status the server is expected to be in after a successful Docker operation.
pub async fn set_status(
    db: &DbPool,
    uuid: &str,
    status: ServerStatus,
    now: &str,
) -> Result<(), AppError> {
    sqlx::query("UPDATE servers SET status = ?, updated_at = ? WHERE uuid = ?")
        .bind(status.as_str())
        .bind(now)
        .bind(uuid)
        .execute(db)
        .await?;
    Ok(())
}

/// Stores new resource limits; 404 when the server does not exist.
pub async fn update_resources(
    db: &DbPool,
    uuid: &str,
    resources: ServerResources,
    now: &str,
) -> Result<(), AppError> {
    let memory_mb = i64::try_from(resources.memory_mb)
        .map_err(|_| AppError::Internal("Memory limit out of range".into()))?;
    let result = sqlx::query(
        "UPDATE servers SET memory_mb = ?, cpu_shares = ?, updated_at = ? WHERE uuid = ?",
    )
    .bind(memory_mb)
    .bind(i64::from(resources.cpu_shares))
    .bind(now)
    .bind(uuid)
    .execute(db)
    .await?;
    if result.rows_affected() == 0 {
        return Err(server_not_found(uuid));
    }
    Ok(())
}

/// Deletes the server row; its port mappings go with it (`ON DELETE CASCADE`).
pub async fn delete_server(db: &DbPool, uuid: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM servers WHERE uuid = ?")
        .bind(uuid)
        .execute(db)
        .await?;
    Ok(())
}

pub(crate) fn server_not_found(uuid: &str) -> AppError {
    AppError::NotFound(format!("Server '{uuid}' not found"))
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
/// managed by Furnarius and unchanged values are no-ops, so `updated_at` only moves on real changes.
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
#[path = "store_tests.rs"]
mod tests;
