use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{path::Path, process::Command};

#[derive(Debug, Serialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub ok: bool,
    pub checks: Vec<Check>,
}

pub fn run(plugin_root: &Path, state_root: &Path) -> DoctorReport {
    let checks = vec![
        command_check("git", &["--version"]),
        command_check("gh", &["auth", "status"]),
        binary_check(plugin_root, "bin/maki-darwin-arm64"),
        binary_check(plugin_root, "bin/maki-codex-darwin-arm64"),
        Check {
            name: "state_root".into(),
            ok: state_root.is_dir(),
            detail: state_root.display().to_string(),
        },
        profile_check(plugin_root),
    ];
    DoctorReport {
        ok: checks.iter().all(|check| check.ok),
        checks,
    }
}

fn profile_check(plugin_root: &Path) -> Check {
    let Some(profile) = std::env::var_os("MAKI_PROFILE").map(std::path::PathBuf::from) else {
        return Check {
            name: "provider_profile".into(),
            ok: false,
            detail: "MAKI_PROFILE is unset".into(),
        };
    };
    profile_check_path(plugin_root, &profile)
}

fn profile_check_path(plugin_root: &Path, profile: &Path) -> Check {
    if !profile.is_absolute() || !profile.is_dir() {
        return Check {
            name: "provider_profile".into(),
            ok: false,
            detail: "MAKI_PROFILE must be an absolute directory".into(),
        };
    }
    let providers = match crate::profile::credential_providers(profile) {
        Ok(providers) => providers,
        Err(error) => {
            return Check {
                name: "provider_profile".into(),
                ok: false,
                detail: error.to_string(),
            };
        }
    };
    let mut command = Command::new(plugin_root.join("bin/maki-darwin-arm64"));
    command.args(["models"]);
    crate::profile::configure_command(&mut command, profile);
    let output = command.output();
    match output {
        Ok(output) => Check {
            name: "provider_profile".into(),
            ok: output.status.success(),
            detail: if output.status.success() {
                format!(
                    "validated provider credential(s): {}; model catalog ready",
                    providers.join(", ")
                )
            } else {
                String::from_utf8_lossy(&output.stderr).trim().into()
            },
        },
        Err(error) => Check {
            name: "provider_profile".into(),
            ok: false,
            detail: error.to_string(),
        },
    }
}

fn command_check(name: &str, args: &[&str]) -> Check {
    match Command::new(name).args(args).output() {
        Ok(output) => Check {
            name: name.into(),
            ok: output.status.success(),
            detail: String::from_utf8_lossy(if output.status.success() {
                &output.stdout
            } else {
                &output.stderr
            })
            .trim()
            .into(),
        },
        Err(error) => Check {
            name: name.into(),
            ok: false,
            detail: error.to_string(),
        },
    }
}

fn binary_check(root: &Path, relative: &str) -> Check {
    let path = root.join(relative);
    if !path.is_file() {
        return Check {
            name: relative.into(),
            ok: false,
            detail: "missing".into(),
        };
    }
    let digest = std::fs::read(&path)
        .map(|bytes| hex::encode(Sha256::digest(bytes)))
        .unwrap_or_default();
    let expected = std::fs::read_to_string(path.with_extension("sha256")).unwrap_or_default();
    let ok = expected.split_whitespace().next() == Some(digest.as_str());
    Check {
        name: relative.into(),
        ok,
        detail: if ok {
            digest
        } else {
            "checksum missing or mismatched".into()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_path_must_be_both_absolute_and_existing() {
        let plugin = Path::new(".");
        let relative = profile_check_path(plugin, Path::new("."));
        assert!(!relative.ok);
        assert_eq!(
            relative.detail,
            "MAKI_PROFILE must be an absolute directory"
        );
        let missing = profile_check_path(plugin, Path::new("/private/tmp/maki-missing-profile"));
        assert!(!missing.ok);
        assert_eq!(missing.detail, "MAKI_PROFILE must be an absolute directory");
    }
}
