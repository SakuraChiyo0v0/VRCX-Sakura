# <img src="images/brand/VRCX-Sakura.svg" width="36" height="36" alt="" /> VRCX-Sakura

**A VRCX-0 fork with PostgreSQL sync, profile history, speech transcription and translation, and a local image cache.**

[![Release](https://img.shields.io/github/v/release/SakuraChiyo0v0/VRCX-Sakura?style=flat-square)](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest)
[![Windows build](https://github.com/SakuraChiyo0v0/VRCX-Sakura/actions/workflows/sakura-release.yml/badge.svg?branch=master)](https://github.com/SakuraChiyo0v0/VRCX-Sakura/actions/workflows/sakura-release.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)](LICENSE)

[简体中文](README.md) · **English** · [Download Sakura](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest) · [Release notes](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases)

## Project and credits

Sakura is a fork of [Map1en / VRCX-0](https://github.com/Map1en/VRCX-0). Friends, instances, worlds, avatars, groups, the Activity timeline, screenshots, and Chatbox come from VRCX-0. Thanks to Map1en and the upstream contributors for maintaining these features. See the [VRCX-0 README](https://github.com/Map1en/VRCX-0/blob/master/README.md) for the shared features.

**VRCX-Sakura is independently maintained by an individual developer with no affiliation with the developers of VRCX or VRCX-0.**

The About dialog loads the contributor list from GitHub and shows a bundled list if GitHub is unavailable.

Sakura's streaming speech recognition draws on Kikitan Translator. Thanks to its authors and contributors for sharing their implementation. [Kikitan Translator](https://github.com/YusufOzmen01/kikitan-translator)

### Why a separate repository

Sakura grew out of the maintainer's own needs, such as keeping VRChat history in sync across several computers. The maintainer develops and releases Sakura features such as PostgreSQL sync and the speech tools in this repository, and handles feedback here. When Sakura incorporates features from other open-source tools, it credits the source and identifies the applicable license.

Sakura has had limited testing and may have stability or compatibility issues in everyday use. If stability is your priority, we recommend the official VRCX-0 release. [Download VRCX-0](https://github.com/Map1en/VRCX-0/releases/latest)

Sakura will continue to follow VRCX-0. When a feature could benefit upstream users or a general fix can be reproduced and verified independently, we may share it through the upstream contribution process. That may mean opening an issue with the use case and steps to reproduce, or submitting a focused pull request. The upstream maintainers decide what to accept. [Upstream contribution guide](https://github.com/Map1en/VRCX-0/blob/master/CONTRIBUTING.md)

This page describes the current source. See the [release notes](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases) for the features in your installed version.

## Maintenance principles

- **Keep data local first.** Sync preserves local writes and uploads queued changes when the connection returns.
- **Follow upstream.** Shared features use upstream implementations where possible. Sakura features reuse existing entry points to simplify future merges.
- **Test recovery.** Check that sync and restore recover from failures and continue to handle existing data.

## What Sakura adds

| Feature                                                   | What it does                                                                                                                                                                                                                                        |
| --------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **PostgreSQL sync**                                       | Sync friend activity, instance logs, and player join and leave records between devices. The app continues writing locally and uploads queued changes when the connection returns.                                                                   |
| **PostgreSQL backup and restore**                         | Back up local data to PostgreSQL, or preview and restore a cloud backup on another device.                                                                                                                                                          |
| **Speech transcription, translation, and text-to-speech** | Transcribe a microphone in real time, send the original text or translation to VRChat Chatbox, and read text aloud with system voices.                                                                                                              |
| **Emoji and thumbnail cache**                             | Reuse downloaded default emoji, avatars, and world covers from disk. The cached thumbnail stays visible until the updated image loads.                                                                                                              |
| **Avatar IDs in screenshots**                             | With Screenshot Helper enabled, Sakura records the avatar when it can identify it at capture time. Open the avatar from screenshot details, or browse photos under Tools → Screenshots → Avatars. The album updates as new screenshots are indexed. |

## Download and updates

[Sakura Releases](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest) provide a Windows x64 installer.

| File                                    | How to use it                                 |
| --------------------------------------- | --------------------------------------------- |
| `VRCX-Sakura_<version>_x64-setup.exe`   | Run the installer.                            |
| `VRCX-Sakura_<version>_x64-Windows.zip` | Extract the ZIP and run the installer inside. |

Sakura uses `upstream-version-sakura.revision`. For example, `2.37.0-sakura.1` is the first Sakura release based on VRCX-0 2.37.0. The app checks for updates from this repository.

## Using the added features

### Profile history

Open your own or a friend's profile and click the clock beside the bio. Filter by bio, bio links, display name, status, status message, current avatar, profile picture, or profile background. Sakura remembers which filters you select on this device. Each entry shows the change inline and the time Sakura noticed it on the right. The timeline uses existing activity and profile logs and records additional fields as Sakura reads profiles.

History for the new fields stays local by default. Once every client sharing a sync workspace supports profile history, enable **Profile history uploads** on each device under **Settings → Integrations → PostgreSQL data sync**. These changes then go to your selected database through regular sync and cloud backups. Local history also works without PostgreSQL.

### PostgreSQL sync and backup

To clean up past records, go to **Settings → Integrations → PostgreSQL data sync** and select **Find duplicates**. Sakura compares local and database copies of friend activity, friend logs, and profile changes. Review the proposed cleanup before confirming. Sakura keeps one record per match and syncs the removals to other devices. The notification counts each removed record once and gives separate local and database counts. Before removing local copies, Sakura saves a restore archive in the data directory under `dedup-backups`.

1. Go to **Settings → Integrations → PostgreSQL data sync**.
2. Enter a connection string or fill in the host, port, database, and credentials. For a new sync space, the database role needs permission to create its schema and tables.
3. Test the connection and preview the data before enabling sync. Connect your other devices to the same database. The app syncs while running, and you can also choose **Sync now**.
4. For a complete snapshot, create a cloud backup. To restore it, choose a backup from the list and preview the restore.

PostgreSQL is optional. Sakura uses local SQLite by default. Sync combines refresh timestamps for identical profile details and merges matching read notifications that have already expired when their expiry times are within five seconds. For browsing records with a common history, it adds the visits made on each device since that point. Other conflicts can be compared and resolved in the sync settings. The preview shows which records sync. Login credentials, image caches, and device state stay local during regular sync.

### Speech and translation

Open **Tools → Voice & translation** and choose transcription, translation, or text-to-speech. After you select **Start listening**, speech recognition and Chatbox delivery continue when you switch pages. Return to the voice tool and select **Pause listening** to stop. Enable OSC in VRChat to use Chatbox delivery.

In translation mode, choose **Google Translate** or **Baidu Translate** beside the listening button. Baidu requires an App ID and secret for its General Translation API. Sakura encrypts the credentials on this device. While listening, microphone audio goes to Bing for recognition, and the resulting text goes to the selected translation provider. [Baidu Translate API](https://fanyi-api.baidu.com/product/113)

## Build from source

The Windows build requires Node.js 24.10 or newer, npm 11.5 or newer, stable Rust, PowerShell 7, and Visual Studio Build Tools with the Desktop development with C++ workload. Add LLVM’s `bin` directory to PATH for the Rust linker.

```powershell
git clone https://github.com/SakuraChiyo0v0/VRCX-Sakura.git
cd VRCX-Sakura
npm ci
npm run tauri:build:sakura
```

The local installer is built under `target/release/bundle/nsis/`.

## Contributing

Submit code or documentation changes through [Sakura Pull Requests](https://github.com/SakuraChiyo0v0/VRCX-Sakura/pulls). Include the full Sakura version and steps to reproduce when reporting a problem with a change. Remove credentials and private server addresses before sharing logs.

## License

Sakura is licensed under the [GNU GPL v3](LICENSE). The upstream [vrchat-output-log](crates/vrchat-output-log) and [vrchat-location](crates/vrchat-location) crates use the MIT or Apache-2.0 license.

The speech tool retains the [Kikitan Translator MIT license](LICENSES/Kikitan-MIT.txt).

Sakura is a third-party desktop application for the VRChat community. See the [installer terms](src-tauri/DISCLAIMER.sakura.txt).
