use std::collections::{BTreeMap, HashMap};

use crate::error::AppError;
use crate::servers::model::{CreateServerRequest, ServerResources, UpdateResourcesRequest};
use crate::templates::model::{GameTemplate, ResourceLimits};

// Display name for lists and cards; fits the UI's longest default name with room to spare.
const MAX_NAME_CHARS: usize = 64;
// Docker rejects memory limits below 6 MiB; fail early with a clear message instead of after an image pull.
const DOCKER_MIN_MEMORY_MB: u64 = 6;
// Headroom for the Docker host's OS, the Docker engine and this daemon, so one container at its
// hard limit cannot push the host into the OOM killer (rules §2.5). Per container only.
const HOST_MEMORY_RESERVE_MB: u64 = 512;
const BYTES_PER_MIB: u64 = 1024 * 1024;
// Linux cgroup `cpu.shares` minimum; 0 would silently mean "Docker default" instead of the requested value.
const MIN_CPU_SHARES: u32 = 2;
// Linux cgroup `cpu.shares` maximum accepted by Docker.
const MAX_CPU_SHARES: u32 = 262_144;
// Bounds the work done per request; templates declare only a handful of variables.
const MAX_ENV_VARS: usize = 64;
// In bytes; generous for POSIX variable names.
const MAX_ENV_KEY_LEN: usize = 128;
// In bytes; fits MOTDs, passwords and JVM flags while keeping the container `Env` and the DB row small.
const MAX_ENV_VALUE_LEN: usize = 4096;
// The daemon injects `FEX_*` emulation controls and owns `FURNARIUS_*`; users must not override them.
const RESERVED_ENV_PREFIXES: &[&str] = &["FEX_", "FURNARIUS_"];

/// Server-creation input after every bound in this module has been enforced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedServerRequest {
    /// Trimmed display name.
    pub name: String,
    pub memory_mb: u64,
    pub cpu_shares: u32,
    /// Template defaults merged with the validated user overrides.
    pub environment: HashMap<String, String>,
}

/// Validates a create-server request against its resolved template and the
/// Docker host's total RAM (pure; no I/O).
pub fn validate_create_request(
    request: &CreateServerRequest,
    template: &GameTemplate,
    host_memory_bytes: u64,
) -> Result<ValidatedServerRequest, AppError> {
    let name = validate_name(&request.name)?;
    let memory_mb = validate_memory(request.memory_mb, &template.resources, host_memory_bytes)?;
    let cpu_shares = validate_cpu_shares(request.cpu_shares, &template.resources)?;
    let environment = validate_environment(request.environment.as_ref(), template)?;

    Ok(ValidatedServerRequest {
        name,
        memory_mb,
        cpu_shares,
        environment,
    })
}

/// Validates new resource limits for an existing server with the same bounds as deployment. Omitted fields keep
/// the `current` value and are not re-validated: the template or the host may have changed since they were stored,
/// and that must not block an unrelated change. The host RAM is only needed (and required) when memory changes.
pub fn validate_resource_update(
    request: &UpdateResourcesRequest,
    template: &GameTemplate,
    current: ServerResources,
    host_memory_bytes: Option<u64>,
) -> Result<ServerResources, AppError> {
    if request.memory_mb.is_none() && request.cpu_shares.is_none() {
        return Err(AppError::BadRequest(
            "Nothing to update: send memory_mb and/or cpu_shares".to_string(),
        ));
    }

    let memory_mb = match request.memory_mb {
        Some(requested) => {
            let host_memory_bytes = host_memory_bytes.ok_or_else(|| {
                AppError::Internal("Host memory is required to validate a memory change".into())
            })?;
            validate_memory(Some(requested), &template.resources, host_memory_bytes)?
        }
        None => current.memory_mb,
    };
    let cpu_shares = match request.cpu_shares {
        Some(requested) => validate_cpu_shares(Some(requested), &template.resources)?,
        None => current.cpu_shares,
    };

    Ok(ServerResources {
        memory_mb,
        cpu_shares,
    })
}

