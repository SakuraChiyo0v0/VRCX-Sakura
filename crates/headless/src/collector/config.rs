use std::env;
use std::path::{Path, PathBuf};

use vrcx_0_platform::app_paths::{AppDataDirResolution, AppDataDirSource};

pub(super) struct Settings {
    pub dir: PathBuf,
    pub owner: String,
    pub key: [u8; 32],
    pub database_url: String,
    pub refresh_profiles: bool,
    pub upload_profiles: bool,
}

fn required(name: &str) -> Result<String, &'static str> {
    env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or("Required collector setting is missing")
}

pub(super) fn directory() -> Result<PathBuf, &'static str> {
    let path = PathBuf::from(required("VRCX_COLLECTOR_DATA_DIR")?);
    if !path.is_absolute() || path.parent().is_none() {
        return Err("Collector data directory must be an absolute, dedicated path");
    }
    Ok(path)
}

fn secret(path: &Path, data: &Path) -> Result<String, &'static str> {
    let path = path
        .canonicalize()
        .map_err(|_| "Missing collector secret file")?;
    if path.starts_with(data) || !path.is_file() {
        return Err("Mount collector secrets separately from the data directory");
    }
    let content = std::fs::read_to_string(path).map_err(|_| "Unreadable collector secret file")?;
    let value = content.trim();
    if value.is_empty() || value.contains(['\n', '\r']) {
        return Err("A collector secret file must contain one non-empty line");
    }
    Ok(value.to_owned())
}

fn decode_key(value: &str) -> Result<[u8; 32], &'static str> {
    const INVALID: &str = "Collector key must contain 64 hexadecimal digits";
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(INVALID);
    }
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * i..2 * i + 2], 16).map_err(|_| INVALID)?;
    }
    if key == [0; 32] {
        return Err(INVALID);
    }
    Ok(key)
}

fn enabled(name: &str) -> Result<bool, &'static str> {
    match env::var(name) {
        Err(env::VarError::NotPresent) => Ok(false),
        Ok(value) if value == "true" => Ok(true),
        Ok(value) if value == "false" => Ok(false),
        _ => Err("Collector options accept only true or false"),
    }
}

impl Settings {
    pub fn load(dir: PathBuf) -> Result<Self, &'static str> {
        let owner = required("VRCX_COLLECTOR_OWNER")?;
        if !owner.strip_prefix("usr_").is_some_and(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        }) {
            return Err("Expected a VRChat usr_ account ID");
        }
        std::fs::create_dir_all(&dir).map_err(|_| "Cannot create collector data directory")?;
        let dir = dir
            .canonicalize()
            .map_err(|_| "Cannot open collector data directory")?;
        let key = decode_key(&secret(
            Path::new(&required("VRCX_COLLECTOR_KEY_FILE")?),
            &dir,
        )?)?;
        let database_url = secret(
            Path::new(&required("VRCX_COLLECTOR_DATABASE_URL_FILE")?),
            &dir,
        )?;
        Ok(Self {
            dir,
            owner,
            key,
            database_url,
            refresh_profiles: enabled("VRCX_COLLECTOR_REFRESH_PROFILES")?,
            upload_profiles: enabled("VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY")?,
        })
    }

    pub fn app_data(&self) -> AppDataDirResolution {
        AppDataDirResolution {
            current_dir: self.dir.clone(),
            default_dir: self.dir.clone(),
            persisted_dir: None,
            cli_dir: Some(self.dir.clone()),
            source: AppDataDirSource::Cli,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_shape_is_checked_before_runtime_construction() {
        assert_eq!(decode_key(&"aF".repeat(32)), Ok([175; 32]));
        for invalid in [
            "0".repeat(64),
            "f".repeat(63),
            "g".repeat(64),
            "密".repeat(22),
        ] {
            assert!(decode_key(&invalid).is_err());
        }
    }

    #[test]
    fn secrets_inside_collector_volume_are_rejected() {
        let root = std::env::temp_dir().join(format!("sakura-key-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("secret");
        std::fs::write(&path, "test-only").unwrap();
        assert!(secret(&path, &root.canonicalize().unwrap()).is_err());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
