# Sakura 共享缓存索引器

本工具面向已经启用 PostgreSQL 多设备同步的用户。它默认从存储端只读扫描 VRChat 的 Windows 缓存，向已存在的 Sakura 同步空间发布清单。它不登录 VRChat，不下载或转换游戏资源，也不需要安装桌面客户端。只有在存储端显式启用旧版清理、授予权限并收到确认请求后，索引器才会删除指定的旧版场景。不同电脑用同一 VRChat 账号、同一同步空间、同一库 ID 即可查看同一份清单。

## 选择目录

- 把游戏当前使用的 `Cache-WindowsPlayer` 目录作为索引根。它通常在 VRChat 配置 `cache_directory` 指向的父目录内。必须包含 `vrc-version` 和 `__info` 两个普通文件。未配置自定义目录时可使用游戏默认目录。
- 在存储端使用实际文件系统路径。例如游戏机通过文件共享访问 `\\storage\games\Cache-WindowsPlayer`，NAS 上索引的是这份共享对应的本地目录。浏览端不需要挂载。请先确认游戏和索引器看到同一批版本目录。
- 每个目录指定一个稳定的 `VRCX_CACHE_STORE`，支持 1 至 64 个英文字母、数字、连字符或下划线。同一空间和账号下，每个库只运行一个发布者。各设备使用独立缓存时请分开设置库 ID。同一目录换了挂载路径可保留 ID，换到不同目录请使用新 ID。
- 共享清单只帮助查看和核对。选择库不会让游戏自动改用该目录，也不协调多台游戏客户端同时写同一个缓存。

## 连接与权限

1. 先在桌面端配置并确认 PostgreSQL 同步。索引器检查现有同步空间，启动时不会创建新的同步空间。
2. 在仓库外创建一个仅运行账号可读的单行文本文件，内容是 PostgreSQL 连接 URL。连接其他主机且没有指定 `sslmode` 时自动启用 `verify-full`。容器内的数据库主机名须能解析到实际服务器。
3. 指定当前 VRChat 账号的 `usr_…` ID。库名仅作显示，不能带路径。默认只读挂载资源目录。容器的 UID 和 GID 须有目录遍历和文件读取权限。不要向索引器提供登录 Cookie、游戏密钥或 SSH 权限。
4. 使用自己的可信数据库。首次发布会在 `vrcx_sakura_dataset` 下建立 [两张附加表](../sync-postgres/src/dataset/cache.sql)，需要建表权限，也可以由管理员事先执行该 SQL。索引器需要读取和锁定空间标识，并读写 `cache_stores`。桌面需要读取两表、对快照行加共享锁以及写入 `cache_worlds`。应用中的账号筛选不限制拥有直接 SQL 访问权的数据库使用者。一个缓存文件夹若混用多个账号，发布的是该目录的整体清单。

## Docker Compose

以下命令从仓库根目录执行。示例使用占位路径与账号，务必按实际环境替换。在宿主机编译前，确认本机可使用 Docker Compose 和访问构建依赖。

```sh
export VRCX_CACHE_ROOT=/srv/games/Cache-WindowsPlayer
export VRCX_CACHE_DATABASE_FILE=/srv/sakura/secrets/postgres-url
export VRCX_CACHE_OWNER=usr_REPLACE_ME
export VRCX_CACHE_STORE=home
export VRCX_CACHE_LABEL="Home NAS"
export VRCX_CACHE_UID=10001
export VRCX_CACHE_GID=10001

docker compose -f crates/cache-indexer/compose.yaml config --quiet
docker compose -f crates/cache-indexer/compose.yaml build
docker compose -f crates/cache-indexer/compose.yaml run --rm cache-indexer --check
```

`--check` 只读取资源目录并输出条目数、场景包数和跳过的目录数。它不会连接数据库。Compose 配置仍需要所有变量及可读的连接文件。确认统计合理后再执行发布。

```sh
docker compose -f crates/cache-indexer/compose.yaml run --rm cache-indexer --once
docker compose -f crates/cache-indexer/compose.yaml up -d
docker compose -f crates/cache-indexer/compose.yaml logs --tail 20
```

`--once` 完成一次扫描与发布后退出。服务默认使用 `--watch`，每轮结束后等 90 秒再扫描。重复扫描会复用大小、修改时间和锁状态相同的完整条目分类。运行时没有对外监听端口。要暂停可执行 `docker compose -f crates/cache-indexer/compose.yaml stop`，不会删除已发布的快照。

## 直接运行

安装 Rust 工具链后在仓库根目录执行。使用与上面相同的环境变量。`--check` 只需设置 `VRCX_CACHE_ROOT`，本机没有容器 UID 和 GID 的要求。

```sh
cargo build --locked --release -p vrcx-0-cache-indexer
./target/release/vrcx-0-cache-indexer --check
./target/release/vrcx-0-cache-indexer --once
./target/release/vrcx-0-cache-indexer --watch
```

Windows 下使用 `target\release\vrcx-0-cache-indexer.exe`。优先在文件直接所在的主机执行。远程挂载上首次扫描可能很慢。

## 按需启用旧版清理

桌面和索引器都需要 `2.37.0-sakura.15` 或更新版本。`2.37.0-sakura.14` 的索引器和默认的 `--watch` 只发布清单。仅查看、识别时无须下列配置。建议先在隔离的缓存副本上验证。

