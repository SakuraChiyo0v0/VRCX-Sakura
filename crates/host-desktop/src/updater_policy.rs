use crate::host_capabilities::{
    current_host_architecture, current_host_capabilities, current_host_platform, HostArchitecture,
    HostPlatform, LinuxPackageKind,
};
use vrcx_0_platform::app_paths::APP_RELEASE_REPOSITORY;
use vrcx_0_platform::Error;

pub fn expected_updater_target() -> Result<String, Error> {
    updater_target(
        current_host_platform(),
        current_host_architecture(),
        current_host_capabilities().linux_package_kind,
    )
}

fn updater_target(
    platform: HostPlatform,
    arch: HostArchitecture,
    linux_package_kind: LinuxPackageKind,
) -> Result<String, Error> {
    let target = match (platform, arch) {
        (HostPlatform::Windows, HostArchitecture::X86_64) => "windows-x86_64-stable".to_string(),
        (HostPlatform::Macos, HostArchitecture::Aarch64) => "macos-aarch64-stable".to_string(),
        (HostPlatform::Macos, HostArchitecture::X86_64) => "macos-x86_64-stable".to_string(),
        (HostPlatform::Linux, HostArchitecture::X86_64) => {
            let kind = match linux_package_kind {
                LinuxPackageKind::Deb => "deb",
                LinuxPackageKind::Rpm => "rpm",
                LinuxPackageKind::Appimage => "appimage",
                LinuxPackageKind::Unknown => {
                    return Err(Error::Custom(
                        "Updates are not installable for an unknown Linux package type.".into(),
                    ))
                }
            };
            format!("linux-x86_64-{kind}-stable")
        }
        (platform, arch) => {
            return Err(Error::Custom(format!(
                "Updates are not installable on {platform}/{arch}."
            )))
        }
    };
    Ok(target)
}

pub fn validate_update_request(manifest_url: &str, target: &str) -> Result<url::Url, Error> {
    let expected_target = expected_updater_target()?;
    validate_update_request_with_expected_target(
        manifest_url,
        target,
        &expected_target,
        APP_RELEASE_REPOSITORY,
    )
}

fn validate_update_request_with_expected_target(
    manifest_url: &str,
    target: &str,
    expected_target: &str,
    repository: &str,
) -> Result<url::Url, Error> {
    if target != expected_target {
        return Err(Error::Custom(format!(
            "Updater target mismatch: expected {expected_target}, got {target}."
        )));
    }

    let endpoint = manifest_url
        .parse::<url::Url>()
        .map_err(|error| Error::Custom(format!("Invalid update manifest URL: {error}")))?;
    let prefix = format!("/{repository}/releases/");
    let asset_path = endpoint.path().strip_prefix(&prefix);
    if endpoint.scheme() != "https"
        || endpoint.host_str() != Some("github.com")
        || endpoint.port().is_some()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.query().is_some()
        || endpoint.fragment().is_some()
        || !matches!(
            asset_path
                .map(|path| path.split('/').collect::<Vec<_>>())
                .as_deref(),
            Some(["latest", "download", _] | ["download", _, _])
        )
        || !matches!(
            endpoint.path().rsplit('/').next(),
            Some("latest_windows.json" | "latest_linux_and_macos.json")
        )
    {
        return Err(Error::Custom(
            "Update manifest must be a release asset from this build's GitHub repository.".into(),
        ));
    }
    Ok(endpoint)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_TARGET: &str = "windows-x86_64-stable";
    const TEST_REPOSITORY: &str = "Map1en/VRCX-0";

    #[test]
    fn linux_unknown_packages_use_the_manual_update_path() {
        assert!(updater_target(
            HostPlatform::Linux,
            HostArchitecture::X86_64,
            LinuxPackageKind::Unknown,
        )
        .is_err());
    }

    #[test]
    fn supported_desktop_packages_keep_their_updater_targets() {
        assert_eq!(
            updater_target(
                HostPlatform::Linux,
                HostArchitecture::X86_64,
                LinuxPackageKind::Appimage,
            )
            .unwrap(),
            "linux-x86_64-appimage-stable"
        );
        assert_eq!(
            updater_target(
                HostPlatform::Macos,
                HostArchitecture::Aarch64,
                LinuxPackageKind::Unknown,
            )
            .unwrap(),
            "macos-aarch64-stable"
        );
    }

    #[test]
    fn rejects_unexpected_target() {
        let result = validate_update_request_with_expected_target(
            "https://github.com/Map1en/VRCX-0/releases/latest/download/latest_windows.json",
            "other-target",
            TEST_TARGET,
            TEST_REPOSITORY,
        );

        assert!(result.is_err());
    }

    #[test]
    fn accepts_github_release_manifest_assets() {
        assert!(validate_update_request_with_expected_target(
            "https://github.com/Map1en/VRCX-0/releases/latest/download/latest_windows.json",
            TEST_TARGET,
            TEST_TARGET,
            TEST_REPOSITORY,
        )
        .is_ok());
        assert!(validate_update_request_with_expected_target(
            "https://github.com/Map1en/VRCX-0/releases/download/v1.0.0/latest_linux_and_macos.json",
            TEST_TARGET,
            TEST_TARGET,
            TEST_REPOSITORY,
        )
        .is_ok());
    }

    #[test]
    fn rejects_non_github_or_unexpected_manifest_urls() {
        assert!(validate_update_request_with_expected_target(
            "http://github.com/Map1en/VRCX-0/releases/latest/download/latest_windows.json",
            TEST_TARGET,
            TEST_TARGET,
            TEST_REPOSITORY,
        )
        .is_err());
        assert!(validate_update_request_with_expected_target(
            "https://example.com/Map1en/VRCX-0/releases/latest/download/latest_windows.json",
            TEST_TARGET,
            TEST_TARGET,
            TEST_REPOSITORY,
        )
        .is_err());
        assert!(validate_update_request_with_expected_target(
            "https://github.com/Map1en/VRCX-0/releases/latest/download/other.json",
            TEST_TARGET,
            TEST_TARGET,
            TEST_REPOSITORY,
        )
        .is_err());
        assert!(validate_update_request_with_expected_target(
            "https://github.com/Map1en/VRCX-0/archive/latest_windows.json",
            TEST_TARGET,
            TEST_TARGET,
            TEST_REPOSITORY,
        )
        .is_err());
    }

    #[test]
    fn sakura_accepts_manifests_from_its_own_release_repository() {
        const SAKURA: &str = "SakuraChiyo0v0/VRCX-Sakura";
        assert!(validate_update_request_with_expected_target(
            "https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/download/v2.36.0-sakura.5/latest_windows.json",
            TEST_TARGET, TEST_TARGET, SAKURA,
        ).is_ok());
        assert!(validate_update_request_with_expected_target(
            "https://github.com/Map1en/VRCX-0/releases/latest/download/latest_windows.json",
            TEST_TARGET,
            TEST_TARGET,
            SAKURA,
        )
        .is_err());
    }
}
