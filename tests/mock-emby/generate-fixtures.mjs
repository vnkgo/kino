#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
export const FIXTURES_DIR = path.join(__dirname, "fixtures");

// ── Minimal pure-Node PNG encoder (RGBA, zlib deflate + CRC32) ─────────────────
const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const typeBuf = Buffer.from(type, "ascii");
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcInput = Buffer.concat([typeBuf, data]);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(crcInput), 0);
  return Buffer.concat([lenBuf, crcInput, crcBuf]);
}

function createGradientPng(width, height, topRgb, bottomRgb, accentRgb) {
  const raw = Buffer.alloc(height * (1 + width * 4));
  for (let y = 0; y < height; y++) {
    const rowOff = y * (1 + width * 4);
    raw[rowOff] = 0; // filter None
    const ty = y / Math.max(1, height - 1);
    for (let x = 0; x < width; x++) {
      const tx = x / Math.max(1, width - 1);
      const pxOff = rowOff + 1 + x * 4;
      const inBand = Math.abs(tx - ty * 0.6 - 0.2) < 0.035;
      const inBorder = x < 3 || y < 3 || x >= width - 3 || y >= height - 3;
      let r = Math.round(topRgb[0] * (1 - ty) + bottomRgb[0] * ty);
      let g = Math.round(topRgb[1] * (1 - ty) + bottomRgb[1] * ty);
      let b = Math.round(topRgb[2] * (1 - ty) + bottomRgb[2] * ty);
      if (inBand) {
        r = Math.round(r * 0.45 + accentRgb[0] * 0.55);
        g = Math.round(g * 0.45 + accentRgb[1] * 0.55);
        b = Math.round(b * 0.45 + accentRgb[2] * 0.55);
      }
      if (inBorder) {
        r = accentRgb[0];
        g = accentRgb[1];
        b = accentRgb[2];
      }
      raw[pxOff] = r;
      raw[pxOff + 1] = g;
      raw[pxOff + 2] = b;
      raw[pxOff + 3] = 255;
    }
  }

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const compressed = zlib.deflateSync(raw, { level: 6 });
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", compressed),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

const VECTOR_GLYPHS = {
  A: [[0.08, 1.0, 0.5, 0.0], [0.5, 0.0, 0.92, 1.0], [0.22, 0.64, 0.78, 0.64]],
  B: [[0.12, 0.0, 0.12, 1.0], [0.12, 0.0, 0.72, 0.0], [0.72, 0.0, 0.88, 0.14], [0.88, 0.14, 0.88, 0.36], [0.88, 0.36, 0.72, 0.48], [0.12, 0.48, 0.76, 0.48], [0.76, 0.48, 0.9, 0.62], [0.9, 0.62, 0.9, 0.86], [0.9, 0.86, 0.74, 1.0], [0.12, 1.0, 0.74, 1.0]],
  D: [[0.12, 0.0, 0.12, 1.0], [0.12, 0.0, 0.62, 0.0], [0.62, 0.0, 0.88, 0.25], [0.88, 0.25, 0.88, 0.75], [0.88, 0.75, 0.62, 1.0], [0.12, 1.0, 0.62, 1.0]],
  E: [[0.14, 0.0, 0.14, 1.0], [0.14, 0.0, 0.88, 0.0], [0.14, 0.5, 0.74, 0.5], [0.14, 1.0, 0.88, 1.0]],
  G: [[0.84, 0.18, 0.68, 0.0], [0.68, 0.0, 0.3, 0.0], [0.3, 0.0, 0.12, 0.22], [0.12, 0.22, 0.12, 0.78], [0.12, 0.78, 0.3, 1.0], [0.3, 1.0, 0.74, 1.0], [0.74, 1.0, 0.88, 0.8], [0.88, 0.8, 0.88, 0.52], [0.54, 0.52, 0.88, 0.52]],
  I: [[0.5, 0.0, 0.5, 1.0], [0.24, 0.0, 0.76, 0.0], [0.24, 1.0, 0.76, 1.0]],
  L: [[0.16, 0.0, 0.16, 1.0], [0.16, 1.0, 0.88, 1.0]],
  N: [[0.14, 1.0, 0.14, 0.0], [0.14, 0.0, 0.86, 1.0], [0.86, 1.0, 0.86, 0.0]],
  O: [[0.3, 0.0, 0.7, 0.0], [0.7, 0.0, 0.88, 0.22], [0.88, 0.22, 0.88, 0.78], [0.88, 0.78, 0.7, 1.0], [0.7, 1.0, 0.3, 1.0], [0.3, 1.0, 0.12, 0.78], [0.12, 0.78, 0.12, 0.22], [0.12, 0.22, 0.3, 0.0]],
  R: [[0.14, 0.0, 0.14, 1.0], [0.14, 0.0, 0.72, 0.0], [0.72, 0.0, 0.88, 0.15], [0.88, 0.15, 0.88, 0.36], [0.88, 0.36, 0.72, 0.5], [0.14, 0.5, 0.72, 0.5], [0.54, 0.5, 0.88, 1.0]],
  S: [[0.84, 0.16, 0.68, 0.0], [0.68, 0.0, 0.28, 0.0], [0.28, 0.0, 0.12, 0.18], [0.12, 0.18, 0.12, 0.36], [0.12, 0.36, 0.32, 0.48], [0.32, 0.48, 0.7, 0.54], [0.7, 0.54, 0.88, 0.68], [0.88, 0.68, 0.88, 0.84], [0.88, 0.84, 0.7, 1.0], [0.7, 1.0, 0.28, 1.0], [0.28, 1.0, 0.12, 0.84]],
  T: [[0.08, 0.0, 0.92, 0.0], [0.5, 0.0, 0.5, 1.0]],
  U: [[0.14, 0.0, 0.14, 0.78], [0.14, 0.78, 0.3, 1.0], [0.3, 1.0, 0.7, 1.0], [0.7, 1.0, 0.86, 0.78], [0.86, 0.78, 0.86, 0.0]],
  V: [[0.08, 0.0, 0.5, 1.0], [0.5, 1.0, 0.92, 0.0]],
  "0": [[0.3, 0.0, 0.7, 0.0], [0.7, 0.0, 0.88, 0.22], [0.88, 0.22, 0.88, 0.78], [0.88, 0.78, 0.7, 1.0], [0.7, 1.0, 0.3, 1.0], [0.3, 1.0, 0.12, 0.78], [0.12, 0.78, 0.12, 0.22], [0.12, 0.22, 0.3, 0.0], [0.22, 0.8, 0.78, 0.2]],
  "2": [[0.14, 0.22, 0.3, 0.0], [0.3, 0.0, 0.72, 0.0], [0.72, 0.0, 0.88, 0.18], [0.88, 0.18, 0.88, 0.38], [0.88, 0.38, 0.12, 1.0], [0.12, 1.0, 0.88, 1.0]],
  "4": [[0.72, 0.0, 0.72, 1.0], [0.72, 0.0, 0.12, 0.68], [0.12, 0.68, 0.9, 0.68]],
  "9": [[0.86, 0.34, 0.7, 0.52], [0.7, 0.52, 0.28, 0.52], [0.28, 0.52, 0.12, 0.34], [0.12, 0.34, 0.12, 0.16], [0.12, 0.16, 0.3, 0.0], [0.3, 0.0, 0.7, 0.0], [0.7, 0.0, 0.86, 0.18], [0.86, 0.18, 0.86, 0.82], [0.86, 0.82, 0.7, 1.0], [0.7, 1.0, 0.25, 1.0]],
};

function distToSegment(px, py, x1, y1, x2, y2) {
  const dx = x2 - x1;
  const dy = y2 - y1;
  const lenSq = dx * dx + dy * dy;
  if (lenSq <= 1e-9) return Math.hypot(px - x1, py - y1);
  const t = Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / lenSq));
  return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy));
}

