<div align="center">

<img src="assets/icon.png" width="84" height="84" alt="Kino Icon" />

# Kino

**纯 Rust 原生 GPU 渲染的 Windows Emby 桌面影院播放器**

零 WebView2 · 零 Electron · 120Hz 双通道 Kawase 液态磨砂玻璃 · 进程内 `libmpv` OpenGL 硬解 · 真双字幕 · Anime4K · 120Hz 弹幕

[![CI](https://github.com/vnkgo/kino/actions/workflows/ci.yml/badge.svg)](https://github.com/vnkgo/kino/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/vnkgo/kino?style=flat&color=111111)](https://github.com/vnkgo/kino/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-black.svg)](LICENSE)
[![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-111111.svg)](#快速开始)

[English](README.md) | 简体中文

</div>

---

## 界面预览

| 深色影院 · 全幅渐隐巨幕与满排继续观看 | 银白浅色 · 原生细腻通透质感 |
| :---: | :---: |
| ![深色首页](docs/screenshots/01_dark_home.png) | ![浅色首页](docs/screenshots/02_light_home.png) |

| 16:9 媒体库封面横排与竖版海报墙 | 零重排液态玻璃浮层侧栏与筛选矩阵 |
| :---: | :---: |
| ![媒体库与海报墙](docs/screenshots/03_home_libraries_posters.png) | ![侧栏与筛选矩阵](docs/screenshots/04_library_and_sidebar.png) |

| 多服跨服聚合（续播 / 追番 / 最新入库） | 详情页透明艺术字 Logo 与起播前液态玻璃选轨 |
| :---: | :---: |
| ![跨服聚合](docs/screenshots/05_federated_vision.png) | ![详情页](docs/screenshots/06_detail_tracks.png) |

| 进程内 `libmpv` 硬解 · 双语字幕 · Infuse 风遥测卡 | 播放中 Anime4K v4 液态玻璃超分面板与剧集抽屉 |
| :---: | :---: |
| ![播放与遥测](docs/screenshots/07_theater_mpv_hud.png) | ![Anime4K与选集](docs/screenshots/08_theater_anime4k_episodes.png) |

| 播放中双语字幕同屏 / 主次互换 / 搜字幕浮层 | 播放器硬解、HDR 色调映射与 `MiSans` 净字设置 |
| :---: | :---: |
| ![双字幕面板](docs/screenshots/09_theater_dualsub_popover.png) | ![播放器设置](docs/screenshots/10_settings_playback.png) |

> *注：预览截图中的海报、剧照与实机播放画面均采用 **Blender Studio / Blender 基金会**出品的开源电影（《Spring 春》《Tears of Steel 钢铁之泪》《Cosmos Laundromat 宇宙洗衣店》《Sintel 辛特尔》《Big Buck Bunny 大雄兔》《Elephants Dream 大象之梦》），遵循 [Creative Commons Attribution (CC BY)](https://studio.blender.org/films/) 知识共享署名协议。*

---

## 核心特性

### 极致轻量与单窗口液态玻璃视觉
- **100% 纯 Rust 原生 GPU 图形栈**：基于 `eframe` / `egui` + 自定义 OpenGL 双通道 Kawase 液态磨砂玻璃着色器（`1.30x` 饱和度增强、微噪点胶片质感与边缘高光折射），彻底告别臃肿浏览器内核；空闲内存仅约 10–25 MB，冷启动 0ms 从本地 SQLite WAL 缓存直出，支持断网离线逛全库。
- **进程内 `libmpv` OpenGL 零空域单窗口合成**：动态加载 `libmpv-2.dll` 将 `NVDEC` / `D3D11VA` 硬件解码画面直接渲染至主窗口 OpenGL FBO（同时保留外部 `mpv.exe --wid` 无缝自动回退），让磨砂玻璃播控栏、浮层菜单与弹幕在 4K HDR 实时视频画面上方实现真·背景模糊透射，任意位置拖拽窗口丝滑零闪烁。
- **苹果黑白灰无框影院美学**：全幅边缘渐隐（Full-bleed dissolve）Hero 巨幕、三线性 Mipmap（`GL_LINEAR_MIPMAP_LINEAR`）无毛刺透明 PNG 影片艺术字 Logo、无边框透明顶栏（支持一键收起直顶 `y=0`）、深色影院 / 银白浅色双主题；内置 `Inter + MiSans` 三字重字体栈与类 CoreText 轻量平滑微调（自动剥离私用区冲突码位），支持纯中 / 纯英彻底分离。
- **全链路零卡顿渲染管线**：零 `glGet*` 管线停顿快速 FBO 采样、120Hz 弹幕 `Arc<Galley>` LRU 排版缓存与静默期自适应休眠、按服全局复用 HTTP/2 连接池、海报后台并发解码 + GPU 纹理 LRU 回收，万级片库虚拟网格恒定高帧率滚动。

### 多服管理与跨服聚合
- **第三方 Emby 深度兼容**：内置 `SenPlayer` / `Yamby` / `Hills` / `Emby Theater` / `Infuse` 客户端白名单伪装预设、分服独立 HTTP/SOCKS5 代理、纯 DirectPlay 禁转码、HTTP 302 跨域直链自动剥离 `X-Emby-*` 认证头防 403、多线路实时测速与 `5xx` 自动故障转移。
- **跨服聚合视图（Federated Vision）**：跨服继续观看、待看追番、最新入库、跨服收藏、全局命令搜索（`Ctrl+K`），以及详情页一键「搜其他播放源」快速切源播放。

### Apple TV+ / Infuse 风格影院播控引擎
- **去边框沉浸式播控台**：画面任意空白处按住即可拖拽窗口，左上无框带阴影实时网速/帧率条，按 `Tab` 呼出 Infuse 风格双栏液态玻璃实时硬解遥测卡，右上 `⋯` 液态玻璃收纳菜单。
- **真·双字幕同屏 + 防黑边穿模净字模式**：支持主/次双字幕上下同屏（`ASS+SRT`、`ASS+ASS` 自动剥离防重叠）、一键主次互换、独立字号/位置/延迟；自动优选静态无重叠轮廓中文字体（`MiSans Medium` / `Noto Sans SC Medium`）并提供 `clean_font` 防笔画交叉黑线；内置 Emby 远程 / OpenSubtitles 字幕搜索下载与拖拽挂载本地 `.ass/.srt/.xml`。
- **Anime4K 与母带级画质调节**：随包 16 个 Anime4K v4.0.1 GLSL 着色器热切换、HDR 色调映射（`BT.2446a` 等）/ 直通、暗场去色带（Deband）、色彩均衡 EQ、画面比例/缩放/旋转、章节刻度、跳过片头片尾（`MediaSegments` + 章节识别 + 按剧记忆）、下集预加载、A-B 循环、无损 PNG 截图与一键移交外部播放器（PotPlayer / MPV / VLC）。
- **双通道跟手进度条缩略图预览**：支持 Emby `Trickplay` / `.bif` 雪碧图与 300ms 防抖 `HTTP Range` 实时抽帧小窗预览（源站直出自动禁抽帧防封控）。
- **多线程环形预读代理与蓝光原盘直播**：内置 `127.0.0.1` 多线程分片预读代理加速 302 CDN 拉流（Seek 毫秒级中断旧连接、源站自动回退单连接），并支持本地 / 局域网 SMB 视频、`BDMV` 原盘目录与 `.iso` 蓝光镜像 `bd://` 免转码直出。
- **120Hz 弹幕与跨端同步**：弹弹play 自动匹配 / 手动搜番 / 本地 XML 弹幕与分轨屏蔽、视频磁盘缓存统计清理、Trakt 设备流授权与 Scrobble 同步、WebDAV 云端备份恢复（默认脱敏，可选 `AES-256-GCM + PBKDF2` 加密）与跨端观看进度同步。

---

## 快速开始

### 方式一：直接下载便携版（推荐）
1. 前往 [GitHub Releases](https://github.com/vnkgo/kino/releases) 下载最新版 `Kino-v*-windows-x64.zip`。
2. 解压到任意目录，双击 `Kino.exe` 即可运行。
3. 点击左下角「添加服务器」登录你的 Emby 账号即可开箱观影。

### 方式二：从源码编译（Windows x64）

```powershell
# 1. 克隆仓库
git clone https://github.com/vnkgo/kino.git
cd kino

# 2. 自动拉取官方 Windows x64 mpv 与 libmpv 运行时到 resources/mpv/
pwsh -NoProfile -File scripts/fetch-mpv.ps1

# 3. 运行全套单元、对抗与 Mock 集群集成测试
cargo test --locked

# 4. 编译并打包便携版（输出到 release/Kino/）
pwsh -NoProfile -File package_portable.ps1
```

> **配置目录说明**：默认保存于 `%LOCALAPPDATA%\kino`（支持通过环境变量 `KINO_CONFIG_DIR` 自定义隔离目录）。

---

## 常用快捷键

| 快捷键 | 功能 |
| :--- | :--- |
| `Ctrl + K` | 全局命令面板与跨服秒搜 |
| `Space` | 播放 / 暂停 |
| `←` / `→` | 快退 / 快进 |
| `↑` / `↓` | 音量增 / 减 |
| `Tab` | 显示 / 隐藏实时硬解与网络遥测卡片 |
| `F` / `双击画面` | 切换无边框全屏 |
| `M` | 静音 / 取消静音 |
| `S` | 保存无损 PNG 截图（`Pictures/Kino`） |
| `Esc` | 关闭浮层 / 退出全屏 / 返回详情页 |

---

## 开源协议与致谢

- 本项目 Rust 源码采用 [MIT License](LICENSE) 开源。
- 第三方组件许可证声明详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)（包含 **mpv / libmpv**、**Anime4K**、**egui/eframe**、**Phosphor Icons** 等）。
- 文档展示截图所使用的开源电影视觉素材版权归 **Blender Studio / Blender Foundation** 所有（*Spring* © CC BY 4.0、*Tears of Steel* © CC BY 3.0、*Cosmos Laundromat* © CC BY 4.0、*Sintel* © CC BY 3.0、*Big Buck Bunny* © CC BY 3.0、*Elephants Dream* © CC BY 2.5）。
