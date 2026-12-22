## ADDED Requirements

### Requirement: 托管名单恢复

客户端 SHALL 在恢复写入前识别采集器已记录的好友新增，并在查询时保留原始历史。本规则取代 sync-v238-sakura 中的连续新增显示过滤。

#### Scenario: 延迟列表刷新

- **WHEN** 托管补传中的名单新增与同一采集器已确认的最近关系一致
- **THEN** 返回原历史的回执，不写入第二条新增

#### Scenario: 解除和实时事件

- **WHEN** 中间已有解除、同批包含解除或补传来自实时事件
- **THEN** 不使用名单恢复规则合并事件

### Requirement: 本机日志计数

客户端 SHALL 将 SQLite 触发器维护的 gamelog_revision 视为本机数据。

#### Scenario: 初始化同步

- **WHEN** 数据库已创建游戏日志变更计数
- **THEN** 同步清单排除该表，仍报告其他未知表
