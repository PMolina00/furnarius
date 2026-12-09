//! Image reference parsing. Splitting on the last `:` is wrong for registries with a port
//! (`registry:5000/game`) and for digests (`game@sha256:…`), so the reference is parsed explicitly.

use crate::error::AppError;

/// An image reference split the way the Engine API's `POST /images/create` expects it: `repository` is the
/// registry host (with optional port) and path, and the version carries either a tag or a digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImageReference {
    pub repository: String,
    pub version: ImageVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ImageVersion {
    Tag(String),
    /// `algorithm:hex`, e.g. `sha256:…`; takes precedence over a tag when both are given, like Docker does.
    Digest(String),
}

impl ImageVersion {
    /// Value for the `tag` query parameter of `POST /images/create` (the API accepts a tag or a digest there).
    pub fn as_api_tag(&self) -> &str {
        match self {
            ImageVersion::Tag(value) | ImageVersion::Digest(value) => value,
        }
    }
}

/// Longest reference accepted (Docker's own limit for a name is 255, plus tag or digest).
const MAX_REFERENCE_LEN: usize = 512;
const MAX_TAG_LEN: usize = 128;
const MIN_DIGEST_HEX_LEN: usize = 32;
/// Characters of a reference echoed back in an error message.
const MAX_ECHOED_LEN: usize = 80;

/// Parses `[registry[:port]/]path[:tag][@algorithm:hex]`; a missing tag and digest means the `latest` tag.
pub(crate) fn parse_image_reference(reference: &str) -> Result<ImageReference, AppError> {
    let invalid = || {
        let shown: String = reference.chars().take(MAX_ECHOED_LEN).collect();
        let ellipsis = if shown.len() < reference.len() {
            "..."
        } else {
            ""
        };
        AppError::BadRequest(format!("Invalid image reference '{shown}{ellipsis}'"))
    };

    if reference.is_empty()
        || reference.len() > MAX_REFERENCE_LEN
        || reference
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(invalid());
    }

    let (name_and_tag, digest) = match reference.split_once('@') {
        Some((name, digest)) => (name, Some(digest)),
        None => (reference, None),
    };
    if digest.is_some_and(|digest| !is_valid_digest(digest)) {
        return Err(invalid());
    }

    // A `:` followed by a `/` belongs to a registry port, not to a tag.
    let (repository, tag) = match name_and_tag.rsplit_once(':') {
        Some((repository, tag)) if !tag.contains('/') => (repository, Some(tag)),
        _ => (name_and_tag, None),
    };
    if !is_valid_repository(repository) || tag.is_some_and(|tag| !is_valid_tag(tag)) {
        return Err(invalid());
    }

    let version = match (digest, tag) {
        (Some(digest), _) => ImageVersion::Digest(digest.to_string()),
        (None, Some(tag)) => ImageVersion::Tag(tag.to_string()),
        (None, None) => ImageVersion::Tag("latest".to_string()),
    };
    Ok(ImageReference {
        repository: repository.to_string(),
        version,
    })
}

fn is_valid_tag(tag: &str) -> bool {
    let mut chars = tag.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    first_ok
        && tag.len() <= MAX_TAG_LEN
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// `algorithm:hex` where the algorithm is lowercase alphanumeric words joined by single `.`, `+`, `_` or `-`.
fn is_valid_digest(digest: &str) -> bool {
    let Some((algorithm, hex)) = digest.split_once(':') else {
        return false;
    };
    let mut previous_was_separator = true;
    for c in algorithm.chars() {
        let is_separator = matches!(c, '.' | '+' | '_' | '-');
        if !(c.is_ascii_lowercase() || c.is_ascii_digit() || is_separator)
            || (is_separator && previous_was_separator)
        {
            return false;
        }
        previous_was_separator = is_separator;
    }
    !previous_was_separator
        && hex.len() >= MIN_DIGEST_HEX_LEN
        && hex.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
}

fn is_valid_repository(repository: &str) -> bool {
    let mut components = repository.split('/');
    let Some(first) = components.next() else {
        return false;
    };
    let rest: Vec<&str> = components.collect();
    let first_is_host =
        !rest.is_empty() && (first.contains('.') || first.contains(':') || first == "localhost");

    let first_ok = if first_is_host {
        is_valid_host(first)
    } else {
        is_valid_path_component(first)
    };
    first_ok && rest.into_iter().all(is_valid_path_component)
}

fn is_valid_host(host_and_port: &str) -> bool {
    let (host, port) = match host_and_port.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_and_port, None),
    };
    let port_ok = port.is_none_or(|port| {
        port.chars().all(|c| c.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0)
    });
    port_ok && host.split('.').all(is_valid_host_label)
}

/// `[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?`: no empty labels, so `a..b` and a leading `-` are rejected.
fn is_valid_host_label(label: &str) -> bool {
    let is_alphanumeric = |c: char| c.is_ascii_alphanumeric();
    let (Some(first), Some(last)) = (label.chars().next(), label.chars().next_back()) else {
        return false;
    };
    is_alphanumeric(first)
        && is_alphanumeric(last)
        && label.chars().all(|c| is_alphanumeric(c) || c == '-')
}

