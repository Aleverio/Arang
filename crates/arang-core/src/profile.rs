//! Portable build profiles and resource budgets (PRD §10 / Phase 5).
//!
//! A profile is a host policy, not a crate feature: the full editor is always
//! the default, while constrained targets can select a smaller budget without
//! changing any API binding. The kernel consumes only the numbers here; it
//! does not read environment variables or depend on a frontend.

use crate::{Error, Result};

pub const PROFILE_ENV: &str = "ARANG_PROFILE";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildProfile {
    #[default]
    Full,
    Minimal,
    Lightweight,
    Embedded,
    Development,
}

impl BuildProfile {
    pub const ALL: [Self; 5] = [
        Self::Full,
        Self::Minimal,
        Self::Lightweight,
        Self::Embedded,
        Self::Development,
    ];

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "full" => Ok(Self::Full),
            "minimal" => Ok(Self::Minimal),
            "lightweight" | "light" => Ok(Self::Lightweight),
            "embedded" => Ok(Self::Embedded),
            "development" | "dev" => Ok(Self::Development),
            "" => Ok(Self::Full),
            other => Err(Error::invalid(format!(
                "unknown build profile: {other} (expected full, minimal, lightweight, embedded, development)"
            ))),
        }
    }

    /// Resolve an optional environment value. `None` and an empty value both
    /// keep the full editor experience.
    pub fn resolve(value: Option<&str>) -> Result<Self> {
        match value {
            Some(value) => Self::parse(value),
            None => Ok(Self::Full),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Minimal => "minimal",
            Self::Lightweight => "lightweight",
            Self::Embedded => "embedded",
            Self::Development => "development",
        }
    }

    /// Resource limits applied by the editor when this profile is selected.
    /// `usize::MAX` means "no kernel-imposed limit"; frontends may still apply
    /// their own display constraints.
    pub fn budget(self) -> ResourceBudget {
        match self {
            Self::Full | Self::Development => ResourceBudget {
                max_buffers: usize::MAX,
                history_limit: usize::MAX,
                max_line_bytes: usize::MAX,
                max_render_cols: u16::MAX,
            },
            Self::Minimal => ResourceBudget {
                max_buffers: 16,
                history_limit: 2_000,
                max_line_bytes: 1_048_576,
                max_render_cols: 200,
            },
            Self::Lightweight => ResourceBudget {
                max_buffers: 8,
                history_limit: 500,
                max_line_bytes: 262_144,
                max_render_cols: 120,
            },
            Self::Embedded => ResourceBudget {
                max_buffers: 2,
                history_limit: 100,
                max_line_bytes: 16_384,
                max_render_cols: 40,
            },
        }
    }

    /// Profiles that keep the complete editing workflow. Tooling can use this
    /// instead of comparing enum variants.
    pub fn is_full_featured(self) -> bool {
        matches!(self, Self::Full | Self::Development)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceBudget {
    /// Maximum number of open buffers; existing buffers are never evicted.
    pub max_buffers: usize,
    /// Per-buffer undo entries retained by the kernel.
    pub history_limit: usize,
    /// Advisory line-size ceiling for frontends and module authors.
    pub max_line_bytes: usize,
    /// Advisory render width for narrow/embedded displays.
    pub max_render_cols: u16,
}

impl Default for ResourceBudget {
    fn default() -> Self {
        BuildProfile::Full.budget()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_aliases_and_rejects_unknown_profiles() {
        assert_eq!(
            BuildProfile::parse("LIGHT").unwrap(),
            BuildProfile::Lightweight
        );
        assert_eq!(
            BuildProfile::parse(" dev ").unwrap(),
            BuildProfile::Development
        );
        assert_eq!(BuildProfile::resolve(None).unwrap(), BuildProfile::Full);
        assert_eq!(BuildProfile::resolve(Some("")).unwrap(), BuildProfile::Full);
        assert!(BuildProfile::parse("unknown").is_err());
    }

    #[test]
    fn constrained_profiles_have_smaller_budgets() {
        let full = BuildProfile::Full.budget();
        let light = BuildProfile::Lightweight.budget();
        let embedded = BuildProfile::Embedded.budget();
        assert_eq!(full.max_buffers, usize::MAX);
        assert!(light.max_buffers < full.max_buffers);
        assert!(embedded.max_buffers <= light.max_buffers);
        assert!(embedded.history_limit < light.history_limit);
        assert!(embedded.max_line_bytes < light.max_line_bytes);
        assert!(embedded.max_render_cols < light.max_render_cols);
    }

    #[test]
    fn every_profile_round_trips_through_its_name() {
        for profile in BuildProfile::ALL {
            assert_eq!(BuildProfile::parse(profile.name()).unwrap(), profile);
        }
    }
}
