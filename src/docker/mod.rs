use bollard::container::LogOutput;
use bollard::models::{
    ContainerConfig, ContainerCreateBody, ContainerUpdateBody, CreateImageInfo, EventMessage,
    HostConfig, PortBinding, PortMap, SystemVersion,
};
use bollard::query_parameters::{
    AttachContainerOptions, CreateContainerOptions, CreateImageOptions, EventsOptions,
    InspectContainerOptions, InspectImageOptions, LogsOptions, RemoveContainerOptions,
    RestartContainerOptions, StopContainerOptions,
};
use bollard::Docker;
use futures_util::{stream, Stream, StreamExt};
use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::AsyncWrite;
use tracing::{info, warn};

use crate::error::AppError;
use crate::servers::model::ServerResources;
use crate::servers::ports::PublishedPort;
use crate::servers::status::FOLLOWED_EVENTS;
use crate::templates::model::StopTimeout;

mod hardening;
pub(crate) mod image_ref;
mod live_state;

pub use hardening::ContainerHardening;
use image_ref::{parse_image_reference, ImageReference};
pub use live_state::ContainerLiveState;

/// Upper bound for pulling one image (large game images on slow links can take minutes; a stalled registry
/// must not hold the deploy request forever).
pub(crate) const IMAGE_PULL_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Margin added to the stop timeout for the client request: Docker answers a stop only after the container has
/// exited, so a client timeout equal to (or below) the grace period would abort a stop that is still saving.
const STOP_REQUEST_MARGIN: Duration = Duration::from_secs(30);

pub(crate) fn stop_request_timeout(timeout: StopTimeout) -> Duration {
    Duration::from_secs(u64::from(timeout.get())) + STOP_REQUEST_MARGIN
}

/// Container settings shared by every game container. Stdin stays open without a TTY: a TTY would add line
/// discipline (control characters acting as signals) and echo every command back into the log stream.
fn game_container_config(
    image: &str,
    exposed_ports: Vec<String>,
    env: Vec<String>,
    host_config: HostConfig,
    stop_timeout: StopTimeout,
) -> ContainerCreateBody {
    ContainerCreateBody {
        image: Some(image.to_string()),
        exposed_ports: Some(exposed_ports),
        env: Some(env),
        host_config: Some(host_config),
        attach_stdin: Some(true),
        attach_stdout: Some(true),
        attach_stderr: Some(true),
        open_stdin: Some(true),
        stdin_once: Some(false),
        tty: Some(false),
        // Stored on the container so a stop issued by anything else (Docker itself, a host shutdown) waits as long.
        stop_timeout: Some(i64::from(stop_timeout.get())),
        ..Default::default()
    }
}

/// Whether the container was created with an open stdin, i.e. whether attaching to it can deliver input.
pub(crate) fn accepts_stdin(config: Option<&ContainerConfig>) -> bool {
    config.is_some_and(|config| config.open_stdin == Some(true))
}

/// Writable end of a container's stdin, or the reason there is none.
pub enum ContainerStdin {
    Attached(Pin<Box<dyn AsyncWrite + Send>>),
    /// The container was created without an open stdin, so no input can ever reach it.
    NotEnabled,
}

/// Whether an error means the Docker object (container or image) does not exist.
pub(crate) fn is_not_found(err: &AppError) -> bool {
    matches!(
        err,
        AppError::Docker(bollard::errors::Error::DockerResponseServerError {
            status_code: 404,
            ..
        })
    )
}

/// Whether an error means the Docker engine could not be reached at all (not running, socket missing, connection
/// dropped), as opposed to Docker answering with an error for one object.
pub(crate) fn is_unreachable(err: &AppError) -> bool {
    use bollard::errors::Error;
    matches!(
        err,
        AppError::Docker(
            Error::IOError { .. }
                | Error::HyperLegacyError { .. }
                | Error::HyperResponseError { .. }
                | Error::SocketNotFoundError(_)
                | Error::RequestTimeoutError
        )
    )
}

