## Why

同步 VRCX-0 v2.38.0，解决多设备重复记录新增好友及戳一戳显示整张帧图的问题。

## What Changes

- 保留 Sakura 的同步、相册、语音和发布渠道，移植上游功能。
- 好友记录按关系变化显示，动态表情按帧播放。

## Capabilities

### New Capabilities

- `sakura-history-and-preview` 规定同步记录及表情预览行为。

## Impact

涉及 Rust 持久化、桌面接口、React 页面及多语言资源。无需迁移原始历史。
