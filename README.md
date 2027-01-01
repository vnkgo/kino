<div align="center">

<img src="assets/icon.png" width="84" height="84" alt="Kino Icon" />

# Kino

**Pure Rust GPU-Accelerated Emby Desktop Player for Windows**

Zero WebView2 · Zero Electron · Multi-Pass GPU Frosted Glass · Embedded MPV (`gpu-next` + D3D11) · Dual Subtitles · Anime4K · 120Hz Danmaku

[![CI](https://github.com/vnkgo/kino/actions/workflows/ci.yml/badge.svg)](https://github.com/vnkgo/kino/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/vnkgo/kino?style=flat&color=111111)](https://github.com/vnkgo/kino/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-black.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-111111.svg)](#quick-start)

English | [简体中文](README.zh-CN.md)

</div>

---

## Preview

| Dark Mode · Monochrome Frosted Glass | Light Mode · Silver Frosted Surface |
| :---: | :---: |
| ![Dark Home](docs/screenshots/01_dark_home.png) | ![Light Home](docs/screenshots/02_light_home.png) |

| Pre-Playback Track Picker & Episodes | Embedded MPV D3D11 · Dual Subtitles · Telemetry HUD |
| :---: | :---: |
| ![Detail View](docs/screenshots/03_detail_tracks.png) | ![Theater Player](docs/screenshots/04_theater_mpv_hud.png) |

---

## Why Kino?

Most desktop Emby clients wrap a full browser runtime (Electron / WebView2), burning hundreds of megabytes of RAM and stuttering on large libraries. **Kino** is built 100% in native Rust (`eframe` / `egui` + custom OpenGL Kawase frosted-glass shaders + native Win32 child-HWND hosting for `mpv.exe`):

- **Instant Cold Start & Tiny Footprint**: ~10–15 MB idle working set, 0ms SWR home rendering from local SQLite WAL cache, offline library browsing.
- **Apple-Inspired Monochrome Glass UI**: Frameless custom titlebar, collapsible topbar, real multi-pass GPU backdrop blur, dark & silver-light themes, smooth spring-eased drawers/hover motion, and clean `ZH | EN` separation.
- **Zero-Blocking Architecture**: Persistent pooled HTTP/2 `reqwest::Client` per server, bounded concurrent poster decoding on background threads, GPU texture LRU eviction, and virtualized grids for 100k+ item libraries.

---

## Feature Highlights

### Multi-Server & Federated Browsing
- **Multi-Server Management**: Client identity presets (`SenPlayer`, `Yamby`, `Hills`, `Emby Theater`, `Infuse`), per-server HTTP/SOCKS5 proxy, DirectPlay-only mode, automatic `X-Emby-*` header stripping across HTTP 302 CDN redirects, and backup route latency probing with automatic `5xx` failover.
- **Federated Vision**: Cross-server Continue Watching, Latest Additions, Favorites, Global Search (`Ctrl+K`), and one-click *Search Other Sources* to switch servers mid-show.
- **Offline SQLite WAL Cache**: Incremental background sync with single-flight throttling and two-tier RAM/disk poster cache.

### Native Embedded MPV Theater Engine
- **Win32 Zero-Flicker Compositing**: Hardware-decoded `mpv.exe --vo=gpu-next --gpu-api=d3d11 --hwdec=auto-safe` hosted inside a native Win32 child `HWND` with synchronized transparent OSD overlay, fullscreen, always-on-top, and frameless mini-player.
- **True Dual Subtitles + Clean CJK Rendering**: Simultaneous primary & secondary subtitles (`ASS + SRT`, `ASS + ASS` with overlap stripping), one-click swap, independent scale/position/delay, static CJK font auto-selection with `clean_font` contour overlap mitigation, Emby Remote + OpenSubtitles search, and drag-and-drop local `.ass/.srt/.xml` mounting.
- **Anime4K & Picture Controls**: 16 bundled Anime4K v4.0.1 GLSL shaders with hot-switching, HDR tone-mapping / passthrough, deband, video EQ, aspect/zoom/rotate, chapter markers, intro/outro skip (`MediaSegments` + chapter detection + per-series memory), next-episode preload, A-B loop, lossless PNG screenshots, and external player handoff (`PotPlayer` / `MPV` / `VLC`).
- **Real-Time Telemetry HUD & Dual-Path Seek Preview**: Live `FPS | Download Speed | Buffer Seconds & Size | Dropped Frames | Server Latency`, plus Trickplay / `.bif` sprite sheet and debounced `HTTP Range` frame extraction preview on timeline hover (automatically disabled on origin-direct streams).
- **Local & Multi-Range Stream Proxy**: Built-in `127.0.0.1` multi-range ring-buffered pre-read proxy for 302 CDN streams (with instant seek abort and single-connection origin protection), plus local/SMB playback including `BDMV` folders and Blu-ray `.iso` (`bd://`) direct playback.
- **Danmaku & Cross-Device Sync**: DandanPlay auto-match / manual search / local XML danmaku with track filtering, Trakt device-flow scrobbling, and WebDAV backup/restore (redacted by default, optional `AES-256-GCM + PBKDF2` encryption) with watch-progress sync.

---

## Quick Start

### Option 1: Portable Release (Recommended)
1. Download the latest `Kino-v*-windows-x64.zip` from [GitHub Releases](https://github.com/vnkgo/kino/releases).
2. Extract anywhere and launch `Kino.exe`.
3. Click **Add Server** and sign in to your Emby server.

### Option 2: Build from Source (Windows x64)

**Prerequisites**:
- Rust stable toolchain (`x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnullvm`)
- PowerShell 7 (`pwsh`) and `7-Zip` (`7z`) for fetching `mpv.exe`
- Node.js 20+ *(optional, only required to run the full Mock Emby integration & E2E test suite)*

```powershell
# 1. Clone the repository
git clone https://github.com/vnkgo/kino.git
cd kino

# 2. Fetch the official Windows x64 mpv runtime into resources/mpv/
pwsh -NoProfile -File scripts/fetch-mpv.ps1

# 3. Run all 201 unit & integration tests
cargo test

# 4. Build & assemble portable bundle in release/Kino/
pwsh -NoProfile -File package_portable.ps1
```

> **Configuration Directory**: By default, Kino stores `config.json`, `catalog.db`, and cached posters under `%LOCALAPPDATA%\kino` (overrideable via `KINO_CONFIG_DIR`).

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl + K` | Global Command & Cross-Server Search |
| `Space` | Play / Pause |
| `←` / `→` | Seek Backward / Forward |
| `↑` / `↓` | Volume Up / Down |
| `F` / `Double-Click` | Toggle Borderless Fullscreen |
| `M` | Mute / Unmute |
| `S` | Lossless PNG Screenshot (`Pictures/Kino`) |
| `Esc` | Close Overlay / Exit Fullscreen / Leave Player |

---

## Privacy & Security

- All credentials, tokens, and private hostnames are redacted from runtime logs and error banners.
- Cross-origin HTTP 302 media redirects automatically strip `X-Emby-*` / `Authorization` headers to prevent token leaks to third-party CDNs.
- WebDAV cloud backups strip server URLs and credentials by default unless explicit `AES-256-GCM + PBKDF2` passphrase encryption is enabled.

---

## License & Acknowledgments

- Kino source code is licensed under the [MIT License](LICENSE).
- See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party licenses including **mpv** (GPLv2+/LGPL), **Anime4K** (MIT), and **egui/eframe** (MIT/Apache-2.0).
