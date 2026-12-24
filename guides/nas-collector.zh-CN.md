# NAS 好友历史采集器

家里所有电脑都关机时，NAS 仍可记录 VRChat 好友的上下线、可见位置、状态、模型及好友关系变化。采集器把记录先写到 NAS 的独立目录，再增量传到 Sakura 的 PostgreSQL 同步空间。桌面仍从本地副本查询历史。游戏日志、截图、备注和主动发出或撤回好友申请仍由桌面处理。

**启用前先升级参与同步的所有桌面，补回并停用[离线记录器](recorder.zh-CN.md)。** 旧版程序可能继续写入重复历史。先在桌面配置并初始化现有 PostgreSQL 同步空间，备份数据，完成同步和冲突处理。一个采集目录只绑定一个账号和空间。请勿挂载桌面数据目录或克隆已启用的目录来运行第二台采集器。新设备或出口地址变化可能触发 VRChat 二次验证、登录失效或账号限制。

## 准备独立目录

以下命令适用于安装 Docker Compose v2 或兼容版本的 Linux 主机，在仓库根目录执行。使用有权限运行 Docker 的普通用户，替换主机路径与账号 ID。选择 NAS 本机支持 SQLite 文件锁的持久目录，放在仓库和公共共享目录之外。重新打开终端后需要恢复这些环境变量。

```sh
export VRCX_COLLECTOR_HOME="$HOME/sakura-collector"
export VRCX_COLLECTOR_OWNER=usr_REPLACE-ME
export VRCX_COLLECTOR_UID="$(id -u)"
export VRCX_COLLECTOR_GID="$(id -g)"

umask 077
mkdir -p "$VRCX_COLLECTOR_HOME/data" "$VRCX_COLLECTOR_HOME/secrets"
chmod 700 "$VRCX_COLLECTOR_HOME" "$VRCX_COLLECTOR_HOME/data" "$VRCX_COLLECTOR_HOME/secrets"
key="$VRCX_COLLECTOR_HOME/secrets/key"
if [ ! -e "$key" ]; then
    (set -C && openssl rand -hex 32 > "$key")
fi
vi "$VRCX_COLLECTOR_HOME/secrets/postgres-url"
chmod 600 "$key" "$VRCX_COLLECTOR_HOME/secrets/postgres-url"
```

- `VRCX_COLLECTOR_OWNER` 填 VRChat 的 `usr_` 账号 ID。使用专用非特权用户，确保容器运行用户可以读两个凭据文件并写入 `data`。不指定 UID/GID 时均为 `10001`。
- `secrets/key` 只在首次安装生成。将这把密钥单独安全备份。丢失密钥将无法打开原目录或恢复其中的加密会话。密钥只保护会话等秘密，好友历史仍需依靠 NAS 权限和备份保护。
- `secrets/postgres-url` 只写一行连接串，格式为 `postgresql://USER:PASSWORD@HOST:5432/DATABASE?sslmode=verify-full`。特殊字符按 URL 规则编码。使用容器可以访问且与证书匹配的主机名。容器里的 `localhost` 指向采集器自身。非本机 TCP 连接未指定 `sslmode` 时默认校验证书和主机名。私有 CA 需将根证书只读挂载到容器并在连接串中用 `sslrootcert` 指定容器内路径。
- 使用专用的非超级用户访问既有同步空间。管理员可预先按[心跳实现](../crates/sync-postgres/src/dataset/collection.rs)创建 `vrcx_sakura_dataset.collection_control`，并核对[事件表](../crates/sync-postgres/src/dataset/events.sql)已初始化。两表齐备后，采集器无需建表、删除或访问备份的权限。不要把密码、数据库连接串、会话或密钥写入命令参数、镜像、仓库或普通日志。

数据库账号需要连接目标数据库，使用 `vrcx_sakura_dataset`，并读取以下六张表。写入权限可按列限制。

- `workspace` 只更新 `current_revision`。`changes`、`receipts` 只新增记录。
- `records` 和 `event_observations` 允许新增记录，分别只更新 `revision` 和 `source_row`。
- `collection_control` 允许新增心跳记录及更新心跳和交接状态。具体列见 `heartbeat` 与 `finish_release`。账号隔离由应用执行，上述表权限覆盖整个同步空间。
- 桌面端和 NAS 采集器都更新后，桌面端会核对 NAS 的连续采集时间，避免把休眠期间错过的心跳当成漏采。采集器拥有表时会自动添加 `coverage_start bigint` 和 `coverage_at timestamptz` 两个可空列。使用受限账号时，请由表所有者添加这两列并授予采集器读写权限。缺少这些列或相应写权限时仍沿用旧版补传规则。

## 登录、启动和启用托管

[Compose 示例](../crates/headless/compose.yaml) 使用只读根文件系统、独立数据挂载和两个只读凭据文件。它不开放入站端口，无需安装桌面程序或前端。容器需能主动连接 VRChat 和 PostgreSQL。

