use bollard::container::{
    Config, CreateContainerOptions, InspectContainerOptions, LogOutput, LogsOptions,
    RemoveContainerOptions, RestartContainerOptions, StartContainerOptions, StopContainerOptions,
};
use bollard::models::{HostConfig, PortBinding, PortMap, RestartPolicy, RestartPolicyNameEnum};
use bollard::system::Version;
use bollard::Docker;
use futures_util::Stream;
use std::collections::HashMap;
use tracing::info;

use crate::error::AppError;
use crate::templates::model::PortMapping;

/// Container operational state snapshot.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContainerStatusInfo {
    pub container_id: String,
    pub status: String,
    pub running: bool,
    pub exit_code: Option<i64>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
}

/// Docker service wrapper managing direct Docker daemon API interactions.
/// Enforces Rule 2.1: Strictly NO docker CLI shell execution.
#[derive(Clone)]
pub struct DockerManager {
    client: Docker,
}

/// Deployment configuration parameters for creating a new game container.
#[derive(Debug, Clone)]
pub struct ContainerDeployConfig<'a> {
    pub name: &'a str,
    pub image: &'a str,
    pub ports: &'a [PortMapping],
    pub env_vars: &'a HashMap<String, String>,
    pub memory_mb: u64,
    pub cpu_shares: u32,
    pub is_emulated: bool,
    pub tso_weakened: bool,
}

impl DockerManager {
    /// Connects to the local Docker daemon using native socket or named pipe defaults.
    pub fn connect() -> Result<Self, AppError> {
        let client = Docker::connect_with_local_defaults()?;
        info!("Initialized Docker API client using local socket/named pipe defaults");
        Ok(Self { client })
    }

    /// Verifies Docker daemon connectivity and retrieves engine version details.
    pub async fn check_health(&self) -> Result<Version, AppError> {
        self.client.ping().await?;
        let version_info = self.client.version().await?;
        Ok(version_info)
    }

    /// Access the underlying Bollard Docker client for container lifecycle operations.
    #[allow(dead_code)]
    pub fn client(&self) -> &Docker {
        &self.client
    }

    /// Ensures a Docker image is present locally; pulls from registry if missing.
    pub async fn ensure_image_exists(&self, image: &str) -> Result<(), AppError> {
        if self.client.inspect_image(image).await.is_ok() {
            info!(image = %image, "Docker image is already cached locally");
            return Ok(());
        }

        info!(image = %image, "Image not found locally. Pulling from container registry...");

        let (from_image, tag) = if let Some((repo, tag)) = image.rsplit_once(':') {
            (repo, tag)
        } else {
            (image, "latest")
        };

        let options = Some(bollard::image::CreateImageOptions {
            from_image,
            tag,
            ..Default::default()
        });

        let mut stream = self.client.create_image(options, None, None);
        while let Some(chunk) = futures_util::StreamExt::next(&mut stream).await {
            chunk?;
        }

        info!(image = %image, "Docker image successfully pulled and verified");
        Ok(())
    }

