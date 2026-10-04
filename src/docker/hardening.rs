//! Host configuration of game containers: resource limits plus the isolation every container gets
//! (no privileged mode, all capabilities dropped except a small baseline, no-new-privileges, PID limit).

use bollard::models::{HostConfig, PortMap, RestartPolicy, RestartPolicyNameEnum};

use crate::templates::model::{ExtraCapability, GameTemplate, PidsLimit};

/// Capabilities every game container keeps. Game images start as root to fix the ownership of their data
/// directories and some then switch to an unprivileged user; together those steps need exactly these.
pub(crate) const BASELINE_CAPABILITIES: [&str; 7] = [
    "CHOWN",
    "DAC_OVERRIDE",
    "FOWNER",
    "FSETID",
    "KILL",
    "SETGID",
    "SETUID",
];

/// Blocks privilege gains through setuid/setgid binaries or file capabilities inside the container.
pub(crate) const NO_NEW_PRIVILEGES: &str = "no-new-privileges:true";

/// Security settings a template contributes to its containers.
#[derive(Debug, Clone, Copy)]
pub struct ContainerHardening<'a> {
    pub extra_capabilities: &'a [ExtraCapability],
    pub pids_limit: PidsLimit,
}

impl<'a> ContainerHardening<'a> {
    pub fn for_template(template: &'a GameTemplate) -> Self {
        Self {
            extra_capabilities: &template.security.extra_capabilities,
            pids_limit: template.resources.pids_limit,
        }
    }
}

/// Complete `HostConfig` for a game container (pure, so the security settings are unit-tested exactly as sent).
pub(crate) fn game_host_config(
    port_bindings: PortMap,
    memory_bytes: i64,
    cpu_shares: u32,
    hardening: ContainerHardening<'_>,
) -> HostConfig {
    HostConfig {
        port_bindings: Some(port_bindings),
        // Hard limits from the template/user protect the host and the daemon from the OOM killer.
        memory: Some(memory_bytes),
        cpu_shares: Some(i64::from(cpu_shares)),
        pids_limit: Some(i64::from(hardening.pids_limit.get())),
        restart_policy: Some(RestartPolicy {
            name: Some(RestartPolicyNameEnum::UNLESS_STOPPED),
            maximum_retry_count: None,
        }),
        // Explicit rather than relying on Docker's default, so a future refactor cannot flip it silently.
        privileged: Some(false),
        // Docker applies CapDrop before CapAdd, so dropping everything and adding an allowlist yields an exact set
        // that does not grow when Docker extends its default capabilities.
        cap_drop: Some(vec!["ALL".to_string()]),
        cap_add: Some(capabilities_to_add(hardening.extra_capabilities)),
        security_opt: Some(vec![NO_NEW_PRIVILEGES.to_string()]),
        // Host networking/PID/IPC and host mounts (including the Docker socket) are forbidden for game containers,
        // so network_mode, pid_mode, ipc_mode, userns_mode, binds, mounts and devices keep Docker's safe defaults.
        ..Default::default()
    }
}

/// Baseline capabilities in their fixed order, then the template's extras in template order without duplicates.
fn capabilities_to_add(extra: &[ExtraCapability]) -> Vec<String> {
    let mut capabilities: Vec<String> = BASELINE_CAPABILITIES
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    for capability in extra {
        let name = capability.as_str();
        if !capabilities.iter().any(|existing| existing == name) {
            capabilities.push(name.to_string());
        }
    }
    capabilities
}

#[cfg(test)]
mod tests {
    use super::*;
    use bollard::models::PortBinding;

    const TWO_GIB: i64 = 2 * 1024 * 1024 * 1024;

    const EXPECTED_BASELINE: [&str; 7] = [
        "CHOWN",
        "DAC_OVERRIDE",
        "FOWNER",
        "FSETID",
        "KILL",
        "SETGID",
        "SETUID",
    ];

    const ALL_EXTRAS: [ExtraCapability; 3] = [
        ExtraCapability::NetBindService,
        ExtraCapability::AuditWrite,
        ExtraCapability::SysChroot,
    ];

    /// Capabilities that reach outside the container or into kernel state; a game container must never hold them.
    const FORBIDDEN_CAPABILITIES: [&str; 31] = [
        "ALL",
        "SYS_ADMIN",
        "NET_ADMIN",
        "NET_RAW",
        "SYS_PTRACE",
        "SYS_MODULE",
        "SYS_RAWIO",
        "SYS_NICE",
        "SYS_TIME",
        "SYS_BOOT",
        "DAC_READ_SEARCH",
        "MKNOD",
        "SETFCAP",
        "SETPCAP",
        "BPF",
        "PERFMON",
        "MAC_ADMIN",
        "MAC_OVERRIDE",
        "LINUX_IMMUTABLE",
        "SYSLOG",
        "WAKE_ALARM",
        "BLOCK_SUSPEND",
        "AUDIT_CONTROL",
        "AUDIT_READ",
        "IPC_LOCK",
        "IPC_OWNER",
        "LEASE",
        "SYS_PACCT",
        "SYS_RESOURCE",
        "SYS_TTY_CONFIG",
        "CHECKPOINT_RESTORE",
    ];

    fn minecraft_bindings() -> PortMap {
        PortMap::from([(
            "25565/tcp".to_string(),
            Some(vec![PortBinding {
                host_ip: Some("0.0.0.0".to_string()),
                host_port: Some("25565".to_string()),
            }]),
        )])
    }

