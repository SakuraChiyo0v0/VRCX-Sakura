use super::{
    journal::{Binding, Journal},
    transport::DatasetBackend,
    DatasetError, DatasetSyncRuntime, Result,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::BTreeSet;
use vrcx_0_sync_postgres::dataset::collection::Control;
use vrcx_0_sync_protocol::dataset::{
    collection::{history, prefix},
    DatasetKey, DatasetMutation, DatasetRow,
};

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CollectorStatus {
    pub owner: String,
    pub workspace: String,
    pub device: Option<String>,
    pub generation: String,
    pub managed: bool,
    pub releasing: bool,
    pub ready: bool,
    pub online: bool,
    pub pending: u32,
    #[serde(default)]
    pub local_standby: bool,
    #[serde(default)]
    pub local_buffered: u32,
    #[serde(default)]
    pub local_pending: u32,
    #[serde(default)]
    pub local_recovered: u32,
    #[serde(default)]
    pub local_isolated: u32,
    pub profile_history: bool,
    pub last_heartbeat_at: Option<String>,
    pub last_upload_at: Option<String>,
    pub gap: Option<String>,
    pub blocker: Option<String>,
}

pub struct CollectorSwitch {
    pub owner: String,
    pub workspace: String,
    pub device: String,
    pub generation: String,
    pub enabled: bool,
}

impl CollectorStatus {
    fn view(owner: &str, workspace: &str, control: Option<&Control>) -> Self {
        Self {
            owner: owner.to_owned(),
            workspace: workspace.to_owned(),
            device: control.map(|v| v.device.clone()),
            generation: control.map_or(0, |v| v.generation).to_string(),
            managed: control.is_some_and(|v| v.managed),
            releasing: control.is_some_and(|v| v.releasing),
            ready: control.is_some_and(Control::collecting),
            online: control.is_some_and(|v| v.online),
            pending: control.map_or(0, |v| v.pending),
            local_standby: false,
            local_buffered: 0,
            local_pending: 0,
            local_recovered: 0,
            local_isolated: 0,
            profile_history: control.is_some_and(|v| v.profiles),
            last_heartbeat_at: control.map(|v| v.heartbeat.clone()),
            last_upload_at: control.and_then(|v| v.last_upload.clone()),
            gap: control.and_then(|v| v.gap.clone()),
            blocker: None,
        }
    }
}

pub(super) struct Roles {
    pub remote: Vec<Control>,
    // Keep the desktop read-only until the final NAS revision has been pulled.
    reserved: BTreeSet<String>,
}

impl Roles {
    pub fn reserved(&self, row: &DatasetRow) -> Option<&str> {
        self.reserved
            .iter()
            .find(|o| history(o, &row.key.table, row.row.as_deref()).is_some())
            .map(String::as_str)
    }
}

impl Journal {
    pub(super) fn cached_controls(&self) -> Result<Vec<CollectorStatus>> {
        let mut q = self.0.prepare(
            "SELECT status FROM collection_owners JOIN binding USING(workspace,profile_id)",
        )?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|s| serde_json::from_str(&s?).map_err(|_| DatasetError::Journal))
            .collect()
    }

    pub(super) fn held_keys(&self) -> Result<BTreeSet<DatasetKey>> {
        let mut q=self.0.prepare("SELECT table_name,identity FROM collection_hold JOIN binding USING(workspace,profile_id)")?;
        let rows = q.query_map([], |r| {
            Ok(DatasetKey {
                table: r.get(0)?,
                identity: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // Retain the original draft for inspection. A late upload from an offline
    // desktop must not appear as a fresh observation after control returns.
    pub(super) fn hold(&mut self, rows: Vec<(&str, DatasetMutation)>, queued: bool) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let tx = self.0.transaction()?;
        for (owner, item) in rows {
            let data = serde_json::to_string(&item).map_err(|_| DatasetError::Journal)?;
            tx.execute(
                "INSERT OR IGNORE INTO collection_hold
                SELECT workspace,profile_id,?1,?2,?3,?4 FROM binding",
                params![owner, item.row.key.table, item.row.key.identity, data],
            )?;
            if queued {
                tx.execute(
                    "DELETE FROM outbox WHERE json_extract(payload,'$.operation_id')=?1",
                    [item.operation_id],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn cache_control(&self, status: &CollectorStatus, advance: bool) -> Result<()> {
        let value = serde_json::to_string(status).map_err(|_| DatasetError::Journal)?;
        let generation = status
            .generation
            .parse::<i64>()
            .map_err(|_| DatasetError::Journal)?;
        self.0.execute("INSERT INTO collection_owners
            SELECT workspace,profile_id,?1,CASE WHEN ?4 THEN ?2 ELSE 0 END,?3 FROM binding WHERE id=1
            ON CONFLICT(workspace,profile_id,owner) DO UPDATE SET status=excluded.status,
            generation=CASE WHEN ?4 THEN excluded.generation ELSE collection_owners.generation END",
            params![status.owner,generation,value,advance])?;
        Ok(())
    }
}

impl DatasetSyncRuntime {
    pub(super) fn check_collection_workspace(
        &self,
        journal: &Journal,
        profile_id: &str,
        workspace: Option<&str>,
    ) -> Result<()> {
        // A local history writer cannot belong to two different spaces. This
        // also covers reconnecting after an explicit disconnect.
        let mut known = journal
            .0
            .prepare("SELECT workspace,status FROM collection_owners WHERE profile_id=?1")?;
        let rows = known.query_map([&profile_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (previous, json) = row?;
            let status: CollectorStatus =
                serde_json::from_str(&json).map_err(|_| DatasetError::Journal)?;
            if workspace != Some(previous.as_str())
                && status.managed
                && self.db.is_managed(&status.owner)?
            {
                return Err(DatasetError::Context(
                    "请先在原同步空间完成 NAS 交接，再更换空间".into(),
                ));
            }
        }
        Ok(())
    }

    fn set_collection_mode(&self, owner: &str, managed: bool) -> Result<()> {
        if self.db.is_managed(owner)? != managed {
            self.db.set_managed(owner, managed)?;
            self.collection_changed
                .store(true, std::sync::atomic::Ordering::Release);
        }
        Ok(())
    }
    pub(super) async fn collection_roles(
        &self,
        journal: &mut Journal,
        binding: &Binding,
        remote: &dyn DatasetBackend,
    ) -> Result<Roles> {
        let controls = match remote.controls(&binding.workspace).await {
            Ok(controls) => controls,
            Err(error) => {
                if journal.cached_controls()?.iter().any(|c| c.managed) {
                    self.db
                        .interrupt_standby(&binding.workspace, &binding.profile_id, None)?;
                }
                return Err(error);
            }
        };
        self.apply_collection_roles(journal, binding, controls)
    }

    pub(super) fn apply_collection_roles(
        &self,
        journal: &Journal,
        binding: &Binding,
        controls: Vec<Control>,
    ) -> Result<Roles> {
        let cached = journal.cached_controls()?;
        if cached
            .iter()
            .any(|old| old.managed && !controls.iter().any(|c| c.owner == old.owner))
        {
            return Err(DatasetError::Context(
                "采集器绑定已丢失，请先核对同步空间".into(),
            ));
        }
        let mut reserved = BTreeSet::new();
        for c in &controls {
            let generation: i64 = journal.0.query_row(
                "SELECT coalesce((SELECT generation FROM collection_owners
                JOIN binding USING(workspace,profile_id) WHERE owner=?1),0)",
                [&c.owner],
                |r| r.get(0),
            )?;
            if c.generation < generation
                || cached.iter().any(|old| {
                    old.owner == c.owner
                        && old
                            .generation
                            .parse::<i64>()
                            .is_ok_and(|g| g > c.generation)
                })
            {
                return Err(DatasetError::Context(
                    "采集器交接版本已回退，请核对数据库".into(),
                ));
            }
            if c.managed || c.generation > generation {
                reserved.insert(c.owner.clone());
                if c.managed {
                    self.arm_standby(binding, c)?;
                } else {
                    self.set_collection_mode(&c.owner, true)?;
                }
            }
            let mut view = CollectorStatus::view(&c.owner, &binding.workspace, Some(c));
            if reserved.contains(&c.owner) && !c.managed {
                view.managed = true;
                view.releasing = true;
            }
            journal.cache_control(&view, false)?;
        }
        Ok(Roles {
            remote: controls,
            reserved,
        })
    }

    pub(super) fn finish_control(
        &self,
        journal: &Journal,
        roles: &Roles,
        cursor: i64,
        freezing: Option<&str>,
    ) -> Result<()> {
        for c in &roles.remote {
            if cursor < c.cutoff {
                continue;
            }
            if !c.managed && freezing != Some(c.owner.as_str()) {
                self.set_collection_mode(&c.owner, false)?;
            }
            journal.cache_control(
                &CollectorStatus::view(
                    &c.owner,
                    &journal.binding()?.ok_or(DatasetError::Journal)?.workspace,
                    Some(c),
                ),
                true,
            )?;
        }
        Ok(())
    }

    pub async fn collector_status(
        &self,
        owner: &str,
        logger_conflict: bool,
    ) -> Result<CollectorStatus> {
        let _guard = self.operation.lock().await;
        let (mut journal, binding, remote) = self.active()?;
        self.check_profile(&binding).await?;
        if prefix(owner).is_none() {
            return Err(DatasetError::Context("请先登录正确的账号".into()));
        }
        // The background exchange retries a failed connection. Keep local
        // counters available without waiting for another network timeout.
        let unavailable = binding.paused
            || self
                .last_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some();
        let roles = if unavailable {
            Err(DatasetError::Context("暂时无法核对采集状态".into()))
        } else {
            self.collection_roles(&mut journal, &binding, remote.backend.as_ref())
                .await
        };
        let mut status = match roles {
            Ok(roles) => {
                let mut v = CollectorStatus::view(
                    owner,
                    &binding.workspace,
                    roles.remote.iter().find(|v| v.owner == owner),
                );
                if !v.managed && self.db.is_managed(owner)? {
                    v.managed = true;
                    v.releasing = true;
                }
                v
            }
            Err(error) => {
                let mut v = journal
                    .cached_controls()?
                    .into_iter()
                    .find(|v| v.owner == owner)
                    .unwrap_or_else(|| CollectorStatus::view(owner, &binding.workspace, None));
                v.managed = self.db.is_managed(owner)?;
                v.online = false;
                v.ready = false;
                v.blocker = Some(error.to_string());
                v
            }
        };
        if logger_conflict && !status.managed {
            status.blocker = Some("请先补回并停用当前账号的离线记录器".into());
        } else if binding.paused {
            status.blocker = Some("请先恢复数据库同步".into());
        }
        let held: i64 = journal.0.query_row(
            "SELECT count(*) FROM collection_hold
             JOIN binding USING(workspace,profile_id) WHERE owner=?1",
            [owner],
            |r| r.get(0),
        )?;
        self.standby_status(&binding, &mut status)?;
        status.local_isolated = status
            .local_isolated
            .saturating_add(u32::try_from(held).unwrap_or(u32::MAX));
        Ok(status)
    }

    pub async fn switch_collector(
        &self,
        request: CollectorSwitch,
        still_valid: impl Fn() -> bool + Send + Sync,
    ) -> Result<()> {
        let _guard = self.operation.lock().await;
        let (mut journal, binding, remote) = self.active()?;
        let stale = || DatasetError::Context("账号、采集器或同步状态已变化，请重新核对".into());
        if binding.workspace != request.workspace || binding.paused || !still_valid() {
            return Err(stale());
        }
        let generation = request.generation.parse::<i64>().map_err(|_| stale())?;
        self.check_profile(&binding).await?;
        let controls = remote.backend.controls(&binding.workspace).await?;
        let owner = &request.owner;
        if !controls.iter().any(|c| {
            c.owner == *owner
                && c.device == request.device
                && c.generation == generation
                && c.online
                && !c.releasing
                && c.managed != request.enabled
                && (!request.enabled || (c.collecting() && c.pending == 0))
        }) {
            return Err(stale());
        }
        if request.enabled {
            if self.db.is_managed(owner)? {
                return Err(stale());
            }
            self.set_collection_mode(owner, true)?;
            // Stop generating history before taking the last local snapshot.
            let mut applied = 0;
            let result = self
                .exchange(
                    &mut journal,
                    &binding,
                    remote.backend.as_ref(),
                    &mut applied,
                    Some(owner),
                )
                .await;
            let pending = journal.counts()?;
            if result.is_err() || pending != (0, 0) || !still_valid() {
                if !journal
                    .cached_controls()?
                    .iter()
                    .any(|c| c.owner == *owner && c.managed)
                {
                    self.set_collection_mode(owner, false)?;
                }
                result?;
                return Err(DatasetError::Context(
                    "请先结清待同步记录与冲突，并核对当前账号".into(),
                ));
            }
        } else if !still_valid() {
            return Err(stale());
        }
        if let Err(error) = remote
            .backend
            .request_collection(
                &binding.workspace,
                owner,
                &request.device,
                generation,
                request.enabled,
            )
            .await
        {
            // The commit reply may have been lost. Only resume after a fresh
            // read confirms the old assignment. Otherwise the next sync settles it.
            if request.enabled
                && remote
                    .backend
                    .controls(&binding.workspace)
                    .await
                    .is_ok_and(|list| {
                        list.iter()
                            .any(|c| c.owner == *owner && !c.managed && c.generation == generation)
                    })
            {
                self.set_collection_mode(owner, false)?;
            }
            return Err(error);
        }
        self.collection_roles(&mut journal, &binding, remote.backend.as_ref())
            .await?;
        Ok(())
    }
}
