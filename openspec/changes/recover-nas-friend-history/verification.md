# NAS 停电与恢复验证

## 验证范围

本地测试使用独立临时 SQLite 资料库和仅监听回环地址的 PostgreSQL 18.4。每个 PostgreSQL 用例使用全新空库。桌面及采集器走实际同步代码。关闭客户端连接池和重建进程内运行时模拟断电、断联及重开。未操作家庭 NAS，未向 VRChat 发送测试事件。

## 结果

- SQLite 对比独立记录与暂存的上下线、位置、状态签名、模型和简介内容。名单增删、昵称、信任变化进入暂存，主动好友申请和撤销沿用正式路径。模拟写失败时名单和队列一起回滚。更换资料库身份后旧队列停用。扫描和云备份排除暂存。
- `standby_power_loss_two_desktops_restart_and_lost_receipt` 覆盖旧版离线升级、应用重启、数据库先恢复、旧心跳、积压未清、写入失败提示、错误设备、删除请求、丢失回执及交接。两台桌面各暂存 3 条，包含 NAS 已有的变化、两端相同的变化和各自独有的变化。最终共享库和两台桌面各有 4 条，桌面合计补入 3 条，原记录的时长和时间未改。
- `standby_drains_large_queue_without_reviving_deletions_or_folding_returns` 覆盖缺口仍开放、分批上限和跨重启继续。1,029 条中第一轮处理 1,024 条，重启后处理剩余 5 条。新增 1,028 条，已删除的历史没有因延迟副本而恢复。四秒内的三次连续位置变化均保留。
- 前端测试覆盖启动时数据库不可用、恢复、暂存数量、动态保存关闭、实时连接中断、上次缺口时间、切换账号和暂停同步。浏览器使用模拟状态渲染真实设置及底栏组件，核对浅色、深色、窄窗口和 11 种语言。

## 复核入口

- `cargo test --locked -p vrcx-0-persistence --lib standby`
- 为每个用例单独指定本机空白测试库，库名前缀为 `vrcx_dataset_desktop_test`，通过 `VRCX_DATASET_DATABASE_URL` 传入连接。分别执行 `cargo test --locked -p vrcx-0-runtime-host-desktop --lib <用例名> -- --ignored --nocapture`。
- `npm test -- NasSegment DatasetCollector DatasetSyncSettingsGroup sakuraMessages`

现场停电时所有设备都缺席、旧版从未保存的变化及跨设备时钟偏差超出匹配窗口的情况，无法保证还原或去重。
