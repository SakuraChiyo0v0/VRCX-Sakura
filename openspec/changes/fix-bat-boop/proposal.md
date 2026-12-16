## Why

Sakura 按显示名 Bats 生成了 `default_bats`。VRChat 拒绝这个编号，已确认可用的编号是 `default_bat`。

## What Changes

保留蝙蝠的名称、位置和预览。直接戳一戳和回复通知使用正确的编号，兼容以前保存的最近使用和通知。

## Capabilities

### New Capabilities

- `boop-emoji-id` 区分默认表情的显示名与发送编号，兼容旧编号。

## Impact

只调整前端的默认表情查找、发送参数和通知解析。沿用现有本机存储和 VRChat 接口。
