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
    #[serde(default)]
    pub security: TemplateSecurity,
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
    /// Process/thread limit of the container (Docker `PidsLimit`).
    #[serde(default)]
    pub pids_limit: PidsLimit,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            default_memory_mb: default_memory(),
            min_memory_mb: default_min_memory(),
            cpu_shares: default_cpu_shares(),
            pids_limit: PidsLimit::default(),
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

/// Maximum number of processes and threads in a game container. Bounded so a template can neither disable the
/// limit nor set one too low for a JVM or Unity server to start its worker threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct PidsLimit(u32);

impl PidsLimit {
    pub const MIN: u32 = 128;
    pub const MAX: u32 = 32_768;
    pub const DEFAULT: u32 = 1024;

    pub const fn get(self) -> u32 {
        self.0
    }
}

impl Default for PidsLimit {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl TryFrom<u32> for PidsLimit {
    type Error = String;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        if (Self::MIN..=Self::MAX).contains(&value) {
            Ok(Self(value))
        } else {
            Err(format!(
                "pids_limit must be between {} and {}, got {value}",
                Self::MIN,
                Self::MAX
            ))
        }
    }
}

impl From<PidsLimit> for u32 {
    fn from(limit: PidsLimit) -> Self {
        limit.0
    }
}

/// Capabilities a template may request on top of the baseline every game container keeps. Closed on purpose:
/// anything not listed here cannot be expressed in a template, so granting a new capability is a reviewed code
/// change rather than a template edit. All of them are part of Docker's default set and stay inside the container.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExtraCapability {
    /// Listening on a container port below 1024.
    NetBindService,
    /// Entrypoints that switch user through PAM (`su`, `runuser`) and write an audit record.
    AuditWrite,
    /// Entrypoints or updaters that call `chroot`.
    SysChroot,
}

impl ExtraCapability {
    /// Name as Docker expects it in `HostConfig.CapAdd`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NetBindService => "NET_BIND_SERVICE",
            Self::AuditWrite => "AUDIT_WRITE",
            Self::SysChroot => "SYS_CHROOT",
        }
    }
}

/// Template security requests; empty by default.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TemplateSecurity {
    #[serde(default)]
    pub extra_capabilities: Vec<ExtraCapability>,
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

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS_MESSAGE: &str = "pids_limit must be between 128 and 32768";

    const MINIMAL_TEMPLATE: &str = "id: test-game\nname: Test Game\ndescription: Template schema tests\nimages:\n  amd64: example/test-game:1.0\n";

    /// A minimal template followed by the given YAML sections.
    fn parse_with(extra_yaml: &str) -> Result<GameTemplate, serde_yaml::Error> {
        serde_yaml::from_str(&format!("{MINIMAL_TEMPLATE}{extra_yaml}"))
    }

    fn with_pids_limit(value: &str) -> Result<GameTemplate, serde_yaml::Error> {
        parse_with(&format!(
            "resources:\n  default_memory_mb: 2048\n  pids_limit: {value}\n"
        ))
    }

    fn with_capabilities(list: &str) -> Result<GameTemplate, serde_yaml::Error> {
        parse_with(&format!("security:\n  extra_capabilities: {list}\n"))
    }

    #[test]
    fn pids_limit_accepts_only_its_bounds() {
        assert_eq!(PidsLimit::try_from(128).map(PidsLimit::get), Ok(128));
        assert_eq!(PidsLimit::try_from(32_768).map(PidsLimit::get), Ok(32_768));

        for value in [127, 32_769, 0] {
            let err = PidsLimit::try_from(value).unwrap_err();
            assert!(
                err.contains(BOUNDS_MESSAGE),
                "unexpected message for {value}: {err}"
            );
        }

        assert_eq!(PidsLimit::default().get(), 1024);
    }

    #[test]
    fn missing_security_and_pid_limit_use_defaults() {
        let without_pids =
            parse_with("resources:\n  default_memory_mb: 2048\n  min_memory_mb: 1024\n").unwrap();
        assert!(without_pids.security.extra_capabilities.is_empty());
        assert_eq!(without_pids.resources.pids_limit.get(), 1024);

        let without_resources = parse_with("").unwrap();
        assert!(without_resources.security.extra_capabilities.is_empty());
        assert_eq!(without_resources.resources.pids_limit.get(), 1024);
    }

    #[test]
    fn pid_limit_from_yaml_is_bounded() {
        assert_eq!(
            with_pids_limit("4096").unwrap().resources.pids_limit.get(),
            4096
        );

        for invalid in ["0", "100", "40000", "-1", "\"lots\""] {
            assert!(
                with_pids_limit(invalid).is_err(),
                "pids_limit {invalid} must make the template invalid"
            );
        }
    }

    #[test]
    fn out_of_range_pid_limit_reports_the_bounds() {
        let err = with_pids_limit("40000").unwrap_err().to_string();
        assert!(err.contains(BOUNDS_MESSAGE), "unexpected error: {err}");
    }

    #[test]
    fn only_allowlisted_capabilities_parse() {
        let template = with_capabilities("[NET_BIND_SERVICE, AUDIT_WRITE, SYS_CHROOT]").unwrap();
        assert_eq!(
            template.security.extra_capabilities,
            vec![
                ExtraCapability::NetBindService,
                ExtraCapability::AuditWrite,
                ExtraCapability::SysChroot,
            ]
        );

        for rejected in [
            "SYS_ADMIN",
            "NET_RAW",
            "ALL",
            "sys_chroot",
            "CAP_SYS_CHROOT",
            "\"\"",
        ] {
            assert!(
                with_capabilities(&format!("[{rejected}]")).is_err(),
                "capability {rejected} must make the template invalid"
            );
        }
    }

    #[test]
    fn capability_names_match_their_yaml_spelling() {
        let expected = [
            (ExtraCapability::NetBindService, "NET_BIND_SERVICE"),
            (ExtraCapability::AuditWrite, "AUDIT_WRITE"),
            (ExtraCapability::SysChroot, "SYS_CHROOT"),
        ];
        for (capability, name) in expected {
            assert_eq!(capability.as_str(), name);
            assert_eq!(
                serde_json::to_value(capability).unwrap(),
                serde_json::json!(capability.as_str())
            );
        }
    }

    #[test]
    fn shipped_templates_declare_their_pid_limits_and_no_extra_capabilities() {
        let minecraft: GameTemplate =
            serde_yaml::from_str(include_str!("../../templates/minecraft-paper.yaml")).unwrap();
        assert_eq!(minecraft.resources.pids_limit.get(), 2048);
        assert!(minecraft.security.extra_capabilities.is_empty());

        let valheim: GameTemplate =
            serde_yaml::from_str(include_str!("../../templates/valheim.yaml")).unwrap();
        assert_eq!(valheim.resources.pids_limit.get(), 1024);
        assert!(valheim.security.extra_capabilities.is_empty());
    }

    #[test]
    fn shipped_minecraft_template_pins_the_game_version() {
        let minecraft: GameTemplate =
            serde_yaml::from_str(include_str!("../../templates/minecraft-paper.yaml")).unwrap();
        let version = minecraft
            .environment
            .get("VERSION")
            .expect("the Minecraft template must declare VERSION");
        let pinned = version.default.trim();
        assert!(!pinned.is_empty(), "VERSION default must not be empty");
        assert!(
            !pinned.eq_ignore_ascii_case("LATEST"),
            "VERSION default must pin a release, not {pinned}"
        );
    }
}
