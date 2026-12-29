# 本地截图与 NAS 图库

适用于已初始化的 PostgreSQL 照片索引。保留 VRChat 的按月分目录设置。安装客户端更新不会自动修改 VRChat 配置，也不会自动安装这些独立任务。

## Windows

1. 备份 VRChat 的 `config.json`。把 `picture_output_folder` 改到本地可写目录，保留按月分目录，重启 VRChat。
2. 在 VRCX-Sakura 的应用数据目录（默认 `%APPDATA%\VRCX-Sakura`）创建 UTF-8 文件 `photo-sync.json`。使用现有图库的 UNC 路径，包含完整共享名，不带末尾分隔符。

```json
{
    "localRoot": "D:\\Photos",
    "nasRoot": "\\\\NAS\\VRChat\\Photos"
}
```

3. 用有共享目录写权限的登录用户运行 Python 3.11 以上版本。通过任务计划程序在登录后和每分钟执行一次 `pythonw.exe -I -B -X utf8 "<脚本目录>\photo_sync.py" "<应用数据目录>\photo-sync.json"`，设置已有实例运行时跳过，超时 15 分钟。先用 python.exe 运行一遍并查看配置旁的 `photo-sync.log`。
4. 重启 VRCX-Sakura，保持 PostgreSQL 同步空间连接。本地目录必须与配置相符。首次打开可直接使用旧缓存，后台刷新远端索引。未配置的电脑保留原来的目录扫描行为。

任务只处理 `YYYY-MM` 目录下的图片。稳定 60 秒后上传，临时文件通过 SHA-256 校验才发布。同名不同内容会带摘要后缀。每次成功都在本地 SQLite 保存回执，已确认的版本不再访问共享目录。离线时仍可拍照。删除远端文件不会自动补回，删除本地文件也不会向远端传播。保留本地原图会持续占用空间。

## NAS

模板适用于 Linux systemd、Python 3.11+ 和名为 postgres 的 PostgreSQL 容器。确认现有图库只对应一个工作空间，数据库名为 postgres，容器内 postgres 系统用户可通过本机套接字使用容器配置的数据库角色。无需在脚本中保存密码。

- 将两个 Python 脚本放入仅管理员可写的 `/opt/vrcx-photo-index`。核对服务文件的实际照片路径和 UNC 映射，`%H` 是 NAS 主机名。
- 在脚本目录运行 `python3 -B nas_index.py /volume1/VRChat/Photos '\\\\NAS\\VRChat\\Photos' --full`，核对已有记录、待写入和缺失数量。默认只读。添加 `--apply` 后才会提交。
- 将 service 和 timer 放入 `/etc/systemd/system`，执行 `systemctl daemon-reload` 和 `systemctl enable --now vrcx-photo-index.timer`。用 `systemctl status vrcx-photo-index.service` 核对最近一次执行结果。
- 每分钟检查变动月份，每小时复核文件名。正常上传只新增文件。手工原地编辑历史照片后，可在磁盘空闲时用 `--verify --apply` 复核文件大小和修改时间。已有索引不物理删除。旧客户端正在扫描时写入会延后。
- 索引提取 PNG 中的 VRCX 描述和 VRChat XMP。其他图片按文件名或修改时间入库，原图按需读取。

## 验证与停用

在仓库根目录运行 `python -B scripts/photo-sync/test_photos.py`。停用时先确认待传照片已经保存，禁用 Windows 补传任务和 NAS 定时器，移走 `photo-sync.json`，恢复 VRChat 保存目录后重启两个客户端。无需删除原图或清空数据库。
