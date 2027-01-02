#!/usr/bin/env node
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  startMockEmbyCluster,
  MOCK_TOKENS,
  MOCK_USER,
  MOCK_OPENSUBTITLES,
  MOCK_WEBDAV,
  MOCK_TRAKT,
} from "../mock-emby/server.mjs";

const KNOWN_SECRETS = [
  MOCK_USER.password,
  MOCK_TOKENS.serverA,
  MOCK_TOKENS.serverB,
  MOCK_OPENSUBTITLES.apiKey,
  MOCK_WEBDAV.password,
  MOCK_TRAKT.clientSecret,
  MOCK_TRAKT.accessToken,
  MOCK_TRAKT.refreshToken,
];

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const PROJECT_ROOT = path.resolve(__dirname, "..", "..");
const RELEASE_DIR = path.join(PROJECT_ROOT, "release", "Kino");
const DEFAULT_EXE_PATH = path.join(RELEASE_DIR, "Kino.exe");
const EXE_PATH = process.env.NERV_NATIVE_TEST_EXE
  ? path.resolve(process.env.NERV_NATIVE_TEST_EXE)
  : DEFAULT_EXE_PATH;
const EXE_IMAGE_NAME = path.basename(EXE_PATH);
const SCREENSHOT_DIR =
  process.env.NERV_E2E_SCREENSHOT_DIR ||
  path.join(__dirname, "screenshots");

const MAX_IDLE_RSS_BYTES = 100 * 1024 * 1024; // 100 MB

function getFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on("error", reject);
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      const port = typeof addr === "object" && addr ? addr.port : 0;
      srv.close((err) => (err ? reject(err) : resolve(port)));
    });
  });
}

function listProcessIds(imageName) {
  try {
    const out = execFileSync(
      "tasklist",
      ["/FI", `IMAGENAME eq ${imageName}`, "/FO", "CSV", "/NH"],
      { encoding: "utf8" }
    );
    return out
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter((l) => l && !l.startsWith("INFO:"))
      .map((l) => {
        const cols = l.split('","').map((c) => c.replace(/^"|"$/g, ""));
        return Number(cols[1]);
      })
      .filter((n) => Number.isFinite(n) && n > 0);
  } catch {
    return [];
  }
}

function getProcessWorkingSetBytes(pid) {
  try {
    const out = execFileSync(
      "pwsh",
      [
        "-NoProfile",
        "-Command",
        `(Get-Process -Id ${pid} -ErrorAction Stop).WorkingSet64`,
      ],
      { encoding: "utf8" }
    ).trim();
    const n = Number(out);
    return Number.isFinite(n) ? n : 0;
  } catch {
    return 0;
  }
}

function verifyPortableBundleLayout() {
  const requiredFiles = [
    EXE_PATH,
    path.join(RELEASE_DIR, "resources", "mpv", "mpv.exe"),
  ];
  if (fs.existsSync(path.join(RELEASE_DIR, "libunwind.dll"))) {
    requiredFiles.push(path.join(RELEASE_DIR, "libunwind.dll"));
  }
  if (fs.existsSync(path.join(PROJECT_ROOT, "resources", "mpv", "d3dcompiler_43.dll"))) {
    requiredFiles.push(path.join(RELEASE_DIR, "resources", "mpv", "d3dcompiler_43.dll"));
  }
  for (const f of requiredFiles) {
    assert.ok(fs.existsSync(f), `Missing required portable file: ${f}`);
  }
  const shadersDir = path.join(RELEASE_DIR, "resources", "mpv", "shaders");
  assert.ok(fs.existsSync(shadersDir), `Missing shaders dir: ${shadersDir}`);
  const glslFiles = fs.readdirSync(shadersDir).filter((f) => f.endsWith(".glsl"));
  assert.equal(glslFiles.length, 16, `Expected 16 Anime4K .glsl shaders, found ${glslFiles.length}`);

  const srcShadersDir = path.join(PROJECT_ROOT, "resources", "mpv", "shaders");
  const expectedGlsl = fs.readdirSync(srcShadersDir).filter((f) => f.endsWith(".glsl"));
  for (const fname of expectedGlsl) {
    assert.ok(glslFiles.includes(fname), `Missing Anime4K shader in portable bundle: ${fname}`);
  }

  const desktopShortcut = path.join(
    process.env.USERPROFILE || os.homedir(),
    "Desktop",
    "Kino.lnk"
  );
  assert.ok(fs.existsSync(desktopShortcut), `Missing Desktop shortcut: ${desktopShortcut}`);

  return {
    requiredFilesCount: requiredFiles.length,
    glslCount: glslFiles.length,
    desktopShortcut,
  };
}

async function getTestState(baseUrl) {
  const res = await fetch(`${baseUrl}/__test/state`);
  if (!res.ok) {
    throw new Error(`GET /__test/state failed: HTTP ${res.status}`);
  }
  const text = await res.text();
  for (const secret of KNOWN_SECRETS) {
    assert.ok(!text.includes(secret), `Secret leaked in /__test/state: ${secret}`);
  }
  return JSON.parse(text);
}

async function postTestAction(baseUrl, action, payload = {}) {
  const res = await fetch(`${baseUrl}/__test/action`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ action, ...payload }),
  });
  const text = await res.text();
  if (!res.ok) {
    throw new Error(`POST /__test/action (${action}) failed HTTP ${res.status}: ${text}`);
  }
  for (const secret of KNOWN_SECRETS) {
    assert.ok(!text.includes(secret), `Secret leaked in /__test/action response`);
  }
  return text ? JSON.parse(text) : { ok: true };
}

async function waitForTestReady(baseUrl, child, timeoutMs = 25_000) {
  const deadline = Date.now() + timeoutMs;
  let lastErr = null;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error(`Kino.exe exited prematurely with code ${child.exitCode}`);
    }
    try {
      const state = await getTestState(baseUrl);
      const mr = state?.hwndRects?.main;
      const w = Array.isArray(mr) ? (mr[2] || 0) : (mr?.w || 0);
      if (state && w > 100 && state.frameCount >= 2) {
        return state;
      }
    } catch (err) {
      lastErr = err;
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error(`Test HTTP driver did not become ready within ${timeoutMs}ms: ${lastErr?.message || "timeout"}`);
}

async function waitUntil(fn, label, timeoutMs = 20_000, intervalMs = 150) {
  const deadline = Date.now() + timeoutMs;
  let lastVal = null;
  while (Date.now() < deadline) {
    lastVal = await fn();
    if (lastVal) return lastVal;
    await new Promise((r) => setTimeout(r, intervalMs));
  }
  throw new Error(`Timed out waiting for ${label} after ${timeoutMs}ms`);
}

