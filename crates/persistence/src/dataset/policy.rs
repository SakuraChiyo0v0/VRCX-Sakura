use crate::database::schema::safe_identifier;
use crate::{Error, Result};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Family {
    Global,
    GameLog,
    Config,
    Assistant,
    Browse,
    Account,
    Bio,
    ProfileHistory,
    Legacy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum References {
    None,
    FavoriteItem,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct TablePolicy {
    pub family: Family,
    pub identity: &'static [&'static str],
    pub generated_id: Option<&'static str>,
    pub map_owner: bool,
    pub references: References,
}

impl TablePolicy {
    const fn new(family: Family, identity: &'static [&'static str]) -> Self {
        Self {
            family,
            identity,
            generated_id: None,
            map_owner: false,
            references: References::None,
        }
    }

    const fn generated(mut self) -> Self {
        self.generated_id = Some("id");
        self
    }

    const fn owner(mut self) -> Self {
        self.map_owner = true;
        self
    }

    const fn references(mut self, references: References) -> Self {
        self.references = references;
        self
    }
}

pub(super) enum TableClass<'a> {
    Business(TablePolicy, Option<&'a str>),
    LocalOnly(&'static str),
    Unrecognized,
}

/// Profile preferences explicitly reviewed for portability. Paths, URL/credential pairs,
/// auto-launch settings, migration bookkeeping, and new keys default to device-local.
pub fn portable_config_key(key: &str) -> bool {
    matches!(
        key,
        "config:vrcx_autodeleteprintsfavoriteids"
            | "config:vrcx_browsehistoryretentiondays"
            | "config:vrcx_applanguage"
            | "config:vrcx_autodeleteprintsfavoriteidsbyuser"
            | "config:vrcx_activityselfperioddays"
            | "config:vrcx_booprecentemojis"
            | "config:vrcx_customnavmenulayoutlist"
            | "config:vrcx_feedhiddenusers"
            | "config:vrcx_feedhiddenusershideall"
            | "config:vrcx_feedhiddenusershidenotifications"
            | "config:vrcx_feedtablefilters"
            | "config:vrcx_feedtablevipfilter"
            | "config:vrcx_friendlogtablefilters"
            | "config:vrcx_gamelogsessionsfilters"
            | "config:vrcx_gamelogtablefilters"
            | "config:vrcx_mutualgraphmaxinactivedays"
            | "config:vrcx_myavatarsviewmode"
            | "config:vrcx_naviscollapsed"
            | "config:vrcx_notificationquickfilter"
            | "config:vrcx_notificationtablefilters"
            | "config:vrcx_playermoderationtablefilters"
            | "config:vrcx_randomusercolours"
            | "config:vrcx_randomusercolourstyle"
            | "config:vrcx_tabledensity"
            | "config:vrcx_tablepagesize"
            | "config:vrcx_weekstartson"
            | "config:vrcx_isfriendsgroupfavorites"
            | "config:vrcx_isfriendsgrouponline"
            | "config:vrcx_isfriendsgroupactive"
            | "config:vrcx_isfriendsgroupoffline"
            | "config:vrcx_ishidefriendsinsameinstance"
            | "config:vrcx_issidebardividebyfriendgroup"
            | "config:vrcx_showfriendslocationspeopleavatarframe"
            | "config:vrcx_showfriendslocationspeoplenameplate"
            | "config:vrcx_showfriendslocationsworldsavatarframe"
            | "config:vrcx_showfriendslocationsworldsnameplate"
            | "config:vrcx_friendlocationshowfavoritesinonline"
            | "config:vrcx_friendlocationshowsameinstance"
    )
}

pub(super) fn classify(table: &str) -> TableClass<'_> {
    use Family::*;
    use TableClass::*;
    let global = |identity| TablePolicy::new(Global, identity);
    let game = |identity| TablePolicy::new(GameLog, identity).generated().owner();
    let legacy = |identity| TablePolicy::new(Legacy, identity);
    let policy = match table {
        "configs" => TablePolicy::new(Config, &["key"]),
        "memos" => global(&["user_id"]),
        "world_memos" => global(&["world_id"]),
        "avatar_memos" => global(&["avatar_id"]),
        "avatar_tags" => global(&["avatar_id", "tag"]),
        "vrcx0_favorite_group" => global(&["kind", "owner_id", "name"]).generated().owner(),
        "vrcx0_favorite_item" => global(&["group_id", "entity_id"])
            .generated()
            .references(References::FavoriteItem),
        "favorite_group_collection" => global(&["owner_id", "name"]).generated().owner(),
        "favorite_world" => legacy(&["world_id", "group_name"]).generated(),
        "favorite_avatar" => legacy(&["avatar_id", "group_name"]).generated(),
        "favorite_friend" => legacy(&["user_id", "group_name", "owner_id"])
            .generated()
            .owner(),
        "browse_history" => {
            TablePolicy::new(Browse, &["owner_user_id", "entity_kind", "entity_id"])
        }
        "assistant_session" => TablePolicy::new(Assistant, &["id"]).owner(),
        "assistant_message" => TablePolicy::new(Assistant, &["id"]),
        "gamelog_revision" => return LocalOnly("本机游戏日志变更计数，由 SQLite 触发器维护"),
        "gamelog_event" => game(&["created_at", "data"]),
        "gamelog_external" => game(&["created_at", "message"]),
        "gamelog_join_leave" => game(&["created_at", "type", "display_name"]),
        "gamelog_location" => game(&["created_at", "location"]),
        "gamelog_portal_spawn" => game(&["created_at", "display_name"]),
        "gamelog_resource_load" => game(&["created_at", "resource_url"]),
        "gamelog_video_play" => game(&["created_at", "video_url"]),
        "cookies" => return LocalOnly("账号登录凭据"),
        "owners" => return LocalOnly("本机编号映射，跨端按账号重建"),
        "favorite_screenshot" => global(&["sha256"]).generated(),
        "cache_avatar" | "cache_world" | "cache_file" => {
            return LocalOnly("可从 VRChat 重建的对象缓存")
        }
        "cache" | "screenshot_files" | "screenshot_thumbnail_cache" => {
            return LocalOnly("本机截图和缩略图索引")
        }
        name if name.starts_with("sqlite_") => return LocalOnly("SQLite 内部元数据"),
        name if name.starts_with(crate::profile_history::TABLE_PREFIX)
            && name.ends_with(crate::profile_history::HISTORY_SUFFIX) =>
        {
            let Some(prefix) = name
                .strip_prefix(crate::profile_history::TABLE_PREFIX)
                .and_then(|name| name.strip_suffix(crate::profile_history::HISTORY_SUFFIX))
                .filter(|prefix| valid_prefix(prefix))
            else {
                return Unrecognized;
            };
            return Business(
                TablePolicy::new(
                    ProfileHistory,
                    &[
                        "user_id",
                        "field",
                        "created_at",
                        "previous_value",
                        "value",
                        "prior_observed_at",
                    ],
                )
                .generated(),
                Some(prefix),
            );
        }
        name if name.starts_with("memo_sync_") || name.starts_with("dataset_sync_") => {
            return LocalOnly("本设备同步状态")
        }
        _ => return classify_account(table),
    };
    Business(policy, None)
}

