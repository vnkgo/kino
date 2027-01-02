# Third-Party Notices

Kino's own Rust source code is licensed under the **MIT License** (see `LICENSE`).
The project interacts with or bundles the following third-party open-source components:

## Anime4K GLSL Shaders (`resources/mpv/shaders/*.glsl`)
- **Author**: bloc97 & Anime4K contributors
- **Project**: https://github.com/bloc97/Anime4K
- **License**: MIT License

## mpv & libmpv Runtime (`resources/mpv/mpv.exe`, `resources/mpv/libmpv-2.dll`, bundled in Windows Release builds only)
- **Project**: https://mpv.io / https://github.com/mpv-player/mpv
- **Windows Builds**: https://github.com/shinchiro/mpv-winbuild-cmake
- **License**: GPLv2+ / LGPLv2.1+ (`shinchiro/mpv-winbuild-cmake` Windows binaries include GPLv3-enabled codecs/filters; when distributed together in a prebuilt release archive, the combined binary distribution is provided under GPLv3 compatibility with Kino's complete MIT-licensed source code published in this repository).
- **Integration**: Kino dynamically probes `libmpv-2.dll` at runtime via Win32 `LoadLibraryW` for OpenGL FBO rendering, and automatically falls back to spawning `mpv.exe` as an external child process over `--wid` and JSON IPC (`\\.\pipe\...`) when `libmpv-2.dll` is absent.

## Major Rust Crates
- **eframe / egui / egui_extras**: MIT OR Apache-2.0 (https://github.com/emilk/egui)
- **egui-phosphor** (Phosphor Icons): MIT (https://github.com/amPerl/egui-phosphor)
- **tokio / reqwest / serde / rusqlite (bundled SQLite Public Domain) / image / aes-gcm / pbkdf2 / quick-xml / rfd / windows-sys**: MIT / Apache-2.0 / Public Domain (see `Cargo.lock` for exact versions).

## LLVM libunwind (`libunwind.dll`, included only in LLVM-MinGW portable builds)
- **Project**: https://llvm.org
- **License**: Apache-2.0 WITH LLVM-exception

## Documentation Preview Artwork (`docs/screenshots/*.png`)
- **Source**: Blender Studio / Blender Foundation Open Movies (https://studio.blender.org/films/ & Wikimedia Commons)
- **Works Featured**: *Spring* (2019, CC BY 4.0), *Tears of Steel* (2012, CC BY 3.0), *Cosmos Laundromat* (2015, CC BY 4.0), *Sintel* (2010, CC BY 3.0), *Big Buck Bunny* (2008, CC BY 3.0), and *Elephants Dream* (2006, CC BY 2.5).
