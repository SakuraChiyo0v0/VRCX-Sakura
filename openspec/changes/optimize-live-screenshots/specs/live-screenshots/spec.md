## ADDED Requirements

### Requirement: 安全处理连拍

截图助手 SHALL 限制重型任务并发，保留原图像素和作者信息。

#### Scenario: 图片未写完

- **WHEN** PNG 不完整或校验失败
- **THEN** 不发布编辑结果

### Requirement: 合并图库

图库 SHALL 优先展示匹配的本地副本。

#### Scenario: 两个根目录包含对应副本

- **WHEN** 查询合并图库
- **THEN** 优先使用本地索引，只统计一次。移除本地条目并重新导入归档索引后显示 NAS 副本

### Requirement: 受限同步

上传器 SHALL 限制单轮处理量并保留校验失败的原图。

#### Scenario: 副本缺失

- **WHEN** 巡检发现目标不存在
- **THEN** 记录异常并保留本地照片