/// Consumes a pull progress stream, failing on the first error or when `timeout` elapses. Bollard's own client
/// timeout only covers the response headers, not the streamed body.
pub(crate) async fn drain_pull<S>(stream: S, timeout: Duration, image: &str) -> Result<(), AppError>
where
    S: Stream<Item = Result<CreateImageInfo, bollard::errors::Error>>,
{
    let drain = async {
        let mut stream = std::pin::pin!(stream);
        while let Some(progress) = stream.next().await {
            progress?;
        }
        Ok::<(), AppError>(())
    };
    tokio::time::timeout(timeout, drain).await.map_err(|_| {
        // A gateway timeout answers the client without being logged, so the operator would not learn which pull stalled.
        warn!(image = %image, timeout_secs = timeout.as_secs(), "Image pull timed out");
        AppError::GatewayTimeout(format!(
            "Pulling image '{image}' took longer than {} minutes",
            timeout.as_secs() / 60
        ))
    })?
}

/// Docker `ExposedPorts` and `HostConfig.PortBindings`: each container port (`"{container}/{proto}"`) is
/// forwarded from its host port on every IPv4 interface.
pub(crate) fn port_config(ports: &[PublishedPort]) -> (Vec<String>, PortMap) {
    let mut exposed_ports = Vec::new();
    let mut port_bindings: PortMap = HashMap::new();

    for p in ports {
        let port_key = format!("{}/{}", p.container_port, p.protocol.as_str());
        if !exposed_ports.contains(&port_key) {
            exposed_ports.push(port_key.clone());
        }
        port_bindings.insert(
            port_key,
            Some(vec![PortBinding {
                host_ip: Some("0.0.0.0".to_string()),
                host_port: Some(p.host_port.to_string()),
            }]),
        );
    }

    (exposed_ports, port_bindings)
}

/// Container operational state snapshot.
#[derive(Debug, Clone)]
pub struct ContainerStatusInfo {
    pub status: String,
    pub exit_code: Option<i64>,
}

/// Docker service wrapper managing direct Docker daemon API interactions.
/// Enforces Rule 2.1: Strictly NO docker CLI shell execution.
#[derive(Clone)]
pub struct DockerManager {
    /// Filled by the first successful connection and shared by every clone of the manager.
    client: Arc<OnceLock<Docker>>,
    /// Opens the connection on demand: the daemon starts without Docker and a later request connects.
    connector: Arc<Connector>,
}

type Connector = dyn Fn() -> Result<Docker, bollard::errors::Error> + Send + Sync;

/// Deployment configuration parameters for creating a new game container.
#[derive(Debug, Clone)]
pub struct ContainerDeployConfig<'a> {
    pub name: &'a str,
    pub image: &'a str,
    pub ports: &'a [PublishedPort],
    pub env_vars: &'a HashMap<String, String>,
    pub memory_mb: u64,
    pub cpu_shares: u32,
    pub is_emulated: bool,
    pub tso_weakened: bool,
    pub hardening: ContainerHardening<'a>,
    pub stop_timeout: StopTimeout,
}

impl DockerManager {
    /// Manager for the local Docker daemon (native socket or named pipe defaults). It never fails: when Docker
    /// is not running yet, every call fails with a Docker error until a later call connects.
    pub fn connect() -> Self {
        Self::with_connector_arc(Arc::new(Docker::connect_with_local_defaults))
    }

    fn with_connector_arc(connector: Arc<Connector>) -> Self {
        Self {
            client: Arc::new(OnceLock::new()),
            connector,
        }
    }

    /// The connected client; connects on first use and retries on every call until it succeeds.
    fn connected_client(&self) -> Result<Docker, bollard::errors::Error> {
        if let Some(client) = self.client.get() {
            return Ok(client.clone());
        }
        let client = (self.connector)()?;
        info!("Connected to the Docker API using local socket/named pipe defaults");
        // A concurrent call may have connected first; both clients talk to the same daemon.
        Ok(self.client.get_or_init(|| client).clone())
    }

    fn client(&self) -> Result<Docker, AppError> {
        Ok(self.connected_client()?)
    }

    /// Verifies Docker daemon connectivity and retrieves engine version details.
    pub async fn check_health(&self) -> Result<SystemVersion, AppError> {
        self.client()?.ping().await?;
        let version_info = self.client()?.version().await?;
        Ok(version_info)
    }

    /// Cheap liveness probe: the engine answers its ping endpoint.
    pub async fn ping(&self) -> Result<(), AppError> {
        self.client()?.ping().await?;
        Ok(())
    }