function writeCaptureHelperPs1(tempRoot) {
  const ps1Path = path.join(tempRoot, "capture_window.ps1");
  const script = `param(
    [Parameter(Mandatory=$true)][int]$TargetPid,
    [Parameter(Mandatory=$true)][string]$OutPath,
    [int]$FallbackX = 0,
    [int]$FallbackY = 0,
    [int]$FallbackW = 0,
    [int]$FallbackH = 0
)
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing
$drawingCommonAsm = [System.Drawing.Bitmap].Assembly.Location
$drawingPrimitivesAsm = [System.Drawing.Rectangle].Assembly.Location

Add-Type -ReferencedAssemblies @($drawingCommonAsm, $drawingPrimitivesAsm) -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class Win32Cap {
    public const uint SRCCOPY = 0x00CC0020;
    public const uint BI_RGB = 0;
    public const uint DIB_RGB_COLORS = 0;
    public const uint PW_RENDERFULLCONTENT = 2;
    public const uint GW_OWNER = 4;

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct BITMAPINFOHEADER {
        public uint biSize;
        public int biWidth;
        public int biHeight;
        public ushort biPlanes;
        public ushort biBitCount;
        public uint biCompression;
        public uint biSizeImage;
        public int biXPelsPerMeter;
        public int biYPelsPerMeter;
        public uint biClrUsed;
        public uint biClrImportant;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct BITMAPINFO {
        public BITMAPINFOHEADER bmiHeader;
        public uint bmiColors;
    }

    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern IntPtr GetWindow(IntPtr hWnd, uint uCmd);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdcBlt, uint nFlags);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern IntPtr GetDC(IntPtr hWnd);

    [DllImport("user32.dll", SetLastError = true)]
    public static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);

    [DllImport("gdi32.dll", SetLastError = true)]
    public static extern IntPtr CreateCompatibleDC(IntPtr hdc);

    [DllImport("gdi32.dll", SetLastError = true)]
    public static extern bool DeleteDC(IntPtr hdc);

    [DllImport("gdi32.dll", SetLastError = true)]
    public static extern IntPtr SelectObject(IntPtr hdc, IntPtr hgdiobj);

    [DllImport("gdi32.dll", SetLastError = true)]
    public static extern bool DeleteObject(IntPtr hObject);

    [DllImport("gdi32.dll", SetLastError = true)]
    public static extern IntPtr CreateDIBSection(
        IntPtr hdc,
        ref BITMAPINFO pbmi,
        uint usage,
        out IntPtr ppvBits,
        IntPtr hSection,
        uint offset
    );

    [DllImport("gdi32.dll", SetLastError = true)]
    public static extern bool BitBlt(
        IntPtr hdcDest,
        int xDest,
        int yDest,
        int width,
        int height,
        IntPtr hdcSrc,
        int xSrc,
        int ySrc,
        uint rop
    );

    [DllImport("gdi32.dll")]
    public static extern bool GdiFlush();

    private static BITMAPINFO MakeTopDownBgra32(int w, int h) {
        BITMAPINFO bmi = new BITMAPINFO();
        bmi.bmiHeader.biSize = (uint)Marshal.SizeOf(typeof(BITMAPINFOHEADER));
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h; // top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        bmi.bmiHeader.biSizeImage = (uint)(w * h * 4);
        return bmi;
    }

    public static byte[] CaptureScreenBitBlt(int x, int y, int w, int h) {
        IntPtr hdcScreen = IntPtr.Zero;
        IntPtr hdcMem = IntPtr.Zero;
        IntPtr hBitmap = IntPtr.Zero;
        IntPtr oldObj = IntPtr.Zero;
        IntPtr hgdiError = new IntPtr(-1);
        try {
            hdcScreen = GetDC(IntPtr.Zero);
            if (hdcScreen == IntPtr.Zero) {
                throw new InvalidOperationException("GetDC(IntPtr.Zero) failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            hdcMem = CreateCompatibleDC(hdcScreen);
            if (hdcMem == IntPtr.Zero) {
                throw new InvalidOperationException("CreateCompatibleDC failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            BITMAPINFO bmi = MakeTopDownBgra32(w, h);
            IntPtr ppvBits = IntPtr.Zero;
            hBitmap = CreateDIBSection(hdcMem, ref bmi, DIB_RGB_COLORS, out ppvBits, IntPtr.Zero, 0);
            if (hBitmap == IntPtr.Zero || ppvBits == IntPtr.Zero) {
                throw new InvalidOperationException("CreateDIBSection failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            oldObj = SelectObject(hdcMem, hBitmap);
            if (oldObj == IntPtr.Zero || oldObj == hgdiError) {
                throw new InvalidOperationException("SelectObject failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            if (!BitBlt(hdcMem, 0, 0, w, h, hdcScreen, x, y, SRCCOPY)) {
                throw new InvalidOperationException("BitBlt(SRCCOPY) failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            GdiFlush();
            byte[] buf = new byte[w * h * 4];
            Marshal.Copy(ppvBits, buf, 0, buf.Length);
            ForceOpaqueAlpha(buf);
            return buf;
        } finally {
            if (hdcMem != IntPtr.Zero && oldObj != IntPtr.Zero && oldObj != hgdiError) {
                SelectObject(hdcMem, oldObj);
            }
            if (hBitmap != IntPtr.Zero) {
                DeleteObject(hBitmap);
            }
            if (hdcMem != IntPtr.Zero) {
                DeleteDC(hdcMem);
            }
            if (hdcScreen != IntPtr.Zero) {
                ReleaseDC(IntPtr.Zero, hdcScreen);
            }
        }
    }

    public static byte[] CaptureWindowPrintWindow(IntPtr hwnd, int w, int h, bool throwOnFail) {
        IntPtr hdcScreen = IntPtr.Zero;
        IntPtr hdcMem = IntPtr.Zero;
        IntPtr hBitmap = IntPtr.Zero;
        IntPtr oldObj = IntPtr.Zero;
        IntPtr hgdiError = new IntPtr(-1);
        try {
            hdcScreen = GetDC(IntPtr.Zero);
            if (hdcScreen == IntPtr.Zero) {
                throw new InvalidOperationException("GetDC(IntPtr.Zero) failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            hdcMem = CreateCompatibleDC(hdcScreen);
            if (hdcMem == IntPtr.Zero) {
                throw new InvalidOperationException("CreateCompatibleDC failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            BITMAPINFO bmi = MakeTopDownBgra32(w, h);
            IntPtr ppvBits = IntPtr.Zero;
            hBitmap = CreateDIBSection(hdcMem, ref bmi, DIB_RGB_COLORS, out ppvBits, IntPtr.Zero, 0);
            if (hBitmap == IntPtr.Zero || ppvBits == IntPtr.Zero) {
                throw new InvalidOperationException("CreateDIBSection failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            oldObj = SelectObject(hdcMem, hBitmap);
            if (oldObj == IntPtr.Zero || oldObj == hgdiError) {
                throw new InvalidOperationException("SelectObject failed (Win32=" + Marshal.GetLastWin32Error() + ")");
            }
            if (!PrintWindow(hwnd, hdcMem, PW_RENDERFULLCONTENT)) {
                if (throwOnFail) {
                    throw new InvalidOperationException("PrintWindow failed (Win32=" + Marshal.GetLastWin32Error() + ")");
                }
                return null;
            }
            GdiFlush();
            byte[] buf = new byte[w * h * 4];
            Marshal.Copy(ppvBits, buf, 0, buf.Length);
            return buf;
        } finally {
            if (hdcMem != IntPtr.Zero && oldObj != IntPtr.Zero && oldObj != hgdiError) {
                SelectObject(hdcMem, oldObj);
            }
            if (hBitmap != IntPtr.Zero) {
                DeleteObject(hBitmap);
            }
            if (hdcMem != IntPtr.Zero) {
                DeleteDC(hdcMem);
            }
            if (hdcScreen != IntPtr.Zero) {
                ReleaseDC(IntPtr.Zero, hdcScreen);
            }
        }
    }

    public static void CompositeSrcOver(byte[] dst, int dstW, int dstH, byte[] src, int srcW, int srcH, int offsetX, int offsetY) {
        for (int sy = 0; sy < srcH; sy++) {
            int dy = offsetY + sy;
            if (dy < 0 || dy >= dstH) continue;
            int srcRowBase = sy * srcW * 4;
            int dstRowBase = dy * dstW * 4;
            for (int sx = 0; sx < srcW; sx++) {
                int dx = offsetX + sx;
                if (dx < 0 || dx >= dstW) continue;
                int sIdx = srcRowBase + sx * 4;
                int srcA = src[sIdx + 3];
                if (srcA == 0) continue;
                int dIdx = dstRowBase + dx * 4;
                if (srcA == 255) {
                    dst[dIdx] = src[sIdx];
                    dst[dIdx + 1] = src[sIdx + 1];
                    dst[dIdx + 2] = src[sIdx + 2];
                    dst[dIdx + 3] = 255;
                } else {
                    int inv = 255 - srcA;
                    for (int c = 0; c < 3; c++) {
                        int sCh = src[sIdx + c] < srcA ? src[sIdx + c] : srcA;
                        int outCh = sCh + (dst[dIdx + c] * inv + 127) / 255;
                        dst[dIdx + c] = (byte)(outCh > 255 ? 255 : outCh);
                    }
                    dst[dIdx + 3] = 255;
                }
            }
        }
    }

    public static void ForceOpaqueAlpha(byte[] bgra) {
        for (int i = 3; i < bgra.Length; i += 4) {
            bgra[i] = 255;
        }
    }

    public static void CopyBgraToBitmap(Bitmap bmp, byte[] bgra) {
        int w = bmp.Width;
        int h = bmp.Height;
        if (bgra.Length != w * h * 4) {
            throw new ArgumentException("BGRA buffer size mismatch");
        }
        Rectangle rect = new Rectangle(0, 0, w, h);
        BitmapData data = bmp.LockBits(rect, ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
        try {
            int rowBytes = w * 4;
            for (int y = 0; y < h; y++) {
                IntPtr rowPtr = new IntPtr(data.Scan0.ToInt64() + (long)y * data.Stride);
                Marshal.Copy(bgra, y * rowBytes, rowPtr, rowBytes);
            }
        } finally {
            bmp.UnlockBits(data);
        }
    }

    public static void AssertOpaqueAlpha(Bitmap bmp) {
        int w = bmp.Width;
        int h = bmp.Height;
        Rectangle rect = new Rectangle(0, 0, w, h);
        BitmapData data = bmp.LockBits(rect, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try {
            int absStride = Math.Abs(data.Stride);
            byte[] row = new byte[absStride];
            int badCount = 0;
            int minAlpha = 255;
            for (int y = 0; y < h; y++) {
                IntPtr rowPtr = new IntPtr(data.Scan0.ToInt64() + (long)y * data.Stride);
                Marshal.Copy(rowPtr, row, 0, absStride);
                for (int x = 0; x < w; x++) {
                    byte a = row[x * 4 + 3];
                    if (a != 255) {
                        badCount++;
                        if (a < minAlpha) minAlpha = a;
                    }
                }
            }
            if (badCount > 0) {
                throw new InvalidOperationException("Transparent pixel detected (" + badCount + " pixels with alpha != 255, minAlpha=" + minAlpha + ")");
            }
        } finally {
            bmp.UnlockBits(data);
        }
    }
}
"@

# DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = (IntPtr)(-4)
[void][Win32Cap]::SetProcessDpiAwarenessContext([IntPtr](-4))

$foundHwnd = [IntPtr]::Zero
$ownedHwnds = New-Object 'System.Collections.Generic.List[IntPtr]'
$bestArea = 0

$cb = [Win32Cap+EnumWindowsProc]{
    param([IntPtr]$hwnd, [IntPtr]$lparam)
    [uint32]$wpid = 0
    [void][Win32Cap]::GetWindowThreadProcessId($hwnd, [ref]$wpid)
    if ($wpid -eq [uint32]$TargetPid -and [Win32Cap]::IsWindowVisible($hwnd) -and -not [Win32Cap]::IsIconic($hwnd)) {
        # Skip owned overlay windows (GW_OWNER = 4) so we get main_hwnd bounding rect
        $owner = [Win32Cap]::GetWindow($hwnd, [Win32Cap]::GW_OWNER)
        if ($owner -eq [IntPtr]::Zero) {
            $r = New-Object Win32Cap+RECT
            if ([Win32Cap]::GetWindowRect($hwnd, [ref]$r)) {
                $w = $r.Right - $r.Left
                $h = $r.Bottom - $r.Top
                $area = $w * $h
                if ($w -gt 100 -and $h -gt 100 -and $area -gt $script:bestArea) {
                    $script:bestArea = $area
                    $script:foundHwnd = $hwnd
                }
            }
        } else {
            [void]$script:ownedHwnds.Add($hwnd)
        }
    }
    return $true
}

[void][Win32Cap]::EnumWindows($cb, [IntPtr]::Zero)

$x = $FallbackX
$y = $FallbackY
$w = $FallbackW
$h = $FallbackH

if ($foundHwnd -ne [IntPtr]::Zero) {
    [void][Win32Cap]::SetForegroundWindow($foundHwnd)
    Start-Sleep -Milliseconds 120
    $rect = New-Object Win32Cap+RECT
    if ([Win32Cap]::GetWindowRect($foundHwnd, [ref]$rect)) {
        $x = $rect.Left
        $y = $rect.Top
        $w = $rect.Right - $rect.Left
        $h = $rect.Bottom - $rect.Top
    }
}

if ($w -le 0 -or $h -le 0) {
    throw "Invalid capture rectangle ($x,$y,$w,$h) for PID $TargetPid"
}

$parent = Split-Path -Parent $OutPath
if ($parent -and -not (Test-Path $parent)) {
    New-Item -ItemType Directory -Force $parent | Out-Null
}

$bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$capMode = "BitBlt"
try {
    $bgra = $null
    try {
        $bgra = [Win32Cap]::CaptureScreenBitBlt($x, $y, $w, $h)
    } catch {
        $capMode = "PrintWindow"
        if ($foundHwnd -eq [IntPtr]::Zero) {
            throw
        }
        $bgra = [Win32Cap]::CaptureWindowPrintWindow($foundHwnd, $w, $h, $true)
        foreach ($oh in $ownedHwnds) {
            $or = New-Object Win32Cap+RECT
            if ([Win32Cap]::GetWindowRect($oh, [ref]$or)) {
                $ow = $or.Right - $or.Left
                $ohPx = $or.Bottom - $or.Top
                if ($ow -gt 50 -and $ohPx -gt 50) {
                    $oBgra = [Win32Cap]::CaptureWindowPrintWindow($oh, $ow, $ohPx, $false)
                    if ($null -ne $oBgra) {
                        [Win32Cap]::CompositeSrcOver($bgra, $w, $h, $oBgra, $ow, $ohPx, $or.Left - $x, $or.Top - $y)
                    }
                }
            }
        }
        # Force alpha = 255 only after all ownedHwnds have been composited
        [Win32Cap]::ForceOpaqueAlpha($bgra)
    }

    [Win32Cap]::CopyBgraToBitmap($bmp, $bgra)
    [Win32Cap]::AssertOpaqueAlpha($bmp)

    # Non-blankness pixel check across a 20x20 interior grid (fail if >= 99% uniform color)
    $x0 = [Math]::Min($w - 1, 16)
    $x1 = [Math]::Max($x0 + 1, $w - 16)
    $y0 = [Math]::Min($h - 1, 44)
    $y1 = [Math]::Max($y0 + 1, $h - 16)
    $refArgb = $bmp.GetPixel($x0, $y0).ToArgb()
    $totalSamples = 0
    $sameSamples = 0
    for ($gy = 0; $gy -lt 20; $gy++) {
        $sy = $y0 + [int][Math]::Floor((($y1 - $y0) * $gy) / 19.0)
        for ($gx = 0; $gx -lt 20; $gx++) {
            $sx = $x0 + [int][Math]::Floor((($x1 - $x0) * $gx) / 19.0)
            $totalSamples++
            if ($bmp.GetPixel($sx, $sy).ToArgb() -eq $refArgb) {
                $sameSamples++
            }
        }
    }
    $uniformRatio = $sameSamples / [double]$totalSamples
    if ($uniformRatio -ge 0.99) {
        throw ("Blank/uniform screenshot detected via $capMode (" + [Math]::Round($uniformRatio * 100, 1) + "% identical pixels)")
    }

    $bmp.Save($OutPath, [System.Drawing.Imaging.ImageFormat]::Png)
} finally {
    $bmp.Dispose()
}
Write-Output "$capMode|$x,$y,$w,$h"
`.replace(/\r\n/g, "\n");
  fs.writeFileSync(ps1Path, script, "utf8");
  return ps1Path;
}

