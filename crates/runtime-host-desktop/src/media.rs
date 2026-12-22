use std::path::{Path, PathBuf};
use std::sync::Arc;

use vrcx_0_application::media::{
    self as application_media, InventoryItemsCollectDeps, InventoryItemsCollectInput,
    InventoryItemsCollectOutput, LegacyEntityImageKind, LegacyEntityImageUploadInput,
    LegacyMediaUploadDeps,
};
use vrcx_0_application::social::{
    favorite_state, set_print_favorite, set_print_favorites, PrintFavoriteBulkResult,
    PrintFavoriteState, PrintFavoritesStore,
};
use vrcx_0_application_core::{
    save_ugc_image_to_file, AuthenticatedMutationContext, ImageCache, RemoteMutationGate,
    RuntimeAuthScope, RuntimeDiagnostics, RuntimeOperationStatus, WebClient,
};
use vrcx_0_contracts::{UgcCategory, UgcThumbnailResponse};
use vrcx_0_core::vrchat_endpoints::VRCHAT_WIKI_FILES_HOST;
use vrcx_0_platform::app_paths::AppPaths;

use crate::{HostFileAccess, Result};

#[derive(Clone)]
pub struct DesktopMediaRuntime {
    pub(crate) file_access: HostFileAccess,
    pub(crate) paths: AppPaths,
    pub(crate) image_cache: Arc<ImageCache>,
    pub(crate) web: Arc<WebClient>,
    pub(crate) print_adapter: Arc<dyn PrintFavoritesStore>,
    pub(crate) media_upload_adapter: Arc<vrcx_0_outbound_adapters::LocalMediaUploadAdapter>,
    pub(crate) inventory_remote: vrcx_0_outbound_adapters::VrchatRequestAdapter,
    pub(crate) auth_scope: RuntimeAuthScope,
    pub(crate) remote_mutations: Arc<RemoteMutationGate>,
    pub(crate) diagnostics: RuntimeDiagnostics,
}

impl DesktopMediaRuntime {
    pub async fn fetch_ugc_thumbnail(
        &self,
        account_id: &str,
        endpoint: &str,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
    ) -> Result<UgcThumbnailResponse> {
        let scope = self.auth_scope.snapshot();
        let session_changed =
            || vrcx_0_application_core::Error::Custom("Thumbnail session changed.".into());
        if !scope.active || scope.current_user_id != account_id || scope.endpoint != endpoint {
            return Err(session_changed().into());
        }
        let thumbnail = self
            .web
            .fetch_ugc_thumbnail(url, etag, last_modified)
            .await?;
        if !self.auth_scope.snapshot().generation_matches(&scope) {
            return Err(session_changed().into());
        }
        Ok(thumbnail)
    }

    pub async fn default_boop_preview(&self, file_name: &str, retry: bool) -> Result<Vec<u8>> {
        let url = format!("https://{VRCHAT_WIKI_FILES_HOST}/{file_name}");
        let file_id = format!("default-boop-{file_name}");
        let path = if retry {
            self.image_cache.retry_image(&url, &file_id, "1").await?
        } else {
            self.image_cache.get_image(&url, &file_id, "1").await?
        };
        Ok(tokio::fs::read(path)
            .await
            .map_err(vrcx_0_application_core::Error::from)?)
    }

    pub fn decode_image_file(
        &self,
        default_name: &str,
        base64_data: &str,
    ) -> Result<(String, Vec<u8>)> {
        Ok(vrcx_0_media::media_files::decode_image_file(
            default_name,
            base64_data,
        )?)
    }

    pub fn write_image_file(&self, path: PathBuf, file_name: &str, bytes: &[u8]) -> Result<String> {
        Ok(vrcx_0_media::media_files::write_image_file(
            path, file_name, bytes,
        )?)
    }

    pub fn resize_image_to_fit_limits(&self, base64_data: &str) -> Result<String> {
        Ok(vrcx_0_media::image_processing::resize_image_to_fit_limits_base64(base64_data)?)
    }

    pub fn emoji_spritesheet_to_gif(
        &self,
        data: &str,
        frames: u32,
        fps: u32,
        ping_pong: bool,
    ) -> Result<String> {
        Ok(
            vrcx_0_media::image_processing::emoji_spritesheet_to_gif_base64(
                data, frames, fps, ping_pong,
            )?,
        )
    }

