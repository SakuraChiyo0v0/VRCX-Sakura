use super::DesktopRuntimeHostState;
use crate::local_data::WorldGetInput;
use serde_json::Value;
use std::{
    fs::File,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use url::Url;
use vrcx_0_host_desktop::asset_bundle_cache::{asset_id, asset_version, WorldMapping};

#[derive(Default)]
struct Transfer {
    id: String,
    owner: String,
    cancelled: AtomicBool,
    received: AtomicU32,
    total: AtomicU32,
}

static ACTIVE: Mutex<Option<Arc<Transfer>>> = Mutex::new(None);

struct Lease;
impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut active) = ACTIVE.lock() {
            *active = None;
        }
    }
}

fn matching_url(world: &Value, key: &WorldMapping) -> Option<String> {
    if !key.valid() || world["id"].as_str()? != key.world_id || world["releaseStatus"] != "public" {
        return None;
    }
    world["unityPackages"].as_array()?.iter().find_map(|pkg| {
        if pkg["platform"] != "standalonewindows" {
            return None;
        }
        let url = Url::parse(pkg["assetUrl"].as_str()?).ok()?;
        if url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
        let reference = match url.host_str()? {
            "api.vrchat.cloud" => url.path().strip_prefix("/api/1/file/")?,
            "file-variants.vrchat.cloud" | "files.vrchat.cloud" => url.path().strip_prefix('/')?,
            _ => return None,
        };
        let (file, number) = reference
            .strip_suffix("/variant/security")?
            .split_once('/')?;
        let id = file.strip_prefix("file_")?;
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        let version = number.parse::<i32>().ok()?;
        let variant = url.query()?.strip_prefix("v=")?.parse::<i32>().ok()?;
        if version <= 0
            || variant <= 0
            || asset_id(file, "security") != key.directory
            || asset_version(version, variant) != key.version
        {
            return None;
        }
        Some(url.to_string())
    })
}

impl DesktopRuntimeHostState {
    pub fn world_transfer_progress(&self, id: &str, cancel: bool) -> [u32; 2] {
        let scope = self.auth_scope_snapshot();
        if let Ok(active) = ACTIVE.lock() {
            if let Some(job) = active
                .as_ref()
                .filter(|job| job.id == id && job.owner == scope.current_user_id)
            {
                if cancel {
                    job.cancelled.store(true, Ordering::Release);
                }
                return [
                    job.received.load(Ordering::Relaxed),
                    job.total.load(Ordering::Relaxed),
                ];
            }
        }
        [0, 0]
    }

    pub async fn download_test_world(
        &self,
        owner: String,
        id: String,
        key: WorldMapping,
    ) -> Result<String, &'static str> {
        let scope = self
            .require_active_scope("World transfer")
            .map_err(|_| "session")?;
        if scope.current_user_id != owner || !key.valid() || uuid::Uuid::parse_str(&id).is_err() {
            return Err("session");
        }
        let job = Arc::new(Transfer {
            id,
            owner,
            ..Default::default()
        });
        let _lease = {
            let mut active = ACTIVE.lock().map_err(|_| "busy")?;
            if active.is_some() {
                return Err("busy");
            }
            *active = Some(job.clone());
            Lease
        };
        let cancelled = || {
            let current = self.auth_scope_snapshot();
            job.cancelled.load(Ordering::Acquire)
                || !current.active
                || current.generation != scope.generation
                || current.current_user_id != scope.current_user_id
        };
        let resolve = || async {
            let response = self
                .local_data()
                .world_get(WorldGetInput {
                    world_id: key.world_id.clone(),
                    force: true,
                    full: true,
                })
                .await
                .map_err(|_| "lookup")?;
            if response.status != 200 {
                return Err("lookup");
            }
            let world: Value = serde_json::from_str(&response.data).map_err(|_| "lookup")?;
            matching_url(&world, &key).ok_or("unavailable")
        };
        let transfer = async {
            let url = resolve().await?;
            if cancelled() {
                return Err("cancelled");
            }
            let directory = tempfile::Builder::new()
                .prefix("VRCX-world-download-")
                .tempdir()
                .map_err(|_| "storage")?;
            let partial = directory.path().join("package.part");
            let output = File::create_new(&partial).map_err(|_| "storage")?;
            self.runtime
                .web_client()
                .download_world_package(&url, output, &|received, total| {
                    job.total.store(total as u32, Ordering::Relaxed);
                    job.received.store(received as u32, Ordering::Relaxed);
                })
                .await
                .map_err(|_| "transfer")?;
            if cancelled() {
                return Err("cancelled");
            }
            if resolve().await? != url {
                return Err("changed");
            }
            if cancelled() {
                return Err("cancelled");
            }
            let name = format!("{}-{}.bundle", key.directory, key.version);
            std::fs::rename(partial, directory.path().join(name)).map_err(|_| "storage")?;
            let path = directory.path().to_str().ok_or("storage")?.to_owned();
            let _ = directory.keep();
            Ok(path)
        };
        tokio::select! {
            result=transfer=>result,
            _=async {while !cancelled(){tokio::time::sleep(Duration::from_millis(200)).await;}}=>Err("cancelled"),
            _=tokio::time::sleep(Duration::from_secs(3*3600))=>Err("timeout"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selects_public_windows_security_only() {
        let key = WorldMapping {
            world_id: "wrld_00000000-0000-4000-8000-000000000001".into(),
            directory: asset_id("file_sample", "security"),
            version: asset_version(5, 9),
            name: "world".into(),
            checked_at: 1,
        };
        let url = "https://api.vrchat.cloud/api/1/file/file_sample/5/variant/security?v=9";
        let mut world = serde_json::json!({"id":key.world_id,"releaseStatus":"public","unityPackages":[{"platform":"standalonewindows","assetUrl":url}]});
        assert_eq!(matching_url(&world, &key).as_deref(), Some(url));
        for raw in [
            url.replace("v=9", "v=8"),
            url.replace("/5/", "/6/"),
            url.replace("variant/security", "file"),
            url.replace("api.vrchat.cloud", "example.org"),
            url.replace("file_sample", "file_other"),
            format!("{url}&other=1"),
        ] {
            world["unityPackages"][0]["assetUrl"] = raw.into();
            assert!(matching_url(&world, &key).is_none());
        }
        world["unityPackages"][0]["assetUrl"] = url.into();
        world["unityPackages"][0]["platform"] = "android".into();
        assert!(matching_url(&world, &key).is_none());
        world["unityPackages"][0]["platform"] = "standalonewindows".into();
        world["releaseStatus"] = "private".into();
        assert!(matching_url(&world, &key).is_none());
    }
}