    /// Total RAM of the Docker host (the machine that runs the containers), from the Engine API `/info`.
    pub async fn host_memory_bytes(&self) -> Result<u64, AppError> {
        let info = self.client()?.info().await?;
        host_memory_bytes_from_info(info.mem_total)
    }

    /// Ensures a Docker image is present locally; pulls from registry if missing. Only a "not found" answer
    /// triggers a pull: any other error (engine down, permissions) is reported as it is.
    async fn ensure_image_exists(
        &self,
        image: &str,
        reference: &ImageReference,
    ) -> Result<(), AppError> {
        match self
            .client()?
            .inspect_image(image, None::<InspectImageOptions>)
            .await
        {
            Ok(_) => {
                info!(image = %image, "Docker image is already cached locally");
                return Ok(());
            }
            Err(err) => {
                let err = AppError::from(err);
                if !is_not_found(&err) {
                    return Err(err);
                }
            }
        }

        info!(image = %image, "Image not found locally. Pulling from container registry...");

        let options = CreateImageOptions {
            from_image: Some(reference.repository.clone()),
            tag: Some(reference.version.as_api_tag().to_string()),
            ..Default::default()
        };
        let stream = self.client()?.create_image(Some(options), None, None);
        drain_pull(stream, IMAGE_PULL_TIMEOUT, image).await?;

        info!(image = %image, "Docker image successfully pulled and verified");
        Ok(())
    }

    /// Creates the game container with the template's resource limits and the isolation settings of
    /// `game_host_config`.
    pub async fn create_game_container(
        &self,
        config: ContainerDeployConfig<'_>,
    ) -> Result<String, AppError> {
        // Fail before any Docker side effect (e.g. a multi-GB image pull) if the limit or the image reference
        // cannot be used.
        let memory_bytes = memory_mb_to_bytes(config.memory_mb)?;
        let image_reference = parse_image_reference(config.image)?;

        // Ensure image exists locally or pull it from the registry
        self.ensure_image_exists(config.image, &image_reference)
            .await?;

        let (exposed_ports, port_bindings) = port_config(config.ports);

        // Format environment variables
        let mut env_list: Vec<String> = config
            .env_vars
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();

        // Rule 3.1: Inject FEX-Emu TSO controls when running under emulation on ARM64
        if config.is_emulated && config.tso_weakened {
            env_list.push("FEX_TSO_ENABLED=0".to_string());
        }

        let host_config = hardening::game_host_config(
            port_bindings,
            memory_bytes,
            config.cpu_shares,
            config.hardening,
        );

        let container_config = game_container_config(
            config.image,
            exposed_ports,
            env_list,
            host_config,
            config.stop_timeout,
        );

        let options = CreateContainerOptions {
            name: Some(config.name.to_string()),
            ..Default::default()
        };

        let res = self
            .client()?
            .create_container(Some(options), container_config)
            .await?;
        info!(container_id = %res.id, name = %config.name, "Game container created successfully");

        Ok(res.id)
    }

    /// Starts a container.
    pub async fn start_container(&self, container_id_or_name: &str) -> Result<(), AppError> {
        self.client()?
            .start_container(container_id_or_name, None)
            .await?;
        info!(container = %container_id_or_name, "Container started");
        Ok(())
    }

    /// Stops a container gracefully: Docker sends SIGTERM and kills it after `timeout`.
    pub async fn stop_container(
        &self,
        container_id_or_name: &str,
        timeout: StopTimeout,
    ) -> Result<(), AppError> {
        let options = StopContainerOptions {
            t: Some(i32::from(timeout.get())),
            ..Default::default()
        };
        self.client()?
            .with_timeout(stop_request_timeout(timeout))
            .stop_container(container_id_or_name, Some(options))
            .await?;
        info!(container = %container_id_or_name, "Container stopped");
        Ok(())
    }

    /// Restarts a container gracefully.
    pub async fn restart_container(
        &self,
        container_id_or_name: &str,
        timeout: StopTimeout,
    ) -> Result<(), AppError> {
        let options = RestartContainerOptions {
            t: Some(i32::from(timeout.get())),
            ..Default::default()
        };
        self.client()?
            .with_timeout(stop_request_timeout(timeout))
            .restart_container(container_id_or_name, Some(options))
            .await?;
        info!(container = %container_id_or_name, "Container restarted");
        Ok(())
    }