```sh
docker compose -f crates/headless/compose.yaml config --quiet
docker compose -f crates/headless/compose.yaml build collector
docker compose -f crates/headless/compose.yaml run --rm collector --login
docker compose -f crates/headless/compose.yaml up -d collector
docker compose -f crates/headless/compose.yaml exec collector sakura-collector --collector --health
```

在交互终端输入登录名、密码及按提示要求的验证码。登录命令校验账号并保存加密会话后退出。常驻服务只用已保存的会话恢复登录，容器重启策略为 `unless-stopped`。健康检查在启动期间可能暂时返回非零退出码。

1. 检查健康输出中 `healthy` 为 `true`。首次启动时 `status.active` 仍为 `false`，表示已就绪，尚未接手采集。
2. 打开 Sakura 桌面端的数据库同步设置，核对账号、同步空间和采集器状态。确认旧版写入端和记录器都已停用、旧记录已传完，再启用 NAS 托管。
3. 等待 `status.active` 为 `true`，再关闭电脑。可以用测试账号完成两次可观察的好友状态变化，检查 `lastUploadAt` 更新且 `pending` 清零。再次打开桌面，等待同步后检查历史有且只有各一条，补回历史不会重放提醒。时间延迟受两端同步周期和网络影响。

普通 `vrcx-0-headless` 保留原用法。容器入口已带 `--collector`。直接运行二进制时要显式加 `--collector`，并设置 `VRCX_COLLECTOR_DATA_DIR` 为数据目录的绝对路径、`VRCX_COLLECTOR_KEY_FILE` 与 `VRCX_COLLECTOR_DATABASE_URL_FILE` 为数据目录外的凭据文件路径，另设上述账号 ID。

## 可选的资料历史

以下两个开关各自默认为 `false`。修改后在相同环境下重新执行 `docker compose -f crates/headless/compose.yaml up -d collector`。重建容器和升级时保留开关、原有数据和密钥。

- `VRCX_COLLECTOR_REFRESH_PROFILES=true` 启用限速的好友资料检查，补充简介、链接和扩展字段变化。首次观察只建立对照。检查间隔内发生的多次修改可能只观察到最终值。
- `VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY=true` 允许向当前空间上传好友的扩展字段历史。关闭时新增的扩展历史只保留在 NAS，桌面看不到这些新增记录。关闭上传会撤销本机授权，不会删除已经上传的记录，也不改变桌面自己的上传选择。

**重新启用上传前先检查存量。** 健康检查的 `status.profilePending` 显示保留在 NAS 的待确认记录数。如果已有存量，只打开开关仍会暂停扩展上传，其他好友历史照常同步。按以下顺序停止服务、预览待传数量和字段范围，确认愿意上传此前和后续的变化时，在交互终端输入提示的记录数。取消时不保存授权。相同数据目录下的正常重启无需重复确认。

```sh
docker compose -f crates/headless/compose.yaml stop collector
export VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY=true
docker compose -f crates/headless/compose.yaml run --rm collector --confirm-profile-history
docker compose -f crates/headless/compose.yaml up -d collector
docker compose -f crates/headless/compose.yaml exec collector sakura-collector --collector --health
```

确认后应看到 `status.profileUpload=true`。允许补传的扩展记录计入 `status.pending`。

## 停电与恢复

从 `2.37.0-sakura.18` 起支持桌面暂存。`2.37.0-sakura.17` 及以前的托管桌面不会保存这份副本。无需给桌面挂载 NAS 目录或重新部署采集器。

从 `2.37.0-sakura.19` 起，打开「好友动态」即可查看本机暂存的上下线、位置、状态及签名、模型和简介变化。列表、分栏和个人资料的动态页沿用原来的显示方式。查看详情请悬停底栏「NAS 托管」。待核对记录在拉回正式历史前保留，拉取失败后会自动重试。两端记录时间或内容不同时，以核对结果为准。好友增删等仍按好友日志的同步流程处理。

1. **先确认托管。** 在每台需要提供保护的电脑上完成一次同步，确认同一账号处于「NAS 托管」。已确认过的旧版桌面即使在停电时升级，也能读取本机的托管记录。保持 Sakura 登录、连接 VRChat 并开启动态保存。
2. **停电期间保留本机数据。** 底栏悬停或打开「设置 → 集成 → PostgreSQL 数据同步 → 好友动态采集」。本机暂存包含约两分钟的近期重叠记录，部分可能已在 NAS 上。遇到断联、心跳中断或采集器报告缺口时，需核对的记录会保留在本机 SQLite 中，重启后继续。它们不占用正式历史条目，也不进入云备份。长时间断电请留意本机剩余磁盘空间。
3. **来电后保留原绑定。** 启动原 PostgreSQL 和采集器，确保桌面同步没有手动暂停。后台通常每 30 秒尝试同步，连续失败时重试间隔最多延长到 5 分钟。桌面等待采集器恢复、确认新心跳或缺口闭合、积压传完，再分批和同一空间的历史核对。回执丢失会用同一操作标识重试。补齐后各端通过正常同步看到历史，不会重新提醒。
4. **核对结果。** 「等待核对」可降到 0，「本机累计补入」只计算本机在这次托管中新增的记录。其他电脑先补入时，本机可能没有新增。正常采集时「本机已暂存」可以一直有少量记录。可能漏记的时段来自采集器最近一次报告，按本地时间显示。数据库不可达时显示上次已知报告。

