use crate::Result;

pub trait GameLogHostActions: Send + Sync {
    fn quit_game(&self) -> i64;
    fn copy_image_to_clipboard(&self, path: &str) -> Result<()>;
    fn ugc_photo_location(&self, configured_path: Option<String>) -> String;
    fn add_screenshot_metadata(
        &self,
        path: &str,
        metadata: &str,
        world_id: &str,
        modify_filename: bool,
    ) -> String;

    /// Only amend a still-present description from the same author.
    fn fill_screenshot_avatar(&self, _path: &str, _user_id: &str, _avatar_id: &str) {}

    fn index_new_screenshot(&self, _path: &str) -> Result<()> {
        Ok(())
    }

    fn screenshot_avatar_id(&self, _user_id: &str, _captured_at_ms: i64) -> Option<String> {
        None
    }

    /// The game log holds paths as the game sees them, which under Proton are Wine paths.
    fn resolve_game_path(&self, path: &str) -> String {
        path.to_string()
    }
}

#[derive(Default)]
pub struct NoopGameLogHostActions;

impl GameLogHostActions for NoopGameLogHostActions {
    fn quit_game(&self) -> i64 {
        0
    }

    fn copy_image_to_clipboard(&self, _path: &str) -> Result<()> {
        Ok(())
    }

    fn ugc_photo_location(&self, configured_path: Option<String>) -> String {
        configured_path.unwrap_or_default()
    }

    fn add_screenshot_metadata(
        &self,
        path: &str,
        _metadata: &str,
        _world_id: &str,
        _modify_filename: bool,
    ) -> String {
        path.to_string()
    }
}