    /// Removes a container. With `delete_volumes` the container's anonymous volumes (where images such as
    /// Minecraft keep the world) go with it; named volumes and bind mounts are never touched.
    pub async fn remove_container(
        &self,
        container_id_or_name: &str,
        delete_volumes: bool,
    ) -> Result<(), AppError> {
        self.client()?
            .remove_container(
                container_id_or_name,
                Some(remove_container_options(delete_volumes)),
            )
            .await?;
        info!(container = %container_id_or_name, delete_volumes, "Container removed");
        Ok(())
    }

    /// Changes the memory and CPU limits of a container in place (a stopped container applies them on its next
    /// start). Only these limits are sent, so the isolation settings chosen at creation stay untouched.
    pub async fn update_container_resources(
        &self,
        container_id: &str,
        resources: ServerResources,
    ) -> Result<(), AppError> {
        let options = resource_update_options(resources)?;
        self.client()?
            .update_container(container_id, options)
            .await?;
        info!(
            container = %container_id,
            memory_mb = resources.memory_mb,
            cpu_shares = resources.cpu_shares,
            "Container resources updated"
        );
        Ok(())
    }

    /// Attaches to the container's stdin. Only stdin is requested: output already reaches the console through
    /// `stream_logs`, and a second output reader would compete with it.
    pub async fn open_stdin(&self, container_id: &str) -> Result<ContainerStdin, AppError> {
        let client = self.client()?;
        let inspect = client
            .inspect_container(container_id, None::<InspectContainerOptions>)
            .await?;
        if !accepts_stdin(inspect.config.as_ref()) {
            return Ok(ContainerStdin::NotEnabled);
        }

        let options = AttachContainerOptions {
            stdin: true,
            stream: true,
            stdout: false,
            stderr: false,
            logs: false,
            detach_keys: None,
        };
        let attached = client.attach_container(container_id, Some(options)).await?;
        Ok(ContainerStdin::Attached(attached.input))
    }

    /// Inspects a container's current execution status.
    pub async fn inspect_container(
        &self,
        container_id_or_name: &str,
    ) -> Result<ContainerStatusInfo, AppError> {
        let inspect = self
            .client()?
            .inspect_container(container_id_or_name, None::<InspectContainerOptions>)
            .await?;

        let state = inspect.state.unwrap_or_default();
        let status_str = state
            .status
            .map(|s| format!("{s:?}").to_lowercase())
            .unwrap_or_else(|| "unknown".to_string());

        Ok(ContainerStatusInfo {
            status: status_str,
            exit_code: state.exit_code,
        })
    }

    /// Container events since `since_unix_secs` (replayed by Docker, then live), limited to the events that can
    /// change a server's status. The stream ends or fails when the connection to Docker drops.
    pub fn container_events(
        &self,
        since_unix_secs: i64,
    ) -> impl Stream<Item = Result<EventMessage, bollard::errors::Error>> {
        match self.connected_client() {
            Ok(client) => client
                .events(Some(EventsOptions {
                    since: Some(since_unix_secs.to_string()),
                    until: None,
                    filters: Some(HashMap::from([
                        ("type".to_string(), vec!["container".to_string()]),
                        (
                            "event".to_string(),
                            FOLLOWED_EVENTS.iter().map(|e| (*e).to_string()).collect(),
                        ),
                    ])),
                }))
                .left_stream(),
            Err(err) => stream::once(std::future::ready(Err(err))).right_stream(),
        }
    }

    /// Streams real-time stdout/stderr log output from a container.
    pub fn stream_logs(
        &self,
        container_id_or_name: &str,
    ) -> impl Stream<Item = Result<LogOutput, bollard::errors::Error>> {
        let options = LogsOptions {
            follow: true,
            stdout: true,
            stderr: true,
            tail: "100".to_string(),
            ..Default::default()
        };

        match self.connected_client() {
            Ok(client) => client
                .logs(container_id_or_name, Some(options))
                .left_stream(),
            Err(err) => stream::once(std::future::ready(Err(err))).right_stream(),
        }
    }
}