fn validate_name(raw_name: &str) -> Result<String, AppError> {
    let name = raw_name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "Server name must not be empty".to_string(),
        ));
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(AppError::BadRequest(format!(
            "Server name must be at most {MAX_NAME_CHARS} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(AppError::BadRequest(
            "Server name must not contain control characters".to_string(),
        ));
    }
    Ok(name.to_string())
}

fn validate_memory(
    requested: Option<u64>,
    resources: &ResourceLimits,
    host_memory_bytes: u64,
) -> Result<u64, AppError> {
    let memory_mb = requested.unwrap_or(resources.default_memory_mb);

    let min_mb = resources.min_memory_mb.max(DOCKER_MIN_MEMORY_MB);
    if memory_mb < min_mb {
        return Err(AppError::BadRequest(format!(
            "Memory limit ({memory_mb} MB) is below the minimum of {min_mb} MB"
        )));
    }

    // Saturating: a host with no more RAM than the reserve yields 0 and rejects every request.
    let max_mb = (host_memory_bytes / BYTES_PER_MIB).saturating_sub(HOST_MEMORY_RESERVE_MB);
    if memory_mb > max_mb {
        return Err(AppError::BadRequest(format!(
            "Memory limit ({memory_mb} MB) exceeds the maximum of {max_mb} MB available on the Docker host"
        )));
    }

    Ok(memory_mb)
}

fn validate_cpu_shares(
    requested: Option<u32>,
    resources: &ResourceLimits,
) -> Result<u32, AppError> {
    let cpu_shares = requested.unwrap_or(resources.cpu_shares);
    if !(MIN_CPU_SHARES..=MAX_CPU_SHARES).contains(&cpu_shares) {
        return Err(AppError::BadRequest(format!(
            "CPU shares must be between {MIN_CPU_SHARES} and {MAX_CPU_SHARES}"
        )));
    }
    Ok(cpu_shares)
}

/// The only value that accepts an agreement variable (the spelling images such as itzg/minecraft-server expect).
const AGREEMENT_ACCEPTED: &str = "TRUE";

fn validate_environment(
    user_env: Option<&HashMap<String, String>>,
    template: &GameTemplate,
) -> Result<HashMap<String, String>, AppError> {
    let mut merged: HashMap<String, String> = template
        .environment
        .iter()
        .map(|(key, var)| (key.clone(), var.default.clone()))
        .collect();

    if let Some(user_env) = user_env {
        if user_env.len() > MAX_ENV_VARS {
            return Err(AppError::BadRequest(format!(
                "Too many environment variables (maximum {MAX_ENV_VARS})"
            )));
        }

        // Sorted so the first reported error is stable across requests.
        let sorted_user_env: BTreeMap<&String, &String> = user_env.iter().collect();
        for (key, value) in sorted_user_env {
            validate_env_entry(key, value, template)?;
            merged.insert(key.clone(), value.clone());
        }
    }

    let sorted_template_env: BTreeMap<&String, _> = template.environment.iter().collect();
    for (&key, var) in &sorted_template_env {
        let Some(agreement_url) = &var.agreement_url else {
            continue;
        };
        // Only the user's own answer counts: a template default must never accept an agreement for them.
        let accepted = user_env
            .and_then(|env| env.get(key))
            .is_some_and(|value| value == AGREEMENT_ACCEPTED);
        if !accepted {
            return Err(AppError::BadRequest(format!(
                "Environment variable '{key}' records acceptance of a third-party agreement: read {} and send \
                 {AGREEMENT_ACCEPTED} to accept it",
                agreement_url.as_str()
            )));
        }
        merged.insert(key.clone(), AGREEMENT_ACCEPTED.to_owned());
    }

    for (&key, var) in &sorted_template_env {
        let is_blank = merged.get(key).is_none_or(|value| value.trim().is_empty());
        if var.required && is_blank {
            return Err(AppError::BadRequest(format!(
                "Environment variable '{key}' is required by the template"
            )));
        }
    }

    for (&key, var) in &sorted_template_env {
        let Some(min_length) = var.min_length else {
            continue;
        };
        let value = merged.get(key).map_or("", String::as_str);
        // Counted in characters, as the game counts them; the value itself is never echoed.
        if !value.is_empty() && value.chars().count() < usize::from(min_length.get()) {
            return Err(AppError::BadRequest(format!(
                "Environment variable '{key}' must be at least {} characters long",
                min_length.get()
            )));
        }
    }

    Ok(merged)
}