function runPngAlphaAudit(pngPaths) {
  const pathsJson = JSON.stringify(pngPaths);
  const psScript = `$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
$drawingCommonAsm = [System.Drawing.Bitmap].Assembly.Location
$drawingPrimitivesAsm = [System.Drawing.Rectangle].Assembly.Location
if (-not ([System.Management.Automation.PSTypeName]'PngAlphaAudit').Type) {
Add-Type -ReferencedAssemblies @($drawingCommonAsm, $drawingPrimitivesAsm) -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class PngAlphaAudit {
    public static string AuditOne(Bitmap b) {
        int w = b.Width;
        int h = b.Height;
        Rectangle rect = new Rectangle(0, 0, w, h);
        BitmapData data = b.LockBits(rect, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        int badCount = 0;
        int minAlpha = 255;
        try {
            int absStride = Math.Abs(data.Stride);
            byte[] row = new byte[absStride];
            for (int y = 0; y < h; y++) {
                IntPtr rowPtr = new IntPtr(data.Scan0.ToInt64() + (long)y * data.Stride);
                Marshal.Copy(rowPtr, row, 0, absStride);
                for (int x = 0; x < w; x++) {
                    byte a = row[x * 4 + 3];
                    if (a != 255) {
                        badCount++;
                        if (a < minAlpha) minAlpha = a;
                    }
                }
            }
        } finally {
            b.UnlockBits(data);
        }
        return w + "," + h + "," + badCount + "," + minAlpha;
    }
}
"@
}
$paths = '${pathsJson.replace(/'/g, "''")}' | ConvertFrom-Json
$results = @()
foreach ($p in $paths) {
    $bmp = [System.Drawing.Bitmap]::FromFile($p)
    try {
        $parts = ([PngAlphaAudit]::AuditOne($bmp)).Split(',')
        $results += [pscustomobject]@{
            path = $p
            width = [int]$parts[0]
            height = [int]$parts[1]
            badAlphaCount = [int]$parts[2]
            minAlpha = [int]$parts[3]
        }
    } finally {
        $bmp.Dispose()
    }
}
$results | ConvertTo-Json -Compress
`;
  const auditDir = fs.mkdtempSync(path.join(os.tmpdir(), "nerv-alpha-audit-"));
  const auditPs1 = path.join(auditDir, "audit_alpha.ps1");
  try {
    fs.writeFileSync(auditPs1, psScript.replace(/\r\n/g, "\n"), "utf8");
    const out = execFileSync("pwsh", ["-NoProfile", "-File", auditPs1], {
      encoding: "utf8",
    }).trim();
    const parsed = JSON.parse(out);
    return Array.isArray(parsed) ? parsed : [parsed];
  } finally {
    try {
      fs.rmSync(auditDir, { recursive: true, force: true });
    } catch {
      // ignore
    }
  }
}

