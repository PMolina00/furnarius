use serde::{Deserialize, Serialize};

/// Seconds Docker waits after SIGTERM before killing the container. Bounded so a template can neither skip the
/// graceful stop (a world save would be cut) nor block a stop request for minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct StopTimeout(u16);

impl StopTimeout {
    pub const MIN: u16 = 1;
    pub const MAX: u16 = 300;
    pub const DEFAULT: u16 = 15;

    pub const fn get(self) -> u16 {
        self.0
    }
}

impl Default for StopTimeout {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl TryFrom<u16> for StopTimeout {
    type Error = String;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        if (Self::MIN..=Self::MAX).contains(&value) {
            Ok(Self(value))
        } else {
            Err(format!(
                "stop_timeout_secs must be between {} and {}, got {value}",
                Self::MIN,
                Self::MAX
            ))
        }
    }
}

impl From<StopTimeout> for u16 {
    fn from(timeout: StopTimeout) -> Self {
        timeout.0
    }
}

/// Minimum length, in characters, a template requires of an environment variable value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct EnvMinLength(u16);

impl EnvMinLength {
    pub const MIN: u16 = 1;
    pub const MAX: u16 = 256;

    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for EnvMinLength {
    type Error = String;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        if (Self::MIN..=Self::MAX).contains(&value) {
            Ok(Self(value))
        } else {
            Err(format!(
                "min_length must be between {} and {}, got {value}",
                Self::MIN,
                Self::MAX
            ))
        }
    }
}

impl From<EnvMinLength> for u16 {
    fn from(length: EnvMinLength) -> Self {
        length.0
    }
}

/// HTTPS link to a third-party agreement (such as a game EULA) that the user must accept explicitly.
/// Restricted to `https://` without whitespace or control characters because the UI renders it as a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgreementUrl(String);

impl AgreementUrl {
    pub const MAX_LEN: usize = 2048;

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for AgreementUrl {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let has_host = value
            .strip_prefix("https://")
            .is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'));
        let clean = !value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>'));
        if has_host && clean && value.len() <= Self::MAX_LEN {
            Ok(Self(value))
        } else {
            Err(format!(
                "agreement_url must be an https:// URL of at most {} bytes without spaces or quotes",
                Self::MAX_LEN
            ))
        }
    }
}

impl From<AgreementUrl> for String {
    fn from(url: AgreementUrl) -> Self {
        url.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_timeout_accepts_only_its_bounds() {
        assert_eq!(StopTimeout::try_from(1).map(StopTimeout::get), Ok(1));
        assert_eq!(StopTimeout::try_from(300).map(StopTimeout::get), Ok(300));
        for value in [0, 301] {
            let err = StopTimeout::try_from(value).unwrap_err();
            assert!(
                err.contains("stop_timeout_secs must be between 1 and 300"),
                "unexpected message for {value}: {err}"
            );
        }
        assert_eq!(StopTimeout::default().get(), 15);
    }

    #[test]
    fn agreement_url_accepts_only_plain_https_links() {
        let eula = "https://www.minecraft.net/en-us/eula";
        assert_eq!(
            AgreementUrl::try_from(eula.to_owned()).map(|url| url.as_str().to_owned()),
            Ok(eula.to_owned())
        );
        let too_long = format!("https://example.com/{}", "a".repeat(AgreementUrl::MAX_LEN));
        for invalid in [
            "http://example.com/eula",
            "javascript:alert(1)",
            "https://",
            "https:///path",
            "https://example.com/a b",
            "https://example.com/\"onmouseover=",
            "https://example.com/\n",
            too_long.as_str(),
        ] {
            let err = AgreementUrl::try_from(invalid.to_owned()).unwrap_err();
            assert!(err.contains("agreement_url"), "{invalid}: {err}");
        }
    }

    #[test]
    fn env_min_length_accepts_only_its_bounds() {
        assert_eq!(EnvMinLength::try_from(1).map(EnvMinLength::get), Ok(1));
        assert_eq!(EnvMinLength::try_from(256).map(EnvMinLength::get), Ok(256));
        for value in [0, 257] {
            let err = EnvMinLength::try_from(value).unwrap_err();
            assert!(
                err.contains("min_length must be between 1 and 256"),
                "unexpected message for {value}: {err}"
            );
        }
    }
}