fn validate_env_entry(key: &str, value: &str, template: &GameTemplate) -> Result<(), AppError> {
    // Checked first so an unvalidated, attacker-controlled key is never echoed in a response.
    if !is_valid_env_key(key) {
        return Err(AppError::BadRequest(
            "Invalid environment variable name: use letters, digits and underscores, not starting with a digit"
                .to_string(),
        ));
    }
    if RESERVED_ENV_PREFIXES
        .iter()
        .any(|prefix| key.starts_with(prefix))
    {
        return Err(AppError::BadRequest(format!(
            "Environment variable '{key}' is reserved by Furnarius"
        )));
    }
    if !template.environment.contains_key(key) {
        return Err(AppError::BadRequest(format!(
            "Environment variable '{key}' is not defined by template '{}'",
            template.id
        )));
    }
    // Values are never echoed: they may be passwords.
    if value.len() > MAX_ENV_VALUE_LEN {
        return Err(AppError::BadRequest(format!(
            "Value of environment variable '{key}' is too long (maximum {MAX_ENV_VALUE_LEN} bytes)"
        )));
    }
    // `execve` takes NUL-terminated strings, so such a value cannot reach the container.
    if value.contains('\0') {
        return Err(AppError::BadRequest(format!(
            "Value of environment variable '{key}' must not contain NUL characters"
        )));
    }
    Ok(())
}