/// Converts a memory limit in MiB to bytes for Docker's `HostConfig.memory` (i64),
/// failing instead of overflowing or wrapping negative.
pub(crate) fn memory_mb_to_bytes(memory_mb: u64) -> Result<i64, AppError> {
    memory_mb
        .checked_mul(1024 * 1024)
        .and_then(|bytes| i64::try_from(bytes).ok())
        .ok_or_else(|| AppError::BadRequest("Memory limit is too large".into()))
}

/// Removal is always forced so a running server can be deleted; `v` only adds the removal of anonymous volumes.
pub(crate) fn remove_container_options(delete_volumes: bool) -> RemoveContainerOptions {
    RemoveContainerOptions {
        force: true,
        v: delete_volumes,
        link: false,
    }
}

/// Docker update payload for new limits. Swap is sent together with memory (twice the memory, the ratio Docker
/// derives at creation) because Docker rejects a memory increase above the stored swap limit.
pub(crate) fn resource_update_options(
    resources: ServerResources,
) -> Result<ContainerUpdateBody, AppError> {
    let memory = memory_mb_to_bytes(resources.memory_mb)?;
    let memory_swap = memory
        .checked_mul(2)
        .ok_or_else(|| AppError::BadRequest("Memory limit is too large".into()))?;

    Ok(ContainerUpdateBody {
        memory: Some(memory),
        memory_swap: Some(memory_swap),
        cpu_shares: Some(i64::from(resources.cpu_shares)),
        ..Default::default()
    })
}

/// Converts `SystemInfo.mem_total` into a usable bound; missing or non-positive values fail closed.
pub(crate) fn host_memory_bytes_from_info(mem_total: Option<i64>) -> Result<u64, AppError> {
    // Deploying without a known ceiling would reintroduce unbounded memory limits, so refuse instead.
    mem_total
        .filter(|bytes| *bytes > 0)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or_else(|| {
            AppError::Internal("Could not determine the Docker host's total memory".into())
        })
}

#[cfg(test)]
impl DockerManager {
    /// Client whose every request fails immediately without opening any socket, named pipe or TCP connection,
    /// so router tests behave identically on hosts with and without a Docker engine.
    pub(crate) fn unreachable_for_tests() -> Result<Self, AppError> {
        let client = Docker::connect_with_custom_transport(
            |_request: bollard::BollardRequest| {
                std::future::ready(Err(bollard::errors::Error::from(std::io::Error::new(
                    std::io::ErrorKind::ConnectionRefused,
                    "Docker is not available in tests",
                ))))
            },
            Some("http://docker.invalid"),
            1,
            bollard::API_DEFAULT_VERSION,
        )?;
        Ok(Self::prefilled(client))
    }

    /// Client whose requests never complete, to exercise timeouts without any I/O.
    pub(crate) fn hanging_for_tests() -> Result<Self, AppError> {
        let client = Docker::connect_with_custom_transport(
            |_request: bollard::BollardRequest| std::future::pending(),
            Some("http://docker.invalid"),
            1,
            bollard::API_DEFAULT_VERSION,
        )?;
        Ok(Self::prefilled(client))
    }

    fn prefilled(client: Docker) -> Self {
        Self {
            client: Arc::new(OnceLock::from(client)),
            connector: Arc::new(|| {
                Err(bollard::errors::Error::SocketNotFoundError(
                    "prefilled test client".into(),
                ))
            }),
        }
    }

