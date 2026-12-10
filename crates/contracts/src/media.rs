#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UgcCategory {
    Prints,
    Stickers,
    Emoji,
}

impl UgcCategory {
    pub fn folder_name(self) -> &'static str {
        match self {
            Self::Prints => "Prints",
            Self::Stickers => "Stickers",
            Self::Emoji => "Emoji",
        }
    }
}
#[derive(Debug, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UgcThumbnailResponse {
    pub status: u16,
    pub mime_type: Option<String>,
    pub base64: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub no_store: bool,
    pub no_cache: bool,
}