    pub fn gif_to_emoji_spritesheet(
        &self,
        base64_data: &str,
        frames: u32,
        fps: u32,
    ) -> Result<String> {
        Ok(
            vrcx_0_media::image_processing::gif_to_emoji_spritesheet_base64(
                base64_data,
                frames,
                fps,
            )?,
        )
    }

    pub fn gif_to_png(&self, base64_data: &str) -> Result<String> {
        Ok(vrcx_0_media::image_processing::gif_to_png_base64(
            base64_data,
        )?)
    }

    pub fn crop_all_prints(&self, ugc_folder_path: &str) -> Result<()> {
        self.file_access
            .ensure_write_allowed(ugc_folder_path, &self.paths)?;
        Ok(vrcx_0_media::image_processing::crop_all_prints(
            ugc_folder_path,
        )?)
    }

    pub fn crop_print_image(&self, path: &str) -> Result<bool> {
        self.file_access.ensure_write_allowed(path, &self.paths)?;
        vrcx_0_media::image_processing::crop_print_file(Path::new(path)).map_err(|error| {
            vrcx_0_application_core::Error::Custom(format!("{path}: {error}")).into()
        })
    }

    pub async fn save_ugc_category(
        &self,
        category: UgcCategory,
        url: String,
        ugc_folder_path: String,
        month_folder: String,
        file_name: String,
    ) -> Result<String> {
        self.file_access
            .ensure_write_allowed(&ugc_folder_path, &self.paths)?;
        Ok(save_ugc_image_to_file(
            &self.image_cache,
            &url,
            &ugc_folder_path,
            category,
            &month_folder,
            &file_name,
        )
        .await?)
    }

    pub async fn upload_legacy_entity_image(
        &self,
        input: LegacyEntityImageUploadInput,
        kind: LegacyEntityImageKind,
        command: &str,
    ) -> Result<vrcx_0_contracts::vrchat_api::VrchatResponse> {
        let mutation = AuthenticatedMutationContext::capture(
            &self.auth_scope,
            &self.remote_mutations,
            "Legacy media mutation",
        )?;
        self.diagnostics.record_command(
            command,
            RuntimeOperationStatus::Running,
            format!("Uploading legacy {} image.", kind.label()),
        );
        let result = application_media::upload_legacy_entity_image(
            LegacyMediaUploadDeps::new(self.media_upload_adapter.as_ref(), mutation),
            input,
            kind,
        )
        .await;
        match &result {
            Ok(response) => self.diagnostics.record_command(
                command,
                RuntimeOperationStatus::Ok,
                format!("status={}", response.status),
            ),
            Err(error) => self.diagnostics.record_command(
                command,
                RuntimeOperationStatus::Error,
                error.to_string(),
            ),
        }
        Ok(result?)
    }

    pub fn print_favorites(&self) -> Result<PrintFavoriteState> {
        Ok(favorite_state(
            self.print_adapter.as_ref(),
            &self.auth_scope.snapshot().current_user_id,
        )?)
    }

    pub fn set_print_favorite(&self, print_id: &str, favorite: bool) -> Result<PrintFavoriteState> {
        Ok(set_print_favorite(
            self.print_adapter.as_ref(),
            &self.auth_scope.snapshot().current_user_id,
            print_id,
            favorite,
        )?)
    }

    pub fn set_print_favorites(
        &self,
        print_ids: &[String],
        favorite: bool,
    ) -> Result<PrintFavoriteBulkResult> {
        Ok(set_print_favorites(
            self.print_adapter.as_ref(),
            &self.auth_scope.snapshot().current_user_id,
            print_ids,
            favorite,
        )?)
    }

    pub async fn collect_inventory_items(
        &self,
        input: InventoryItemsCollectInput,
    ) -> Result<InventoryItemsCollectOutput> {
        let expected_scope = self.auth_scope.snapshot();
        if !expected_scope.active || expected_scope.current_user_id.trim().is_empty() {
            return Err(vrcx_0_application_core::Error::Custom(
                "Inventory collect requires an authenticated session.".into(),
            )
            .into());
        }
        Ok(application_media::collect_inventory_items(
            &InventoryItemsCollectDeps::new(
                &self.inventory_remote,
                &self.auth_scope,
                expected_scope,
            ),
            input,
        )
        .await?)
    }
}
