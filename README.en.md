# <img src="images/brand/VRCX-Sakura.svg" width="36" height="36" alt="" /> VRCX-Sakura

**VRCX-Sakura is a VRChat desktop companion based on [VRCX-0](https://github.com/Map1en/VRCX-0). Run the optional NAS collector to keep recording friend activity around the clock, even when every PC is off.**

[![Release](https://img.shields.io/github/v/release/SakuraChiyo0v0/VRCX-Sakura?style=flat-square)](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest)
[![Windows build](https://github.com/SakuraChiyo0v0/VRCX-Sakura/actions/workflows/sakura-release.yml/badge.svg?branch=master)](https://github.com/SakuraChiyo0v0/VRCX-Sakura/actions/workflows/sakura-release.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square)](LICENSE)

[简体中文](README.md) · **English** · [Download Sakura](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest) · [Release notes](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases)

## Project and credits

**VRCX-Sakura is independently maintained by an individual developer with no affiliation with the developers of VRCX or VRCX-0.**

Sakura is a fork of [Map1en / VRCX-0](https://github.com/Map1en/VRCX-0). Friends, instances, worlds, avatars, groups, the Activity timeline, screenshots, and Chatbox come from VRCX-0. Thanks to Map1en and the upstream contributors for maintaining these features. See the [VRCX-0 README](https://github.com/Map1en/VRCX-0/blob/master/README.md) for the shared features.

Sakura will continue to follow VRCX-0. When a feature could benefit upstream users or a general fix can be reproduced and verified independently, we may share it through the upstream contribution process. That may mean opening an issue with the use case and steps to reproduce, or submitting a focused pull request. The upstream maintainers decide what to accept. [Upstream contribution guide](https://github.com/Map1en/VRCX-0/blob/master/CONTRIBUTING.md)

The About dialog loads the contributor list from GitHub and shows a bundled list if GitHub is unavailable.

Sakura's streaming speech recognition draws on Kikitan Translator. Thanks to its authors and contributors for sharing their implementation. [Kikitan Translator](https://github.com/YusufOzmen01/kikitan-translator)

## Why a separate repository

Sakura grew out of the maintainer's own needs, first to share VRChat history across PCs and later to keep recording friend activity while those PCs were off. The maintainer develops and releases Sakura features such as NAS recording, multi-device sync and the speech tools in this repository, and handles feedback here. When Sakura incorporates features from other open-source tools, it credits the source and identifies the applicable license.

Sakura has had limited testing and may have stability or compatibility issues in everyday use. If stability is your priority, we recommend the official VRCX-0 release. [Download VRCX-0](https://github.com/Map1en/VRCX-0/releases/latest)

Version `2.37.0-sakura.11` adds the NAS status light to the desktop status bar. Version `2.37.0-sakura.10` adds NAS friend history collection and linked photos in avatar details. Sync, voice, high-resolution screenshot previews and speed test improvements are available from `2.37.0-sakura.9`. See the [release notes](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases) for the features in your installed version.

The standalone Sakura build disables anonymous usage reporting, including install, startup and version reports. Checking for updates and loading contributor names still contact GitHub.

**Shut down one PC at night and open Sakura on another in the morning.** Once it syncs, you can browse overnight friend activity. After handoff, the NAS collects friend history. Updated desktops automatically buffer the changes they receive and show new local activity in the feed even when the NAS is offline.

- **Record around the clock.** See [NAS recording and the status light](#nas-friend-history-collector) or follow the [NAS deployment guide](guides/nas-collector.md).
- **Sync across PCs.** Set up [sync and backup](#postgresql-sync-and-backup) without a collector. Recording stops when all recording devices are off.
- **Use one PC.** [Install the desktop app](#download-and-updates). It records locally by default without a NAS or external database.

## What Sakura adds

**MCP write access (since 2.38.0-sakura.9)** is off by default in MCP server settings. When enabled, authenticated external clients can change favorites on the active VRChat account. The setting survives app and server restarts. Turn it off manually to revoke write access.

| Feature                                                   | What it does                                                                                                                                                                                                                                       |
| --------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **NAS friend history collector**                          | Run the [headless collector](guides/nas-collector.md) on your NAS to record friend activity while all PCs are off. Check the status light in the desktop app.                                                                                      |
| **Download speed and game cache**                         | [Test a specific world or avatar](#download-speed-and-game-cache), inspect game queue and transfer times, and check world versions in local or shared caches.                                                                                      |
| **Multi-device sync**                                     | Sync friend activity, instance logs, and player join and leave records across PCs. Read synced history offline. When the connection returns, Sakura uploads changes this device is allowed to send.                                                |
| **Backup and restore**                                    | Back up local data to PostgreSQL, or preview and restore a cloud backup on another device.                                                                                                                                                         |
| **Quick friend favorites**                                | Right-click a friend to choose a VRChat or local group, or drag a friend from the sidebar into the group you’re viewing.                                                                                                                           |
| **Speech transcription, translation, and text-to-speech** | Transcribe a microphone in real time, send the original text or translation to VRChat Chatbox, and read text aloud with system voices.                                                                                                             |
| **Emoji and thumbnail cache**                             | Reuse downloaded default emoji, avatars, and world covers from disk. The cached thumbnail stays visible until the updated image loads.                                                                                                             |
| **Photos Together**                                       | Open another player’s Activity Summary to see the [photo count](#screenshots-and-images). Click it to browse screenshots filtered to that player.                                                                                                  |
| **Avatar IDs in screenshots**                             | With Screenshot Helper enabled, Sakura records the avatar when it can identify it at capture time. Open the avatar from screenshot details, or browse photos under Tools → Screenshot → Avatars. The album updates as new screenshots are indexed. |
| **Linked photos**                                         | Open Avatar details → Linked photos to browse local screenshots you took while wearing that avatar in fullscreen.                                                                                                                                  |
| **High-resolution screenshot previews**                   | Tools → Screenshot reuses thumbnails and creates previews on demand. Pause on a photo to preload one preview in the direction you’re browsing. Sakura shows the original when you zoom in, enter fullscreen or a preview fails.                    |

High-resolution previews are available from `2.37.0-sakura.9`. Creating a preview requires reading the original once, which can take time on network storage. Sakura keeps the original intact and saves a local copy with the same aspect ratio and a maximum long edge of 2048 pixels. When the preview cache exceeds 1 GiB, periodic cleanup removes the least recently used previews until about 800 MiB remain. Grid thumbnails have a separate budget.

## Changes in 2.38.0-sakura.4 · NAS recovery and history cleanup

- During recovery, the desktop checks the latest closed collector gap. If the last desktop transition matches a unique NAS observation on restart, it keeps the NAS record and timestamp. This covers friendship changes, display names, trust levels and friend feeds. Ambiguous events and existing duplicates are left intact.
- **Find duplicates** now shows sources and event details. Choose individual pairs to clean up. Uncertain matches start unchecked.

## Changes in 2.38.0-sakura.3 · Image cache

The desktop profile editor automatically reuses cached icons, banners, frames, effects, nameplates and backgrounds. Group cards, group galleries, inventory tiles and animated emoji also reuse downloaded images. After a connection problem, refresh **Tools → My Groups** to retry missing icons and banners.

The first load requires a connection. The cache separates accounts and endpoints and holds up to 512 images or 64 MiB in total, whichever comes first. Images over 2 MiB, URLs with query parameters and responses marked `no-store` are excluded.

## Changes in 2.38.0-sakura.2

- Animated emoji play in Boop (Recent, Custom and Inventory), emoji management and boop notifications. Recent entries recover missing frame settings by ID from current lists. Recent, Inventory and notifications can request missing file metadata from VRChat. The original image remains available when the frame count is unknown.
- Open an animated emoji from Inventory or a notification to view the original sprite sheet. Download Image saves that sheet. The adjacent GIF button encodes the occupied frames locally into a looping animation. The uploaded resolution and timing are subject to GIF palette, transparency and timing limits.
- During managed NAS recovery, the desktop checks additions inferred from a full roster against the collector's observations and keeps the collector's original time for an existing friendship. Friend Log shows individual records again. Previously stored duplicates may reappear. Upgrading leaves history and unmarked older queued events intact.
- The local game log counter `gamelog_revision` no longer blocks sync setup as an unknown table. It stays on this device.

## Changes in 2.38.0-sakura.1

This release includes features from [VRCX-0 2.38.0](https://github.com/Map1en/VRCX-0/releases/tag/v2.38.0). Check the Sakura release notes for installed builds.

- In this version only, Friend Log shows the earliest of consecutive synced friend additions. Adding someone again after removal still appears. Original records are preserved.
- Boop now previews custom animated emoji at their configured frame rate. New recent entries retain animation settings. Starting in 2.38.0-sakura.2, Sakura tries to recover missing frame data automatically.
- In Tools → Screenshots, use Fill in missing players in the title bar to match capture times against local game history. You can cancel the scan. Confirmation writes metadata to the image files. Back up originals first, as inferred lists may be incomplete.
- Choose Pulsoid in the Chatbox heart rate settings and authorize in your browser. Sakura reads your heart rate from Pulsoid and can share it with VRChat when Chatbox output is enabled.
- Sidebar and page searches recognize stylized names. Queue-ready sounds follow notification sound settings by default. Group instance options reflect your creation permissions.
- macOS adds Obelisk game logs, launching and screenshots, plus Chatbox media and GPU information. The VR overlay remains unavailable.

## Download and updates

[Sakura Releases](https://github.com/SakuraChiyo0v0/VRCX-Sakura/releases/latest) provide a Windows x64 installer.

| File                                    | How to use it                                 |
| --------------------------------------- | --------------------------------------------- |
| `VRCX-Sakura_<version>_x64-setup.exe`   | Run the installer.                            |
| `VRCX-Sakura_<version>_x64-Windows.zip` | Extract the ZIP and run the installer inside. |

Sakura uses `upstream-version-sakura.revision`. For example, `2.37.0-sakura.1` is the first Sakura release based on VRCX-0 2.37.0. The app checks for updates from this repository.

## Using the added features

### Avatar favorites and friend activity (since 2.37.0-sakura.20)

- **Avatar favorites** — In a VRChat group, choose Clear unknown avatars and verify the group and count before confirming. This removes only non-public `??? / Unknown Author` placeholders in that group. Refresh first in case they are temporarily unavailable. Search results, local favorites and history are excluded.
- **Feed** — In table view, select Avatar as the only event type. The icon beside search cycles through all, likely public and likely private. A lock means the wearer owns the cover file. Actual visibility may differ. Unknown ownership appears only under All. Clicking an avatar opens its details when available. If lookup fails, you can choose to view the file owner’s profile when the owner differs from the wearer.
- **Calendar** — Days without visible activity appear dimmed and remain selectable. This uses local dates and the current account’s hidden user settings, independent of search and event filters.
- **Friends sidebar** — VRChat and local favorite groups have individually collapsible sections by default. Saved preferences take precedence. Toggle grouping in sidebar settings.
- **Large images** — At 20 MB for avatar and world covers, avatar gallery images, invite attachments and inventory uploads, or above 10 MB for screenshot gallery uploads, you can approve local conversion to a static PNG before continuing the usual crop or upload. The copy is under 10 MB and at most 2000 px per side. Animation and metadata may be lost. Originals stay intact. Inventory drops of 100 MiB or more are rejected before reading.

### Sidebar order, world cleanup and tool switches (from `2.37.0-sakura.21`)

- The friends sidebar follows folder order unless you saved a custom order. Hover over or focus a heading and drag its six-dot handle, or focus the handle and press Up or Down. The main favorites list and each collection tab’s status sections save their orders separately. Reset the main order in sidebar settings.
- In a VRChat world favorites group with deleted worlds, use the cleanup button and confirm the group and count to remove those favorites. Private or loading worlds, search results and local favorites are excluded.
- In Tools, toggle Chatbox globally or start and stop voice listening. Listening defaults to translation and reuses the last successfully started mode per account in this window. Switching off also stops reconnection. Click elsewhere on the row for details.

### NAS friend history collector

The NAS records friend presence, visible location, status, avatar and relationship changes. Periodic profile checks and additional profile history uploads are off by default. Live alerts, friend actions, game logs, screenshots and notes stay on the desktop.

**Set up NAS recording**

1. Upgrade every desktop sharing the workspace, finish syncing and resolve conflicts. If you used the offline recorder, import its remaining records and disable it.
2. Reuse your existing workspace or [set up PostgreSQL sync](#postgresql-sync-and-backup) first. With sync alone, desktops still record friend activity.
3. Follow the [deployment guide](guides/nas-collector.md) to run the headless collector on your NAS. Use a separate data directory and key. Sign in with the same VRChat account and connect to the same workspace.
4. In **Settings → Integrations → PostgreSQL data sync → Friend activity recording**, enable NAS mode. At startup, `healthy=true` means the service is ready. Wait for `status.active=true` to confirm the handoff before shutting down your PCs.

**Check the status light**　From `2.37.0-sakura.11`, **NAS managed** appears next to SteamVR when Sakura detects a collector for the current account. Hover for the last heartbeat, last upload and pending count. Right-click the status bar to hide it.

| Light     | Meaning                                                                                                                              |
| --------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| 🟢 Green  | The NAS has taken over, the collector is ready and the upload queue is empty.                                                        |
| 🟡 Yellow | Handoff is in progress, the collector is not ready, uploads are pending or the desktop cannot confirm the status. Hover for details. |
| 🔴 Red    | The heartbeat expired or the desktop warns that events may be missed. Check the NAS, VRChat connection and feed settings.            |
| ⚪ Gray   | This account is in standalone mode. The desktop records friend activity.                                                             |

**Local buffering and recovery** are available from `2.37.0-sakura.18`. Managed desktops on `2.37.0-sakura.17` or earlier lack this protection. An upgraded desktop can reuse its confirmed assignment while the NAS is offline. Keep Sakura signed in, connected to VRChat and saving feed events. Leave NAS mode enabled.

- From `2.37.0-sakura.19`, the feed table, columns and user profile feed show locally saved changes alongside synced history, including entries already waiting for recovery. Search, filters and paging work without switching modes or reading source labels. Other devices see local-only changes after sync resumes.
- Hover over the NAS indicator or open Friend activity recording for buffered, pending, recovered and isolated counts. The buffer includes about two minutes of potential overlap. The status bar warns of missed activity when the NAS is unavailable and the desktop cannot record.
- When the collector is ready and has cleared its backlog, the desktop submits buffered observations to the original PostgreSQL workspace for matching against the NAS and other PCs. Once the desktop pulls the confirmed history, matching entries merge automatically using the NAS timestamps and details, without replaying alerts. Pending observations survive restarts and stay out of cloud backups.

**What happens during an outage?**

- **PC offline.** The NAS keeps recording. You can read previously synced history offline. When the PC reconnects, Sakura fetches missed events without replaying alerts.
- **PostgreSQL offline.** An active collector that stays connected to VRChat queues new events on the NAS and uploads them when the database returns.
- **PC offline during handoff.** The PC may still be recording independently. When it reconnects and learns that the NAS has taken over, Sakura sets aside that account’s unsent friend activity locally to prevent duplicate uploads. If you notice gaps, keep the original data and compare both histories before making changes.
- **NAS downtime or lost VRChat connection.** Updated managed desktops can recover changes they received and were allowed to save. Events missed by every device or never saved by older clients cannot be reconstructed. Clock skew or differences in visibility may leave duplicates. Finish recovery and handoff in the original workspace before switching modes or databases. See [power loss and recovery](guides/nas-collector.md#power-loss-and-recovery).

### Quick friend favorites

Starting with `2.37.0-sakura.13`, you can add a friend to favorites in two ways.

- **Choose a group.** Right-click a friend in the sidebar, friends list or Friend Locations. Select **Add to favorites**, then choose a VRChat or local group. The menu shows counts and capacity, with a checkmark beside groups the friend has already joined.
- **Drop into the current group.** Open **Favorites → Favorite Friends** and select a group. Drag a friend from the right sidebar into the highlighted content area, even if the group is empty. Press Esc or drop outside the area to cancel. Dragging is disabled while searching or editing the order.

A friend can belong to multiple local groups and one VRChat favorite group. Before moving a friend between VRChat groups, Sakura shows both group names and asks for confirmation. Full groups and groups that already contain the friend are disabled. Use the existing removal action to remove a favorite.

### Friend numbers

Starting with `2.37.0-sakura.16`, Sakura keeps assigned numbers when you sign in, reconnect or refresh the list. Click the number column to sort by number. If the numbers themselves have changed, open **Friend List → More → Restore friend numbers**. Pick VRCX or VRCX-0 and search the preview by name or number. Sakura reads the default local data folder for that app. The same account must have a matching list with a valid, unique number for each friend.

Sakura matches players by ID and leaves gaps where friends have left. New friends and recorded re-additions come next in the order Sakura observed them. If two additions share a timestamp, their numbers at the time take precedence. Friends without dates keep their relative order at the end, marked **Estimated order**. Confirming applies the entire preview, including rows hidden by search. Friendships, history and the source database stay intact.

If you use sync, let all devices finish syncing first and restore on one PC. The new numbers sync with your friend list. The backup stays on that PC. Choose **Last backup** in the same dialog to preview and undo the last restore while membership and numbers remain unchanged.

### Profile history

Starting with `2.37.0-sakura.16`, open your own or a friend's profile and click the clock beside the **bio** to see only changes to the bio text. The clock beside the **status message** on the left shows edits and cleared messages, even when the current message is empty. Changes to online status alone are excluded.

Each entry shows when Sakura observed the change. Both views use existing activity and profile logs and can only show recorded changes. Hiding other fields leaves previous records and collection and upload settings intact.

History for the new fields stays local by default. Once every client sharing a sync workspace supports profile history, enable **Profile history uploads** on each device under **Settings → Integrations → PostgreSQL data sync**. These changes then go to your selected database through regular sync and cloud backups. Local history also works without PostgreSQL.

### PostgreSQL sync and backup

1. Go to **Settings → Integrations → PostgreSQL data sync**.
2. Enter a connection string or fill in the host, port, database, and credentials. For a new sync space, the database role needs permission to create its schema and tables.
3. Test the connection and review counts and selections by account before enabling sync. Sync covers **every account in this local database**, including friend activity, browsing history and game logs. Connect your other devices to the same database for automatic sync, or choose **Sync now**.
4. Under **Uploads from this device**, choose whether to send assistant chats and notes. New workspaces include user, world and avatar notes by default. Assistant conversations and additional profile history are off by default. Enabling chats sends the full message text. Each device controls its uploads, including future cloud backups. Profile history has a separate **Stop uploads** button. Existing cloud copies remain and the device can still receive changes.
5. Cloud backups also include activity statistics and cached world, avatar and file details such as names, creators, descriptions and image links. Sign-in credentials and image files stay on this device. Preview a backup before restoring it.

Sakura stores data locally in SQLite by default. NAS recording, multi-device sync and cloud backups use your own PostgreSQL server. The preview shows which records sync. Login credentials, image caches and device state stay local during regular sync.

To clean up past records, go to **Settings → Integrations → PostgreSQL data sync** and select **Find duplicates**. You can also find it through settings search. Sakura compares local and database copies of friend activity, friend logs, and profile changes. Review the proposed cleanup before confirming. Sakura keeps one record per match and syncs the removals to other devices. The notification counts each removed record once and gives separate local and database counts. Before removing local copies, Sakura saves a restore archive in the data directory under `dedup-backups`.

Changes in 2.38.0-sakura.4 to **Find duplicates**. Review and select individual pairs. Standard matches are preselected. For adjacent matching events from distinct sources, the desktop observation is preselected for removal if it precedes the NAS observation and both fall inside the collector’s latest closed gap. Other eligible NAS matches up to 12 hours apart require manual selection. Expand a pair to check times, sources and details. Sakura rechecks the preview before applying changes and leaves current friend numbers unchanged.

Sync combines refresh timestamps for identical profile details and merges matching read notifications that have already expired when their expiry times are within five seconds. For browsing records with a common history, it adds the visits made on each device since that point. When two copies of a location change or online status event differ only in duration, sync keeps the longer value. Recent game logs use event time. Adding older visits or deleting them through sync triggers a recalculation of activity statistics.

- **Clean up history.** Clearing browsing history removes all local records matching the selected category, search and dates, including results you have yet to load. Clearing browsing history and automatically pruning friends’ avatar changes leave other devices and cloud copies intact. Confirmed duplicate removals sync across devices.
- **Resolve conflicts.** Expand the list to compare versions by page, refresh or choose which copy to keep. The current window reloads preferences such as language and layout after accepting remote settings. User note conflicts let you keep editing your draft. For world and avatar notes, choosing to overwrite saves your draft immediately.
- **Switch workspaces or move data.** Pending changes and conflicts stay on this device when you switch workspaces. Reconnect to the old workspace to resume. Moving the app data directory also transfers sync state, duplicate recovery archives and voice settings. Cleanup leaves the originals of these three items in the old folder so you can verify the new copy before removing them.

### Speech and translation

On Windows, open **Tools → Voice & translation**. For **Transcription** or **Translation**, enable VRChat’s OSC interface to send messages to the game. Select **Start listening** and wait for the listening indicator before speaking. Listening continues across pages. Each finished phrase goes to Chatbox as original text or a translation. The preview follows the current phrase and shows the shortened text if it exceeds 144 characters or 9 lines. A successful local submission does not confirm receipt in VRChat.

- Starting with `2.37.0-sakura.16`, **Input threshold** applies to transcription and translation. It is off by default. Start at −40 dBFS and use the input meter to set it above background noise and below your normal speaking voice. Moving closer to 0 filters more sound. You can adjust it while listening. Sakura saves it on this PC and replaces quieter audio with silence before sending it to Bing. High thresholds can cut off soft speech, and louder voices nearby can still get through.
- **Pause listening** works offline. If you try to start offline, select Start again after reconnecting. If the app cannot read microphone status, choose **Stop microphone now**.
- Changing rooms or translation providers discards pending phrases. Speech may be missed during reconnection. Signing out or switching accounts stops listening and playback and clears the previous account’s results.
- **Text to speech** keeps the draft and selected voice for the current sign-in session. Return to the page to stop playback.

**Multiple languages and original text (from `2.37.0-sakura.18`).** In **Translation → Translate to**, select one to four languages in display order. Turn on **Include original in Chatbox** to show the original in VRChat. This option defaults to off. Upgrading preserves your existing language and provider. Sakura always shows the original and individual results locally. Changing the target languages or the original text option discards pending phrases and keeps listening.

Each phrase produces at most one message. The optional original comes first, followed by successful translations. Identical lines appear once. Sakura marks failed languages and sends nothing if every translation fails. When the combined text exceeds 144 characters, Sakura shortens long lines to leave room for each language. Expand **View Chatbox text** to inspect the combined text. Shortened messages appear automatically. Line wrapping in VRChat can still affect what fits.

**Listening recovery (from `2.37.0-sakura.18`).** Transcription and translation skip older audio or phrases when processing falls behind. Phrases expire 12 seconds after recognition. Sakura reports skipped phrases or missing audio and continues listening. Temporary network interruptions, speech service rate limits and unavailable devices trigger automatic retries. Speech may be missed while reconnecting. Other pages show a notice for prolonged retries or unexpected stops. Errors that require action, such as denied microphone access, show the reason. Pausing manually cancels retries.

**Providers and privacy.** While listening, microphone audio goes to Bing for recognition. Only translation mode sends recognized text to the selected provider. Sakura never switches providers automatically on failure.

- **Microsoft (Edge)** is available from `2.37.0-sakura.18`. It supports multiple languages in one request without an API key. The Edge online translation service may change or rate-limit requests.
- **Google Translate** is the default provider. It receives parallel requests for multiple languages.
- **Baidu Translate** requires an App ID and secret for its [General Translation API](https://fanyi-api.baidu.com/product/113). Sakura encrypts the credentials on this device and starts requests at least one second apart.

### Screenshots and images

Starting with `2.37.0-sakura.17`, open another player’s profile and look under **Info → Activity Summary → Photos Together**. Click the row, even when the count is zero, to open **Tools → Screenshot** with only that player selected. The count covers indexed files in your local library, including enabled external folders. Opening a profile does not scan folders. The count may change after a library scan.

Sakura matches the player ID recorded in each photo, so a new name still matches and identical names stay separate. A player present at capture time may be out of frame. Shots without player records are excluded.

Starting with `2.37.0-sakura.16`, friend pictures, profile banners and list thumbnails show placeholders while loading. The picture appears once ready. Failed loads show a fallback icon or the existing alternative. With reduced motion, placeholders stay still.

**2.37.0-sakura.12 · Read-only external folders** — Add folders under Tools → Screenshot → External folders. Photos with a recorded photographer’s avatar ID also appear under Linked photos. Removing a folder leaves the originals intact. Cached thumbnails remain available offline. Reconnect to open originals. Scanning an on-demand folder such as OneDrive may download every photo to this PC.

**Avatar details → Linked photos** shows local screenshots taken while wearing that avatar, newest first. Open a photo to browse in fullscreen. New screenshots appear as they are indexed. Only the photographer’s avatar ID counts. Photos without that ID and group shots where only someone else wore the avatar are excluded.

**Settings → Media → Screenshot Helper** is on by default. When the game and Sakura accounts match, it can write world, instance and player details and the photographer’s avatar ID into the original PNG. If the game account is unknown or differs, Sakura only indexes the file. It leaves the avatar blank if it detects a swap within three seconds of capture or conflicting records. Longer delays in swap notifications can still cause errors.

**Check metadata before sharing originals.** ZIP exports and gallery uploads ask for confirmation. Discord sharing omits screenshot metadata by default. To keep the details private, remove metadata from a copy first. With the helper off, Sakura only indexes existing data locally. Information already in the files stays intact.

A regular scan refreshes old index entries after upgrading. New photos update avatar albums and active searches. Choosing a world or person from suggestions replaces the avatar search text. Automatic copying no longer waits for the gallery scan.

An unavailable older thumbnail size leaves newer covers intact, and images over 2 MiB can load directly. Older boop notifications recognize default emoji such as `can't_see`.

Version `2.37.0-sakura.18` fixes the send error for **Boop → Default Emojis → Bats**. You can also select Bats from **Recent** or use it to reply to a boop. Older notifications keep the bat preview. No need to clear your history.

### Download speed and game cache

Starting with `2.37.0-sakura.14`, open **Tools → Download Speed Test** to switch between the network test, game downloads and the resource cache.

- **Network test** selects a Windows world and a public avatar. It prefers the security variant for the same compatible Unity version. Enter an ID or a VRChat link to choose a specific resource. Automatic selection tries up to three files per category. A specified target never falls back to another file. Each attempt allows 15 seconds for the first byte and then up to 10 seconds or 64 MiB. Overall speed includes the wait for the first byte. Transfer speed is shown separately. Changing a target clears its result. Both measurements are required for an overall rating. Wait for cancellation to finish before testing again.
- **Game downloads** shows up to 500 completed world and avatar downloads from the last 8 MiB of each of the six most recent local VRChat logs. Estimates use logged size and whole seconds excluding queue time. Zero-second transfers have no estimate. View this on the gaming device. Logs stay local. Active tests use Sakura's network and proxy and cannot predict queueing, disk access or decompression in the game.
- **Resource cache** opens a shared store when available. Select the local game setting and choose **Scan folder** for a temporary read-only scan. Check a world link or identify recent worlds from the 500 most recent location records. Each check requests world details from VRChat. The package can change even when the file version stays the same. A lock file does not confirm current use. A matching key cannot guarantee a cache hit. Unknown bundles stay unidentified.
- **Multiple devices** can use the [indexer (read-only by default)](crates/cache-indexer/README.md) on the storage host. Connect the same VRChat account to the same PostgreSQL workspace and select the same store. Viewing computers need no filesystem mount. The store contains directory keys, type, size, timestamps, flags and manually matched world IDs, names and versions. Game files, logs, URLs and local paths stay off the index. Snapshots older than five minutes are marked stale. **World details → Technical information → Check shared cache** is read-only. Selecting a store leaves game settings intact.

Starting with `2.37.0-sakura.15`, **Resource cache** supports continuous identification and manual cleanup of old world versions. Version `2.37.0-sakura.14` checks up to 20 worlds per click and only reads shared caches.

- **Identify recent worlds** checks unique recent and previously identified worlds in one run, prioritizing unchecked IDs. You can navigate to other pages while it runs. Matches are saved every 20 checks and when you stop. Return to the cache tab to continue. Network errors and rate limits pause the run. Switching accounts or stores ends the active run. Local results stay available while the local store remains selected in the same window. Closing the window discards local results and the queue.
- **Clean up old versions** shows world names, versions and sizes for the selected store. Close VRChat on every device using the cache first. Nothing starts selected. **Select only duplicates** covers old copies whose complete current version is cached. If only an older copy remains, select it individually. Visiting that world again will require a download. **Verify selection** asks VRChat for current versions. Review each entry and confirm to permanently remove the listed versions. Unidentified, unverified, locked and changed entries are skipped. If another device starts downloading the current version, Sakura also keeps the older copy.
- **Storage scope** limits local cleanup to recognized local disks. Network drives support scans only. A NAS requires [separate opt-in on the storage host](crates/cache-indexer/README.md#按需启用旧版清理). Read-only stores still show counts and sizes. Removing a version affects all devices using the selected store. The requesting desktop refreshes on receipt. Other desktops can refresh manually or wait for their next read.

Starting with `2.37.0-sakura.17`, the list shows the world name or resource type, size, modification time and version status. Expand a row for an explanation and choose **Technical details** to see the world ID, directory and full version information. Search still accepts world IDs, directory names and version keys. Cleanup marks older copies with the same file version as “Older package”. Version checks and cleanup rules are unchanged.

The catalog covers Windows game caches. Preloading and automatic cleanup are unavailable. See the [experiment notes](openspec/changes/add-resource-cache-catalog/verification.md) for limitations.

## Maintenance principles

- **Keep data local first.** Desktops keep a local copy of synced history. In NAS mode, the collector saves new events locally before uploading them to the shared workspace.
- **Follow upstream.** Shared features use upstream implementations where possible. Sakura features reuse existing entry points to simplify future merges.
- **Test recovery.** Check that sync and restore recover from failures and continue to handle existing data.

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
