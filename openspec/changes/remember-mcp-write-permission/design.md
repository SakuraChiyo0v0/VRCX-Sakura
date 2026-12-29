## Context

设置已有持久化键。

## Goals / Non-Goals

沿用用户选择，保持认证及局域网策略不变。

## Decisions

移除启动时的覆盖操作，复用现有读取逻辑。

## Risks / Trade-offs

已授权客户端可持续写入，提示用户手动关闭。
