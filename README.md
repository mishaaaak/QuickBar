# QuickBar

Ultra-fast, lightweight Spotlight-style launcher for Windows built with **Tauri v2 (Rust)** and featuring a crystal-clear **Liquid Glass** UI.

## Features
- ⚡ **Instant response** — tiny native Rust/Tauri app (~1.6 MB installer)
- 🪟 **Crystal-clear Liquid Glass UI** — transparent pill search bar (`Alt + Space`) and circular filter buttons without heavy window frames
- 🧩 **Real app icons** — automatically scans Start Menu `.lnk` shortcuts, extracts real icons, and caches them for instant loading
- 🛠 **Built-in system commands** — `lock`, `sleep`, `trash`
- 🚀 **Silent autostart** — starts directly in the system tray with Windows via native registry (`HKCU\...\Run`)

## Installation
1. Download the latest installer from the [Releases](https://github.com/mishaaaak/QuickBar/releases) page.
2. Run the installer *(if Windows SmartScreen pops up, click **More info → Run anyway**)*.
3. Press **`Alt + Space`** anywhere to open QuickBar.

> A portable `quickbar.exe` is also attached in Releases if you don't want to install it.

## Build from source
```bash
npm install
npm run tauri build
