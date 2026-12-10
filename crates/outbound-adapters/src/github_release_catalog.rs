use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use vrcx_0_application::profile::{
    AppUpdateCatalogAsset, AppUpdateCatalogRelease, AppUpdateReleaseCatalogFuture,
    AppUpdateReleaseCatalogPort,
};
use vrcx_0_application_core::{Error, Result, WebClient};
use vrcx_0_contracts::external_api::{self, ExternalApiScope, ExternalWebExecuteRequest};
use vrcx_0_platform::app_paths::{APP_RELEASE_REPOSITORY, IS_SAKURA_BUILD};

const WINDOWS_MANIFEST: &str = "latest_windows.json";
const WINDOWS_TARGET: &str = "windows-x86_64-stable";
const MAX_MANIFEST_BYTES: usize = 64 * 1024;

pub struct GitHubReleaseCatalogAdapter {
    web: Arc<WebClient>,
}

impl GitHubReleaseCatalogAdapter {
    pub fn new(web: Arc<WebClient>) -> Self {
        Self { web }
    }

    async fn latest_sakura_release(&self) -> Result<Vec<AppUpdateCatalogRelease>> {
        let repository = format!("https://github.com/{APP_RELEASE_REPOSITORY}/releases");
        // This fixed public URL is used by the desktop updater and needs no GitHub API quota.
        let mut request = ExternalWebExecuteRequest::new(
            format!("{repository}/latest/download/{WINDOWS_MANIFEST}"),
            "GET",
        );
        request.response_body_limit = Some(MAX_MANIFEST_BYTES);
        let (status, data) = self.web.execute_external(request).await?;
        if status != 200 {
            return Err(Error::Custom(format!(
                "Sakura update manifest request failed ({status})."
            )));
        }
        Ok(vec![parse_sakura_manifest(&data, &repository)?])
    }
}

impl AppUpdateReleaseCatalogPort for GitHubReleaseCatalogAdapter {
    fn list_releases(&self) -> AppUpdateReleaseCatalogFuture<'_> {
        Box::pin(async move {
            let mut headers = HashMap::new();
            headers.insert(
                "Accept".to_string(),
                "application/vnd.github+json".to_string(),
            );
            let url = format!("https://api.github.com/repos/{APP_RELEASE_REPOSITORY}/releases");
            let input = external_api::github_releases_get_input(&url, headers);
            let response = self
                .web
                .execute_external_api(input, ExternalApiScope::UpdateRelease)
                .await?;
            if IS_SAKURA_BUILD && matches!(response.status, 403 | 429) {
                return self.latest_sakura_release().await;
            }
            let mut releases = parse_catalog_response(response.status, &response.data)?;
            releases.retain(|release| {
                release
                    .tag_name
                    .as_deref()
                    .is_some_and(|tag| tag.contains("-sakura."))
                    == IS_SAKURA_BUILD
            });
            Ok(releases)
        })
    }
}

#[derive(Deserialize)]
struct SakuraReleaseManifest {
    version: String,
    notes: Option<String>,
    pub_date: Option<String>,
    platforms: HashMap<String, SakuraInstaller>,
}

#[derive(Deserialize)]
struct SakuraInstaller {
    url: String,
    signature: String,
}

fn parse_sakura_manifest(data: &str, repository: &str) -> Result<AppUpdateCatalogRelease> {
    let manifest: SakuraReleaseManifest = serde_json::from_str(data)?;
    let invalid_manifest = || Error::Custom("Invalid Sakura update manifest.".into());
    let version = &manifest.version;
    let (base, revision) = version
        .split_once("-sakura.")
        .ok_or_else(invalid_manifest)?;
    let numeric = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    if base.split('.').count() != 3 || !base.split('.').all(numeric) || !numeric(revision) {
        return Err(invalid_manifest());
    }

    let tag = format!("v{version}");
    let download_base = format!("{repository}/download/{tag}");
    let expected_installer = format!("{download_base}/VRCX-Sakura_{version}_x64-setup.exe");
    let installer = manifest
        .platforms
        .get(WINDOWS_TARGET)
        .ok_or_else(invalid_manifest)?;
    if installer.url != expected_installer || installer.signature.trim().is_empty() {
        return Err(invalid_manifest());
    }

    // Pin the updater to the discovered version so a concurrent release cannot change the request.
    // Tauri still verifies the announced version and the installer signature before installation.
    Ok(AppUpdateCatalogRelease {
        tag_name: Some(tag.clone()),
        html_url: Some(format!("{repository}/tag/{tag}")),
        published_at: manifest.pub_date,
        body: manifest.notes,
        assets: vec![AppUpdateCatalogAsset {
            name: Some(WINDOWS_MANIFEST.into()),
            state: Some("uploaded".into()),
            browser_download_url: Some(format!("{download_base}/{WINDOWS_MANIFEST}")),
        }],
        ..Default::default()
    })
}

