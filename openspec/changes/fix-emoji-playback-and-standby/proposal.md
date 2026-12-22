## Why

动态表情预览会闪烁，旧的最近使用记录可能只显示整张图。桌面端恢复同步时还可能把好友列表刷新误作新事件，上一版的查询过滤掩盖了原始记录。

## What Changes

- 复用逐帧预览，补齐旧记录参数，保留原图并支持本机 GIF 导出。
- 用托管补传时的来源核对替代连续新增过滤，保留已有数据。

## Capabilities

### New Capabilities

- `emoji-playback-and-export` 支持多入口预览和导出。
- `roster-recovery` 区分名单刷新与实时好友变更。

## Impact

影响桌面媒体命令、通知、库存、好友列表协调、暂存队列和 PostgreSQL 恢复事务。无需变更 NAS 表结构。