    /// Manager that connects through `connector`, to test the lazy connection without a Docker engine.
    pub(crate) fn with_connector(
        connector: impl Fn() -> Result<Docker, bollard::errors::Error> + Send + Sync + 'static,
    ) -> Self {
        Self::with_connector_arc(Arc::new(connector))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::ports::PortProtocol;
    use bollard::errors::Error as BollardError;
    use futures_util::stream;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn game_containers_open_stdin_without_a_tty() {
        let config = game_container_config(
            "img:1",
            Vec::new(),
            vec!["A=b".into()],
            HostConfig::default(),
            StopTimeout::try_from(120).unwrap(),
        );
        assert_eq!(config.tty, Some(false));
        assert_eq!(config.open_stdin, Some(true));
        assert_eq!(config.attach_stdin, Some(true));
        assert_eq!(config.stdin_once, Some(false));
        assert_eq!(config.image.as_deref(), Some("img:1"));
        assert_eq!(config.stop_timeout, Some(120));
        assert_eq!(config.env, Some(vec!["A=b".to_string()]));
    }

    #[test]
    fn stop_requests_outlive_the_grace_period_by_thirty_seconds() {
        assert_eq!(
            stop_request_timeout(StopTimeout::try_from(120).unwrap()),
            Duration::from_secs(150)
        );
    }

    #[test]
    fn accepts_stdin_only_when_open_stdin_is_true() {
        let with = |open_stdin| ContainerConfig {
            open_stdin,
            ..Default::default()
        };
        assert!(accepts_stdin(Some(&with(Some(true)))));
        assert!(!accepts_stdin(Some(&with(Some(false)))));
        assert!(!accepts_stdin(Some(&with(None))));
        assert!(!accepts_stdin(None));
    }

    const HOST_MEMORY_ERROR: &str = "Could not determine the Docker host's total memory";

    fn assert_memory_too_large(result: Result<i64, AppError>) {
        assert!(
            matches!(result, Err(AppError::BadRequest(_))),
            "expected BadRequest, got {result:?}"
        );
    }

    fn assert_host_memory_unknown(result: Result<u64, AppError>) {
        assert!(
            matches!(result, Err(AppError::Internal(ref m)) if m.contains(HOST_MEMORY_ERROR)),
            "expected Internal host-memory error, got {result:?}"
        );
    }

    #[test]
    fn memory_mb_to_bytes_converts_small_values() {
        assert_eq!(memory_mb_to_bytes(0).unwrap(), 0);
        assert_eq!(memory_mb_to_bytes(2048).unwrap(), 2_147_483_648);
    }

    #[test]
    fn memory_mb_to_bytes_converts_one_tebibyte() {
        assert_eq!(memory_mb_to_bytes(1_048_576).unwrap(), 1_099_511_627_776);
    }

    // Regression: the old `memory_mb * 1024 * 1024` overflowed.
    #[test]
    fn memory_mb_to_bytes_rejects_u64_max_without_panicking() {
        assert_memory_too_large(memory_mb_to_bytes(u64::MAX));
    }

    // Regression: smallest value whose product overflows u64.
    #[test]
    fn memory_mb_to_bytes_rejects_smallest_u64_overflow() {
        assert_memory_too_large(memory_mb_to_bytes(u64::MAX / (1024 * 1024) + 1));
    }

    // Regression: the old `as i64` cast turned 2^63 bytes negative.
    #[test]
    fn memory_mb_to_bytes_rejects_product_that_does_not_fit_i64() {
        assert_memory_too_large(memory_mb_to_bytes(8_796_093_022_208));
        assert_eq!(
            memory_mb_to_bytes(8_796_093_022_207).unwrap(),
            i64::MAX - 1_048_575
        );
    }

    #[test]
    fn removal_with_volumes_is_forced_and_removes_anonymous_volumes() {
        let options = remove_container_options(true);
        assert!(options.v);
        assert!(options.force);
        assert!(!options.link);
    }

    // Regression guard: deleting without the opt-in must keep the world data, as it always did.
    #[test]
    fn removal_without_volumes_keeps_them_and_stays_forced() {
        let options = remove_container_options(false);
        assert!(!options.v);
        assert!(options.force);
        assert!(!options.link);
    }

    #[test]
    fn resource_update_sends_memory_swap_and_cpu_shares_and_keeps_the_restart_policy() {
        let options = resource_update_options(ServerResources {
            memory_mb: 2048,
            cpu_shares: 512,
        })
        .unwrap();

        let json = serde_json::to_value(&options).unwrap();
        let mut keys: Vec<&str> = json
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["CpuShares", "Memory", "MemorySwap"]);
        assert_eq!(json["Memory"], 2_147_483_648_i64);
        assert_eq!(json["MemorySwap"], 4_294_967_296_i64);
        assert_eq!(json["CpuShares"], 512);
        // No policy is sent, so the container's current policy stays in place.
        assert!(json.get("RestartPolicy").is_none());
    }