/// Matches `^[A-Za-z_][A-Za-z0-9_]*$` within `MAX_ENV_KEY_LEN` bytes.
fn is_valid_env_key(key: &str) -> bool {
    if key.len() > MAX_ENV_KEY_LEN {
        return false;
    }
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::templates::model::EnvVariable;

    const HOST_8_GIB: u64 = 8 * 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;
    // Distinctive value used to prove env values are never echoed in error messages.
    const SECRET: &str = "s3cr3t-P4ssw0rd-DO-NOT-ECHO";

    const N1: &str = "Server name must not be empty";
    const N2: &str = "Server name must be at most 64 characters";
    const N3: &str = "Server name must not contain control characters";
    const M2_SUFFIX: &str = "MB available on the Docker host";
    const C1: &str = "CPU shares must be between 2 and 262144";
    const E1: &str = "Too many environment variables (maximum 64)";
    const E2: &str = "Invalid environment variable name: use letters, digits and underscores, not starting with a digit";

    const BASE_TEMPLATE_YAML: &str = r#"
id: test-game
name: Test Game
description: Template used by validation tests
images:
  amd64: example/test-game:1.0
ports:
  - port: 2456
    protocol: udp
    description: Game port
environment:
  SERVER_NAME:
    default: "x"
    description: Server name shown in the browser
    required: true
  OPTIONAL_VAR:
    default: ""
    description: Optional setting
    required: false
resources:
  min_memory_mb: 1024
  default_memory_mb: 2048
  cpu_shares: 1024
"#;

    fn base_template() -> GameTemplate {
        GameTemplate::from_yaml(BASE_TEMPLATE_YAML).unwrap()
    }

    fn env_var(default: &str, required: bool) -> EnvVariable {
        EnvVariable {
            default: default.to_string(),
            description: "test variable".to_string(),
            required,
            min_length: None,
            secret: false,
            agreement_url: None,
        }
    }

    fn request() -> CreateServerRequest {
        CreateServerRequest {
            name: "My server".to_string(),
            template_id: "test-game".to_string(),
            port: None,
            memory_mb: None,
            cpu_shares: None,
            environment: None,
        }
    }

    fn request_with_env(entries: &[(&str, &str)]) -> CreateServerRequest {
        CreateServerRequest {
            environment: Some(
                entries
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            ),
            ..request()
        }
    }

    fn with_memory(memory_mb: u64) -> CreateServerRequest {
        CreateServerRequest {
            memory_mb: Some(memory_mb),
            ..request()
        }
    }

    fn with_cpu(cpu_shares: u32) -> CreateServerRequest {
        CreateServerRequest {
            cpu_shares: Some(cpu_shares),
            ..request()
        }
    }

    fn with_name(name: &str) -> CreateServerRequest {
        CreateServerRequest {
            name: name.to_string(),
            ..request()
        }
    }

    fn validate(request: &CreateServerRequest) -> Result<ValidatedServerRequest, AppError> {
        validate_create_request(request, &base_template(), HOST_8_GIB)
    }

    /// Returns the message of a `BadRequest`, failing the test for any other outcome.
    fn bad_request(result: Result<ValidatedServerRequest, AppError>) -> String {
        match result {
            Err(AppError::BadRequest(message)) => message,
            other => panic!("expected AppError::BadRequest, got {other:?}"),
        }
    }

    fn assert_bad_request(result: Result<ValidatedServerRequest, AppError>, expected: &str) {
        let message = bad_request(result);
        assert!(
            message.contains(expected),
            "message {message:?} does not contain {expected:?}"
        );
    }

    fn assert_memory_above_max(result: Result<ValidatedServerRequest, AppError>, max_mb: u64) {
        assert_bad_request(
            result,
            &format!("exceeds the maximum of {max_mb} {M2_SUFFIX}"),
        );
    }

    // ---------- Happy path ----------

    #[test]
    fn defaults_come_from_the_template() {
        let validated = validate(&with_name("  My server  ")).unwrap();

        let expected_env = HashMap::from([
            ("SERVER_NAME".to_string(), "x".to_string()),
            ("OPTIONAL_VAR".to_string(), String::new()),
        ]);
        assert_eq!(
            validated,
            ValidatedServerRequest {
                name: "My server".to_string(),
                memory_mb: 2048,
                cpu_shares: 1024,
                environment: expected_env,
            }
        );
    }

    #[test]
    fn valid_user_overrides_replace_template_defaults() {
        let request = CreateServerRequest {
            memory_mb: Some(4096),
            cpu_shares: Some(512),
            ..request_with_env(&[("SERVER_NAME", "Custom")])
        };

        let validated = validate(&request).unwrap();
        assert_eq!(validated.memory_mb, 4096);
        assert_eq!(validated.cpu_shares, 512);
        assert_eq!(
            validated.environment,
            HashMap::from([
                ("SERVER_NAME".to_string(), "Custom".to_string()),
                ("OPTIONAL_VAR".to_string(), String::new()),
            ])
        );
    }

    // ---------- Name ----------

    #[test]
    fn empty_or_blank_name_is_rejected() {
        assert_bad_request(validate(&with_name("")), N1);
        assert_bad_request(validate(&with_name("   ")), N1);
    }

    #[test]
    fn name_is_trimmed() {
        assert_eq!(validate(&with_name("  ok  ")).unwrap().name, "ok");
    }

    #[test]
    fn name_length_is_capped_at_64_characters() {
        let max = "a".repeat(64);
        assert_eq!(validate(&with_name(&max)).unwrap().name, max);
        assert_bad_request(validate(&with_name(&"a".repeat(65))), N2);
    }

    #[test]
    fn name_length_counts_characters_not_bytes() {
        let name = "ñ".repeat(64);
        assert_eq!(name.len(), 128);
        assert_eq!(validate(&with_name(&name)).unwrap().name, name);
    }

    #[test]
    fn name_with_control_characters_is_rejected() {
        assert_bad_request(validate(&with_name("bad\nname")), N3);
        assert_bad_request(validate(&with_name("bad\u{0}name")), N3);
    }

    // ---------- Memory ----------

    #[test]
    fn memory_below_template_minimum_is_rejected() {
        assert_eq!(
            bad_request(validate(&with_memory(1023))),
            "Memory limit (1023 MB) is below the minimum of 1024 MB"
        );
        assert_eq!(validate(&with_memory(1024)).unwrap().memory_mb, 1024);
    }

    // Docker's 6 MiB floor applies even when the template allows less.
    #[test]
    fn memory_below_docker_floor_is_rejected() {
        let mut template = base_template();
        template.resources.min_memory_mb = 0;

        assert_bad_request(
            validate_create_request(&with_memory(5), &template, HOST_8_GIB),
            "Memory limit (5 MB) is below the minimum of 6 MB",
        );
        let validated = validate_create_request(&with_memory(6), &template, HOST_8_GIB).unwrap();
        assert_eq!(validated.memory_mb, 6);
    }

    // 8 GiB host minus the 512 MiB reserve = 7680 MB.
    #[test]
    fn memory_is_capped_by_host_ram_minus_reserve() {
        assert_eq!(validate(&with_memory(7680)).unwrap().memory_mb, 7680);
        assert_eq!(
            bad_request(validate(&with_memory(7681))),
            "Memory limit (7681 MB) exceeds the maximum of 7680 MB available on the Docker host"
        );
    }

    // Regression: values that overflowed `memory_mb * 1024 * 1024` or
    // wrapped negative through `as i64` are rejected without panicking.
    #[test]
    fn overflowing_memory_values_are_rejected_without_panic() {
        for memory_mb in [u64::MAX, u64::MAX / (1024 * 1024) + 1, 8_796_093_022_208] {
            assert_memory_above_max(validate(&with_memory(memory_mb)), 7680);
        }
    }

    #[test]
    fn template_default_memory_above_host_max_is_rejected() {
        let mut template = base_template();
        template.resources.default_memory_mb = 16384;

        assert_memory_above_max(
            validate_create_request(&request(), &template, HOST_8_GIB),
            7680,
        );
    }

    #[test]
    fn host_memory_is_floored_to_whole_mebibytes() {
        let host = HOST_8_GIB + 1000;
        let ok = validate_create_request(&with_memory(7680), &base_template(), host).unwrap();
        assert_eq!(ok.memory_mb, 7680);
        assert_memory_above_max(
            validate_create_request(&with_memory(7681), &base_template(), host),
            7680,
        );
    }

    // Regression: a host at or below the reserve rejects everything, without underflow.
    #[test]
    fn host_memory_at_or_below_reserve_rejects_every_request() {
        for host in [512 * MIB, 512 * MIB - 1, MIB, 0] {
            for request in [request(), with_memory(1024), with_memory(u64::MAX)] {
                assert_memory_above_max(
                    validate_create_request(&request, &base_template(), host),
                    0,
                );
            }
        }
    }

    #[test]
    fn huge_host_memory_does_not_overflow() {
        let ok = validate_create_request(&with_memory(2048), &base_template(), u64::MAX).unwrap();
        assert_eq!(ok.memory_mb, 2048);

        let message = bad_request(validate_create_request(
            &with_memory(u64::MAX),
            &base_template(),
            u64::MAX,
        ));
        assert!(
            message.contains(M2_SUFFIX),
            "unexpected message {message:?}"
        );
    }

    // 1024 MB meets the template minimum but exceeds the 512 MB host maximum.
    #[test]
    fn memory_min_check_runs_before_host_max_check() {
        assert_memory_above_max(
            validate_create_request(&with_memory(1024), &base_template(), 1024 * MIB),
            512,
        );
    }

    // ---------- CPU shares ----------

    #[test]
    fn cpu_shares_out_of_range_are_rejected() {
        for cpu_shares in [0, 1, 262_145, u32::MAX] {
            assert_bad_request(validate(&with_cpu(cpu_shares)), C1);
        }
    }

    #[test]
    fn cpu_shares_bounds_are_accepted() {
        assert_eq!(validate(&with_cpu(2)).unwrap().cpu_shares, 2);
        assert_eq!(validate(&with_cpu(262_144)).unwrap().cpu_shares, 262_144);
    }

    #[test]
    fn template_default_cpu_shares_zero_is_rejected() {
        let mut template = base_template();
        template.resources.cpu_shares = 0;

        assert_bad_request(
            validate_create_request(&request(), &template, HOST_8_GIB),
            C1,
        );
    }

    // ---------- Environment ----------

    fn template_declaring(count: usize) -> GameTemplate {
        let mut template = base_template();
        template.environment = (0..count)
            .map(|i| (format!("VAR_{i:03}"), env_var("", false)))
            .collect();
        template
    }

    fn user_env(count: usize) -> CreateServerRequest {
        CreateServerRequest {
            environment: Some(
                (0..count)
                    .map(|i| (format!("VAR_{i:03}"), "value".to_string()))
                    .collect(),
            ),
            ..request()
        }
    }

    #[test]
    fn more_than_64_environment_variables_are_rejected() {
        let template = template_declaring(65);
        assert_bad_request(
            validate_create_request(&user_env(65), &template, HOST_8_GIB),
            E1,
        );

        let validated = validate_create_request(&user_env(64), &template, HOST_8_GIB).unwrap();
        assert_eq!(validated.environment.len(), 65);
        assert_eq!(validated.environment["VAR_063"], "value");
        assert_eq!(validated.environment["VAR_064"], "");
    }

    // Unvalidated keys are attacker-controlled, so they must never be echoed.
    #[test]
    fn malformed_environment_keys_are_rejected_without_echo() {
        let long_key = "A".repeat(129);
        for key in ["", "A=B", "A\u{0}B", "1ABC", "MY-VAR", long_key.as_str()] {
            let message = bad_request(validate(&request_with_env(&[(key, "value")])));
            assert_eq!(message, E2, "key {key:?}");
            if !key.is_empty() {
                assert!(!message.contains(key), "key {key:?} echoed in {message:?}");
            }
        }
    }

    // Regression: the daemon injects FEX_TSO_ENABLED, so users must not override it,
    // even when a template (wrongly) declares it.
    #[test]
    fn fex_tso_enabled_is_reserved() {
        let expected = "Environment variable 'FEX_TSO_ENABLED' is reserved by Furnarius";
        let request = request_with_env(&[("FEX_TSO_ENABLED", SECRET)]);

        let message = bad_request(validate(&request));
        assert!(message.contains(expected), "unexpected message {message:?}");
        assert!(!message.contains(SECRET));

        let mut declaring = base_template();
        declaring
            .environment
            .insert("FEX_TSO_ENABLED".to_string(), env_var("1", false));
        assert_bad_request(
            validate_create_request(&request, &declaring, HOST_8_GIB),
            expected,
        );
    }

    // Env names are case-sensitive on Linux, so only the exact prefixes are reserved.
    #[test]
    fn reserved_prefixes_are_case_sensitive() {
        assert_bad_request(
            validate(&request_with_env(&[("FURNARIUS_ANYTHING", "1")])),
            "Environment variable 'FURNARIUS_ANYTHING' is reserved by Furnarius",
        );

        let message = bad_request(validate(&request_with_env(&[("fex_tso_enabled", "1")])));
        assert!(!message.contains("is reserved by Furnarius"), "{message:?}");
        assert!(
            message.contains("Environment variable 'fex_tso_enabled' is not defined by template"),
            "{message:?}"
        );
    }

    // Template allowlist: blocks loader variables such as LD_PRELOAD.
    #[test]
    fn undeclared_environment_key_is_rejected() {
        let message = bad_request(validate(&request_with_env(&[("LD_PRELOAD", SECRET)])));
        assert_eq!(
            message,
            "Environment variable 'LD_PRELOAD' is not defined by template 'test-game'"
        );
        assert!(!message.contains(SECRET));
    }

    #[test]
    fn environment_value_length_is_capped_at_4096_bytes() {
        let max = "v".repeat(4096);
        let validated = validate(&request_with_env(&[("SERVER_NAME", &max)])).unwrap();
        assert_eq!(validated.environment["SERVER_NAME"], max);

        assert_bad_request(
            validate(&request_with_env(&[("SERVER_NAME", &"v".repeat(4097))])),
            "Value of environment variable 'SERVER_NAME' is too long (maximum 4096 bytes)",
        );
    }

    #[test]
    fn environment_value_with_nul_is_rejected() {
        assert_bad_request(
            validate(&request_with_env(&[("SERVER_NAME", "a\u{0}b")])),
            "Value of environment variable 'SERVER_NAME' must not contain NUL characters",
        );
    }

    // Values may be passwords, so they must never be echoed.
    #[test]
    fn rejected_environment_values_are_not_echoed() {
        let too_long = SECRET.repeat(4096 / SECRET.len() + 1);
        let with_nul = format!("{SECRET}\u{0}");
        for value in [too_long.as_str(), with_nul.as_str()] {
            let message = bad_request(validate(&request_with_env(&[("SERVER_NAME", value)])));
            assert!(!message.contains(SECRET), "value echoed in {message:?}");
        }
    }

    #[test]
    fn required_variables_must_not_be_blank() {
        let expected = "Environment variable 'SERVER_NAME' is required by the template";
        assert_bad_request(
            validate(&request_with_env(&[("SERVER_NAME", "")])),
            expected,
        );
        assert_bad_request(
            validate(&request_with_env(&[("SERVER_NAME", "   ")])),
            expected,
        );

        let mut blank_default = base_template();
        blank_default
            .environment
            .insert("SERVER_NAME".to_string(), env_var("", true));
        assert_bad_request(
            validate_create_request(&request(), &blank_default, HOST_8_GIB),
            expected,
        );

        let validated = validate(&request_with_env(&[("OPTIONAL_VAR", "")])).unwrap();
        assert_eq!(validated.environment["OPTIONAL_VAR"], "");
    }

    #[test]
    fn first_environment_error_is_deterministic() {
        let entries = [
            ("UNDECLARED_A", "value"),
            ("UNDECLARED_B", "value"),
            ("UNDECLARED_C", "value"),
            ("UNDECLARED_D", "value"),
            ("UNDECLARED_E", "value"),
            ("UNDECLARED_F", "value"),
            ("UNDECLARED_G", "value"),
            ("UNDECLARED_H", "value"),
        ];
        let first = bad_request(validate(&request_with_env(&entries)));
        // Each fresh HashMap gets a new random hasher seed, so its iteration order varies.
        for _ in 0..32 {
            assert_eq!(bad_request(validate(&request_with_env(&entries))), first);
        }
    }

    const CURRENT: ServerResources = ServerResources {
        memory_mb: 3000,
        cpu_shares: 1024,
    };

    fn update(
        memory_mb: Option<u64>,
        cpu_shares: Option<u32>,
        host_memory_bytes: Option<u64>,
    ) -> Result<ServerResources, AppError> {
        validate_resource_update(
            &UpdateResourcesRequest {
                memory_mb,
                cpu_shares,
            },
            &base_template(),
            CURRENT,
            host_memory_bytes,
        )
    }

    fn assert_update_rejected(result: Result<ServerResources, AppError>, expected: &str) {
        match result {
            Err(AppError::BadRequest(message)) => assert!(
                message.contains(expected),
                "message {message:?} does not contain {expected:?}"
            ),
            other => panic!("expected AppError::BadRequest, got {other:?}"),
        }
    }

    #[test]
    fn update_without_fields_is_rejected() {
        assert_update_rejected(update(None, None, Some(HOST_8_GIB)), "Nothing to update");
    }

    #[test]
    fn update_of_only_cpu_keeps_the_current_memory_and_needs_no_host_memory() {
        let resources = update(None, Some(512), None).unwrap();
        assert_eq!(
            resources,
            ServerResources {
                memory_mb: 3000,
                cpu_shares: 512
            }
        );
    }

    #[test]
    fn update_memory_below_the_template_minimum_is_rejected() {
        assert_update_rejected(
            update(Some(1023), None, Some(HOST_8_GIB)),
            "is below the minimum of 1024 MB",
        );
    }

    #[test]
    fn update_memory_above_the_host_ceiling_is_rejected() {
        assert_update_rejected(
            update(Some(7681), None, Some(HOST_8_GIB)),
            &format!("exceeds the maximum of 7680 {M2_SUFFIX}"),
        );
        assert_eq!(
            update(Some(7680), None, Some(HOST_8_GIB))
                .unwrap()
                .memory_mb,
            7680
        );
    }

    #[test]
    fn update_cpu_shares_are_bounded_like_deploy() {
        for invalid in [1, 262_145] {
            assert_update_rejected(update(None, Some(invalid), None), C1);
        }
        for valid in [2, 262_144] {
            assert_eq!(update(None, Some(valid), None).unwrap().cpu_shares, valid);
        }
    }

    #[test]
    fn update_memory_without_host_memory_is_an_internal_error() {
        assert!(matches!(
            update(Some(2048), None, None),
            Err(AppError::Internal(_))
        ));
    }

    /// The base template plus a variable the user must fill in with at least five characters.
    fn template_with_password(required: bool) -> GameTemplate {
        let mut template = base_template();
        template.environment.insert(
            "PASSWORD".to_string(),
            EnvVariable {
                min_length: Some(crate::templates::model::EnvMinLength::try_from(5).unwrap()),
                secret: true,
                ..env_var("", required)
            },
        );
        template
    }

    fn validate_password(
        template: &GameTemplate,
        value: Option<&str>,
    ) -> Result<ValidatedServerRequest, AppError> {
        let entries: Vec<(&str, &str)> = value.map(|v| ("PASSWORD", v)).into_iter().collect();
        validate_create_request(&request_with_env(&entries), template, HOST_8_GIB)
    }

    #[test]
    fn required_variable_without_default_must_be_supplied() {
        assert_bad_request(
            validate_password(&template_with_password(true), None),
            "Environment variable 'PASSWORD' is required by the template",
        );
    }

    #[test]
    fn value_shorter_than_min_length_is_rejected_without_echoing_it() {
        let template = template_with_password(true);
        let message = bad_request(validate_password(&template, Some("abcd")));
        assert!(
            message.contains("'PASSWORD' must be at least 5 characters long"),
            "{message}"
        );
        assert!(!message.contains("abcd"), "value echoed in {message:?}");

        let validated = validate_password(&template, Some("abcde")).unwrap();
        assert_eq!(validated.environment["PASSWORD"], "abcde");
    }

    #[test]
    fn min_length_counts_characters_not_bytes() {
        let template = template_with_password(true);
        assert!(validate_password(&template, Some("ñññññ")).is_ok());
        assert_bad_request(
            validate_password(&template, Some("ññññ")),
            "must be at least 5 characters long",
        );
    }

    #[test]
    fn optional_variable_with_min_length_may_be_left_empty() {
        let validated = validate_password(&template_with_password(false), None).unwrap();
        assert_eq!(validated.environment["PASSWORD"], "");
    }

    const EULA_URL: &str = "https://www.minecraft.net/en-us/eula";

    /// The base template plus an agreement variable whose template default would accept it, to prove that a
    /// default never counts as the user's acceptance.
    fn template_with_agreement() -> GameTemplate {
        let mut template = base_template();
        template.environment.insert(
            "EULA".to_string(),
            EnvVariable {
                agreement_url: Some(
                    crate::templates::model::AgreementUrl::try_from(EULA_URL.to_string()).unwrap(),
                ),
                ..env_var("TRUE", true)
            },
        );
        template
    }

    #[test]
    fn an_agreement_is_never_accepted_by_the_template_default() {
        let message = bad_request(validate_create_request(
            &request(),
            &template_with_agreement(),
            HOST_8_GIB,
        ));
        assert!(message.contains("'EULA'"), "{message}");
        assert!(message.contains(EULA_URL), "{message}");
    }

    #[test]
    fn an_agreement_is_accepted_only_with_an_explicit_true() {
        let template = template_with_agreement();
        for refused in ["", "FALSE", "true", "yes", " TRUE"] {
            let result = validate_create_request(
                &request_with_env(&[("EULA", refused)]),
                &template,
                HOST_8_GIB,
            );
            assert!(
                bad_request(result).contains("third-party agreement"),
                "{refused:?} was accepted"
            );
        }

        let validated = validate_create_request(
            &request_with_env(&[("EULA", "TRUE")]),
            &template,
            HOST_8_GIB,
        )
        .unwrap();
        assert_eq!(validated.environment["EULA"], "TRUE");
    }

    #[test]
    fn the_shipped_minecraft_template_requires_explicit_eula_acceptance() {
        let template =
            GameTemplate::from_yaml(include_str!("../../templates/minecraft-paper.yaml")).unwrap();
        let eula = &template.environment["EULA"];
        assert_eq!(eula.default, "", "the EULA must not be pre-accepted");
        assert!(eula.required);
        assert_eq!(
            eula.agreement_url
                .as_ref()
                .map(crate::templates::model::AgreementUrl::as_str),
            Some(EULA_URL)
        );
        let message = bad_request(validate_create_request(
            &CreateServerRequest {
                template_id: template.id.clone(),
                ..request()
            },
            &template,
            HOST_8_GIB,
        ));
        assert!(message.contains("'EULA'"), "{message}");
    }
}