function createLogoPng(width, height, title, subtitle) {
  const raw = Buffer.alloc(height * (1 + width * 4), 0);
  for (let y = 0; y < height; y++) {
    raw[y * (1 + width * 4)] = 0; // filter None
  }

  const segments = [];
  const addTextLine = (text, startX, startY, charW, charH, gap, strokeRadius) => {
    let cx = startX;
    for (const ch of text) {
      if (ch === " ") {
        cx += charW * 0.65 + gap;
        continue;
      }
      const segs = VECTOR_GLYPHS[ch];
      if (segs) {
        for (const [x1, y1, x2, y2] of segs) {
          segments.push([
            cx + x1 * charW,
            startY + y1 * charH,
            cx + x2 * charW,
            startY + y2 * charH,
            strokeRadius,
          ]);
        }
      }
      cx += charW + gap;
    }
    return cx - gap;
  };

  const titleEndX = addTextLine(title, 20, 20, 32, 62, 12, 3.6);
  // Sleek thin silver divider rule
  segments.push([20, 98, Math.min(width - 20, titleEndX), 98, 1.4]);
  addTextLine(subtitle, 22, 114, 15, 26, 7, 2.0);

  for (let y = 0; y < height; y++) {
    const rowOff = y * (1 + width * 4);
    const ty = y / Math.max(1, height - 1);
    for (let x = 0; x < width; x++) {
      let maxCov = 0;
      for (let i = 0; i < segments.length; i++) {
        const [x1, y1, x2, y2, radius] = segments[i];
        const minX = Math.min(x1, x2) - radius - 2;
        const maxX = Math.max(x1, x2) + radius + 2;
        const minY = Math.min(y1, y2) - radius - 2;
        const maxY = Math.max(y1, y2) + radius + 2;
        if (x < minX || x > maxX || y < minY || y > maxY) continue;
        const d = distToSegment(x, y, x1, y1, x2, y2);
        const cov = Math.max(0, Math.min(1, 1.0 - (d - radius) / 1.15));
        if (cov > maxCov) maxCov = cov;
        if (maxCov >= 1.0) break;
      }
      if (maxCov > 0.004) {
        const pxOff = rowOff + 1 + x * 4;
        raw[pxOff] = Math.round(248 - 26 * ty);
        raw[pxOff + 1] = Math.round(248 - 24 * ty);
        raw[pxOff + 2] = Math.round(252 - 18 * ty);
        raw[pxOff + 3] = Math.round(maxCov * 255);
      }
    }
  }

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const compressed = zlib.deflateSync(raw, { level: 6 });
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", compressed),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

function checkFfmpeg() {
  try {
    const out = execFileSync("ffmpeg", ["-version"], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
    const firstLine = out.split(/\r?\n/)[0] ?? "ffmpeg";
    return firstLine.trim();
  } catch (err) {
    throw new Error(`ffmpeg is required to generate video fixtures: ${err.message}`);
  }
}

export function ensureFixtures({ force = false, quiet = false } = {}) {
  fs.mkdirSync(FIXTURES_DIR, { recursive: true });
  const log = (...args) => {
    if (!quiet) console.log("[mock-fixtures]", ...args);
  };

  const animeMkvPath = path.join(FIXTURES_DIR, "anime_ep01.mkv");
  const movie4kPath = path.join(FIXTURES_DIR, "movie_4k_mock.mp4");
  const needVideoGen = force || !fs.existsSync(animeMkvPath) || !fs.existsSync(movie4kPath);
  if (needVideoGen) {
    const ffmpegVer = checkFfmpeg();
    log("Using", ffmpegVer);
  }

  const tmpDir = path.join(FIXTURES_DIR, "_tmp");
  fs.mkdirSync(tmpDir, { recursive: true });

  // 1. External SRT subtitle
  const srtPath = path.join(FIXTURES_DIR, "external_zh.srt");
  if (force || !fs.existsSync(srtPath)) {
    const srtContent = [
      "1",
      "00:00:00,500 --> 00:00:03,000",
      "NERV-Cinema 外挂中文字幕 [00:00-00:03 片头 Intro]",
      "",
      "2",
      "00:00:03,200 --> 00:00:08,800",
      "正片内容：Anime4K / HDR / 弹幕联动测试中",
      "",
      "3",
      "00:00:09,000 --> 00:00:11,800",
      "片尾 Outro 跳过测试片段",
      "",
    ].join("\n");
    fs.writeFileSync(srtPath, srtContent, "utf8");
    log("Generated", srtPath);
  }

  // 1b. External ASS subtitle
  const extAssPath = path.join(FIXTURES_DIR, "external_sec.ass");
  if (force || !fs.existsSync(extAssPath)) {
    const extAssContent = [
      "[Script Info]",
      "Title: NERV-Cinema Mock External Secondary ASS",
      "ScriptType: v4.00+",
      "PlayResX: 1280",
      "PlayResY: 720",
      "",
      "[V4+ Styles]",
      "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding",
      "Style: Default,Arial,40,&H0000FFFF,&H000000FF,&H00000000,&H64000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,30,1",
      "",
      "[Events]",
      "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text",
      "Dialogue: 0,0:00:00.20,0:00:05.80,Default,,0,0,0,,{\\pos(640,650)\\c&H00FFFF&}Secondary ASS Line 1: Sync Ratio 400%",
      "Dialogue: 0,0:00:05.85,0:00:11.90,Default,,0,0,0,,{\\pos(640,650)\\c&H80FF80&}Secondary ASS Line 2: Dual Sub Active",
      "",
    ].join("\n");
    fs.writeFileSync(extAssPath, extAssContent, "utf8");
    log("Generated", extAssPath);
  }

  // 2. DanDanPlay / Bilibili XML danmaku fixture
  const xmlPath = path.join(FIXTURES_DIR, "danmaku_sample.xml");
  if (force || !fs.existsSync(xmlPath)) {
    const xmlContent = [
      '<?xml version="1.0" encoding="UTF-8"?>',
      "<i>",
      "  <chatserver>chat.bilibili.com</chatserver>",
      "  <chatid>100001</chatid>",
      '  <d p="1.5,1,25,16777215,0,0,0,1">测试滚动弹幕</d>',
      '  <d p="2.5,5,25,16711680,0,0,0,2">顶部测试</d>',
      '  <d p="4.0,4,25,65280,0,0,0,3">底部测试</d>',
      '  <d p="5.5,1,25,65535,0,0,0,4">NERV-Cinema 4K 弹幕渲染正常</d>',
      '  <d p="7.5,1,25,16776960,0,0,0,5">高能预警前方名场面</d>',
      "</i>",
      "",
    ].join("\n");
    fs.writeFileSync(xmlPath, xmlContent, "utf8");
    log("Generated", xmlPath);
  }

  // 3. Embedded ASS subtitle & FFMETADATA1 chapters for anime_ep01.mkv
  if (force || !fs.existsSync(animeMkvPath)) {
    const assPath = path.join(tmpDir, "embedded.ass");
    const metaPath = path.join(tmpDir, "chapters.ffmeta");

    const assContent = [
      "[Script Info]",
      "Title: NERV-Cinema Mock Embedded ASS",
      "ScriptType: v4.00+",
      "PlayResX: 1280",
      "PlayResY: 720",
      "",
      "[V4+ Styles]",
      "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding",
      "Style: Default,Arial,42,&H00FFFFFF,&H000000FF,&H00000000,&H64000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,28,1",
      "",
      "[Events]",
      "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text",
      "Dialogue: 0,0:00:00.40,0:00:02.90,Default,,0,0,0,,{\\c&H00FFFF&}Chapter 1: Intro (OP)",
      "Dialogue: 0,0:00:03.10,0:00:08.80,Default,,0,0,0,,Chapter 2: Main Feature [Mock ASS Stream]",
      "Dialogue: 0,0:00:09.10,0:00:11.80,Default,,0,0,0,,{\\c&HFF8080&}Chapter 3: Outro (ED)",
      "",
    ].join("\n");
    fs.writeFileSync(assPath, assContent, "utf8");

    const metaContent = [
      ";FFMETADATA1",
      "title=Mock Anime Ep01",
      "[CHAPTER]",
      "TIMEBASE=1/1000",
      "START=0",
      "END=3000",
      "title=Intro",
      "[CHAPTER]",
      "TIMEBASE=1/1000",
      "START=3000",
      "END=9000",
      "title=Main",
      "[CHAPTER]",
      "TIMEBASE=1/1000",
      "START=9000",
      "END=12000",
      "title=Outro",
      "",
    ].join("\n");
    fs.writeFileSync(metaPath, metaContent, "utf8");

    execFileSync(
      "ffmpeg",
      [
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=1280x720:rate=24:duration=12",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=12",
        "-i",
        assPath,
        "-i",
        metaPath,
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-map",
        "2:s:0",
        "-map_metadata",
        "3",
        "-map_chapters",
        "3",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-c:s",
        "ass",
        "-metadata:s:a:0",
        "language=jpn",
        "-metadata:s:a:0",
        "title=Japanese AAC 2.0",
        "-metadata:s:s:0",
        "language=chi",
        "-metadata:s:s:0",
        "title=内嵌繁简特效 ASS",
        animeMkvPath,
      ],
      { stdio: ["ignore", "pipe", "pipe"] }
    );
    log("Generated", animeMkvPath);
  }

  // 4. 4K / UHD Movie mock fixture (6s, 3840x2160 H264 + AAC)
  if (force || !fs.existsSync(movie4kPath)) {
    execFileSync(
      "ffmpeg",
      [
        "-y",
        "-f",
        "lavfi",
        "-i",
        "color=c=#101828:size=3840x2160:rate=24:duration=6,drawbox=x=120:y=120:w=3600:h=1920:color=#ef4444@0.45:t=8",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=528:sample_rate=48000:duration=6",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-metadata",
        "title=NERV 4K Test Feature",
        "-movflags",
        "+faststart",
        movie4kPath,
      ],
      { stdio: ["ignore", "pipe", "pipe"] }
    );
    log("Generated", movie4kPath);
  }

  // 5. PNG Images
  const pngSpecs = [
    ["lib_anime.png", 640, 360, [26, 15, 46], [88, 28, 135], [244, 63, 94]],
    ["lib_movies.png", 640, 360, [15, 23, 42], [30, 58, 138], [56, 189, 248]],
    ["lib_boxset.png", 640, 360, [24, 24, 27], [120, 53, 15], [245, 158, 11]],
    ["lib_tv.png", 640, 360, [14, 42, 71], [0, 119, 182], [56, 189, 248]],
    ["lib_doc.png", 640, 360, [15, 46, 30], [46, 125, 50], [74, 222, 128]],
    ["poster_anime.png", 320, 480, [49, 16, 66], [15, 23, 42], [236, 72, 153]],
    ["poster_movie.png", 320, 480, [12, 34, 56], [17, 24, 39], [239, 68, 68]],
    ["poster_boxset.png", 320, 480, [68, 32, 12], [24, 24, 27], [251, 191, 36]],
    ["poster_scifi.png", 320, 480, [44, 24, 12], [17, 18, 22], [255, 107, 26]],
    ["poster_tv.png", 320, 480, [16, 32, 54], [17, 18, 22], [52, 180, 255]],
    ["backdrop_anime.png", 800, 450, [30, 27, 75], [88, 28, 135], [168, 85, 247]],
    ["backdrop_movie.png", 800, 450, [15, 23, 42], [69, 10, 10], [239, 68, 68]],
    ["backdrop_scifi.png", 800, 450, [36, 20, 10], [17, 18, 22], [255, 107, 26]],
    ["backdrop_tv.png", 800, 450, [16, 32, 54], [17, 18, 22], [52, 180, 255]],
    ["person_director.png", 240, 240, [30, 41, 59], [51, 65, 85], [56, 189, 248]],
    ["person_va.png", 240, 240, [74, 29, 150], [49, 46, 129], [244, 114, 182]],
  ];

  for (const [name, w, h, c1, c2, acc] of pngSpecs) {
    const outPath = path.join(FIXTURES_DIR, name);
    if (force || !fs.existsSync(outPath)) {
      fs.writeFileSync(outPath, createGradientPng(w, h, c1, c2, acc));
      log("Generated", outPath);
    }
  }

  // 6. Transparent RGBA PNG logo fixtures
  const logoSpecs = [
    ["logo_eva.png", 520, 156, "EVANGELION", "NERV TEST"],
    ["logo_bladerunner.png", 560, 156, "BLADE RUNNER", "2049"],
  ];
  for (const [name, w, h, title, subtitle] of logoSpecs) {
    const outPath = path.join(FIXTURES_DIR, name);
    if (force || !fs.existsSync(outPath)) {
      fs.writeFileSync(outPath, createLogoPng(w, h, title, subtitle));
      log("Generated", outPath);
    }
  }

  fs.rmSync(tmpDir, { recursive: true, force: true });
  return FIXTURES_DIR;
}

if (process.argv[1] && path.resolve(process.argv[1]) === __filename) {
  const force = process.argv.includes("--force");
  const dir = ensureFixtures({ force });
  console.log(JSON.stringify({ ok: true, fixturesDir: dir }));
}