#[derive(Deserialize)]
struct GitHubReleaseAsset {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    browser_download_url: Option<String>,
}

impl From<GitHubReleaseAsset> for AppUpdateCatalogAsset {
    fn from(asset: GitHubReleaseAsset) -> Self {
        Self {
            state: asset.state,
            name: asset.name,
            browser_download_url: asset.browser_download_url,
        }
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    tag_name: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubReleaseAsset>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
}

impl From<GitHubRelease> for AppUpdateCatalogRelease {
    fn from(release: GitHubRelease) -> Self {
        Self {
            tag_name: release.tag_name,
            assets: release.assets.into_iter().map(Into::into).collect(),
            html_url: release.html_url,
            name: release.name,
            prerelease: release.prerelease,
            published_at: release.published_at,
            body: release.body,
        }
    }
}

fn parse_catalog_response(status: i32, data: &str) -> Result<Vec<AppUpdateCatalogRelease>> {
    if status != 200 {
        return Err(Error::Custom(format!(
            "GitHub release request failed ({status})."
        )));
    }
    let value: Value = serde_json::from_str(data)?;
    if let Some(message) = value.get("message").and_then(Value::as_str) {
        return Err(Error::Custom(message.to_string()));
    }
    let releases = match value {
        Value::Array(_) => serde_json::from_value::<Vec<GitHubRelease>>(value)?,
        other => vec![serde_json::from_value::<GitHubRelease>(other)?],
    };
    Ok(releases.into_iter().map(Into::into).collect())
}

#[cfg(test)]
mod tests {
    use super::{parse_catalog_response, parse_sakura_manifest, WINDOWS_TARGET};

    const SAKURA_RELEASES: &str = "https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases";

    fn sakura_manifest() -> serde_json::Value {
        serde_json::json!({
            "version": "2.36.0-sakura.7",
            "pub_date": "2026-12-10T05:00:00Z",
            "notes": "Sakura update",
            "platforms": {
                (WINDOWS_TARGET): {
                    "url": format!("{SAKURA_RELEASES}/download/v2.36.0-sakura.7/VRCX-Sakura_2.36.0-sakura.7_x64-setup.exe"),
                    "signature": "sample signature"
                }
            }
        })
    }

    #[test]
    fn public_sakura_manifest_builds_a_version_pinned_release() {
        let release =
            parse_sakura_manifest(&sakura_manifest().to_string(), SAKURA_RELEASES).unwrap();
        assert_eq!(release.tag_name.as_deref(), Some("v2.36.0-sakura.7"));
        assert!(!release.prerelease);
        assert_eq!(release.body.as_deref(), Some("Sakura update"));
        assert_eq!(
            release.assets[0].browser_download_url.as_deref().unwrap(),
            format!("{SAKURA_RELEASES}/download/v2.36.0-sakura.7/latest_windows.json")
        );
    }

    #[test]
    fn public_sakura_manifest_rejects_wrong_asset_and_missing_signature() {
        let mut invalid = sakura_manifest();
        invalid["platforms"][WINDOWS_TARGET]["url"] = "https://example.org/installer.exe".into();
        assert!(parse_sakura_manifest(&invalid.to_string(), SAKURA_RELEASES).is_err());

        let mut invalid = sakura_manifest();
        invalid["platforms"][WINDOWS_TARGET]["signature"] = "".into();
        assert!(parse_sakura_manifest(&invalid.to_string(), SAKURA_RELEASES).is_err());

        let mut invalid = sakura_manifest();
        invalid["version"] = "2.36.0-sakura.7/another".into();
        assert!(parse_sakura_manifest(&invalid.to_string(), SAKURA_RELEASES).is_err());
    }

    #[test]
    fn catalog_response_maps_github_json_to_application_releases() {
        let releases = parse_catalog_response(
            200,
            r#"[{"tag_name":"v2.15.0","prerelease":false,"assets":[{"state":"uploaded","name":"latest_windows.json","browser_download_url":"https://example.test/latest.json"}]}]"#,
        )
        .unwrap();

        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].tag_name.as_deref(), Some("v2.15.0"));
        assert_eq!(releases[0].assets.len(), 1);
        assert_eq!(
            releases[0].assets[0].browser_download_url.as_deref(),
            Some("https://example.test/latest.json")
        );
    }

    #[test]
    fn catalog_response_preserves_http_and_api_errors() {
        assert_eq!(
            parse_catalog_response(503, "unavailable")
                .unwrap_err()
                .to_string(),
            "GitHub release request failed (503)."
        );
        assert_eq!(
            parse_catalog_response(200, r#"{"message":"rate limited"}"#)
                .unwrap_err()
                .to_string(),
            "rate limited"
        );
    }
}
