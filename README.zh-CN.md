<div align="center">

<img src="assets/icon.png" width="84" height="84" alt="Kino Icon" />

# Kino

**纯 Rust 原生 GPU 渲染的 Windows Emby 桌面播放器**

零 WebView2 · 零 Electron · 多通道 GPU 磨砂玻璃 · 内嵌 MPV（`gpu-next` + D3D11）· 真双字幕 · Anime4K · 120Hz 弹幕

[![CI](https://github.com/vnkgo/kino/actions/workflows/ci.yml/badge.svg)](https://github.com/vnkgo/kino/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/vnkgo/kino?style=flat&color=111111)](https://github.com/vnkgo/kino/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-black.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-111111.svg)](#快速开始)

[English](README.md) | 简体中文

</div>

---

## 界面预览

| 深色影院 · 黑白灰磨砂玻璃 | 浅色银白 · 原生磨砂质感 |
| :---: | :---: |
| ![深色首页](docs/screenshots/01_dark_home.png) | ![浅色首页](docs/screenshots/02_light_home.png) |

| 详情页起播前直选片源 / 音轨 / 双字幕 | 内嵌 MPV D3D11 · 双字幕同屏 · 实时性能 HUD |
| :---: | :---: |
| ![详情页](docs/screenshots/03_detail_tracks.png) | ![播放页](docs/screenshots/04_theater_mpv_hud.png) |

---

## 核心特性

### 极致轻量与原生视觉
- **100% 纯 Rust 原生 GPU 界面**：基于 `eframe` / `egui` + 自定义 OpenGL 多通道 Kawase 磨砂玻璃着色器，零浏览器内核，空闲内存约 10–15 MB，冷启动 0ms 从本地 SQLite WAL 缓存直出，支持断网离线逛库。
- **苹果黑白灰无框影院设计**：自定义无边框顶栏（支持一键收起直顶 `y=0`）、深色 / 银白浅色双主题、零重排浮层抽屉与灵动微交互动画、纯中 / 纯英彻底分离。
- **全链路零阻塞架构**：按服务器全局复用 HTTP/2 连接池、海报后台限流解码 + GPU 纹理 LRU 控显存、支持万级片库虚拟网格高帧率滚动。

### 多服管理与跨服聚合
- **第三方 Emby 深度适配**：内置 `SenPlayer` / `Yamby` / `Hills` / `Emby Theater` / `Infuse` 客户端白名单预设、独立 HTTP/SOCKS5 代理、纯 DirectPlay 禁转码、302 跨域直链自动剥离 `X-Emby-*` 认证头防 403、多线路测速与 `5xx` 自动故障转移。
- **跨服聚合视图（Federated Vision）**：跨服续播、最新入库、跨服收藏、全局命令搜索（`Ctrl+K`），以及详情页一键「搜其他播放源」快速切服播放。

### 影院级内嵌 MPV 引擎
- **Win32 原生双层零闪烁合成**：独立子句柄 `HWND` 承载 `mpv.exe --vo=gpu-next --gpu-api=d3d11 --hwdec=auto-safe`，配合同步跟随的透明原生 OSD、剧集抽屉、无边框全屏与迷你置顶窗。
- **真·双字幕同屏 + 防穿模净字模式**：支持主/次双字幕上下同屏（`ASS+SRT`、`ASS+ASS` 防重叠）、一键互换、独立字号/位置/延迟；自动优选本机静态中文字体并提供 `clean_font` 防笔画穿模黑线；内置 Emby 远程 / OpenSubtitles 字幕搜索与窗口拖拽挂载本地字幕/弹幕。
- **Anime4K 与高阶播控**：随包 16 个 Anime4K v4.0.1 着色器热切换、HDR 色调映射/直通、Deband、色彩 EQ、章节刻度、跳过片头片尾（`MediaSegments` + 章节识别 + 按剧记忆）、下集预加载、A-B 循环、无损 PNG 截图与外接播放器（PotPlayer / MPV / VLC）。
- **实时性能 HUD 与进度条缩略图预览**：左上常驻 `FPS | 实时网速 | 缓冲时长与大小 | 丢帧 | 服务器延迟`；悬停进度条自动展示 Emby `Trickplay` / `.bif` 雪碧图或防抖 `HTTP Range` 实时抽帧（源站直出自动禁抽帧防风控）。
- **多线程预读代理与本地原盘直播**：内置 `127.0.0.1` 环形分片预读代理加速 302 CDN 播放（Seek 毫秒级中断旧连接、源站自动回退单连接），并支持本地 / SMB 视频、`BDMV` 目录与 `.iso` 蓝光原盘 `bd://` 免转码直播。
- **弹幕与跨端同步**：弹弹play 自动匹配 / 手动搜番 / 本地 XML 弹幕与分轨屏蔽、Trakt 设备流授权与 Scrobble 同步、WebDAV 云端备份恢复（默认脱敏，可选 `AES-256-GCM + PBKDF2` 加密）与跨端观看进度同步。

---

## 快速开始

### 方式一：直接下载便携版（推荐）
1. 前往 [GitHub Releases](https://github.com/vnkgo/kino/releases) 下载 `Kino-v1.0.0-windows-x64.zip`。
2. 解压到任意目录，双击 `Kino.exe` 即可运行。

### 方式二：从源码编译（Windows x64）

```powershell
# 1. 克隆仓库
git clone https://github.com/vnkgo/kino.git
cd kino

# 2. 自动下载官方 Windows x64 mpv 运行时到 resources/mpv/
pwsh -NoProfile -File scripts/fetch-mpv.ps1

# 3. 运行全套 201 项单元与 Mock 集成测试
cargo test

# 4. 编译并生成便携版（输出到 release/Kino/）
pwsh -NoProfile -File package_portable.ps1
```

> **配置目录说明**：默认保存于 `%LOCALAPPDATA%\kino`（支持通过环境变量 `KINO_CONFIG_DIR` 自定义目录）。

---

## 开源协议与致谢

- 本项目 Rust 源码采用 [MIT License](LICENSE) 开源。
- 第三方组件与分发声明详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)（包含 **mpv**、**Anime4K**、**egui/eframe** 等）。