    #[test]
    fn resource_update_rejects_memory_whose_swap_overflows_without_panicking() {
        // Fits i64 as bytes (2^62) but doubling it does not.
        let result = resource_update_options(ServerResources {
            memory_mb: 1 << 42,
            cpu_shares: 512,
        });
        assert!(matches!(result, Err(AppError::BadRequest(_))), "{result:?}");
    }

    #[test]
    fn host_memory_missing_fails_closed() {
        assert_host_memory_unknown(host_memory_bytes_from_info(None));
    }

    #[test]
    fn host_memory_non_positive_fails_closed() {
        for mem_total in [0, -1, i64::MIN] {
            assert_host_memory_unknown(host_memory_bytes_from_info(Some(mem_total)));
        }
    }

    #[test]
    fn host_memory_positive_values_are_returned_unchanged() {
        assert_eq!(
            host_memory_bytes_from_info(Some(8_589_934_592)).unwrap(),
            8_589_934_592
        );
        assert_eq!(
            host_memory_bytes_from_info(Some(i64::MAX)).unwrap(),
            i64::MAX as u64
        );
    }

    // ---------- Port publishing ----------

    fn published(host_port: u16, container_port: u16, protocol: PortProtocol) -> PublishedPort {
        PublishedPort {
            host_port,
            container_port,
            protocol,
        }
    }

    fn bound_to(host_port: &str) -> Option<Vec<PortBinding>> {
        Some(vec![PortBinding {
            host_ip: Some("0.0.0.0".to_string()),
            host_port: Some(host_port.to_string()),
        }])
    }

    // Regression: the host port used to be exposed as the container port, and only one port was published.
    #[test]
    fn port_config_exposes_container_ports_and_binds_host_ports() {
        let (exposed, bindings) = port_config(&[
            published(2466, 2456, PortProtocol::Udp),
            published(2467, 2457, PortProtocol::Udp),
        ]);

        let exposed_keys: BTreeSet<&str> = exposed.iter().map(String::as_str).collect();
        assert_eq!(exposed_keys, BTreeSet::from(["2456/udp", "2457/udp"]));
        assert_eq!(
            bindings,
            HashMap::from([
                ("2456/udp".to_string(), bound_to("2466")),
                ("2457/udp".to_string(), bound_to("2467")),
            ])
        );
        assert!(!exposed.iter().any(|port| port == "2466/udp"));
        assert!(!bindings.contains_key("2466/udp"));
    }

    #[test]
    fn port_config_keeps_both_protocols_of_one_port() {
        let (exposed, bindings) = port_config(&[
            published(28000, 27015, PortProtocol::Tcp),
            published(28000, 27015, PortProtocol::Udp),
        ]);

        let exposed_keys: BTreeSet<&str> = exposed.iter().map(String::as_str).collect();
        assert_eq!(exposed_keys, BTreeSet::from(["27015/tcp", "27015/udp"]));
        assert_eq!(
            bindings,
            HashMap::from([
                ("27015/tcp".to_string(), bound_to("28000")),
                ("27015/udp".to_string(), bound_to("28000")),
            ])
        );
    }

    #[test]
    fn port_config_without_ports_is_empty() {
        let (exposed, bindings) = port_config(&[]);
        assert!(exposed.is_empty());
        assert!(bindings.is_empty());
    }

    // ---------- Image pulls and not-found detection ----------

