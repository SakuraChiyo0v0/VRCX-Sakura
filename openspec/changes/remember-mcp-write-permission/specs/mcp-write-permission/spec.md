## ADDED Requirements

### Requirement: 保留外部 MCP 写入选择

外部 MCP 服务 SHALL 在启动时读取已保存的 VRChat 写入权限，无配置时默认关闭。

#### Scenario: 首次启动

- **WHEN** 没有保存过写入权限
- **THEN** 写入关闭

#### Scenario: 服务重启

- **WHEN** 用户打开或关闭写入后重启服务
- **THEN** 写入权限与最后一次选择一致