function verifyImageNonBlank(pngPath) {
  const [audit] = runPngAlphaAudit([pngPath]);
  assert.equal(
    audit.badAlphaCount,
    0,
    `Transparent pixel detected in ${pngPath}: badAlphaCount=${audit.badAlphaCount}, minAlpha=${audit.minAlpha}`
  );
  assert.equal(
    audit.minAlpha,
    255,
    `Expected minAlpha == 255 in ${pngPath}, got ${audit.minAlpha}`
  );

  const psScript = `$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
$b = [System.Drawing.Bitmap]::FromFile('${pngPath.replace(/'/g, "''")}')
try {
    $w = $b.Width
    $h = $b.Height
    $x0 = [Math]::Min($w - 1, 16)
    $x1 = [Math]::Max($x0 + 1, $w - 16)
    $y0 = [Math]::Min($h - 1, 44)
    $y1 = [Math]::Max($y0 + 1, $h - 16)
    $ref = $b.GetPixel($x0, $y0).ToArgb()
    $tot = 0
    $same = 0
    for ($gy = 0; $gy -lt 20; $gy++) {
        $sy = $y0 + [int][Math]::Floor((($y1 - $y0) * $gy) / 19.0)
        for ($gx = 0; $gx -lt 20; $gx++) {
            $sx = $x0 + [int][Math]::Floor((($x1 - $x0) * $gx) / 19.0)
            $tot++
            if ($b.GetPixel($sx, $sy).ToArgb() -eq $ref) { $same++ }
        }
    }
    $ratio = $same / [double]$tot
    if ($ratio -ge 0.99) {
        throw ('Blank/uniform screenshot (' + [Math]::Round($ratio * 100, 1) + '% identical)')
    }
    Write-Output "$w,$h,$([Math]::Round($ratio * 100, 1)),minAlpha=255"
} finally {
    $b.Dispose()
}
`;
  const encoded = Buffer.from(psScript, "utf16le").toString("base64");
  const out = execFileSync("pwsh", ["-NoProfile", "-EncodedCommand", encoded], {
    encoding: "utf8",
  }).trim();
  return out;
}