暂存包括收到的上下线、可见位置、状态及签名、模型、有前后对照的简介、好友增删、昵称和信任等级变化。不会额外轮询资料或打开扩展字段上传。关闭动态保存后，仅保留好友关系等变化。没有桌面连接 VRChat、本机无法写入或旧版从未记录的变化，可能永久缺失。

2.38.0-sakura.4 的修复只影响桌面补传。采集器报告完整起止时间后，桌面跨批次核对缺口内同一好友、同一类变化的最后一条记录。如果稍后只有一条对应的 NAS 记录、内容一致且没有其他变化夹在中间，就采用已同步的 NAS 时间。比如桌面 11:43 看到改名，NAS 13:55 恢复时才看到同一次改名，最终显示 13:55。普通同步仍使用原时间窗口。仅报告最近一次缺口，无法确认的情况可能仍有重复，升级不会合并旧记录。

多台电脑使用各自的本地队列。根据账号、对象、变化内容和观察时间核对，保留可辨认的连续往返。通常匹配窗口为 8 秒，好友增删为 2 秒。各端可见内容不同、时间相差较大或有多个候选时，仍可能有重复。更换空间、恢复资料库、更换采集器或重新开启另一轮托管会隔离不匹配的旧记录。请在切换前等原空间完成核对，保留原始目录和密钥。

## 看状态和恢复

健康检查从本地状态文件读取，正常时返回 0。超过 90 秒未更新会标为 `stale`。没有新事件时 `lastUploadAt` 可以不变，查看 `lastSyncAt` 可判断最近一次成功同步。以下字段位于输出的 `status` 中。

| 现象                                               | 处理                                                                                                                       |
| -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `login=login_required`                             | 服务等待人工验证。按下方命令先停服务，再交互登录和启动，避免两个进程争用目录。                                             |
| `syncError=database`、`pending` 增长               | 检查 PostgreSQL 连接、证书和读写权限。已确认托管且仍能连接 VRChat 时，本地可继续记录，恢复后按队列补传。                   |
| `syncError=identity_mismatch`                      | 核对账号、原数据目录和同步空间，检查数据库是否回退到旧版本。恢复原有空间和进度，避免把原队列传到新库。                     |
| `syncError=assignment_conflict`                    | 核对是否已有另一台采集器、交接未完成或旧队列需要处理。保留原目录和密钥，不要强制覆盖现有绑定。                             |
| `syncError=local_storage`                          | 检查 NAS 的队列与历史库、磁盘空间和挂载权限。以上故障会按递增间隔重试，成功同步后清空 `syncError`。                        |
| `realtimeConnected=false` 或 `localWritable=false` | 检查 VRChat 网络、磁盘容量、挂载和权限。若状态文件也无法写入，请查看容器日志与最后更新时间。                               |
| `gapStart`、`gapEnd`                               | 最近一次可能漏记的时间段。结束时间为空表示仍未恢复。采集器停机、实时断线或本地不可写期间从未收到或保存的事件无法保证补回。 |
| 启动时报目录或身份错误                             | 检查是否已有进程、路径是否独立、原密钥和账号是否匹配。不要删除身份文件、重置数据库或重新生成密钥。                         |

```sh
docker compose -f crates/headless/compose.yaml stop collector
docker compose -f crates/headless/compose.yaml run --rm collector --login
docker compose -f crates/headless/compose.yaml up -d collector
```

**自动暂存期间仍保持 NAS 托管。** 已同步历史仍可在桌面查看，在线提醒继续按本机设置运行。需要切回独立模式时，先恢复采集器和数据库连接，在桌面发起退出托管并等待采集器结清允许上传的队列、桌面同步完成。确认已切回后再停容器。若设备损坏或队列无法结清，请保留原目录和密钥供核对，当前版本没有强制接管。

## 好友序号

在桌面打开「好友列表 → 更多 → 恢复好友序号 → 本机快照」。核对名单后可保存一次当前序号。快照按账号保存在本机数据目录的 `friend-numbers-*.json` 中，包含好友 ID、序号和用于识别重新加友的时间。请妥善保管。同步和恢复都不会覆盖这份文件。

恢复前可按昵称或序号搜索并核对变更，确认后会应用完整预览。旧号保留空位。新增和重新添加的好友排在后面。同步完成且双方好友 ID 完全一致时，NAS 采用桌面同步的序号。序号重复、未分配或名单不一致时不会覆盖 NAS 名单。历史日志保留采集当时的序号。
