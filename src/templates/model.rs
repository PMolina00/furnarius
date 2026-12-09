use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub use crate::templates::bounds::{AgreementUrl, EnvMinLength, StopTimeout};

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
    /// Grace period between SIGTERM and SIGKILL when the server stops, long enough for the game to save.
    #[serde(default)]
    pub stop_timeout_secs: StopTimeout,
}

impl GameTemplate {
    /// Single entry point for parsing template YAML so production and tests behave the same.
    /// `strict_booleans` keeps YAML 1.2 semantics (`yes`/`on` are strings, so a boolean field rejects them
    /// instead of silently accepting YAML 1.1 spellings); `with_snippet: false` keeps the error on one line
    /// without echoing template text into logs and API responses.
    pub fn from_yaml(content: &str) -> Result<Self, serde_saphyr::Error> {
        serde_saphyr::from_str_with_options(
            content,
            serde_saphyr::options! { strict_booleans: true, with_snippet: false },
        )
    }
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
    /// Value used when the user supplies none; empty when the template leaves the choice to the user.
    #[serde(default)]
    pub default: String,
    pub description: String,
    #[serde(default)]
    pub required: bool,
    /// Shortest value accepted, in characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_length: Option<EnvMinLength>,
    /// Hint for the UI to hide the value while typing; it does not change how the value is stored.
    #[serde(default)]
    pub secret: bool,
    /// Marks the variable as the acceptance of a third-party agreement (for example a game EULA) published at
    /// this URL. The user must send `TRUE` explicitly when deploying; a template default never counts as
    /// acceptance, so the project never accepts an agreement on the user's behalf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreement_url: Option<AgreementUrl>,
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
    fn parse_with(extra_yaml: &str) -> Result<GameTemplate, serde_saphyr::Error> {
        GameTemplate::from_yaml(&format!("{MINIMAL_TEMPLATE}{extra_yaml}"))
    }

    fn with_pids_limit(value: &str) -> Result<GameTemplate, serde_saphyr::Error> {
        parse_with(&format!(
            "resources:\n  default_memory_mb: 2048\n  pids_limit: {value}\n"
        ))
    }

    fn with_capabilities(list: &str) -> Result<GameTemplate, serde_saphyr::Error> {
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
        let minecraft =
            GameTemplate::from_yaml(include_str!("../../templates/minecraft-paper.yaml")).unwrap();
        assert_eq!(minecraft.resources.pids_limit.get(), 2048);
        assert!(minecraft.security.extra_capabilities.is_empty());

        let valheim =
            GameTemplate::from_yaml(include_str!("../../templates/valheim.yaml")).unwrap();
        assert_eq!(valheim.resources.pids_limit.get(), 1024);
        assert!(valheim.security.extra_capabilities.is_empty());
    }

