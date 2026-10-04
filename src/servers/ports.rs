use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::error::AppError;
use crate::templates::model::GameTemplate;

/// Transport protocol of a published port; Docker's port keys use the lowercase name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortProtocol {
    Tcp,
    Udp,
}

impl PortProtocol {
    /// Case-insensitive "tcp" | "udp"; anything else is None.
    pub fn parse(value: &str) -> Option<Self> {
        if value.eq_ignore_ascii_case("tcp") {
            Some(Self::Tcp)
        } else if value.eq_ignore_ascii_case("udp") {
            Some(Self::Udp)
        } else {
            None
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }
}

/// One host port forwarded to one container port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedPort {
    pub host_port: u16,
    pub container_port: u16,
    pub protocol: PortProtocol,
}

/// Every port of a server: the user's host port for the template's primary port, plus all bindings in template order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortPlan {
    pub primary_host_port: u16,
    pub bindings: Vec<PublishedPort>,
}

/// Maps the requested host port (or the template default) onto every port the template declares (pure; no I/O).
///
/// The container side always keeps the template's numbers, because that is what the image listens on.
/// Additional ports are shifted by the same offset as the primary one, so relations such as
/// "query port = game port + 1" still hold on the host and two instances never claim each other's extras.
pub fn plan_port_bindings(
    requested_host_port: Option<u16>,
    template: &GameTemplate,
) -> Result<PortPlan, AppError> {
    let declared = declared_container_ports(template)?;

    let Some(&(primary_container_port, _)) = declared.first() else {
        return Err(AppError::BadRequest(format!(
            "Template '{}' does not declare any ports",
            template.id
        )));
    };

    let primary_host_port = requested_host_port.unwrap_or(primary_container_port);
    // `u16` already caps the upper bound at 65535; only 0 is out of range.
    if primary_host_port == 0 {
        return Err(port_out_of_range());
    }

    // Both operands fit in u16, so the difference always fits in i32.
    let offset = i32::from(primary_host_port) - i32::from(primary_container_port);
    let bindings = declared
        .iter()
        .map(|&(container_port, protocol)| {
            u16::try_from(i32::from(container_port) + offset)
                .ok()
                .filter(|&host_port| host_port != 0)
                .map(|host_port| PublishedPort {
                    host_port,
                    container_port,
                    protocol,
                })
                .ok_or_else(|| {
                    offset_out_of_range(
                        primary_host_port,
                        primary_container_port,
                        &declared,
                        template,
                    )
                })
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(PortPlan {
        primary_host_port,
        bindings,
    })
}

/// The template's `(container port, protocol)` pairs in declaration order, after checking that
/// every port is non-zero, every protocol is supported and no pair repeats. An empty template
/// passes here and is rejected by the caller.
fn declared_container_ports(template: &GameTemplate) -> Result<Vec<(u16, PortProtocol)>, AppError> {
    if template.ports.iter().any(|p| p.port == 0) {
        return Err(port_out_of_range());
    }

    let declared = template
        .ports
        .iter()
        .map(|p| {
            PortProtocol::parse(&p.protocol)
                .map(|protocol| (p.port, protocol))
                .ok_or_else(|| {
                    // The protocol comes from the template file, not from the caller, so echoing it is safe.
                    AppError::BadRequest(format!(
                        "Template '{}' declares an unsupported port protocol '{}'",
                        template.id, p.protocol
                    ))
                })
        })
        .collect::<Result<Vec<_>, _>>()?;

    // Docker keys ports by "port/protocol"; a repeated pair would silently overwrite the earlier one.
    let mut seen = BTreeSet::new();
    for &(port, protocol) in &declared {
        if !seen.insert((port, protocol)) {
            return Err(AppError::BadRequest(format!(
                "Template '{}' declares port {port}/{} more than once",
                template.id,
                protocol.as_str()
            )));
        }
    }

    Ok(declared)
}

fn port_out_of_range() -> AppError {
    AppError::BadRequest("Port must be between 1 and 65535".to_string())
}

/// Tells the caller which primary host ports keep every shifted port inside 1..=65535.
fn offset_out_of_range(
    primary_host_port: u16,
    primary_container_port: u16,
    declared: &[(u16, PortProtocol)],
    template: &GameTemplate,
) -> AppError {
    let lowest_container_port = declared
        .iter()
        .map(|&(port, _)| port)
        .min()
        .unwrap_or(primary_container_port);
    let highest_container_port = declared
        .iter()
        .map(|&(port, _)| port)
        .max()
        .unwrap_or(primary_container_port);
    let lowest_host_port = i32::from(primary_container_port) + 1 - i32::from(lowest_container_port);
    let highest_host_port =
        i32::from(primary_container_port) + i32::from(u16::MAX) - i32::from(highest_container_port);
    AppError::BadRequest(format!(
        "Port {primary_host_port} cannot be used with template '{}': its additional ports would fall outside 1-65535; choose a port between {lowest_host_port} and {highest_host_port}",
        template.id
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PORT_RANGE: &str = "Port must be between 1 and 65535";
    const NO_PORTS: &str = "Template 'test-game' does not declare any ports";
    const BAD_PROTOCOL: &str = "Template 'test-game' declares an unsupported port protocol";
    const OFFSET_SUFFIX: &str = "its additional ports would fall outside 1-65535";

    const MINECRAFT: &[(u16, &str)] = &[(25565, "tcp")];
    const VALHEIM: &[(u16, &str)] = &[(2456, "udp"), (2457, "udp")];
    // The primary port is the first one declared, not the lowest.
    const QUERY_BELOW_GAME: &[(u16, &str)] = &[(27015, "udp"), (27005, "udp")];

    /// A minimal template whose `ports` section lists the given `(port, protocol)` pairs in order.
    fn template_with_ports(ports: &[(u16, &str)]) -> GameTemplate {
        let mut yaml = String::from(
            "id: test-game\nname: Test Game\ndescription: Port planning tests\nimages:\n  amd64: example/test-game:1.0\nports:",
        );
        if ports.is_empty() {
            yaml.push_str(" []");
        }
        for (port, protocol) in ports {
            yaml.push_str(&format!(
                "\n  - port: {port}\n    protocol: \"{protocol}\"\n    description: test port"
            ));
        }
        GameTemplate::from_yaml(&yaml).unwrap()
    }

    fn pp(host_port: u16, container_port: u16, protocol: PortProtocol) -> PublishedPort {
        PublishedPort {
            host_port,
            container_port,
            protocol,
        }
    }

    fn plan(requested: Option<u16>, ports: &[(u16, &str)]) -> Result<PortPlan, AppError> {
        plan_port_bindings(requested, &template_with_ports(ports))
    }

    fn assert_plan(
        requested: Option<u16>,
        ports: &[(u16, &str)],
        primary_host_port: u16,
        bindings: &[PublishedPort],
    ) {
        assert_eq!(
            plan(requested, ports).unwrap(),
            PortPlan {
                primary_host_port,
                bindings: bindings.to_vec(),
            },
            "requested {requested:?} with template ports {ports:?}"
        );
    }

    /// Returns the message of a `BadRequest`, failing the test for any other outcome.
    fn bad_request(result: Result<PortPlan, AppError>) -> String {
        match result {
            Err(AppError::BadRequest(message)) => message,
            other => panic!("expected AppError::BadRequest, got {other:?}"),
        }
    }

    fn assert_contains(message: &str, expected: &str) {
        assert!(
            message.contains(expected),
            "message {message:?} does not contain {expected:?}"
        );
    }

    fn assert_bad_request(result: Result<PortPlan, AppError>, expected: &str) {
        assert_contains(&bad_request(result), expected);
    }

    // ---------- Mapping ----------

    #[test]
    fn default_host_port_is_the_primary_container_port() {
        assert_plan(
            None,
            MINECRAFT,
            25565,
            &[pp(25565, 25565, PortProtocol::Tcp)],
        );
    }

    // Regression: the requested port used to be published as the container port too.
    #[test]
    fn requested_port_is_only_the_host_side() {
        assert_plan(
            Some(30000),
            MINECRAFT,
            30000,
            &[pp(30000, 25565, PortProtocol::Tcp)],
        );
        assert_plan(Some(1), MINECRAFT, 1, &[pp(1, 25565, PortProtocol::Tcp)]);
        assert_plan(
            Some(65535),
            MINECRAFT,
            65535,
            &[pp(65535, 25565, PortProtocol::Tcp)],
        );
    }

    // Regression: only the first template port used to be published.
    #[test]
    fn every_template_port_is_published() {
        assert_plan(
            None,
            VALHEIM,
            2456,
            &[
                pp(2456, 2456, PortProtocol::Udp),
                pp(2457, 2457, PortProtocol::Udp),
            ],
        );
    }

    #[test]
    fn additional_ports_keep_the_primary_offset() {
        assert_plan(
            Some(2466),
            VALHEIM,
            2466,
            &[
                pp(2466, 2456, PortProtocol::Udp),
                pp(2467, 2457, PortProtocol::Udp),
            ],
        );
    }

    #[test]
    fn bindings_follow_template_order_when_primary_is_not_lowest() {
        assert_plan(
            Some(30000),
            QUERY_BELOW_GAME,
            30000,
            &[
                pp(30000, 27015, PortProtocol::Udp),
                pp(29990, 27005, PortProtocol::Udp),
            ],
        );
    }

    #[test]
    fn same_number_with_both_protocols_shares_the_host_number() {
        assert_plan(
            Some(28000),
            &[(27015, "tcp"), (27015, "udp")],
            28000,
            &[
                pp(28000, 27015, PortProtocol::Tcp),
                pp(28000, 27015, PortProtocol::Udp),
            ],
        );
    }

    // ---------- Rejections ----------

    #[test]
    fn requested_port_zero_is_rejected() {
        assert_bad_request(plan(Some(0), MINECRAFT), PORT_RANGE);
        assert_bad_request(plan(Some(0), VALHEIM), PORT_RANGE);
    }

    // Regression: a template without ports used to publish 25565/udp.
    #[test]
    fn template_without_ports_is_rejected_without_fallback() {
        assert_bad_request(plan(None, &[]), NO_PORTS);
        assert_bad_request(plan(Some(25565), &[]), NO_PORTS);
    }

    #[test]
    fn template_port_zero_is_rejected() {
        assert_bad_request(plan(None, &[(0, "udp")]), PORT_RANGE);
        assert_bad_request(plan(Some(2466), &[(2456, "udp"), (0, "udp")]), PORT_RANGE);
    }

    #[test]
    fn offset_pushing_extra_ports_above_65535_is_rejected() {
        let message = bad_request(plan(Some(65535), VALHEIM));
        assert_contains(
            &message,
            "Port 65535 cannot be used with template 'test-game'",
        );
        assert_contains(&message, OFFSET_SUFFIX);
        assert_contains(&message, "choose a port between 1 and 65534");

        assert_plan(
            Some(65534),
            VALHEIM,
            65534,
            &[
                pp(65534, 2456, PortProtocol::Udp),
                pp(65535, 2457, PortProtocol::Udp),
            ],
        );
    }

    #[test]
    fn offset_pushing_extra_ports_below_1_is_rejected() {
        let message = bad_request(plan(Some(10), QUERY_BELOW_GAME));
        assert_contains(&message, "Port 10 cannot be used with template 'test-game'");
        assert_contains(&message, OFFSET_SUFFIX);
        assert_contains(&message, "choose a port between 11 and 65535");

        assert_plan(
            Some(11),
            QUERY_BELOW_GAME,
            11,
            &[
                pp(11, 27015, PortProtocol::Udp),
                pp(1, 27005, PortProtocol::Udp),
            ],
        );
    }

    #[test]
    fn protocol_is_case_insensitive_and_normalised() {
        assert_plan(
            Some(28000),
            &[(27015, "TCP"), (27016, "Udp")],
            28000,
            &[
                pp(28000, 27015, PortProtocol::Tcp),
                pp(28001, 27016, PortProtocol::Udp),
            ],
        );
    }

    #[test]
    fn unsupported_protocol_is_rejected() {
        assert_bad_request(plan(None, &[(2456, "sctp")]), BAD_PROTOCOL);
        assert_bad_request(plan(None, &[(2456, "")]), BAD_PROTOCOL);
        assert_bad_request(plan(None, &[(2456, "udp"), (2457, "sctp")]), BAD_PROTOCOL);
    }

    #[test]
    fn duplicate_port_and_protocol_is_rejected() {
        assert_bad_request(
            plan(None, &[(2456, "udp"), (2456, "UDP")]),
            "Template 'test-game' declares port 2456/udp more than once",
        );
        assert_plan(
            None,
            &[(2456, "udp"), (2456, "tcp")],
            2456,
            &[
                pp(2456, 2456, PortProtocol::Udp),
                pp(2456, 2456, PortProtocol::Tcp),
            ],
        );
    }

    // ---------- Types ----------

    #[test]
    fn protocol_parse_and_as_str_round_trip() {
        for protocol in [PortProtocol::Tcp, PortProtocol::Udp] {
            assert_eq!(PortProtocol::parse(protocol.as_str()), Some(protocol));
        }
        assert_eq!(PortProtocol::Tcp.as_str(), "tcp");
        assert_eq!(PortProtocol::Udp.as_str(), "udp");
        assert_eq!(PortProtocol::parse("sctp"), None);
        assert_eq!(PortProtocol::parse(""), None);
        assert_eq!(PortProtocol::parse(" tcp"), None);
    }

    #[test]
    fn published_port_serializes_with_lowercase_protocol() {
        assert_eq!(
            serde_json::to_value(pp(2466, 2456, PortProtocol::Udp)).unwrap(),
            json!({"host_port": 2466, "container_port": 2456, "protocol": "udp"})
        );
    }
}
