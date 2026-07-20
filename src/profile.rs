use anyhow::Context;
use serde_json::Value;
use std::{path::Path, process::Command};

pub fn configure_command(command: &mut Command, profile: &Path) {
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", profile.join("home"))
        .env("XDG_CONFIG_HOME", profile.join("config"))
        .env("XDG_DATA_HOME", profile.join("data"))
        .env("XDG_STATE_HOME", profile.join("state"))
        .env("XDG_CACHE_HOME", profile.join("cache"));
}

pub fn validate_provider_credential(profile: &Path, provider: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        !provider.is_empty()
            && provider
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
        "provider name is invalid"
    );
    let credential = profile
        .join("state/maki/auth")
        .join(format!("{provider}.json"));
    anyhow::ensure!(
        credential.is_file() && !credential.symlink_metadata()?.file_type().is_symlink(),
        "requested provider is not authenticated in MAKI_PROFILE"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        anyhow::ensure!(
            credential.metadata()?.permissions().mode() & 0o077 == 0,
            "Maki provider credential permissions are too broad"
        );
    }
    let value: Value = serde_json::from_slice(&std::fs::read(&credential)?)
        .context("Maki provider credential is malformed JSON")?;
    let object = value
        .as_object()
        .context("Maki provider credential must be a JSON object")?;
    let usable_secret = object.iter().any(|(key, value)| {
        matches!(
            key.to_ascii_lowercase().as_str(),
            "api_key"
                | "apikey"
                | "access"
                | "access_token"
                | "refresh"
                | "refresh_token"
                | "token"
        ) && value
            .as_str()
            .is_some_and(|secret| !secret.trim().is_empty())
    });
    anyhow::ensure!(
        usable_secret,
        "Maki provider credential contains no usable authentication material"
    );
    if object
        .get("expires")
        .and_then(Value::as_i64)
        .is_some_and(|expires| expires <= chrono::Utc::now().timestamp())
    {
        let refresh = object
            .get("refresh")
            .or_else(|| object.get("refresh_token"))
            .and_then(Value::as_str)
            .is_some_and(|secret| !secret.trim().is_empty());
        anyhow::ensure!(refresh, "Maki provider credential is expired");
    }
    Ok(())
}

pub fn credential_providers(profile: &Path) -> anyhow::Result<Vec<String>> {
    let auth_dir = profile.join("state/maki/auth");
    let mut providers = Vec::new();
    for entry in std::fs::read_dir(&auth_dir)
        .with_context(|| format!("read provider credentials under {}", auth_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let provider = path
            .file_stem()
            .and_then(|value| value.to_str())
            .context("provider credential filename is not UTF-8")?;
        validate_provider_credential(profile, provider)?;
        providers.push(provider.to_owned());
    }
    anyhow::ensure!(!providers.is_empty(), "no valid provider credentials found");
    providers.sort();
    Ok(providers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn credentials_must_be_private_parseable_and_contain_auth_material() {
        use std::os::unix::fs::PermissionsExt;

        let profile = tempdir().unwrap();
        let auth = profile.path().join("state/maki/auth");
        std::fs::create_dir_all(&auth).unwrap();
        let credential = auth.join("openai.json");
        std::fs::write(
            &credential,
            r#"{"access":"live","refresh":"renew","expires":1}"#,
        )
        .unwrap();
        std::fs::set_permissions(&credential, std::fs::Permissions::from_mode(0o600)).unwrap();
        validate_provider_credential(profile.path(), "openai").unwrap();
        assert_eq!(credential_providers(profile.path()).unwrap(), ["openai"]);

        std::fs::write(&credential, "{}").unwrap();
        assert!(validate_provider_credential(profile.path(), "openai").is_err());
        std::fs::write(&credential, "not json").unwrap();
        assert!(validate_provider_credential(profile.path(), "openai").is_err());
        std::fs::write(&credential, r#"{"access":"live","expires":1}"#).unwrap();
        assert!(validate_provider_credential(profile.path(), "openai").is_err());
        std::fs::set_permissions(&credential, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(validate_provider_credential(profile.path(), "openai").is_err());
    }
}
