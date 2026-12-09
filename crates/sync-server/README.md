# PostgreSQL 同步服务

当前 VRCX-Sakura 桌面端可以直接填写 PostgreSQL 连接参数。这里的 HTTP 服务供独立集成使用，并与桌面端复用 `crates/sync-postgres` 中的存储实现。首期支持好友备注。一套服务和一个 PostgreSQL 数据库对应一个同步空间，同一空间内获授权的设备共享备注和快照。不同同步空间用不同 PostgreSQL 数据库和服务进程。

## 启动

1. 准备独立的 PostgreSQL 数据库和登录角色。该角色需要可以在数据库中创建和管理自己的 `vrcx_sakura_sync` 架构与表。服务首次启动初始化表，保留已有数据。
2. 将 PostgreSQL 连接地址交给 `VRCX_SYNC_DATABASE_URL`。非回环数据库地址强制校验证书和主机名。私有 CA 可在 PostgreSQL URL 中配置 `sslrootcert`。
3. 为每台设备生成独立的随机凭据，将逗号分隔的凭据交给 `VRCX_SYNC_DEVICE_TOKENS`。每条用 32 至 256 个字母、数字、短横线或下划线。吊销一台设备时移除其凭据并重启服务。
4. 执行 `cargo run --release -p vrcx-0-sync-server`。服务默认绑定 `127.0.0.1:5278`。部署到容器时可用 `VRCX_SYNC_BIND` 显式配置内部监听地址。
5. 在服务前配置 HTTPS 反向代理，转发 `/v1/sync/` 路径、`Authorization` 和 `X-VRCX-Sync-Epoch` 请求头。代理允许最大 16 MiB 的请求体。客户端配置代理的 HTTPS 地址和自己的凭据。直连 HTTP 仅用于本机测试。

环境变量由进程管理器或密钥管理服务注入。PostgreSQL 登录信息和设备凭据不要写入仓库或访问日志。

桌面端入口为「设置 → 集成 → 数据库同步」。填写 PostgreSQL 主机与账号或连接串。连接预览确认后，备注仍从本机读取和保存；断线期间积累的改动会在重连后补传。另一个同步空间使用单独的本地数据目录。

## 同步协议

所有端点使用设备凭据。除 `GET /v1/sync/info` 外，请求还要发送该端点返回的 `epoch` 值作为 `X-VRCX-Sync-Epoch` 请求头。其他工具接入时也走这些接口，由服务统一维护版本、变更记录和上传回执。

| 方法与路径                                          | 用途                                         |
| --------------------------------------------------- | -------------------------------------------- |
| `GET /v1/sync/info`                                 | 查询空间标识、同步版本和协议版本             |
| `POST /v1/sync/push`                                | 提交操作 ID、记录标识和编辑前的版本          |
| `GET /v1/sync/pull?after=0&limit=100`               | 按提交顺序读取变更，每页可读 1 至 200 条     |
| `GET /v1/sync/snapshot`                             | 获取当前记录、删除标记及相同时间点的下载进度 |
| `POST /v1/sync/backups`                             | 创建只读的共享备注快照                       |
| `GET /v1/sync/backups`、`GET /v1/sync/backups/{id}` | 浏览或下载快照                               |

单条备注最多 64 KiB（以 UTF-8 编码后计）。快照最多 20,000 条。上传快照的 JSON 请求体上限为 16 MiB。读取当前完整快照时，服务也会按序列化大小估算并限制在 16 MiB 内。如果一次写入会使共享空间的完整快照超限，服务会拒绝该次写入，本地数据可保留在待同步队列中。删除标记也计入条数。增量拉取仍可分页使用。

## 快照和故障恢复

- 设备创建的快照独立于实时备注，仅包含同步范围内的记录。保留多份快照会消耗数据库空间。
- 为应对整个 PostgreSQL 实例或存储丢失，另行配置数据库提供方的独立备份。
- 从数据库备份恢复后，先停止服务和流量，再用相同的连接环境运行 `cargo run --release -p vrcx-0-sync-server -- --rotate-epoch`。确认命令成功后再恢复服务。客户端会发现同步基线已变化，并可保留本地数据后重新核对。
- 推送操作回执、变更记录和删除标记目前一直保留，以便长期离线的设备恢复后识别重复和冲突。

## PostgreSQL 集成测试

在独立的本地测试 PostgreSQL 实例创建名称以 `vrcx_sync_test` 起始的空数据库。把回环连接地址传给 `VRCX_SYNC_TEST_DATABASE_URL`，执行 `cargo test -p vrcx-0-sync-server --test postgres -- --nocapture`。测试会写入该库并刷新其同步基线。
