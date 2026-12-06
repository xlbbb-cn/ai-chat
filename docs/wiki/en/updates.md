Rabbit Chat Studio checks GitHub Releases for this repository. It does not replace files automatically; it points you at the matching installer and lets you download and run it.

> Builds installed from the Microsoft Store do not use this channel: the Store updates them, and the in-app check always reports "up to date". See [Microsoft Store build](#microsoft-store-build) below.

## In-app check

### On startup

**Settings → About & Updates → Check for updates on startup** is on by default. Each launch requests:

```text
https://api.github.com/repos/xlbbb-cn/ai-chat/releases
```

Behavior:

- only **published** releases; drafts are invisible to the public API;
- pre-releases are skipped unless **Include pre-release versions** is on;
- the highest semver wins;
- installers are ranked for the current OS/architecture, and the preferred one is marked **Recommended**;
- when a newer version exists, a banner appears at the top: `Version x.y.z available — current a.b.c`.

### Manual check

**Settings → About & Updates → Check Now…** opens the update panel:

| Element | Description |
| --- | --- |
| Current version / platform | e.g. `v3.3.3 · windows-x64` |
| Check again | Query the GitHub API again |
| Latest version | Shows the version and publish date when up to date |
| New version | Version, pre-release badge, recommended asset |
| Download | Download the matching bundle; shows progress |
| Run installer | Open the downloaded installer |
| Show in folder | Reveal the downloaded file |
| Release notes | Markdown release notes |
| Open release page | Open the GitHub Release in a browser |

### Download behavior

- downloads to the OS Downloads folder;
- with the **Simplified Chinese** interface the bundle comes through the `https://gh-proxy.com/` mirror (noted in the panel footer); a failing mirror falls back to the direct GitHub URL, and Traditional Chinese or any other language always downloads directly;
- progress is delivered through `update-download-progress`;
- when done, run the installer or reveal the file;
- no silent install and no system permission changes.

## Manual update

### Windows

- download `Rabbit-Chat-Studio-Windows-x64-setup.exe` and install over the old version;
- the Store build should not use this: let the Store update it.

### macOS

- download the `.dmg` for your architecture and drag it into **Applications**;
- builds are ad-hoc signed, so the first launch after an update may still require right-click → **Open**.

### Linux

- AppImage: replace the old file and `chmod +x`;
- `.deb` / `.rpm`: upgrade with the package manager.

## Installing over a running version

Installing over the old version does not require closing it first — just double-click the new one afterwards:

- if the previous process still holds the single-instance lock **and** the exe it is running has been overwritten by the installer (the file is newer than the process start time, i.e. this really is a version jump), the new build asks it to close. It waits up to 6 seconds, then terminates it, and continues starting.
- the old build exits through its normal quit path, which checkpoints the database and removes its shadow directories — nothing for you to do.
- if it cannot be closed (permissions), a dialog names the pid and the reason instead of vanishing.

That used to be a dead end: the single-instance lock is keyed on the bundle identifier **alone**, so the first launch after an upgrade forwarded its command line to the old build's window and called `exit(0)` — no window, no log line, indistinguishable from a crash. Double-clicking the *same* exe (file untouched) does not trigger a close; it still just brings the existing window forward.

## Startup failures: dialog and crash.log

A packaged build has no console, and `AppLogger` is only created inside `setup`, so a failure that early used to leave nothing behind. Now:

- if the window / WebView2 cannot be created, a dialog shows the error chain, the error code and the data directory; `0x8007007e` = missing DLL, `0x80040154` = WebView2 runtime not registered, `0x80070002` = runtime uninstalled;
- any panic before `setup` finishes is appended to `%APPDATA%\com.leonard.aichat\crash.log` (macOS `~/Library/Application Support/com.leonard.aichat/`, Linux `~/.config/com.leonard.aichat/`) and shown in a dialog;
- a panic after `setup` has finished only goes to `crash.log` — the window is there by then.

### Reading the exit code

| Exit code | Meaning |
| --- | --- |
| `0` | The launch was handed to another instance (the new build closes an older one first; a second launch of the same build still ends here) |
| `101` (`0x65`) | Panic during startup, e.g. `Failed to setup app`; see `crash.log` |
| `0xC0000139` / `0xC0000135` | Load-time problem: entry point not found / missing dependency DLL |
| `0xC0000005` | Access violation, crashed early in startup |

## Microsoft Store build

The build installed from the Microsoft Store is an MSIX package, and the Store owns its updates:

- the Store updates it in the background — no installer to download, and your workspace data is untouched;
- **Settings → About & Updates → Check for updates** always reports "up to date": `is_store_packaged()` in `update.rs` short-circuits as soon as the executable path contains `\WindowsApps\`, so nobody is pointed at a second GitHub install;
- to pull a new version immediately: open Microsoft Store → **Library** → **Get updates**, or reopen <https://apps.microsoft.com/detail/9MV82J9G95GS>;
- the Store build and the GitHub installer build do **not** share their app config (MSIX redirects `%APPDATA%` into `%LOCALAPPDATA%\Packages\XLBBB.RabbitChatStudio\LocalCache\`), so do not alternate between them expecting one profile; `.data/chat.db` inside your workspace is the same file for both.

The `.msix` bundle itself is built by CI as a workflow artifact — it is not attached to the GitHub Release, so the Store channel and the installer channel stay separate.

## Why an update may not appear

| Reason | Explanation |
| --- | --- |
| Already latest | The panel says "You are on the latest published version" |
| Installed from the Store | The Store updates it, and the in-app check always says "up to date"; use Microsoft Store → Library → Get updates |
| Release is a draft | `GET /releases` never returns drafts; publish it first |
| Only pre-releases | Turn on **Include pre-release versions** |
| No asset for your platform | The panel says so; download from the Release page manually |
| Network/proxy blocks the GitHub API | Check the connection; the app shows the error |

## Release and versioning (maintainers)

- The app version comes from the **newest git tag**; `sync-version:git-tag` inside `npm run build` updates `package.json`, `Cargo.toml` and `tauri.conf.json`.
- Pushing a `v*` tag triggers `.github/workflows/release.yml` and builds Windows/macOS/Linux in parallel.
- Releases are created as drafts (`releaseDraft: true`): all four platforms upload while the Release stays invisible, then a maintainer publishes it by hand.
- macOS builds are ad-hoc signed and not notarized.
- `.github/workflows/winget.yml` is kept but inactive: it only submits once the package is accepted into `microsoft/winget-pkgs` and `WINGET_TOKEN` exists.

See [Installation and Build](Installation-and-Build).

## FAQ

| Symptom | Check |
| --- | --- |
| Update offered but download fails | Network/proxy; assets may still be uploading; download manually |
| Downloaded but cannot run | macOS right-click Open; Windows SmartScreen; Linux execute permission |
| Config lost after update | Config lives in app data and should survive; check user/install method |
| Want to install with winget | No package-manager build yet (winget / Homebrew / Scoop); use the Store build or the Release installer |
| Do not want automatic checks | Turn off startup checking; manual checks still work |
| Pre-release not visible | Enable **Include pre-release versions**; drafts stay invisible |
| Clicking the app after an over-install does nothing | An older version was still running; the new build closes it. If not, read `crash.log` and the exit-code table above |
| A dialog with an error code appears at startup | The dialog carries the full error chain; `crash.log` has the same record |
