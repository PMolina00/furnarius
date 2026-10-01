use serde::{Deserialize, Serialize};

/// Represents supported host CPU architectures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostArch {
    X86_64,
    Aarch64,
    Other,
}

impl HostArch {
    /// Detects the CPU architecture of the compiled host environment.
    /// Strictly avoids spawning shell processes (no `uname` command executions).
    pub fn current() -> Self {
        match std::env::consts::ARCH {
            "x86_64" => HostArch::X86_64,
            "aarch64" => HostArch::Aarch64,
            _ => HostArch::Other,
        }
    }

    /// Determines if an emulated execution layer (e.g. FEX-Emu / Box64)
    /// is required to run target x86_64 binaries.
    pub fn requires_x86_emulation(&self) -> bool {
        matches!(self, HostArch::Aarch64)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            HostArch::X86_64 => "x86_64",
            HostArch::Aarch64 => "aarch64",
            HostArch::Other => "unknown",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arch_detection() {
        let arch = HostArch::current();
        assert!(!arch.as_str().is_empty());
    }

    #[test]
    fn test_emulation_flags() {
        assert!(HostArch::Aarch64.requires_x86_emulation());
        assert!(!HostArch::X86_64.requires_x86_emulation());
        assert_eq!(HostArch::X86_64.as_str(), "x86_64");
        assert_eq!(HostArch::Aarch64.as_str(), "aarch64");
    }
}