    fn config(extra: &[ExtraCapability], pids: u32) -> HostConfig {
        game_host_config(
            minecraft_bindings(),
            TWO_GIB,
            1024,
            ContainerHardening {
                extra_capabilities: extra,
                pids_limit: PidsLimit::try_from(pids).unwrap(),
            },
        )
    }

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn drops_every_capability_first() {
        assert_eq!(config(&[], 1024).cap_drop, Some(strings(&["ALL"])));
        assert_eq!(config(&ALL_EXTRAS, 1024).cap_drop, Some(strings(&["ALL"])));
    }

    #[test]
    fn adds_back_exactly_the_baseline_in_order() {
        assert_eq!(config(&[], 1024).cap_add, Some(strings(&EXPECTED_BASELINE)));
    }

    #[test]
    fn sets_no_new_privileges() {
        assert_eq!(
            config(&[], 1024).security_opt,
            Some(strings(&["no-new-privileges:true"]))
        );
    }

    #[test]
    fn applies_the_template_pid_limit() {
        assert_eq!(config(&[], 1024).pids_limit, Some(1024));
        assert_eq!(config(&[], 2048).pids_limit, Some(2048));
        for pids in [PidsLimit::MIN, PidsLimit::DEFAULT, PidsLimit::MAX] {
            let limit = config(&[], pids).pids_limit;
            assert!(
                limit.is_some_and(|value| value > 0),
                "a PID limit of {pids} must be sent as a positive value, got {limit:?}"
            );
        }
    }

    #[test]
    fn never_privileged_nor_attached_to_the_host() {
        for extras in [&[][..], &ALL_EXTRAS[..]] {
            let host = config(extras, 1024);
            assert_eq!(host.privileged, Some(false));
            assert_eq!(host.network_mode, None);
            assert_eq!(host.pid_mode, None);
            assert_eq!(host.ipc_mode, None);
            assert_eq!(host.userns_mode, None);
            assert_eq!(host.binds, None);
            assert_eq!(host.mounts, None);
            assert_eq!(host.devices, None);

            let added = host.cap_add.unwrap();
            for capability in &added {
                assert!(
                    !FORBIDDEN_CAPABILITIES.contains(&capability.as_str()),
                    "forbidden capability {capability} added with extras {extras:?}"
                );
            }
        }
    }

    #[test]
    fn appends_extras_in_template_order_without_duplicates() {
        let extras = [
            ExtraCapability::SysChroot,
            ExtraCapability::NetBindService,
            ExtraCapability::SysChroot,
        ];
        let mut expected = strings(&EXPECTED_BASELINE);
        expected.extend(strings(&["SYS_CHROOT", "NET_BIND_SERVICE"]));

        let added = config(&extras, 1024).cap_add.unwrap();
        assert_eq!(added.len(), 9);
        assert_eq!(added, expected);
    }

    #[test]
    fn keeps_resource_limits_restart_policy_and_ports() {
        let host = config(&[], 1024);
        assert_eq!(host.memory, Some(2_147_483_648));
        assert_eq!(host.cpu_shares, Some(1024));
        assert_eq!(
            host.restart_policy.and_then(|policy| policy.name),
            Some(RestartPolicyNameEnum::UNLESS_STOPPED)
        );
        assert_eq!(host.port_bindings, Some(minecraft_bindings()));
    }

    #[test]
    fn serializes_with_docker_wire_names() {
        let json = serde_json::to_value(config(&[], 1024)).unwrap();

        assert_eq!(json["CapDrop"], serde_json::json!(["ALL"]));
        assert_eq!(json["CapAdd"], serde_json::json!(EXPECTED_BASELINE));
        assert_eq!(json["CapAdd"].as_array().map(Vec::len), Some(7));
        assert_eq!(
            json["SecurityOpt"],
            serde_json::json!(["no-new-privileges:true"])
        );
        assert_eq!(json["PidsLimit"], serde_json::json!(1024));
        assert_eq!(json["Privileged"], serde_json::json!(false));
        assert_eq!(json["Memory"], serde_json::json!(TWO_GIB));
        assert_eq!(json["CpuShares"], serde_json::json!(1024));

        let object = json.as_object().unwrap();
        for absent in ["Binds", "NetworkMode", "PidMode", "Mounts", "Devices"] {
            assert!(
                !object.contains_key(absent),
                "{absent} must not be sent, got {:?}",
                object.get(absent)
            );
        }
    }

    #[test]
    fn shipped_templates_harden_with_their_own_limits() {
        let minecraft: GameTemplate =
            GameTemplate::from_yaml(include_str!("../../templates/minecraft-paper.yaml")).unwrap();
        let valheim: GameTemplate =
            GameTemplate::from_yaml(include_str!("../../templates/valheim.yaml")).unwrap();

        let minecraft_hardening = ContainerHardening::for_template(&minecraft);
        assert_eq!(minecraft_hardening.pids_limit.get(), 2048);
        assert!(minecraft_hardening.extra_capabilities.is_empty());

        let valheim_hardening = ContainerHardening::for_template(&valheim);
        assert_eq!(valheim_hardening.pids_limit.get(), 1024);
        assert!(valheim_hardening.extra_capabilities.is_empty());
    }
}