async function captureMainWindow(baseUrl, ps1Path, pid, filename, state, opts = {}) {
  const { compositeMpv = false } = opts;
  await postTestAction(baseUrl, "focus_window");
  await new Promise((r) => setTimeout(r, 250));
  const outPath = path.join(SCREENSHOT_DIR, filename);
  const mr = state?.hwndRects?.main;
  const fx = Array.isArray(mr) ? (mr[0] || 0) : (mr?.x || 0);
  const fy = Array.isArray(mr) ? (mr[1] || 0) : (mr?.y || 0);
  const fw = Array.isArray(mr) ? Math.max(0, mr[2] || 0) : (mr?.w || 0);
  const fh = Array.isArray(mr) ? Math.max(0, mr[3] || 0) : (mr?.h || 0);

  let capOut = "";
  try {
    capOut = execFileSync(
      "pwsh",
      [
        "-NoProfile",
        "-File",
        ps1Path,
        "-TargetPid",
        String(pid),
        "-OutPath",
        outPath,
        "-FallbackX",
        String(Math.round(fx)),
        "-FallbackY",
        String(Math.round(fy)),
        "-FallbackW",
        String(Math.round(fw)),
        "-FallbackH",
        String(Math.round(fh)),
      ],
      { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }
    ).trim();
  } catch (err) {
    const errMsg = `${err?.stderr?.toString?.() || ""}\n${err?.message || ""}`;
    if (!/Blank\/uniform screenshot|handle is invalid|PrintWindow/i.test(errMsg)) {
      throw err;
    }
    const resp = await postTestAction(baseUrl, "capture_frame", {
      outPath,
      compositeMpv,
    });
    const r = resp?.result || {};
    const check = verifyImageNonBlank(outPath);
    capOut = `${r.mode || "GpuFramebuffer"}|${r.width || 0}x${r.height || 0}|nonBlank(${check})`;
  }
  const stat = fs.statSync(outPath);
  assert.ok(stat.size > 10_000, `Screenshot ${filename} is unexpectedly small (${stat.size} bytes)`);
  return { outPath, size: stat.size, rect: capOut };
}

