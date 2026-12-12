# NAS 采集器验证记录

2026-12-12 先在 Windows 开发环境验证，再按授权在 NAS 部署。本机 PostgreSQL 18 使用回环地址、专用临时实例和独立空库，SQLite 使用临时目录及合成账号。本机测试不依赖真实账号或 NAS。

## 本机验证

| 范围                 | 方法和结果                                                                                                                                                                                                                                                                                                           |
| -------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 本机生成、查询与提醒 | 同步协议、持久层、实时业务、应用层及账号隔离共 1,496 项通过，2 项真实消息回放和 1 项性能基准按原条件跳过。离线记录器设置和补回另有 32 项通过。                                                                                                                                                                       |
| 多台桌面             | [三份 SQLite 的测试](../../../crates/persistence/src/feed/query/tests.rs)模拟两台桌面与采集器相差正负 20 秒，按真实写入、导入、重复拉取、搜索及重启路径验证。独立的[实时业务测试](../../../crates/application-realtime/src/realtime/service/host/friend_baseline_tests.rs)核对当前状态和提醒仍产生，历史不重复投递。 |
| PostgreSQL           | 存储层 1 项、桌面 6 项和采集器 1 项集成测试分别使用新空库，显式执行需要外部数据库的忽略用例。覆盖备份恢复、资料授权、清理和去重、合并中断、两个桌面副本与 NAS 正常交接。桌面普通同步另有 10 项单测通过。                                                                                                             |
| 采集器恢复           | [采集同步测试](../../../crates/collector-sync/src/tests.rs)关闭测试连接池模拟断库，保存三条变化，重开队列后模拟服务端提交成功、客户端未记回执。原操作重放后远端仍为三条。故意阻止 SQLite 队列插入模拟磁盘失败时，业务记录一同回滚。                                                                                  |
| 归属与隐私           | 错账号、错空间、版本回退、旧交接版本、实例竞争、心跳过期、资料撤权与存量再次授权、跨过无关数据和删除后旧副本重放均有测试。心跳不增加业务版本。                                                                                                                                                                       |
| 登录与容器入口       | 无界面程序 9 项单测、1 项命令行集成测试通过。加密会话重开、密钥缺失、模拟二次验证、远端操作拦截和凭据脱敏通过相关测试。Compose 配置解析通过。按镜像文件范围解析 Linux x86_64 和 aarch64 依赖，均不引入 Tauri 或桌面宿主。                                                                                            |
| 桌面与界面           | 后端分层检查 32 项通过。重新生成桌面绑定，核对两个采集命令、状态和托管读取标志。前端 15 个文件共 139 项测试及类型、格式和静态检查通过。                                                                                                                                                                              |

## 复测入口

数据库测试只用于专用的本机空库，每个场景分别新建。通过安全的本地环境注入连接信息，勿将密码写入命令、日志或仓库。存储层与采集器使用 `VRCX_DATASET_TEST_DATABASE_URL` 和 `vrcx_dataset_test` 前缀。桌面使用 `VRCX_DATASET_DATABASE_URL` 和 `vrcx_dataset_desktop_test` 前缀。保持 `VRCX_DATASET_PROFILE_COPY` 未设置。

```sh
cargo test --locked -p vrcx-0-sync-postgres --test dataset -- --nocapture
cargo test --locked -p vrcx-0-collector-sync --lib -- --include-ignored
cargo test --locked -p vrcx-0-runtime-host-desktop --lib dataset_sync
cargo test --locked -p vrcx-0-runtime-host-desktop --lib two_desktops_only_read_nas -- --ignored
cargo test --locked -p vrcx-0-headless --features vrcx-0-platform/sakura-build
cargo test --locked -p vrcx-0 --test backend_architecture
npm run typecheck
openspec validate add-nas-social-collector --strict --no-interactive
```

## NAS 部署验证

2026-12-12 通过 Kura 在 Linux x86_64 NAS 上执行。以下检查只涉及本次部署，不在现有同步空间写入模拟历史或中断其他服务。

- 本机 Docker 引擎不可用，改在 NAS 上构建。由于软件源访问缓慢，使用按锁文件校验的离线依赖、构建镜像自带的编译器和 CA 证书。限制为两路编译，关闭链接时优化，使用 `opt-level=0`。离线 `cargo build --release --locked` 及镜像导出成功。该构建验证了 Linux 运行路径，尚未测量长期资源占用，也未验证仓库 Dockerfile 的在线下载步骤。
- 对现有 PostgreSQL 16 同步空间预建独立控制表并配置专用登录角色。实测容器内连接成功，检查角色无超级用户、建表、删除历史或读取备份的权限。通过 `EXPLAIN` 检查心跳、交接、版本、历史、索引、回执和事件写入权限，不执行写入。
- Compose 配置、登录脚本语法、运行库及许可证文件检查通过。容器以 UID/GID 10001 启动，只读根目录，凭据只读挂载，独立数据目录可写。没有发布端口，进程未监听 TCP 入站连接。容器中只有采集器主进程，能解析 PostgreSQL 和 VRChat 域名。
- 在同一 Docker 网络中使用临时非特权容器，对 [VRChat API 和实时服务](../../../crates/core/src/vrchat_endpoints.rs) 的两个默认域名分别建立 TLS 1.3 连接，证书与主机名校验通过。此检查不涉及账号认证或实时消息收发。
- 首次启动报告 `login_required`、`localWritable=true`、`active=false`，控制表为空。向采集器发送停止信号后状态变为 `stopped`，退出码为 0。按原挂载再次启动后恢复等待登录，待传数量为零。登录前健康检查返回非零，不能据此认定已开始采集。
- 用户在交互终端完成二次验证后，常驻容器恢复已保存的会话。登录状态为 `authenticated`，实时连接、持久目录写入及数据库连接正常，`healthy=true`，待上传为 0。PostgreSQL 中同一条控制记录的心跳约 30 秒后再次更新，`ready=true`、`managed=false` 与采集器的 `active=false` 一致。此时仍由桌面记录，尚未验证托管后的好友事件写入。

## 待实机验收

1. 按[部署指南](../../../guides/nas-collector.zh-CN.md)在支持托管的桌面端完成交接，核对 `active=true`。
2. 关闭全部桌面，用另一测试账号产生上线和换房。先核对 PostgreSQL 中两条记录，再依次打开两台桌面，核对各两条历史和零次旧提醒。再次换房时核对两台桌面的实时提醒以及远端仅新增一条。
3. 分别中断测试库、重建容器、断开 VRChat 和触发人工登录。核对待传数量、恢复时间及可能缺失的时段。数据库中断期间已落盘的数据应补传。实时断线、进程停止或存储不可写期间未观察或未保存的变化无法保证补回。
4. 验证交接受阻时原归属保留。恢复测试环境后切回独立模式，确认桌面追至最后业务版本，再停止采集器。保留脱敏结果后归档。
