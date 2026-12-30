# Third-Party Notices

Kino's own Rust source code is licensed under the **MIT License** (see `LICENSE`).
The project interacts with or bundles the following third-party open-source components:

## Anime4K GLSL Shaders (`resources/mpv/shaders/*.glsl`)
- **Author**: bloc97 & Anime4K contributors
- **Project**: https://github.com/bloc97/Anime4K
- **License**: MIT License

## mpv Media Player (`resources/mpv/mpv.exe`, bundled in Windows Release builds only)
- **Project**: https://mpv.io / https://github.com/mpv-player/mpv
- **Windows Builds**: https://github.com/shinchiro/mpv-winbuild-cmake
- **License**: GPLv2+ / LGPLv2.1+ (depending on build flags; `shinchiro/mpv-winbuild-cmake` builds include GPL components and are distributed as GPLv3-compatible standalone executables).
- **Integration**: Kino launches `mpv.exe` as an independent external child process and communicates over Win32 window hosting (`--wid`) and JSON IPC (`\\.\pipe\...`). Kino does not link `libmpv` directly.

## Major Rust Crates
- **eframe / egui / egui_extras**: MIT OR Apache-2.0 (https://github.com/emilk/egui)
- **egui-phosphor** (Phosphor Icons): MIT (https://github.com/amPerl/egui-phosphor)
- **tokio / reqwest / serde / rusqlite (bundled SQLite Public Domain) / image / aes-gcm / pbkdf2 / quick-xml / rfd / windows-sys**: MIT / Apache-2.0 / Public Domain (see `Cargo.lock` for exact versions).

## LLVM libunwind (`libunwind.dll`, included only in LLVM-MinGW portable builds)
- **Project**: https://llvm.org
- **License**: Apache-2.0 WITH LLVM-exception
