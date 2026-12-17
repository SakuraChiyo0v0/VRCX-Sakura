## ADDED Requirements

### Requirement: Unified managed feed

The desktop SHALL show committed feed observations for the active owner alongside synchronized history with the same controls and without per-row source indicators.

#### Scenario: Offline reading and restart

- **WHEN** 托管桌面离线保存好友动态后重启
- **THEN** 表格、分栏、筛选、搜索和翻页均可读取本机记录，并遵循账号和隐藏规则

#### Scenario: Open page

- **WHEN** 当前账号收到新的已保存动态
- **THEN** 已打开的视图刷新，不插入第二份未经核对的实时事件，不重放提醒

### Requirement: Continuous recovery

The desktop SHALL retain pending observations through a failed pull and converge to canonical records on recovery.

#### Scenario: Interrupted recovery

- **WHEN** 补传已提交但正式历史尚未拉回
- **THEN** 本机仍可读取原记录，重试使用原操作编号

#### Scenario: Overlap

- **WHEN** 同一变化既有本机观察又有正式历史
- **THEN** 优先展示正式历史，保留真正的连续变化，核对后遵守已有删除结果

### Requirement: Quiet status

The desktop SHALL reserve prominent warnings for risk of missing observations.

#### Scenario: Protected outage

- **WHEN** NAS 断开而本机仍正常保存
- **THEN** 底栏不显示暂存数量，悬停和设置保留详细信息

#### Scenario: Capture unavailable

- **WHEN** NAS 不可用且本机无法记录
- **THEN** 底栏明确提醒可能漏记
