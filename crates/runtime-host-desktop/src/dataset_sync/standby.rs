//! Coordinate local standby observations with the existing NAS assignment.
//! Only a sync cycle can advance the checkpoint or acknowledge a batch.
use super::{
    journal::{Binding, Journal},
    transport::DatasetBackend,
    CollectorStatus, DatasetError, DatasetSyncRuntime, Result,
};
use chrono::DateTime;
use std::sync::atomic::Ordering;
use vrcx_0_application_core::RuntimeOperationStatus;
use vrcx_0_sync_postgres::dataset::collection::Control;
use vrcx_0_sync_protocol::dataset::{
    collection::StandbyScope,
    event::{valid_coalescence, valid_restart_recovery, valid_roster_recovery, RecoveryGap},
    DatasetPushResult,
};

fn timestamp(value: &str) -> Result<i64> {
    DateTime::parse_from_rfc3339(value)
        .map(|date| date.timestamp())
        .map_err(|_| DatasetError::Context("无法核对 NAS 心跳时间".into()))
}

fn scope(binding: &Binding, owner: &str, device: &str, generation: i64) -> StandbyScope {
    StandbyScope {
        workspace: binding.workspace.clone(),
        profile_id: binding.profile_id.clone(),
        owner: owner.to_owned(),
        device: device.to_owned(),
        generation,
    }
}

pub(super) struct VerifiedRecovery {
    pub scope: StandbyScope,
    pub receipts: Vec<(String, bool)>,
    pub revision: i64,
}

impl DatasetSyncRuntime {
    /// On upgrade the last assignment can predate the standby tables. Arm it
    /// before login even if the first attempted network connection will fail.
    pub(super) fn restore_standby(&self) -> Result<()> {
        if !self.journal_path.is_file() {
            return Ok(());
        }
        let journal = Journal::open(&self.journal_path)?;
        let Some(binding) = journal.binding()? else {
            return Ok(());
        };
        if self.db.profile_id()?.as_deref() != Some(&binding.profile_id) {
            return Ok(());
        }
        for status in journal.cached_controls()? {
            if !status.managed
                || status.releasing
                || status.workspace != binding.workspace
                || !self.db.is_managed(&status.owner)?
            {
                continue;
            }
            let device = status.device.as_deref().ok_or(DatasetError::Journal)?;
            let generation = status
                .generation
                .parse()
                .map_err(|_| DatasetError::Journal)?;
            let target = scope(&binding, &status.owner, device, generation);
            let seen = timestamp(
                status
                    .last_heartbeat_at
                    .as_deref()
                    .ok_or(DatasetError::Journal)?,
            )?;
            self.db
                .activate_standby(&target, seen, status.gap.as_deref())?;
        }
        Ok(())
    }

    pub(super) fn arm_standby(&self, binding: &Binding, c: &Control) -> Result<()> {
        let was_managed = self.db.is_managed(&c.owner)?;
        let target = scope(binding, &c.owner, &c.device, c.generation);
        self.db
            .activate_standby(&target, timestamp(&c.heartbeat)?, c.gap.as_deref())?;
        if !was_managed {
            self.collection_changed.store(true, Ordering::Release);
        }
        if !c.collecting() || c.releasing {
            self.db
                .interrupt_standby(&binding.workspace, &binding.profile_id, Some(&c.owner))?;
        }
        Ok(())
    }

    pub(super) fn standby_status(
        &self,
        binding: &Binding,
        status: &mut CollectorStatus,
    ) -> Result<()> {
        let Some(device) = status.device.as_deref() else {
            return Ok(());
        };
        let generation: i64 = status
            .generation
            .parse()
            .map_err(|_| DatasetError::Journal)?;
        let mut target = scope(
            binding,
            &status.owner,
            device,
            if status.managed {
                generation
            } else {
                generation.saturating_sub(1)
            },
        );
        let mut report = self.db.standby_report(&target)?;
        // After the NAS releases its role, local reads still use the outgoing
        // assignment until the desktop has pulled the final revision.
        if status.managed && status.releasing && !report.active && generation > 1 {
            target.generation -= 1;
            let outgoing = self.db.standby_report(&target)?;
            if outgoing.active {
                report = outgoing;
            }
        }
        // Reading a previously committed buffer can succeed on a full disk.
        // Do not advertise protection while the live writer reports an error.
        let write_failed = self.sync_health.snapshot().domains.iter().any(|d| {
            d.domain == "realtimeFriends" && matches!(d.status, RuntimeOperationStatus::Error)
        });
        status.local_standby = report.active && status.managed && !write_failed;
        status.local_buffered = report.buffered;
        status.local_pending = report.pending;
        status.local_recovered = report.recovered;
        status.local_isolated = report.isolated;
        Ok(())
    }

