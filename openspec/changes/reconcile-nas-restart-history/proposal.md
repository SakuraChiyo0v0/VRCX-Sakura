## Why

停机时桌面先观察到变化。恢复时 NAS 先写入同一变化，普通时间窗口无法消除相隔数小时的重复。

## What Changes

在已确认的采集缺口内核对桌面暂存与 NAS 恢复记录，保留真实往返，不改写旧历史。

## Capabilities

### New Capabilities

- `nas-restart-history` 断联恢复时的历史核对。

## Impact

涉及桌面补传、同步协议和 PostgreSQL 事务内匹配。无需迁移。

## 历史清理

扩展既有历史记录去重入口，按组预览和选择。用户确认前不清理本机或远端数据。
