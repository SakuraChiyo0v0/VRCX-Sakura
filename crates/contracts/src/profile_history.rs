use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProfileHistoryField {
    Bio,
    BioLinks,
    DisplayName,
    Status,
    StatusDescription,
    Avatar,
    ProfilePicture,
    Background,
    Pronouns,
    Languages,
    RepresentedGroup,
    AllowAvatarCopying,
}

impl ProfileHistoryField {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bio => "bio",
            Self::BioLinks => "bioLinks",
            Self::DisplayName => "displayName",
            Self::Status => "status",
            Self::StatusDescription => "statusDescription",
            Self::Avatar => "avatar",
            Self::ProfilePicture => "profilePicture",
            Self::Background => "background",
            Self::Pronouns => "pronouns",
            Self::Languages => "languages",
            Self::RepresentedGroup => "representedGroup",
            Self::AllowAvatarCopying => "allowAvatarCopying",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileFieldObservation {
    pub user_id: String,
    pub observed_at: String,
    pub fields: Vec<(ProfileHistoryField, Value)>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileHistoryCursor {
    pub observed_at: String,
    pub source: u8,
    pub row_id: String,
}

#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileHistoryQuery {
    pub target_user_id: String,
    pub expected_owner_user_id: String,
    pub fields: Vec<ProfileHistoryField>,
    pub cursor: Option<ProfileHistoryCursor>,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileHistoryEntry {
    pub cursor: ProfileHistoryCursor,
    pub field: ProfileHistoryField,
    /// A JSON-encoded visible value. None means that the previous value was unknown.
    pub before: Option<String>,
    pub after: String,
    pub prior_observed_at: Option<String>,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProfileHistoryPage {
    pub entries: Vec<ProfileHistoryEntry>,
    pub next_cursor: Option<ProfileHistoryCursor>,
}