async function main() {
  fs.mkdirSync(SCREENSHOT_DIR, { recursive: true });
  const layout = verifyPortableBundleLayout();

  const baselineNativePids = new Set(listProcessIds(EXE_IMAGE_NAME));
  const baselineMpvPids = new Set(listProcessIds("mpv.exe"));

  // Start mock Emby cluster with 18+ libraries on BOTH Server 1 (serverA) and Server 2 (serverB)
  const cluster = await startMockEmbyCluster({ serverALibs: 18 });
  const testPort = await getFreePort();
  const testBaseUrl = `http://127.0.0.1:${testPort}`;

  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), "nerv-native-smoke-"));
  const configDir = path.join(tempRoot, "config");
  fs.mkdirSync(configDir, { recursive: true });
  const ps1Path = writeCaptureHelperPs1(tempRoot);

  // Seed isolated config.json (NO plaintext password!) & native_ui_prefs.json (default pinned sidebar)
  const seedConfig = {
    servers: [
      {
        id: "smoke-srv-b",
        name: "Anime 动漫服",
        url: cluster.serverBUrl,
        backupUrls: [],
        username: MOCK_USER.username,
        userId: MOCK_USER.userId,
        accessToken: MOCK_TOKENS.serverB,
        deviceId: "smoke-native-dev-b",
        clientPreset: "senplayer",
        clientName: "SenPlayer",
        deviceName: "Windows Desktop",
        clientVersion: "5.5.0",
        userAgent: "SenPlayer/5.5.0",
        proxyUrl: "",
        allowInvalidCerts: false,
        disableTranscoding: true,
        serverVersion: "4.8.10.0",
        lastConnectedAt: Date.now(),
        lastWatchedAt: 0,
      },
      {
        id: "smoke-srv-a",
        name: "UHD 影院",
        url: cluster.serverAUrl,
        backupUrls: [],
        username: MOCK_USER.username,
        userId: MOCK_USER.userId,
        accessToken: MOCK_TOKENS.serverA,
        deviceId: "smoke-native-dev-a",
        clientPreset: "yamby",
        clientName: "Yamby",
        deviceName: "Windows Desktop",
        clientVersion: "1.0.4",
        userAgent: "Yamby/1.0.4",
        proxyUrl: "",
        allowInvalidCerts: false,
        disableTranscoding: true,
        serverVersion: "4.8.10.0",
        lastConnectedAt: Date.now(),
        lastWatchedAt: 0,
      },
    ],
    activeServerId: "smoke-srv-b",
    playerSettings: {
      popoutMpv: false,
      danmakuEnabled: true,
      anime4kPreset: "off",
      secondarySubEnabled: true,
      secondarySubPos: 14,
      secondarySubFontSize: 44,
      secondarySubAssOverride: "strip",
    },
    seriesIntroSkip: {},
    seriesPrefs: {},
  };
  fs.writeFileSync(path.join(configDir, "config.json"), JSON.stringify(seedConfig, null, 2), "utf8");
  fs.writeFileSync(
    path.join(configDir, "native_ui_prefs.json"),
    JSON.stringify(
      {
        ui_lang: "zh",
        theme: "dark",
        topbar_collapsed: false,
      },
      null,
      2
    ),
    "utf8"
  );

  let stdoutLog = "";
  let stderrLog = "";
  const child = spawn(EXE_PATH, [], {
    cwd: RELEASE_DIR,
    env: {
      ...process.env,
      NERV_CINEMA_CONFIG_DIR: configDir,
      NERV_NATIVE_TEST_HTTP: `127.0.0.1:${testPort}`,
      NERV_DANDANPLAY_API_BASE: cluster.dandanplayUrl,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (d) => (stdoutLog += d.toString("utf8")));
  child.stderr.on("data", (d) => (stderrLog += d.toString("utf8")));

  const screenshots = {};
  try {
    await waitForTestReady(testBaseUrl, child, 25_000);

    // Wait for home loaded from Mock Emby (18+ views in sidebar, >=1 populated latestByLibrary row)
    let homeState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.homeLoaded && s.homeRowCount >= 1 ? s : null;
    }, "homeLoaded", 20_000);

    // Wait briefly for initial cold-boot texture upload & idle settle before sampling idle RSS
    await new Promise((r) => setTimeout(r, 1200));
    homeState = await getTestState(testBaseUrl);

    // Verify idle RSS memory < 100 MB & embedded transparency mode active
    const idleRss = homeState.rssBytes || getProcessWorkingSetBytes(child.pid);
    const idlePrivateBytes = homeState.privateBytes || 0;
    assert.ok(idleRss > 0 && idleRss < MAX_IDLE_RSS_BYTES, `Idle RSS ${idleRss} bytes exceeds 100 MB limit!`);
    assert.equal(homeState.transparencySupported, true, "Expected transparencySupported == true for embedded overlay");
    assert.equal(homeState.popoutMpv, false, "Expected popoutMpv == false for embedded playback");

    // Lock 4-digit latency (1411ms) in test mode to verify zero topbar overlap across Dark & Light modes
    await postTestAction(testBaseUrl, "set_ping_ms", { pingMs: 1411, lock: true });
    homeState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.activePingMs === 1411 ? s : null;
    }, "1411ms ping override");

    // 01: Dark Home + Default Unobstructed 60px Slim Rail (hover) + 18 libraries + 1411ms topbar
    assert.equal(homeState.theme, "dark");
    assert.equal(homeState.sidebarMode, "hover");
    assert.equal(homeState.sidebarDrawerOpen, false);
    assert.equal(homeState.topbarCollapsed, false);
    assert.equal(homeState.activePingMs, 1411);
    screenshots["01"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "01_dark_home_collapsed_rail_18libs.png",
      homeState
    );

    // 01b: Dark Home Scrolled > 100px (verifies frosted translucent scrolled topbar instead of opaque strip)
    await postTestAction(testBaseUrl, "scroll_to", { offsetY: 220 });
    await new Promise((r) => setTimeout(r, 250));
    const homeScrolledState = await getTestState(testBaseUrl);
    screenshots["01b"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "01b_dark_home_scrolled_frosted_topbar.png",
      homeScrolledState
    );
    await postTestAction(testBaseUrl, "scroll_to", { offsetY: 0 });
    await new Promise((r) => setTimeout(r, 150));

    // 01c: Locked Collapsed Rail (60px unclipped ring & glow) zero-reflow regression
    await postTestAction(testBaseUrl, "set_sidebar_mode", { mode: "collapsed" });
    const lockedRailState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.sidebarMode === "collapsed" ? s : null;
    }, "collapsed sidebar rail");
    assert.deepEqual(
      lockedRailState.hwndRects.main,
      homeState.hwndRects.main,
      "Main window geometry must not change on sidebar mode collapsed"
    );
    screenshots["01c"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "01c_dark_home_collapsed_rail_18libs.png",
      lockedRailState
    );
    await postTestAction(testBaseUrl, "set_sidebar_mode", { mode: "hover" });
    await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.sidebarMode === "hover" ? s : null;
    }, "restore hover sidebar rail");

    // 02: Light Home (Apple silver-white scrim + topbar scrim + Light Logo contrast + dark ink)
    await postTestAction(testBaseUrl, "set_theme", { theme: "light" });
    const lightState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.theme === "light" ? s : null;
    }, "light theme");
    assert.equal(lightState.activePingMs, 1411);
    await new Promise((r) => setTimeout(r, 250));
    screenshots["02"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "02_light_home.png",
      lightState
    );

    // 03: Topbar Collapsed flush y=0 (Dark theme)
    await postTestAction(testBaseUrl, "set_theme", { theme: "dark" });
    await postTestAction(testBaseUrl, "set_topbar_collapsed", { collapsed: true });
    const topbarCollapsedState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.theme === "dark" && s.topbarCollapsed === true ? s : null;
    }, "topbar collapsed");
    screenshots["03"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "03_topbar_collapsed_flush_y0.png",
      topbarCollapsedState
    );

    // 04: Non-Reflowing 240px Sidebar Overlay Drawer + 18 libraries expanded + Zero Grid Reflow
    await postTestAction(testBaseUrl, "set_topbar_collapsed", { collapsed: false });
    await postTestAction(testBaseUrl, "set_sidebar_drawer", { open: true });
    await postTestAction(testBaseUrl, "set_libraries_open", { open: true });
    const overlayState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return !s.topbarCollapsed && s.sidebarDrawerOpen === true ? s : null;
    }, "expanded 240px sidebar overlay drawer");
    assert.deepEqual(
      overlayState.hwndRects.main,
      homeState.hwndRects.main,
      "Main window geometry must not change on sidebar overlay expand"
    );
    assert.equal(overlayState.activeServerId, "smoke-srv-b");
    await new Promise((r) => setTimeout(r, 350));
    screenshots["04"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "04_sidebar_overlay_18libs_zero_reflow.png",
      overlayState
    );

    // 04b: Immediate Emby Server Selection Switch in Expanded Sidebar (smoke-srv-b -> smoke-srv-a)
    await postTestAction(testBaseUrl, "select_server", { serverId: "smoke-srv-a" });
    const switchedState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.activeServerId === "smoke-srv-a" ? s : null;
    }, "immediate server switch to smoke-srv-a", 5_000, 50);
    assert.equal(switchedState.activeServerId, "smoke-srv-a");
    const switchedHomeState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.activeServerId === "smoke-srv-a" && s.homeLoaded ? s : null;
    }, "smoke-srv-a homeLoaded after switch", 15_000);
    await new Promise((r) => setTimeout(r, 300));
    screenshots["04b"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "04b_sidebar_server_switch_srv_a.png",
      switchedHomeState
    );

    // Switch back to smoke-srv-b and close overlay drawer cleanly before EN/ZH & Detail checks
    await postTestAction(testBaseUrl, "select_server", { serverId: "smoke-srv-b" });
    await postTestAction(testBaseUrl, "set_libraries_open", { open: false });
    await postTestAction(testBaseUrl, "set_sidebar_drawer", { open: false });
    await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.activeServerId === "smoke-srv-b" && s.homeLoaded && !s.sidebarDrawerOpen ? s : null;
    }, "switch back to smoke-srv-b with drawer closed", 15_000);
    await new Promise((r) => setTimeout(r, 300));

    // 05: Home Pure EN (frameless Topbar EN nav + 60px rail)
    await postTestAction(testBaseUrl, "set_lang", { lang: "en" });
    const enState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.lang === "en" ? s : null;
    }, "pure EN lang");
    screenshots["05"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "05_home_pure_en.png",
      enState
    );

    // 06: Home Pure ZH (60px rail)
    await postTestAction(testBaseUrl, "set_lang", { lang: "zh" });
    await postTestAction(testBaseUrl, "set_sidebar_mode", { mode: "hover" });
    const zhState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.lang === "zh" && s.sidebarMode === "hover" && !s.sidebarDrawerOpen ? s : null;
    }, "pure ZH lang");
    screenshots["06"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06_home_pure_zh.png",
      zhState
    );

    // 06b: Library Virtualized Grid View
    await postTestAction(testBaseUrl, "navigate_library", { serverId: "smoke-srv-b" });
    const libState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.route === "library" && s.libraryItemsCount > 0 ? s : null;
    }, "library view loaded", 15_000);
    await new Promise((r) => setTimeout(r, 350));
    screenshots["06b"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06b_library_grid.png",
      libState
    );

    // 06c: Federated View
    await postTestAction(testBaseUrl, "navigate_federated");
    const fedState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.route === "federated" ? s : null;
    }, "federated view loaded", 15_000);
    await new Promise((r) => setTimeout(r, 450));
    screenshots["06c"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06c_federated.png",
      fedState
    );

    // 06d: Settings Sheet Drawer
    await postTestAction(testBaseUrl, "open_settings", { open: true, tab: "playback" });
    const settingsDrawerState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.settingsOpen === true ? s : null;
    }, "settings drawer open");
    await new Promise((r) => setTimeout(r, 300));
    screenshots["06d"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06d_settings_sheet.png",
      settingsDrawerState
    );
    await postTestAction(testBaseUrl, "open_settings", { open: false });

    // 06e: _4 Full-Page Player Settings (non-reflowing overlay drawer open for check, then restored to hover rail)
    await postTestAction(testBaseUrl, "set_sidebar_drawer", { open: true });
    await postTestAction(testBaseUrl, "navigate_settings", { tab: "playback" });
    const settingsPageState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.route === "settings" && s.settingsOpen === true ? s : null;
    }, "settings full page (_4)");
    await new Promise((r) => setTimeout(r, 350));
    screenshots["06e"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06e_settings_page_4.png",
      settingsPageState
    );
    await postTestAction(testBaseUrl, "set_sidebar_drawer", { open: false });
    await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return !s.sidebarDrawerOpen ? s : null;
    }, "close sidebar drawer after settings page");
    await new Promise((r) => setTimeout(r, 250));

    // 06f: _5 Search & Filter Matrix (verify filtered query + full matrix grid)
    await postTestAction(testBaseUrl, "navigate_search", {
      serverId: "smoke-srv-b",
      query: "Dolby Vision",
    });
    const dvSearchState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.route === "search" && s.libraryItemsCount >= 1 ? s : null;
    }, "Dolby Vision search filter");
    assert.ok(
      dvSearchState.libraryItemsCount <= 2,
      `Expected narrow Dolby Vision subset, got ${dvSearchState.libraryItemsCount}`
    );

    await postTestAction(testBaseUrl, "navigate_search", {
      serverId: "smoke-srv-b",
      query: "",
    });
    const searchMatrixState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.route === "search" && s.libraryItemsCount >= 4 ? s : null;
    }, "search & filter matrix (_5)", 15_000);
    await new Promise((r) => setTimeout(r, 400));
    screenshots["06f"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06f_search_filter_matrix_5.png",
      searchMatrixState
    );

    // 06g: emby_1 Add Emby Server workspace
    await postTestAction(testBaseUrl, "navigate_add_server");
    const addServerState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.route === "add_server" ? s : null;
    }, "add server workspace (emby_1)");
    await new Promise((r) => setTimeout(r, 300));
    screenshots["06g"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06g_add_server_emby_1.png",
      addServerState
    );

    // 06h: Narrow-Window Responsive Check (960x620 < 1024px breakpoint -> rail + zero overflow)
    await postTestAction(testBaseUrl, "navigate_home");
    const initialLogicalW = 1280;
    const initialLogicalH = 820;
    await postTestAction(testBaseUrl, "set_window_size", { width: 960, height: 620 });
    await new Promise((r) => setTimeout(r, 450));
    const narrowHomeState = await getTestState(testBaseUrl);
    screenshots["06h"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06h_narrow_960x620_home.png",
      narrowHomeState
    );
    await postTestAction(testBaseUrl, "set_window_size", {
      width: initialLogicalW,
      height: initialLogicalH,
    });
    await new Promise((r) => setTimeout(r, 350));

    // 06i: Command Search Palette (Ctrl+K / Topbar search circle)
    await postTestAction(testBaseUrl, "open_command_palette", { open: true });
    await new Promise((r) => setTimeout(r, 250));
    const cmdSearchState = await getTestState(testBaseUrl);
    screenshots["06i"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "06i_command_search_ctrl_k.png",
      cmdSearchState
    );
    await postTestAction(testBaseUrl, "open_command_palette", { open: false });
    await new Promise((r) => setTimeout(r, 150));

    // 07: Detail View Dark Mode (y=0 Hero + Emby Logo + Glass Play + 2 Glass Circles + Underline Seasons + 16:9 Strip + Collapsed Preplay Capsule)
    await postTestAction(testBaseUrl, "navigate_detail", { itemId: "ep-b-01", serverId: "smoke-srv-b" });
    const detailState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.detailLoaded && s.detailItemId === "ep-b-01" ? s : null;
    }, "detail view loaded for ep-b-01");
    await new Promise((r) => setTimeout(r, 600));
    screenshots["07"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "07_detail_tracks_episodes.png",
      detailState
    );

    // 07c: Detail View Scrolled > 100px (verifies frosted translucent scrolled topbar over artwork)
    await postTestAction(testBaseUrl, "scroll_to", { offsetY: 160 });
    await new Promise((r) => setTimeout(r, 250));
    const detailScrolledState = await getTestState(testBaseUrl);
    screenshots["07c"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "07c_detail_scrolled_frosted_topbar.png",
      detailScrolledState
    );
    await postTestAction(testBaseUrl, "scroll_to", { offsetY: 0 });
    await new Promise((r) => setTimeout(r, 200));

    // 07b: Detail View in Apple Silver-White Light Mode (Logo contrast + silver-white scrim + dark ink + underline tabs)
    await postTestAction(testBaseUrl, "set_theme", { theme: "light" });
    const detailLightState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.theme === "light" ? s : null;
    }, "detail view light theme");
    await new Promise((r) => setTimeout(r, 250));
    screenshots["07b"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "07b_detail_light.png",
      detailLightState
    );

    // 07d: Detail View Dark Mode with Expanded Pre-Play Glass Overlay (via set_preplay_expanded)
    await postTestAction(testBaseUrl, "set_theme", { theme: "dark" });
    await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.theme === "dark" ? s : null;
    }, "restore dark theme for preplay expanded");
    await postTestAction(testBaseUrl, "set_preplay_expanded", { open: true });
    await new Promise((r) => setTimeout(r, 300));
    const detailPreplayState = await getTestState(testBaseUrl);
    screenshots["07d"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "07d_detail_preplay_expanded.png",
      detailPreplayState
    );
    await postTestAction(testBaseUrl, "set_preplay_expanded", { open: false });
    await new Promise((r) => setTimeout(r, 150));

    // 07e: Detail View Pure EN + Light Mode + Graceful Large-Title Fallback (mov-a-dv-03 has no Emby Logo)
    await postTestAction(testBaseUrl, "set_theme", { theme: "light" });
    await postTestAction(testBaseUrl, "set_lang", { lang: "en" });
    await postTestAction(testBaseUrl, "navigate_detail", { itemId: "mov-a-dv-03", serverId: "smoke-srv-a" });
    const detailFallbackState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.detailLoaded && s.detailItemId === "mov-a-dv-03" && s.lang === "en" && s.theme === "light"
        ? s
        : null;
    }, "detail view loaded for mov-a-dv-03 (EN + Light + fallback title)");
    await new Promise((r) => setTimeout(r, 500));
    screenshots["07e"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "07e_detail_light_en_fallback.png",
      detailFallbackState
    );

    // Restore Dark + ZH + smoke-srv-b detail (ep-b-01) so episodes/seasons are populated for Theater drawer
    await postTestAction(testBaseUrl, "set_lang", { lang: "zh" });
    await postTestAction(testBaseUrl, "set_theme", { theme: "dark" });
    await postTestAction(testBaseUrl, "select_server", { serverId: "smoke-srv-b" });
    await postTestAction(testBaseUrl, "navigate_detail", { itemId: "ep-b-01", serverId: "smoke-srv-b" });
    await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return (
        s.theme === "dark" &&
        s.lang === "zh" &&
        s.activeServerId === "smoke-srv-b" &&
        s.detailLoaded &&
        s.detailItemId === "ep-b-01"
      )
        ? s
        : null;
    }, "restore dark + zh + smoke-srv-b ep-b-01 before theater", 15_000);

    // 08: Live MPV D3D11 + Always-on Telemetry HUD + Dual Sub + Danmaku (loopFile=true so short fixture never hits EOF)
    await postTestAction(testBaseUrl, "toggle_danmaku", { enabled: true });
    await postTestAction(testBaseUrl, "play_focused", { itemId: "ep-b-01", serverId: "smoke-srv-b", loopFile: true });

    const mpvState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      if (!s.mpvRunning || !s.mpvState || !(s.mpvState.duration > 5)) {
        return null;
      }
      if (s.mpvBackend === "libmpv-opengl") {
        if ((s.mpvState.videoWidth || 0) > 100 && (s.mpvState.videoHeight || 0) > 100) {
          return s;
        }
        return null;
      }
      const childMpvs = listProcessIds("mpv.exe").filter((pid) => !baselineMpvPids.has(pid));
      const vr = s.hwndRects?.video;
      const or = s.hwndRects?.overlay;
      const vw = Array.isArray(vr) ? (vr[2] || 0) : (vr?.w || 0);
      const ow = Array.isArray(or) ? (or[2] || 0) : (or?.w || 0);
      if (childMpvs.length > 0 && vw > 100 && ow > 100) {
        return s;
      }
      return null;
    }, "live embedded mpv playback (libmpv-opengl or external-mpv)", 25_000, 200);

    // Ensure secondary subtitle is active on live MPV and seek to t=1.5s for clear dual-sub + danmaku frame
    if (mpvState.mpvState.secondarySid == null) {
      await postTestAction(testBaseUrl, "select_secondary_sub", {});
    }
    await postTestAction(testBaseUrl, "seek", { seconds: 1.5 });
    await new Promise((r) => setTimeout(r, 600));
    const liveState = await getTestState(testBaseUrl);

    const clusterStats = cluster.getStats();
    assert.ok(clusterStats.cdn.cdnHits >= 1, `Expected CDN hit during playback, got ${JSON.stringify(clusterStats)}`);
    assert.equal(clusterStats.cdn.cdnRejectedAuthLeak, 0, "CDN reported leaked Emby auth header!");

    screenshots["08"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "08_live_mpv_d3d11_hud_dualsub_danmaku.png",
      liveState,
      { compositeMpv: true }
    );

    // 08b: _3 Theater Episode Drawer (320px right drawer) + DualSub Popover (non-overlapping)
    await postTestAction(testBaseUrl, "open_episodes_drawer", { open: true });
    await postTestAction(testBaseUrl, "open_sub_popover", { open: true });
    const drawerPopoverState = await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.episodesDrawerOpen === true ? s : null;
    }, "episodes drawer open");
    await new Promise((r) => setTimeout(r, 450));
    screenshots["08b"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "08b_theater_episodes_drawer_dualsub.png",
      drawerPopoverState,
      { compositeMpv: true }
    );
    await postTestAction(testBaseUrl, "open_sub_popover", { open: false });
    await postTestAction(testBaseUrl, "open_episodes_drawer", { open: false });
    await waitUntil(async () => {
      const s = await getTestState(testBaseUrl);
      return s.episodesDrawerOpen === false ? s : null;
    }, "episodes drawer closed");

    // 09: Seek Preview Popover
    await postTestAction(testBaseUrl, "hover_timeline", { timestampSec: 4.5, fraction: 0.375 });
    await new Promise((r) => setTimeout(r, 650));
    const seekState = await getTestState(testBaseUrl);
    screenshots["09"] = await captureMainWindow(
      testBaseUrl,
      ps1Path,
      child.pid,
      "09_seek_preview_popover.png",
      seekState,
      { compositeMpv: true }
    );

    // Clean stop & exit
    await postTestAction(testBaseUrl, "stop_mpv").catch(() => {});
    await postTestAction(testBaseUrl, "close_app").catch(() => {});

    for (let i = 0; i < 24; i++) {
      if (child.exitCode !== null) break;
      await new Promise((r) => setTimeout(r, 250));
    }
    if (child.exitCode === null) {
      execFileSync("taskkill", ["/PID", String(child.pid)], { stdio: "ignore" });
      for (let i = 0; i < 20; i++) {
        if (child.exitCode !== null) break;
        await new Promise((r) => setTimeout(r, 250));
      }
    }
    assert.ok(child.exitCode !== null, "Kino.exe did not exit cleanly");

    // Verify zero orphan Kino.exe or mpv.exe processes
    await new Promise((r) => setTimeout(r, 500));
    const leftoverNative = listProcessIds(EXE_IMAGE_NAME).filter((pid) => !baselineNativePids.has(pid));
    const leftoverMpv = listProcessIds("mpv.exe").filter((pid) => !baselineMpvPids.has(pid));
    assert.equal(leftoverNative.length, 0, `Orphan ${EXE_IMAGE_NAME} PIDs: ${leftoverNative}`);
    assert.equal(leftoverMpv.length, 0, `Orphan mpv.exe PIDs: ${leftoverMpv}`);

    // Verify zero secret leaks in stdout/stderr
    const combinedLogs = `${stdoutLog}\n${stderrLog}`;
    for (const secret of KNOWN_SECRETS) {
      assert.ok(!combinedLogs.includes(secret), `Secret leaked in exe stdout/stderr!`);
    }

    // Strict opaque-alpha gate across all captured screenshots (0 transparent pixels allowed)
    const expectedScreenshotCount = 25;
    assert.equal(
      Object.keys(screenshots).length,
      expectedScreenshotCount,
      `Expected ${expectedScreenshotCount} screenshots, got ${Object.keys(screenshots).length}`
    );
    const alphaAudit = runPngAlphaAudit(
      Object.values(screenshots).map((entry) => entry.outPath)
    );
    assert.equal(
      alphaAudit.length,
      expectedScreenshotCount,
      `Expected ${expectedScreenshotCount} alpha audit entries, got ${alphaAudit.length}`
    );
    for (const entry of alphaAudit) {
      assert.equal(
        entry.badAlphaCount,
        0,
        `Screenshot ${entry.path} has ${entry.badAlphaCount} non-opaque pixels (minAlpha=${entry.minAlpha})`
      );
      assert.equal(
        entry.minAlpha,
        255,
        `Screenshot ${entry.path} minAlpha expected 255, got ${entry.minAlpha}`
      );
    }

    console.log(
      JSON.stringify(
        {
          ok: true,
          exePath: EXE_PATH,
          activePingMsTest: 1411,
          serverSwitchVerified: true,
          layout,
          idleRssBytes: idleRss,
          idlePrivateBytes,
          transparencySupported: homeState.transparencySupported,
          popoutMpv: homeState.popoutMpv,
          hwndRects: liveState.hwndRects,
          mpvState: {
            duration: liveState.mpvState?.duration,
            videoWidth: liveState.mpvState?.videoWidth,
            videoHeight: liveState.mpvState?.videoHeight,
            videoFps: liveState.mpvState?.videoFps,
            cacheSpeed: liveState.mpvState?.cacheSpeed,
            primarySid: liveState.mpvState?.primarySid,
            secondarySid: liveState.mpvState?.secondarySid,
            subText: liveState.mpvState?.subText,
            secondarySubText: liveState.mpvState?.secondarySubText,
          },
          alphaAudit: {
            checked: alphaAudit.length,
            totalBadAlphaPixels: alphaAudit.reduce((acc, a) => acc + a.badAlphaCount, 0),
          },
          screenshots,
          clusterStats,
        },
        null,
        2
      )
    );
  } finally {
    if (child.exitCode === null) {
      try {
        child.kill("SIGKILL");
      } catch {
        // ignore
      }
    }
    await cluster.close();
    try {
      fs.rmSync(tempRoot, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch {
      // ignore transient handle release
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
