//! Self-update via GitHub releases.

use anyhow::{bail, Context, Result};
use self_update::cargo_crate_version;
use semver::Version;

const REPO_OWNER: &str = "Aleverio";
const REPO_NAME: &str = "Arang";
const BIN_NAME: &str = "ar";
/// Release archives wrap the binaries in `arang-v<version>-<target>/`.
/// `self_update` looks for the binary at the archive root by default, so the
/// nested path has to be declared explicitly.
const ARCHIVE_BIN_PATH: &str = "arang-v{{ version }}-{{ target }}/{{ bin }}";

/// Detect the release asset target string matching our workflow naming.
/// Format: arang-{version}-{target}.{tar.gz|zip}
fn detect_target() -> Result<&'static str> {
    let target = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => {
            // Prefer musl static build when available in release; fall back to gnu.
            // We try musl first by naming convention; the updater picks by asset name.
            if cfg!(target_env = "musl") {
                "x86_64-unknown-linux-musl"
            } else {
                "x86_64-unknown-linux-gnu"
            }
        }
        ("linux", "aarch64") => {
            if cfg!(target_env = "musl") {
                "aarch64-unknown-linux-musl"
            } else {
                "aarch64-unknown-linux-gnu"
            }
        }
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        (os, arch) => bail!("unsupported platform for self-update: {os}/{arch}"),
    };
    Ok(target)
}

pub fn current_version() -> &'static str {
    cargo_crate_version!()
}

pub fn check() -> Result<Option<String>> {
    let target = detect_target()?;
    let releases = self_update::backends::github::ReleaseList::configure()
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .build()?
        .fetch()?;

    let current = Version::parse(current_version()).context("invalid current version")?;
    let mut best: Option<(Version, String)> = None;
    for release in releases {
        let tag = release.version.trim_start_matches('v');
        let Ok(ver) = Version::parse(tag) else {
            continue;
        };
        if ver <= current {
            continue;
        }
        let has_asset = release.assets.iter().any(|a| {
            a.name.contains(target)
                && (a.name.ends_with(".tar.gz") || a.name.ends_with(".zip"))
                && !a.name.ends_with("-setup.exe")
        });
        if !has_asset {
            continue;
        }
        match &best {
            Some((best_ver, _)) if ver <= *best_ver => {}
            _ => best = Some((ver, release.version)),
        }
    }

    Ok(best.map(|(_, tag)| tag))
}

pub fn run_update(check_only: bool) -> Result<i32> {
    let target = detect_target()?;
    let current = current_version();

    println!("arang {current}");
    println!("platform: {target}");
    println!("checking {REPO_OWNER}/{REPO_NAME} releases...");

    if check_only {
        match check()? {
            Some(tag) => {
                println!("update available: {tag}");
                println!("run `ar --update` to install it");
                Ok(0)
            }
            None => {
                println!("already up to date");
                Ok(0)
            }
        }
    } else {
        // Build identifier that matches our asset naming: contains target.
        let identifier = target.to_string();
        let status = self_update::backends::github::Update::configure()
            .repo_owner(REPO_OWNER)
            .repo_name(REPO_NAME)
            .bin_name(BIN_NAME)
            .bin_path_in_archive(ARCHIVE_BIN_PATH)
            .identifier(&identifier)
            .show_download_progress(true)
            .current_version(current)
            .no_confirm(true)
            .build()?
            .update()?;

        match status {
            self_update::Status::UpToDate(v) => {
                println!("already up to date ({v})");
            }
            self_update::Status::Updated(v) => {
                println!("updated to {v}");
                println!("restart `ar` to use the new version");
            }
        }
        Ok(0)
    }
}

pub fn update_command() -> Result<i32> {
    run_update(false)
}

pub fn check_command() -> Result<i32> {
    run_update(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_bin_path_matches_release_layout() {
        assert_eq!(
            ARCHIVE_BIN_PATH,
            "arang-v{{ version }}-{{ target }}/{{ bin }}"
        );
        assert!(ARCHIVE_BIN_PATH.contains("{{ version }}"));
        assert!(ARCHIVE_BIN_PATH.contains("{{ target }}"));
        assert!(ARCHIVE_BIN_PATH.ends_with("/{{ bin }}"));
    }

    #[test]
    fn detects_target() {
        // Should not panic on supported CI/dev platforms.
        let target = detect_target();
        if cfg!(any(
            all(target_os = "linux", target_arch = "x86_64"),
            all(target_os = "linux", target_arch = "aarch64"),
            all(target_os = "macos", target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64"),
            all(target_os = "windows", target_arch = "x86_64"),
            all(target_os = "windows", target_arch = "aarch64"),
        )) {
            assert!(target.is_ok());
        }
    }
}
