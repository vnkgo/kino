# Changelog

All notable changes to **Kino** follow strict [Semantic Versioning 2.0.0](https://semver.org/):

- **`0.MINOR.PATCH` (Pre-1.0 Phase)**:
  - `PATCH` (`0.1.x`): UI polish, bug fixes, performance tuning, font/rendering refinements, and backward-compatible enhancements.
  - `MINOR` (`0.x.0`): Major architectural milestones or config/database schema migrations.
  - `MAJOR` (`1.0.0`): Reserved strictly for long-term API, schema, and cross-platform feature freeze.
- **Single Source of Truth**: `Cargo.toml`, `assets/app.manifest`, `package_portable.ps1`, and Git release tags (`vMAJOR.MINOR.PATCH`) are enforced at compile and release time to match identically.

---

## [0.1.2] - 2027-01-02

### Added
- **In-Process `libmpv` OpenGL Render Engine**: Dynamic `libmpv-2.dll` FBO hardware decoding (`NVDEC` / `D3D11VA`) inside the single root viewport, with automatic fallback to external `mpv.exe --wid`.
- **120Hz Dual-Kawase Liquid Glass**: Hardware 1/4-scale downsampled multi-pass backdrop blur (`1.30x` saturation, subtle film grain, perimeter specular refraction) directly over live video and artwork.
- **Apple Cinema Monochrome Redesign**: Full-bleed edge-dissolve Hero banners, trilinear-mipmapped (`GL_LINEAR_MIPMAP_LINEAR`) transparent movie `/Images/Logo` rendering, frameless topbar navigation, collapsible pre-playback track selector, and Infuse-inspired two-column live telemetry HUD (`Tab`).
- **Refined `Inter + MiSans` 3-Weight Typography**: CoreText-style light smooth hinting, in-memory SFNT `cmap` BMP Private Use Area (`U+E000..U+F8FF`) stripping to prevent Phosphor icon collisions, tightened `12.5px` desktop typography scale, and `MiSans Medium` clean subtitle font auto-detection.
- **Strict Version Governance**: Compile-time `build.rs` and `release.yml` version gates enforcing exact parity across `Cargo.toml`, `assets/app.manifest`, portable zip packaging, and Git tags.

### Fixed
- Fixed window dragging across the frameless Theater video stage and top OSD during windowed playback.
- Fixed a UTF-8 char-boundary slice panic in `normalize_season_label` and `person_view` when encountering mixed ASCII + CJK custom season names.
- Eliminated 22 per-frame `glGet*` pipeline stalls in the glass blur and FBO blit paths and added `Arc<Galley>` LRU caching + adaptive idle sleep for 120Hz danmaku.

## [0.1.1] - 2027-01-01
- Locked Win32 overlay/video `HWND` synchronization across maximize, borderless fullscreen, and episode switches.

## [0.1.0] - 2026-12-30
- Initial open-source preview of Kino for Windows x64 (pure Rust `eframe`/`egui` GPU UI, multi-server Emby management, Federated Vision, SQLite WAL offline cache, dual subtitles, Anime4K shaders, stream pre-read proxy, and DandanPlay/Trakt/WebDAV integration).
