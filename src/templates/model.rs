use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Game Template Specification (Game-agnostic definition loaded from YAML/JSON).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameTemplate {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: Option<String>,
    #[serde(default = "default_arch")]
    pub architecture_native: String,
    pub images: TemplateImages,
    #[serde(default)]
    pub emulation: Option<EmulationConfig>,
    #[serde(default)]
    pub ports: Vec<PortMapping>,
    #[serde(default)]
    pub environment: HashMap<String, EnvVariable>,
    #[serde(default)]
    pub install: Option<InstallConfig>,
    #[serde(default)]
    pub log_parser: Option<LogParserConfig>,
    #[serde(default)]
    pub resources: ResourceLimits,
}

fn default_arch() -> String {
    "x86_64".to_string()
}

/// Target Docker images per architecture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateImages {
    pub amd64: String,
    pub arm64: Option<String>,
}

/// Emulation settings for running x86/x86_64 games on ARM64 hosts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmulationConfig {
    #[serde(default)]
    pub required_on_arm64: bool,
    #[serde(default = "default_emulation_layer")]
    pub layer: String,
    /// Total Store Ordering memory model: disabling/weakening TSO eliminates stuttering on heavy ARM workloads.
    #[serde(default)]
    pub tso_enabled: bool,
    pub rootfs_path: Option<String>,
}

fn default_emulation_layer() -> String {
    "fex-emu".to_string()
}

/// Port bindings for the game container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortMapping {
    pub port: u16,
    #[serde(default = "default_protocol")]
    pub protocol: String,
    pub description: String,
}

fn default_protocol() -> String {
    "udp".to_string()
}

/// Container environment variable definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvVariable {
    pub default: String,
    pub description: String,
    #[serde(default)]
    pub required: bool,
}

/// Installation directives (e.g. SteamCMD or custom scripts).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallConfig {
    pub tool: Option<String>,
    pub app_id: Option<u32>,
    #[serde(default)]
    pub commands: Vec<String>,
}

/// Log parser patterns for live server state detection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogParserConfig {
    pub ready_pattern: Option<String>,
    pub crash_pattern: Option<String>,
}

/// Default and minimum resource limits (Rule 3.2: Prevent OOM & assign CPU shares).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceLimits {
    #[serde(default = "default_memory")]
    pub default_memory_mb: u64,
    #[serde(default = "default_min_memory")]
    pub min_memory_mb: u64,
    #[serde(default = "default_cpu_shares")]
    pub cpu_shares: u32,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            default_memory_mb: default_memory(),
            min_memory_mb: default_min_memory(),
            cpu_shares: default_cpu_shares(),
        }
    }
}

fn default_memory() -> u64 {
    2048
}

fn default_min_memory() -> u64 {
    1024
}

fn default_cpu_shares() -> u32 {
    1024
}

/// Resolved template view tailored for the current host CPU architecture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedTemplateView {
    pub template: GameTemplate,
    pub active_docker_image: String,
    pub is_emulated: bool,
    pub emulation_layer: Option<String>,
    pub tso_weakened: bool,
}