1. 确认同一库只有一个索引器，已发布过一次快照。管理员在该同步库执行[可选控制表 SQL](../sync-postgres/src/dataset/cache_cleanup.sql)。它依赖 `cache_stores`，不会随常规同步自动创建。
2. 下例假设已有可用的桌面同步账号 `sakura_desktop` 和专用索引账号 `sakura_indexer`，请按实际角色替换。索引器需要读取空间标识并加行锁。PostgreSQL 的行锁要求至少一列可更新。桌面保留原有同步和识别权限，清理额外需要读取控制表和更新请求列。
3. 只给索引器的系统账号开放目标缓存的必要写权限，包括版本目录的重命名和文件删除。不要开放其他共享目录。所有能修改控制表的数据库账号都应视为可信操作者。界面中的账号和库筛选不能隔离直接执行 SQL 的用户。不同信任范围使用独立数据库。

```sql
GRANT USAGE ON SCHEMA vrcx_sakura_dataset TO sakura_indexer;
GRANT SELECT, UPDATE (singleton) ON vrcx_sakura_dataset.workspace TO sakura_indexer;
GRANT SELECT, INSERT, UPDATE ON vrcx_sakura_dataset.cache_stores TO sakura_indexer;
GRANT SELECT ON vrcx_sakura_dataset.cache_worlds TO sakura_indexer;
GRANT SELECT, INSERT, UPDATE ON vrcx_sakura_dataset.cache_cleanup TO sakura_indexer;
GRANT SELECT, UPDATE (ticket, issued_at, payload, reply)
    ON vrcx_sakura_dataset.cache_cleanup TO sakura_desktop;
```

复用上面的环境变量，先核对合并配置。决定启用清理时才执行以下命令。叠加配置只将 `/cache` 改为可写，容器其余目录保持只读，沿用非特权用户、连接文件和原有 PostgreSQL 连接，无须开放端口。

```sh
docker compose -f crates/cache-indexer/compose.yaml -f crates/cache-indexer/compose.cleanup.yaml config
docker compose -f crates/cache-indexer/compose.yaml -f crates/cache-indexer/compose.cleanup.yaml up -d --build
```

直接运行时使用 `--watch-cleanup`。进程约每 3 秒读取一次请求，每轮约 90 秒更新清单。新进程在旧进程的 30 秒心跳过期后才能接管。切换后若暂时只读，请等待下一轮发布再刷新。

**在桌面上操作**　先退出所有使用该库的游戏。选择「工具 → 下载测速 → 资源缓存 → 清理旧版本」。默认不选择任何项。批选只包含当前版已完整缓存的旧副本。若当前版尚未缓存，须逐项勾选并留意下次进入需要重新下载。桌面先刷新清单、向 VRChat 核对当前版本，确认前展示所选库、大小和逐项版本。复核结果有效期 5 分钟。若清单过长，应用会先列出已经核实的部分，留出确认时间。其余勾选项可在结果页继续复核并单独确认。确认后将旧版标识、原清单元数据、核对结果和是否允许清除仅存旧版发到控制表。请求不包含任意路径或命令参数。

**结果与停用**　同一库一次只接受一个请求，20 秒内未被认领的请求不会执行。存储端核实清单、标记、锁和版本，跳过无法确认的条目，执行后重新发布并逐项回执。掉线或超时不自动重试。请刷新清单后再判断，关闭客户端无法取消已提交的清理。若文件系统在重命名后报错，可能残留以 `.sakura-cleanup-` 开头的暂存目录，请先检查内容。删除无法撤销。停用前等当前任务结束，再用 `docker compose -f crates/cache-indexer/compose.yaml up -d --force-recreate` 恢复默认模式和只读挂载，收回额外写权限。直接运行时停止清理进程，改用 `--watch`。

## 验收与排错

- 两台桌面打开 **工具 → 下载测速 → 资源缓存**，选择同一共享库，刷新后对比扫描时间和场景包数量。刷新只重新读取共享快照。游戏新增资源要等索引器下一轮发布。
- 输入一个已到访世界的链接，点「核对世界」。匹配成功后，另一端刷新即可看到名称、上次核对时间和版本情况。从 `2.37.0-sakura.15` 起，桌面点「识别最近的世界」会自动查完近期记录和已有关联，切换应用内页面也会继续。每核对 20 个自动保存一次，可随时停止和续查。世界名称和 ID 可能涉及非公开内容，请只在信任的同步空间使用。
- 「版本不同」支持区分文件变化和变体变化。新旧版本可能同时在盘上，每行代表一个目录。锁标记只代表检测到锁文件。目录匹配不能保证游戏将复用。清单不包含游戏包、原始日志、下载 URL、访问令牌或绝对路径。
- 共享库没有出现时，检查账号 ID、同步空间、同步暂停状态、目录标记、数据库权限和索引器输出。没有挂载、读取错误、超过 50,000 个版本或清单超过 16 MiB 时不覆盖上一次快照。超过 5 分钟未更新会标记为旧快照。数据库不可达时仅当前已读取的页面可保留快照。
- 清单和世界关联不进入常规同步修订或 Sakura 资料备份。目录消失后历史关联保留在数据库，但不在当前快照中返回。相同资源重新出现时可以复用曾经的识别结果。重新核对才能确认当前版本。停止索引器后数据库中的历史清单会保留。