    pub(super) async fn recover_history(
        &self,
        binding: &Binding,
        controls: &[Control],
        remote: &dyn DatasetBackend,
    ) -> Result<Vec<VerifiedRecovery>> {
        let mut verified = Vec::new();
        for c in controls {
            if c.generation < 1 || c.releasing || c.pending > 0 || (c.managed && !c.collecting()) {
                continue;
            }
            // A clean release increments the generation once. A subsequent
            // re-assignment must never claim the old queue.
            let generation = if c.managed {
                c.generation
            } else {
                c.generation - 1
            };
            let target = scope(binding, &c.owner, &c.device, generation);
            if !self.db.checkpoint_standby(
                &target,
                timestamp(&c.heartbeat)?,
                c.gap.as_deref(),
                !c.managed,
                c.continuous_since,
            )? {
                continue;
            }
            // Bound work so other datasets still get a turn after a long outage.
            let mut recovery = VerifiedRecovery {
                scope: target,
                receipts: Vec::new(),
                revision: 0,
            };
            // Scan across page boundaries before settling anything. A return
            // on the next page must not collapse an earlier real transition.
            let first = self.db.standby_batch_after(&recovery.scope, None)?;
            let Some(last) = first.last() else { continue };
            let mut gap = c.gap.as_deref().and_then(RecoveryGap::parse);
            if let Some(window) = &mut gap {
                for item in &first {
                    window.include(item);
                }
                let mut cursor = last.operation_id.clone();
                loop {
                    let page = self
                        .db
                        .standby_batch_after(&recovery.scope, Some(&cursor))?;
                    let Some(last) = page.last() else { break };
                    for item in &page {
                        window.include(item);
                    }
                    cursor = last.operation_id.clone();
                }
            }
            let mut first = Some(first);
            for _ in 0..8 {
                let batch = match first.take() {
                    Some(page) => page,
                    None => {
                        let after = recovery.receipts.last().map(|(op, _)| op.as_str());
                        self.db.standby_batch_after(&recovery.scope, after)?
                    }
                };
                if batch.is_empty() {
                    break;
                }
                let receipts = remote
                    .recover_history(&recovery.scope, &batch, gap.as_ref())
                    .await?;
                let invalid =
                    || DatasetError::Context("本机暂存回执不完整，已保留记录等待重试".into());
                if receipts.len() != batch.len() {
                    return Err(invalid());
                }
                for (mutation, receipt) in batch.iter().zip(receipts) {
                    let (revision, added) = match receipt {
                        DatasetPushResult::Applied(r)
                            if r.revision > 0 && r.row == mutation.row =>
                        {
                            (r.revision, true)
                        }
                        DatasetPushResult::Coalesced(r)
                            if valid_coalescence(mutation, &r)
                                || valid_roster_recovery(mutation, &r)
                                || valid_restart_recovery(mutation, &r) =>
                        {
                            (r.revision, false)
                        }
                        // The identity includes the event time and transition.
                        // Keep the NAS's metadata (or deletion) on an exact hit.
                        DatasetPushResult::Conflict(Some(r))
                            if r.revision > 0 && r.row.key == mutation.row.key =>
                        {
                            (r.revision, false)
                        }
                        _ => return Err(invalid()),
                    };
                    recovery.revision = recovery.revision.max(revision);
                    recovery
                        .receipts
                        .push((mutation.operation_id.clone(), added));
                }
            }
            if !recovery.receipts.is_empty() {
                verified.push(recovery);
            }
        }
        Ok(verified)
    }
}