fn classify_account(table: &str) -> TableClass<'_> {
    use Family::*;
    use TableClass::*;

    const SUFFIXES: &[&str] = &[
        "activity_sync_state_v2",
        "activity_sessions_v2",
        "activity_bucket_cache_v2",
        "activity_page_cache",
        "annual_recap",
        "moderation",
        "notes",
        "profile_bio",
        "mutual_graph_friends_old",
        "mutual_graph_links_old",
        "mutual_graph_friends",
        "mutual_graph_links",
        "mutual_graph_meta",
        "tracked_nonfriends",
        "manual_relations_MANUEL",
        "feed_gps",
        "feed_status",
        "feed_bio",
        "feed_avatar",
        "feed_online_offline",
        "self_profile_log",
        "friend_log_current",
        "friend_log_history",
        "notifications_v2",
        "app_notification_log",
        "notifications",
        "avatar_history",
        "avatar_wear_log",
    ];
    let Some((prefix, suffix)) = SUFFIXES.iter().find_map(|&suffix| {
        let prefix = table.strip_suffix(suffix)?.strip_suffix('_')?;
        valid_prefix(prefix).then_some((prefix, suffix))
    }) else {
        return Unrecognized;
    };
    let account = |key| TablePolicy::new(Account, key);
    let event = |key| TablePolicy::new(Account, key).generated();
    let policy = match suffix {
        "activity_sync_state_v2"
        | "activity_sessions_v2"
        | "activity_bucket_cache_v2"
        | "activity_page_cache" => return LocalOnly("由活动和进房日志重建的统计状态"),
        "mutual_graph_friends_old" | "mutual_graph_links_old" => {
            return LocalOnly("旧版关联图的迁移副本")
        }
        "annual_recap" => account(&["user_id", "year"]),
        "moderation" | "notes" | "friend_log_current" => account(&["user_id"]),
        "profile_bio" => TablePolicy::new(Bio, &["user_id"]),
        "tracked_nonfriends" => TablePolicy::new(Legacy, &["user_id"]),
        "manual_relations_MANUEL" => TablePolicy::new(Legacy, &["user_id_a", "user_id_b"]),
        "mutual_graph_friends" | "mutual_graph_meta" => account(&["friend_id"]),
        "mutual_graph_links" => account(&["friend_id", "mutual_id"]),
        "notifications" | "notifications_v2" | "app_notification_log" => account(&["id"]),
        "avatar_history" => account(&["avatar_id"]),
        "avatar_wear_log" => event(&["avatar_id", "started_at", "ended_at"]),
        "self_profile_log" => event(&["created_at", "field", "value", "previous_value"]),
        "feed_gps" => event(&["created_at", "user_id", "location", "previous_location"]),
        "feed_status" => event(&[
            "created_at",
            "user_id",
            "status",
            "status_description",
            "previous_status",
            "previous_status_description",
        ]),
        "feed_bio" => event(&[
            "created_at",
            "user_id",
            "bio",
            "previous_bio",
            "bio_links",
            "previous_bio_links",
        ]),
        "feed_avatar" => event(&[
            "created_at",
            "user_id",
            "owner_id",
            "avatar_name",
            "current_avatar_image_url",
            "current_avatar_thumbnail_image_url",
            "previous_current_avatar_image_url",
        ]),
        "feed_online_offline" => event(&["created_at", "user_id", "type", "location"]),
        "friend_log_history" => event(&[
            "created_at",
            "user_id",
            "type",
            "display_name",
            "previous_display_name",
            "trust_level",
            "previous_trust_level",
        ]),
        _ => return Unrecognized,
    };
    Business(policy, Some(prefix))
}

fn valid_prefix(prefix: &str) -> bool {
    let core = prefix.strip_prefix('_').unwrap_or(prefix);
    !core.is_empty()
        && core.len() <= 128
        && core.chars().all(|c| c.is_ascii_alphanumeric())
        && (prefix.starts_with('_') == core.as_bytes()[0].is_ascii_digit())
}

pub(super) fn quote(name: &str) -> Result<String> {
    let identifier = safe_identifier(name, "Sync SQLite identifier")?;
    Ok(format!("\"{identifier}\""))
}

pub(super) fn invalid(message: impl Into<String>) -> Error {
    Error::InvalidData(message.into())
}