    /// Creates a dedicated game server container based on template specifications.
    /// Strictly injects resource constraints (Rule 3.2: RAM limits and CPU shares).
    pub async fn create_game_container(
        &self,
        config: ContainerDeployConfig<'_>,
    ) -> Result<String, AppError> {
        // Ensure image exists locally or pull it from the registry
        self.ensure_image_exists(config.image).await?;

        let mut port_bindings: PortMap = HashMap::new();
        let mut exposed_ports: HashMap<String, HashMap<(), ()>> = HashMap::new();

        for p in config.ports {
            let container_proto = p.protocol.to_lowercase();
            let port_key = format!("{}/{}", p.port, container_proto);
            exposed_ports.insert(port_key.clone(), HashMap::new());

            port_bindings.insert(
                port_key,
                Some(vec![PortBinding {
                    host_ip: Some("0.0.0.0".to_string()),
                    host_port: Some(p.port.to_string()),
                }]),
            );
        }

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

        // Rule 3.2: Abusive Resource Management
        // Hard RAM limits to prevent OS OOM killer from terminating the host or the Rust daemon
        let memory_bytes = (config.memory_mb * 1024 * 1024) as i64;
        let host_config = HostConfig {
            port_bindings: Some(port_bindings),
            memory: Some(memory_bytes),
            cpu_shares: Some(config.cpu_shares as i64),
            restart_policy: Some(RestartPolicy {
                name: Some(RestartPolicyNameEnum::UNLESS_STOPPED),
                maximum_retry_count: None,
            }),
            ..Default::default()
        };

        let container_config = Config {
            image: Some(config.image.to_string()),
            exposed_ports: Some(exposed_ports),
            env: Some(env_list),
            host_config: Some(host_config),
            attach_stdin: Some(true),
            attach_stdout: Some(true),
            attach_stderr: Some(true),
            open_stdin: Some(true),
            tty: Some(true),
            ..Default::default()
        };

        let options = CreateContainerOptions {
            name: config.name,
            platform: None,
        };

        let res = self
            .client
            .create_container(Some(options), container_config)
            .await?;
        info!(container_id = %res.id, name = %config.name, "Game container created successfully");

        Ok(res.id)
    }

    /// Starts a container.
    pub async fn start_container(&self, container_id_or_name: &str) -> Result<(), AppError> {
        self.client
            .start_container(container_id_or_name, None::<StartContainerOptions<String>>)
            .await?;
        info!(container = %container_id_or_name, "Container started");
        Ok(())
    }

    /// Stops a container gracefully with a timeout.
    pub async fn stop_container(
        &self,
        container_id_or_name: &str,
        timeout_secs: i64,
    ) -> Result<(), AppError> {
        let options = StopContainerOptions { t: timeout_secs };
        self.client
            .stop_container(container_id_or_name, Some(options))
            .await?;
        info!(container = %container_id_or_name, "Container stopped");
        Ok(())
    }

    /// Restarts a container gracefully.
    pub async fn restart_container(
        &self,
        container_id_or_name: &str,
        timeout_secs: i64,
    ) -> Result<(), AppError> {
        let options = RestartContainerOptions {
            t: timeout_secs as isize,
        };
        self.client
            .restart_container(container_id_or_name, Some(options))
            .await?;
        info!(container = %container_id_or_name, "Container restarted");
        Ok(())
    }

    /// Removes a container.
    pub async fn remove_container(&self, container_id_or_name: &str) -> Result<(), AppError> {
        let options = RemoveContainerOptions {
            force: true,
            v: false,
            link: false,
        };
        self.client
            .remove_container(container_id_or_name, Some(options))
            .await?;
        info!(container = %container_id_or_name, "Container removed");
        Ok(())
    }

    /// Inspects a container's current execution status.
    pub async fn inspect_container(
        &self,
        container_id_or_name: &str,
    ) -> Result<ContainerStatusInfo, AppError> {
        let inspect = self
            .client
            .inspect_container(container_id_or_name, None::<InspectContainerOptions>)
            .await?;

        let state = inspect.state.unwrap_or_default();
        let status_str = state
            .status
            .map(|s| format!("{s:?}").to_lowercase())
            .unwrap_or_else(|| "unknown".to_string());

        Ok(ContainerStatusInfo {
            container_id: inspect
                .id
                .unwrap_or_else(|| container_id_or_name.to_string()),
            status: status_str,
            running: state.running.unwrap_or(false),
            exit_code: state.exit_code,
            started_at: state.started_at,
            finished_at: state.finished_at,
        })
    }

    /// Streams real-time stdout/stderr log output from a container.
    pub fn stream_logs(
        &self,
        container_id_or_name: &str,
    ) -> impl Stream<Item = Result<LogOutput, bollard::errors::Error>> {
        let options = LogsOptions::<String> {
            follow: true,
            stdout: true,
            stderr: true,
            tail: "100".to_string(),
            ..Default::default()
        };

        self.client.logs(container_id_or_name, Some(options))
    }
}
