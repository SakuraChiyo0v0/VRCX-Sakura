## Why

VRChat 同步写入 SMB 时，NAS 的 I/O 延迟可能阻塞游戏。桌面端反复遍历远端月份目录也会加重争用。

## What Changes

- 让 VRChat 写入本地，独立任务在文件稳定后向共享目录单向补传。
- 由 NAS 就地更新已有 PostgreSQL 索引。显式配置后，桌面端合并本地与远端索引，不扫描共享目录。

## Capabilities

### New Capabilities

- `local-first-nas-photos` 截图保存、异步归档与服务器索引。

## Impact

涉及 Windows 登录任务、NAS 定时任务、现有图库缓存和用户配置。保留两端原图。