    #[test]
    fn shipped_minecraft_template_pins_the_game_version() {
        let minecraft =
            GameTemplate::from_yaml(include_str!("../../templates/minecraft-paper.yaml")).unwrap();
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

    const MINECRAFT_YAML: &str = include_str!("../../templates/minecraft-paper.yaml");
    const VALHEIM_YAML: &str = include_str!("../../templates/valheim.yaml");

    #[test]
    fn minecraft_template_parses_to_its_documented_values() {
        let t = GameTemplate::from_yaml(MINECRAFT_YAML).unwrap();
        assert_eq!(t.id, "minecraft-paper");
        assert_eq!(t.name, "Minecraft (PaperMC)");
        assert_eq!(t.category.as_deref(), Some("Survival"));
        assert_eq!(t.architecture_native, "universal");
        assert_eq!(t.images.amd64, "itzg/minecraft-server:java25@sha256:b660e538bf8b25ea4a2608d667fab21e11c381cba66c85477bb466191b90f620");
        assert_eq!(
            t.images.arm64.as_deref(),
            Some("itzg/minecraft-server:java25@sha256:b660e538bf8b25ea4a2608d667fab21e11c381cba66c85477bb466191b90f620")
        );
        let emulation = t.emulation.unwrap();
        assert_eq!(emulation.layer, "none");
        assert!(emulation.tso_enabled);
        assert!(!emulation.required_on_arm64);
        assert_eq!(t.ports.len(), 1);
        assert_eq!(t.ports[0].port, 25565);
        assert_eq!(t.ports[0].protocol, "tcp");
        assert_eq!(t.environment["EULA"].default, "");
        assert!(t.environment["EULA"].agreement_url.is_some());
        assert!(t.environment["EULA"].required);
        assert_eq!(t.environment["VERSION"].default, "26.2");
        assert!(!t.environment["VERSION"].required);
        assert_eq!(t.environment["MEMORY"].default, "2G");
        assert_eq!(t.resources.default_memory_mb, 2048);
        assert_eq!(t.resources.min_memory_mb, 1024);
        assert_eq!(t.resources.cpu_shares, 1024);
        assert_eq!(t.resources.pids_limit.get(), 2048);
        assert_eq!(
            t.log_parser.unwrap().ready_pattern.as_deref(),
            Some("Done \\([0-9.]+s\\)! For help, type \"help\"")
        );
        assert!(t.install.is_none());
    }

    #[test]
    fn valheim_template_parses_to_its_documented_values() {
        let t = GameTemplate::from_yaml(VALHEIM_YAML).unwrap();
        assert_eq!(t.architecture_native, "x86_64");
        let emulation = t.emulation.unwrap();
        assert!(emulation.required_on_arm64);
        assert_eq!(emulation.layer, "fex-emu");
        assert!(!emulation.tso_enabled);
        assert_eq!(
            emulation.rootfs_path.as_deref(),
            Some("/var/lib/furnarius/rootfs/ubuntu-x86_64")
        );
        let ports: Vec<_> = t
            .ports
            .iter()
            .map(|p| (p.port, p.protocol.as_str()))
            .collect();
        assert_eq!(ports, [(2456, "udp"), (2457, "udp")]);
        assert_eq!(t.environment.len(), 5);
        for key in ["SERVER_NAME", "WORLD_NAME", "SERVER_PASS"] {
            assert!(t.environment[key].required, "{key} must stay required");
        }
        let install = t.install.unwrap();
        assert_eq!(install.tool.as_deref(), Some("steamcmd"));
        assert_eq!(install.app_id, Some(896660));
        assert_eq!(install.commands, ["app_update 896660 validate"]);
        assert_eq!(t.resources.default_memory_mb, 4096);
        assert_eq!(t.resources.min_memory_mb, 2048);
        assert_eq!(t.resources.cpu_shares, 2048);
        assert_eq!(t.resources.pids_limit.get(), 1024);
    }

    #[test]
    fn malformed_yaml_fails_with_a_located_single_line_error() {
        let err = GameTemplate::from_yaml("id: [unclosed").unwrap_err();
        assert!(err.location().is_some());
        assert!(!err.to_string().contains('\n'), "{err}");
    }

    #[test]
    fn yaml_1_1_boolean_spelling_is_rejected() {
        let env = "environment:
  X:
    default: a
    description: b
    required: yes
";
        assert!(parse_with(env).is_err());
        let ok = env.replace("yes", "true");
        assert!(parse_with(&ok).is_ok());
    }

    #[test]
    fn duplicate_top_level_key_is_rejected() {
        assert!(parse_with(
            "id: other
"
        )
        .is_err());
    }

    #[test]
    fn empty_and_blank_input_are_rejected() {
        assert!(GameTemplate::from_yaml("").is_err());
        assert!(GameTemplate::from_yaml(
            "  

"
        )
        .is_err());
    }

    #[test]
    fn multiple_documents_are_rejected() {
        let two = format!(
            "{MINIMAL_TEMPLATE}---
{MINIMAL_TEMPLATE}"
        );
        assert!(GameTemplate::from_yaml(&two).is_err());
    }

    #[test]
    fn unquoted_scalars_load_into_string_fields_verbatim() {
        for (raw, expected) in [("5", "5"), ("26.2", "26.2")] {
            let t = parse_with(&format!(
                "environment:
  X:
    default: {raw}
    description: d
"
            ))
            .unwrap();
            assert_eq!(t.environment["X"].default, expected);
        }
    }

    #[test]
    fn missing_required_field_is_named_in_the_error() {
        let err = GameTemplate::from_yaml(
            "id: a
name: b
description: c
",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("images"), "{err}");
    }

    #[test]
    fn unknown_top_level_keys_are_ignored() {
        assert!(parse_with(
            "future_field: 1
"
        )
        .is_ok());
    }

    #[test]
    fn stop_timeout_defaults_to_fifteen_seconds_and_is_bounded() {
        assert_eq!(parse_with("").unwrap().stop_timeout_secs.get(), 15);
        assert_eq!(
            parse_with("stop_timeout_secs: 120\n")
                .unwrap()
                .stop_timeout_secs
                .get(),
            120
        );
        let err = parse_with("stop_timeout_secs: 301\n")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("stop_timeout_secs must be between 1 and 300"),
            "{err}"
        );
    }

    #[test]
    fn env_variable_default_is_optional_and_constraints_parse() {
        let t = parse_with(
            "environment:
  PLAIN:
    description: d
  PASS:
    description: d
    required: true
    min_length: 5
    secret: true
",
        )
        .unwrap();
        let plain = &t.environment["PLAIN"];
        assert_eq!(plain.default, "");
        assert!(plain.min_length.is_none());
        assert!(!plain.secret);
        let pass = &t.environment["PASS"];
        assert_eq!(pass.min_length.map(EnvMinLength::get), Some(5));
        assert!(pass.secret);

        let plain_json = serde_json::to_value(plain).unwrap();
        assert!(plain_json.get("min_length").is_none(), "{plain_json}");
        let pass_json = serde_json::to_value(pass).unwrap();
        assert_eq!(pass_json["min_length"], 5);
        assert_eq!(pass_json["secret"], true);
    }

    #[test]
    fn shipped_valheim_template_pins_its_image_and_requires_a_password() {
        use crate::docker::image_ref::{parse_image_reference, ImageVersion};

        let t = GameTemplate::from_yaml(VALHEIM_YAML).unwrap();
        let arm64 = t.images.arm64.clone().unwrap();
        for image in [&t.images.amd64, &arm64] {
            assert!(
                image.starts_with("ghcr.io/community-valheim-tools/valheim-server:1.4.0@sha256:"),
                "{image}"
            );
            let reference = parse_image_reference(image).unwrap();
            assert_eq!(
                reference.version,
                ImageVersion::Digest(
                    "sha256:f3ccde9a4e292663cf5096d502ff33cc9617015f6d70b6a9ca0968543f165ef2"
                        .to_string()
                )
            );
        }

        let pass = &t.environment["SERVER_PASS"];
        assert!(pass.required);
        assert_eq!(pass.default, "");
        assert_eq!(pass.min_length.map(EnvMinLength::get), Some(5));
        assert!(pass.secret);
        for id in ["PUID", "PGID"] {
            assert_eq!(t.environment[id].default, "1000");
            assert!(!t.environment[id].required);
        }
        assert_eq!(t.stop_timeout_secs.get(), 120);
        let ports: Vec<u16> = t.ports.iter().map(|p| p.port).collect();
        assert_eq!(ports, [2456, 2457]);
    }

    #[test]
    fn shipped_defaults_satisfy_their_own_min_length() {
        for yaml in [MINECRAFT_YAML, VALHEIM_YAML] {
            let t = GameTemplate::from_yaml(yaml).unwrap();
            for (key, variable) in &t.environment {
                if let (false, Some(min)) = (variable.default.is_empty(), variable.min_length) {
                    assert!(
                        variable.default.chars().count() >= usize::from(min.get()),
                        "default of {key} is shorter than its min_length"
                    );
                }
            }
        }
    }
}
