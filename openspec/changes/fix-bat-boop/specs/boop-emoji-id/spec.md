## ADDED Requirements

### Requirement: 默认蝙蝠表情的发送与兼容

Sakura SHALL 将 Bats 作为一个默认表情展示，发送时使用 `default_bat`，读取时兼容 `default_bats`。

#### Scenario: 选择蝙蝠发送或回复

- **WHEN** 用户从默认表情或最近使用选择 Bats 并点击发送
- **THEN** 直接戳一戳与回复通知均只发送一次，使用 `emojiId` 字段且不带库存物品

#### Scenario: 读取新旧记录

- **WHEN** 最近使用同时包含两个编号
- **THEN** 按最近一次的位置显示一项，读取时不改写记录，下次成功发送表情后只保留正确编号

#### Scenario: 显示旧通知

- **WHEN** 编号、图片字段或旧版戳一戳消息以单数或复数标识蝙蝠
- **THEN** 显示同一张蝙蝠预览，只移除与已识别表情匹配的戳一戳后缀
