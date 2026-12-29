## Why

在网络相册中，补全预览重复遍历目录并逐张打开图片。列目录时没有进度反馈。

## What Changes

- 默认使用当前图库索引匹配游戏历史，保留直接扫描和写入前复查。
- 分阶段显示进度，成功写入后更新对应索引。

## Capabilities

### New Capabilities

- `screenshot-backfill-index` 使用已索引照片预览补全并安全写回。

## Impact

涉及本机图库查询、桌面补全流程、进度事件、对话框和本地化。不迁移数据库，不更改 NAS 服务或同步配置。
