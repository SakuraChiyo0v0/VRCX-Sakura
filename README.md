# <img src="images/brand/VRCX-Sakura.svg" width="36" height="36" alt="" /> VRCX-Sakura

**基于 VRCX-0，增加 PostgreSQL 多设备同步、资料历史、语音转写与翻译、图片本地缓存。**

[![Release](https://img.shields.io/github/v/release/SakuraChiyo0v0/VRCX-Sakura?style=flat-square)](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest)
[![Windows build](https://github.com/SakuraChiyo0v0/VRCX-Sakura/actions/workflows/sakura-release.yml/badge.svg?branch=master)](https://github.com/SakuraChiyo0v0/VRCX-Sakura/actions/workflows/sakura-release.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)](LICENSE)

**简体中文** · [English](README.en.md) · [下载 Sakura](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest) · [更新记录](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases)

## 致谢与项目定位

Sakura fork 自 [Map1en / VRCX-0](https://github.com/Map1en/VRCX-0)。好友与房间、世界与模型、群组、活动时间线、截图管理和 Chatbox 等基础能力来自 VRCX-0。感谢 Map1en 和上游贡献者维护这些功能。常规功能与用法见 [VRCX-0 中文文档](https://github.com/Map1en/VRCX-0/blob/master/README.zh-CN.md)。

**VRCX-Sakura 由个人开发者独立维护，维护者与 VRCX 及 VRCX-0 的开发人员均无关联。**

Sakura 的「关于」页面会从 GitHub 获取贡献者名单。暂时无法访问 GitHub 时，显示随版本附带的名单。

Sakura 的流式语音识别参考了 Kikitan Translator。感谢项目作者和贡献者公开这套实现。 [Kikitan Translator](https://github.com/YusufOzmen01/kikitan-translator)

### 为什么另建仓库

Sakura 源于维护者自己的使用需求，例如在几台电脑之间同步 VRChat 记录。PostgreSQL 同步和语音工具等增强功能由 Sakura 维护者在本仓库开发和发布，相关反馈也在这里处理。整合其他开源工具的能力时，Sakura 会注明功能来源和适用的许可。

**稳定性说明**。Sakura 目前尚未经过广泛测试，日常使用中可能遇到稳定性或兼容性问题。如果你优先考虑稳定性，建议使用 VRCX-0 的正式发布版。 [下载 VRCX-0](https://github.com/Map1en/VRCX-0/releases/latest)

Sakura 会继续跟随 VRCX-0 主线。遇到对上游用户也有价值的功能，或能独立复现和验证的通用修复，我们会视情况按上游流程反馈。可以先提交 Issue 说明场景和复现步骤，适合独立合入的修复也可以整理成 PR。是否纳入由上游维护者决定。 [上游贡献指南](https://github.com/Map1en/VRCX-0/blob/master/CONTRIBUTING.md)

本页介绍当前源码。已安装版本所包含的功能以对应的 [Release 说明](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases) 为准。

## 维护原则

- **本地优先**。新增同步路径保留本机写入，连接恢复后再补传。
- **跟随上游**。基础功能优先沿用上游实现，Sakura 的增强功能尽量复用现有入口，降低后续同步上游的成本。
- **验证关键流程**。同步、恢复和发布前，检查失败后的恢复路径以及旧数据能否继续使用。

## Sakura 增加了什么

| 能力                      | 具体用途                                                                                                                                            |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| **PostgreSQL 多设备同步** | 同步好友动态、房间日志、玩家进出记录等本地业务数据。应用继续写入本机，断线期间的改动会在恢复连接后补传。                                            |
| **PostgreSQL 备份与恢复** | 将本地数据备份到 PostgreSQL，或从另一台设备预览并恢复云端备份。                                                                                     |
| **语音转写、翻译与朗读**  | 用麦克风实时转写，可把原文或译文发送到 VRChat Chatbox，也可以用系统语音朗读文字。                                                                   |
| **表情与缩略图缓存**      | 已加载的默认表情、头像、世界封面等可从本机读取。发现新版缩略图时先显示旧图，新图加载成功再替换。                                                    |
| **截图模型记录**          | 启用截图助手后，Sakura 会在能确认模型时记录拍照使用的模型。可从截图详情打开模型，或到「工具 → 截图 → 模型」按模型找照片。截图入库后会自动更新分类。 |

## 下载与更新

当前 [Sakura Releases](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest) 提供 Windows x64 安装版。

| 文件                                 | 使用方式                   |
| ------------------------------------ | -------------------------- |
| `VRCX-Sakura_<版本>_x64-setup.exe`   | 双击安装。                 |
| `VRCX-Sakura_<版本>_x64-Windows.zip` | 解压后运行里面的安装程序。 |

版本号采用 `上游版本-sakura.修订号`。例如 `2.37.0-sakura.1` 表示基于 VRCX-0 2.37.0 的第 1 次 Sakura 发布。应用内检查更新使用本仓库的发布渠道。

## 使用增强功能

### 资料历史

在自己的资料或好友资料里，点击「个人简介」右侧的时钟。上方可多选个人简介、简介链接、昵称、状态、状态签名、正在使用的模型、个人头像和资料背景，选择会保存在这台设备上。每条记录直接显示改动，右侧是 Sakura 观察到变化的时间。页面使用现有好友动态和资料日志，也会在日常读取资料时记录新增字段。

新增字段历史默认保存在本机。等同一同步空间内的所有客户端升级到支持资料历史的版本后，可在 **设置 → 集成 → PostgreSQL 数据同步 → 资料历史上传** 中逐台启用。启用后，这些变更会随现有同步和云端备份发送到用户配置的数据库。无需配置 PostgreSQL 即可在本地记录与查看。

### PostgreSQL 同步与备份

需要清理旧记录时，在 **设置 → 集成 → PostgreSQL 数据同步** 点击 **查找重复**。Sakura 会比对本机与数据库中的好友动态、好友记录和资料变更，预览可确认的重复条数。确认后每组保留一条，其他设备会在同步时收到删除，完成通知会列出合计和两端各自清掉的条数。同一条记录两端都存在时，合计只算一条。涉及本机清理时，应用会先在数据目录的 `dedup-backups` 保存恢复包。

1. 打开 **设置 → 集成 → PostgreSQL 数据同步**。
2. 用连接串或主机、端口、数据库名和账号密码连接自己的 PostgreSQL。首次初始化时，数据库角色需要有创建同步架构和表的权限。
3. 选择 **测试并预览**，核对参与同步的数据，再点 **确认并启用同步**。其他设备连接同一个数据库即可同步。应用运行时会自动同步，也可以点 **立即同步**。
4. 要迁移或保留完整快照，可选择 **备份到云端**。恢复时，先从云端备份列表选择 **预览恢复**。

PostgreSQL 是可选的，应用默认使用本地 SQLite。同步会合并内容相同的资料刷新时间，以及内容一致、到期时间相差不超过 5 秒的已读且已过期通知。有共同历史的浏览记录会合并两端新增的次数。其他冲突可在同步页比较并选择保留哪个版本。日常同步范围以应用预览为准，登录凭据、图片缓存和设备内部状态留在本机。

### 语音与翻译

打开 **工具 → 语音与翻译**，选择 **语音转写**、**翻译** 或 **文字朗读**。点击 **开始监听** 后可以切换页面，识别和 Chatbox 发送会继续在后台运行。回到语音工具点击 **暂停监听** 即可结束。使用 Chatbox 发送前，请在 VRChat 中启用 OSC。

翻译模式下可在输入设备右侧选择 **Google 翻译** 或 **百度翻译**。使用百度翻译时，填写百度翻译开放平台「通用文本翻译」的 App ID 和密钥，Sakura 会在本机加密保存。监听时麦克风音频发送给 Bing 语音识别，识别原文发送给所选翻译服务。 [百度翻译开放平台](https://fanyi-api.baidu.com/product/113)

## 从源码构建

Windows 构建需要 Node.js 24.10 或更新版本、npm 11.5 或更新版本、稳定版 Rust、PowerShell 7，以及装有 C++ 桌面开发组件的 Visual Studio Build Tools。将 LLVM 的 `bin` 目录加入 PATH，供 Rust 链接使用。

```powershell
git clone https://github.com/SakuraChiyo0v0/VRCX-Sakura.git
cd VRCX-Sakura
npm ci
npm run tauri:build:sakura
```

本地安装包位于 `target/release/bundle/nsis/`。

## 参与改进

提交代码或文档改进请使用 [Sakura 的 Pull Requests](https://github.com/SakuraChiyo0v0/VRCX-Sakura/pulls)。描述问题时可附完整 Sakura 版本、复现步骤和相关日志，分享前请移除凭据和私有服务器地址。

## 开源许可

项目使用 [GNU GPL v3](LICENSE)。上游的 [vrchat-output-log](crates/vrchat-output-log) 和 [vrchat-location](crates/vrchat-location) 分别按 MIT 或 Apache-2.0 授权。

语音工具保留 Kikitan Translator 的 [MIT 许可](LICENSES/Kikitan-MIT.txt)。

Sakura 是面向 VRChat 社区的第三方桌面工具，使用条款见 [安装说明](src-tauri/DISCLAIMER.sakura.txt)。
