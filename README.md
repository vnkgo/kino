<div align="center">

<img src="assets/icon.png" width="84" height="84" alt="Kino Icon" />

# Kino

**Pure Rust GPU-Accelerated Emby Desktop Player for Windows**

Zero WebView2 · Zero Electron · 120Hz Dual-Kawase Liquid Glass · In-Process `libmpv` OpenGL + `NVDEC/D3D11` · Dual Subtitles · Anime4K · 120Hz Danmaku

[![CI](https://github.com/vnkgo/kino/actions/workflows/ci.yml/badge.svg)](https://github.com/vnkgo/kino/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/vnkgo/kino?style=flat&color=111111)](https://github.com/vnkgo/kino/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-black.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-111111.svg)](#quick-start)

English | [简体中文](README.zh-CN.md)

</div>

---

## Preview

| Dark Cinema · Full-Bleed Hero & Resume | Silver-White Light · Frosted Surface |
| :---: | :---: |
| ![Dark Home](docs/screenshots/01_dark_home.png) | ![Light Home](docs/screenshots/02_light_home.png) |

| 16:9 Media Libraries & Poster Wall | Floating Liquid Glass Sidebar & Filter Matrix |
| :---: | :---: |
| ![Libraries & Posters](docs/screenshots/03_home_libraries_posters.png) | ![Library & Sidebar](docs/screenshots/04_library_and_sidebar.png) |

| Federated Multi-Server Vision | Detail View · Transparent Logo & Track Picker |
| :---: | :---: |
| ![Federated Vision](docs/screenshots/05_federated_vision.png) | ![Detail View](docs/screenshots/06_detail_tracks.png) |

| In-Process `libmpv` · Dual Subtitles · Infuse HUD | Live Anime4K v4 Popover & Episode Drawer |
| :---: | :---: |
| ![Theater HUD](docs/screenshots/07_theater_mpv_hud.png) | ![Anime4K & Episodes](docs/screenshots/08_theater_anime4k_episodes.png) |

| Live Dual-Subtitle Switcher & Sync | Hardware Decode, HDR & Clean CJK Font Settings |
| :---: | :---: |
| ![Dual Subtitle Popover](docs/screenshots/09_theater_dualsub_popover.png) | ![Player Settings](docs/screenshots/10_settings_playback.png) |

> *Preview screenshots feature open-source films by **Blender Studio / Blender Foundation** (**Spring**, **Tears of Steel**, **Cosmos Laundromat**, **Sintel**, **Big Buck Bunny**, and **Elephants Dream**), licensed under [Creative Commons Attribution (CC BY)](https://studio.blender.org/films/).*

---

## Why Kino?

Most desktop Emby clients bundle an entire browser engine (Electron / WebView2), consuming hundreds of megabytes of RAM and suffering from Win32 airspace clipping over hardware video surfaces. **Kino** is engineered 100% in native Rust (`eframe` / `egui` + custom OpenGL Dual-Kawase Liquid Glass shaders + in-process `libmpv` OpenGL FBO rendering):

- **Instant Cold Start & Tiny Footprint**: ~10–25 MB idle working set, 0ms SWR home rendering directly from a local SQLite WAL catalog cache, and full offline library browsing.
- **Single-Window `libmpv` + 120Hz Liquid Glass**: Renders hardware-decoded (`NVDEC` / `D3D11VA`) video directly into an OpenGL FBO inside the main viewport (with seamless fallback to external `mpv.exe --wid`), enabling real multi-pass Dual-Kawase backdrop blur (`1.30x` saturation, subtle film grain, and specular rim refraction) over live 4K HDR video with zero window-drag lag or flicker.
- **Apple-Inspired Monochrome Cinema UI**: Full-bleed edge-dissolve Hero banners with trilinear-mipmapped (`GL_LINEAR_MIPMAP_LINEAR`) transparent movie `/Images/Logo` artwork, frameless navigation bar, collapsible `y=0` topbar, dark & silver-white themes, crisp `Inter + MiSans` 3-weight typography with CoreText-style light smooth hinting, and strict `ZH | EN` monolingual separation.
- **Zero-Stall GPU & Network Pipeline**: Zero-`glGet*` fast FBO blitting, `Arc<Galley>` LRU-cached danmaku layout with adaptive idle sleep, persistent pooled HTTP/2 `reqwest::Client` per server, bounded background poster decoding with GPU texture LRU eviction, and virtualized grids for 100k+ item libraries.

---

## Feature Highlights

### Multi-Server & Federated Browsing
- **Third-Party Emby Compatibility**: Built-in client presets (`SenPlayer`, `Yamby`, `Hills`, `Emby Theater`, `Infuse`), per-server HTTP/SOCKS5 proxy, DirectPlay-only enforcement, automatic `X-Emby-*` / `Authorization` header stripping across cross-origin HTTP 302 CDN redirects, multi-route latency probing, and automatic `5xx` failover.
- **Federated Vision**: Cross-server Continue Watching, Next Up, Latest Additions, Favorites, Global Command Search (`Ctrl+K`), and one-click *Search Other Sources* to switch servers seamlessly.
- **Offline SQLite WAL Cache**: Single-flight throttled incremental background sync paired with a two-tier RAM + disk poster cache.

### Frameless Theater & MPV Engine
- **Apple TV+ / Infuse-Style Frameless Player**: Drag-anywhere video stage, borderless shadowed telemetry strip (`FPS · Download Speed · Buffer · Dropped Frames · Latency`), two-column Liquid Glass live hardware telemetry HUD (`Tab`), and compact `⋯` Liquid Glass More Menu.
- **True Dual Subtitles & Clean CJK Typography**: Simultaneous primary & secondary subtitles (`ASS + SRT`, `ASS + ASS` with overlap stripping), one-click primary/secondary swap, independent size/position/delay, automatic static CJK font selection (`MiSans Medium` / `Noto Sans SC Medium`) with `clean_font` contour-overlap protection, Emby Remote + OpenSubtitles search, and drag-and-drop `.ass/.srt/.xml` mounting.
- **Anime4K & Mastering Controls**: 16 bundled Anime4K v4.0.1 GLSL shaders with hot-switching, HDR tone-mapping (`BT.2446a`, `Spline`, `ST2094-40`) & passthrough, deband, video EQ, aspect/zoom/rotate, chapter markers, intro/outro skip (`MediaSegments` + chapter detection + per-series memory), next-episode preload, A-B loop, lossless PNG screenshots, and external player handoff (`PotPlayer` / `MPV` / `VLC`).
- **Dual-Channel Timeline Seek Preview**: Supports Emby `Trickplay` / `.bif` sprite sheets and 300ms-debounced `HTTP Range` live frame extraction on timeline hover (automatically disabled on origin-direct streams to prevent rate-limit triggers).
- **Local Multi-Range Stream Proxy & Blu-ray Direct Play**: Built-in `127.0.0.1` multi-range ring-buffered pre-read proxy for 302 CDN streams (with millisecond seek abort and single-connection origin fallback), plus local/SMB video, `BDMV` folders, and Blu-ray `.iso` (`bd://`) direct playback.
- **120Hz Danmaku & Cross-Device Sync**: DandanPlay auto-match / manual search / local XML danmaku with lane collision & track filtering, Trakt device-flow scrobbling, and WebDAV cloud backup/restore (redacted by default, optional `AES-256-GCM + PBKDF2` encryption) with watch-progress sync.

---

## Quick Start

### Option 1: Portable Release (Recommended)
1. Download the latest `Kino-v*-windows-x64.zip` from [GitHub Releases](https://github.com/vnkgo/kino/releases).
2. Extract anywhere and launch `Kino.exe`.
3. Click **Add Server** and sign in to your Emby server.

### Option 2: Build from Source (Windows x64)

**Prerequisites**:
- Rust stable toolchain (`x86_64-pc-windows-msvc` or `x86_64-pc-windows-gnullvm`)
- PowerShell 7 (`pwsh`) and `7-Zip` (`7z`) for fetching `mpv.exe` & `libmpv-2.dll`
- Node.js 20+ *(optional, only required to run the Mock Emby integration & E2E test suite)*

```powershell
# 1. Clone the repository
git clone https://github.com/vnkgo/kino.git
cd kino

# 2. Fetch the official Windows x64 mpv & libmpv runtime into resources/mpv/
pwsh -NoProfile -File scripts/fetch-mpv.ps1

# 3. Run the full unit, adversarial, and Mock Emby integration test suite
cargo test --locked

# 4. Build & assemble the portable bundle in release/Kino/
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
| `Tab` | Toggle Live Hardware Decode & Stream Telemetry Card |
| `F` / `Double-Click` | Toggle Borderless Fullscreen |
| `M` | Mute / Unmute |
| `S` | Lossless PNG Screenshot (`Pictures/Kino`) |
| `Esc` | Close Overlay / Exit Fullscreen / Leave Player |

---

## Privacy & Security

- All credentials, access tokens, and private server hostnames are automatically redacted from logs and error banners.
- Cross-origin HTTP 302 media redirects strip `X-Emby-*` and `Authorization` headers to prevent credential leakage to third-party CDNs.
- WebDAV cloud backups strip server URLs and tokens by default unless explicit `AES-256-GCM + PBKDF2` passphrase encryption is enabled.

---

## License & Acknowledgments

- Kino's Rust source code is licensed under the [MIT License](LICENSE).
- See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party licenses including **mpv / libmpv** (GPLv2+/LGPLv2.1+), **Anime4K** (MIT), **egui / eframe** (MIT/Apache-2.0), and **Phosphor Icons** (MIT).
- Documentation preview screenshots showcase open-source films produced by **Blender Studio / Blender Foundation** (*Spring* © CC BY 4.0, *Tears of Steel* © CC BY 3.0, *Cosmos Laundromat* © CC BY 4.0, *Sintel* © CC BY 3.0, *Big Buck Bunny* © CC BY 3.0, *Elephants Dream* © CC BY 2.5).