    #[tokio::test]
    async fn drain_pull_accepts_finished_and_empty_streams() {
        let progress = stream::iter([
            Ok(CreateImageInfo::default()),
            Ok(CreateImageInfo::default()),
        ]);
        assert!(drain_pull(progress, Duration::from_secs(5), "img")
            .await
            .is_ok());

        let empty = stream::iter(Vec::<Result<CreateImageInfo, BollardError>>::new());
        assert!(drain_pull(empty, Duration::from_secs(5), "img")
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn drain_pull_fails_on_the_first_stream_error() {
        let progress = stream::iter([
            Ok(CreateImageInfo::default()),
            Err(BollardError::DockerStreamError {
                error: "denied".into(),
            }),
        ]);
        let result = drain_pull(progress, Duration::from_secs(5), "img").await;
        assert!(matches!(result, Err(AppError::Docker(_))), "{result:?}");
    }

    // Regression: a stalled registry used to keep the deploy request open forever.
    #[tokio::test]
    async fn drain_pull_times_out_on_a_stalled_stream() {
        let stalled = stream::pending::<Result<CreateImageInfo, BollardError>>();
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            drain_pull(stalled, Duration::from_millis(20), "game:1"),
        )
        .await;
        let result = outcome.unwrap();
        assert!(
            matches!(result, Err(AppError::GatewayTimeout(ref m)) if m.contains("game:1")),
            "{result:?}"
        );
    }

    fn test_client() -> Result<Docker, BollardError> {
        DockerManager::unreachable_for_tests()
            .ok()
            .and_then(|manager| manager.client.get().cloned())
            .ok_or_else(|| BollardError::SocketNotFoundError("unavailable".into()))
    }

    #[tokio::test]
    async fn docker_connects_lazily_and_caches_the_client() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let docker = DockerManager::with_connector(move || {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(BollardError::SocketNotFoundError(
                    "/var/run/docker.sock".into(),
                ));
            }
            test_client()
        });

        let first = docker.ping().await.unwrap_err();
        assert!(is_unreachable(&first), "{first:?}");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // The second call connects (the test client then fails like an engine that dropped the request).
        assert!(docker.ping().await.is_err());
        assert!(docker.ping().await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2, "the client is cached");
    }

    #[tokio::test]
    async fn streams_report_an_unconnected_docker_as_one_error_item() {
        let docker = DockerManager::with_connector(|| {
            Err(BollardError::SocketNotFoundError("missing".into()))
        });

        let events: Vec<_> = docker.container_events(0).collect().await;
        let logs: Vec<_> = docker.stream_logs("c").collect().await;

        assert!(matches!(
            events.as_slice(),
            [Err(BollardError::SocketNotFoundError(_))]
        ));
        assert!(matches!(
            logs.as_slice(),
            [Err(BollardError::SocketNotFoundError(_))]
        ));
    }

    #[test]
    fn is_unreachable_only_matches_connection_failures() {
        let docker = AppError::Docker;
        assert!(is_unreachable(&docker(std::io::Error::other("x").into())));
        assert!(is_unreachable(&docker(BollardError::SocketNotFoundError(
            "x".into()
        ))));
        assert!(is_unreachable(&docker(BollardError::RequestTimeoutError)));
        for status_code in [404, 500] {
            assert!(!is_unreachable(&docker(
                BollardError::DockerResponseServerError {
                    status_code,
                    message: "x".into()
                }
            )));
        }
        assert!(!is_unreachable(&AppError::NotFound("x".into())));
        assert!(!is_unreachable(&AppError::Internal("x".into())));
    }

    #[test]
    fn is_not_found_only_matches_a_404_from_docker() {
        let server_error = |status_code| {
            AppError::Docker(BollardError::DockerResponseServerError {
                status_code,
                message: "x".into(),
            })
        };
        assert!(is_not_found(&server_error(404)));
        assert!(!is_not_found(&server_error(409)));
        assert!(!is_not_found(&server_error(500)));
        assert!(!is_not_found(&AppError::Docker(
            BollardError::RequestTimeoutError
        )));
        assert!(!is_not_found(&AppError::Docker(
            std::io::Error::other("x").into()
        )));
        assert!(!is_not_found(&AppError::NotFound("x".into())));
    }

    // The test client answers every request with a Docker error, so a BadRequest proves the reference was
    // checked before any Docker call.
    #[tokio::test]
    async fn invalid_image_is_rejected_before_docker_is_contacted() {
        let docker = DockerManager::unreachable_for_tests().unwrap();
        let env_vars = HashMap::new();
        let result = docker
            .create_game_container(ContainerDeployConfig {
                name: "furnarius-test",
                image: "Not A Valid Image",
                ports: &[],
                env_vars: &env_vars,
                memory_mb: 512,
                cpu_shares: 1024,
                is_emulated: false,
                tso_weakened: false,
                hardening: ContainerHardening {
                    extra_capabilities: &[],
                    pids_limit: crate::templates::model::PidsLimit::default(),
                },
                stop_timeout: StopTimeout::default(),
            })
            .await;
        assert!(matches!(result, Err(AppError::BadRequest(_))), "{result:?}");
    }
}
