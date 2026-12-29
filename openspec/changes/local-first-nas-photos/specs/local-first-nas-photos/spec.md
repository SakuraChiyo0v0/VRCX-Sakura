## ADDED Requirements

### Requirement: 本地保存与单向补传

系统 MUST 让 VRChat 直接保存到本地，在后台将写完的截图补传到 NAS，保留两端原图。

#### Scenario: 离线后恢复

- **WHEN** 共享目录离线后重新可用
- **THEN** 未完成的截图自动重试，同名不同内容不能覆盖已有原图

### Requirement: NAS 维护索引

NAS MUST 就地更新既有照片索引，桌面端启用该模式后只从索引读取远端清单。

#### Scenario: 共享目录卡住

- **WHEN** 用户刷新图库或执行强制扫描
- **THEN** 只枚举本地及普通外部目录，保留已缓存的 NAS 历史记录