/// Docker's path component grammar `[a-z0-9]+((\.|_|__|-+)[a-z0-9]+)*`: lowercase alphanumeric runs joined by
/// exactly one separator (`.`, `_`, `__` or any number of `-`), never at the start or the end.
fn is_valid_path_component(component: &str) -> bool {
    let is_word_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let mut previous_was_word = false;
    let mut separator = String::new();
    for c in component.chars() {
        if is_word_char(c) {
            if !previous_was_word && !separator.is_empty() && !is_valid_separator(&separator) {
                return false;
            }
            separator.clear();
            previous_was_word = true;
        } else if matches!(c, '.' | '_' | '-') {
            if !previous_was_word && separator.is_empty() {
                // Leading separator.
                return false;
            }
            separator.push(c);
            previous_was_word = false;
        } else {
            return false;
        }
    }
    previous_was_word
}

fn is_valid_separator(separator: &str) -> bool {
    matches!(separator, "." | "_" | "__") || separator.chars().all(|c| c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn parsed(reference: &str) -> ImageReference {
        parse_image_reference(reference)
            .unwrap_or_else(|err| panic!("{reference} should parse: {err:?}"))
    }

    fn tag(value: &str) -> ImageVersion {
        ImageVersion::Tag(value.to_string())
    }

    #[test]
    fn plain_references_parse_with_tag_or_default_latest() {
        let minecraft = parsed("itzg/minecraft-server:java21");
        assert_eq!(minecraft.repository, "itzg/minecraft-server");
        assert_eq!(minecraft.version, tag("java21"));

        let nginx = parsed("nginx");
        assert_eq!(nginx.repository, "nginx");
        assert_eq!(nginx.version, tag("latest"));

        let valheim = parsed("ghcr.io/lloesche/valheim-server:latest");
        assert_eq!(valheim.repository, "ghcr.io/lloesche/valheim-server");
        assert_eq!(valheim.version, tag("latest"));
    }

    // Regression: the port of the registry used to be taken as the tag.
    #[test]
    fn registry_port_is_kept_in_the_repository() {
        let without_tag = parsed("registry.example.com:5000/team/game");
        assert_eq!(
            without_tag.repository,
            "registry.example.com:5000/team/game"
        );
        assert_eq!(without_tag.version, tag("latest"));

        let with_tag = parsed("localhost:5000/game:1.2.3");
        assert_eq!(with_tag.repository, "localhost:5000/game");
        assert_eq!(with_tag.version, tag("1.2.3"));
    }

    // Regression: `repo@sha256` used to be the repository and the hex the tag.
    #[test]
    fn digest_references_split_repository_and_digest() {
        let reference = parsed(&format!("ghcr.io/org/game@sha256:{HEX}"));
        let digest = format!("sha256:{HEX}");
        assert_eq!(reference.repository, "ghcr.io/org/game");
        assert_eq!(reference.version, ImageVersion::Digest(digest.clone()));
        assert_eq!(reference.version.as_api_tag(), digest);
    }

    #[test]
    fn digest_takes_precedence_over_tag() {
        let reference = parsed(&format!("registry:5000/org/game:1.0@sha256:{HEX}"));
        assert_eq!(reference.repository, "registry:5000/org/game");
        assert_eq!(
            reference.version,
            ImageVersion::Digest(format!("sha256:{HEX}"))
        );
    }

    #[test]
    fn invalid_references_are_bad_requests() {
        let long_tag = format!("repo:{}", "a".repeat(129));
        let long_reference = "a".repeat(513);
        let invalid = [
            "",
            " nginx",
            "ngi nx",
            "nginx:",
            "nginx:bad tag",
            "Upper/Case:1",
            "repo//double",
            "host:99999/game",
            "host:port/game",
            "repo@sha256:xyz",
            "repo@sha256:abc",
            "repo@:",
            "repo\u{0}x",
            long_tag.as_str(),
            long_reference.as_str(),
        ];
        for reference in invalid {
            assert!(
                matches!(
                    parse_image_reference(reference),
                    Err(AppError::BadRequest(_))
                ),
                "{reference:?} should be rejected"
            );
        }
    }

    // Regression: the old check accepted any run of `.`, `_` and `-`, including `a/../x` (a path-traversal shape).
    #[test]
    fn malformed_separators_and_host_labels_are_bad_requests() {
        for reference in [
            "a/../x",
            "-a/b",
            "a..b",
            "a-/b",
            "_a",
            "a___b",
            "a/b.",
            "-reg.io/x",
            "reg..io/x",
            "reg.-io/x",
            "reg.io-/x",
        ] {
            assert!(
                matches!(
                    parse_image_reference(reference),
                    Err(AppError::BadRequest(_))
                ),
                "{reference:?} should be rejected"
            );
        }
    }

    #[test]
    fn valid_separators_still_parse() {
        for reference in [
            "a__b/c",
            "a--b",
            "a.b_c",
            "my.reg:5000/a/b",
            "localhost/a",
            "reg-1.io/x",
        ] {
            parsed(reference);
        }
    }

    #[test]
    fn error_message_for_a_long_reference_is_bounded() {
        let Err(AppError::BadRequest(message)) = parse_image_reference(&"a".repeat(513)) else {
            panic!("expected BadRequest");
        };
        assert!(message.len() <= 120, "{} chars", message.len());
    }

    #[test]
    fn shipped_template_images_parse() {
        for image in [
            "itzg/minecraft-server:java25",
            "itzg/minecraft-server:java25@sha256:b660e538bf8b25ea4a2608d667fab21e11c381cba66c85477bb466191b90f620",
            "ghcr.io/lloesche/valheim-server:latest",
        ] {
            parsed(image);
        }
    }
}
