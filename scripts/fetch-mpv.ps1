param(
    [string]$OutDir = "",
    [switch]$Force
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $root "resources\mpv"
}
New-Item -ItemType Directory -Force $OutDir | Out-Null

$mpvExe = Join-Path $OutDir "mpv.exe"
if ((Test-Path $mpvExe) -and -not $Force) {
    Write-Output "mpv.exe already present at $mpvExe (pass -Force to re-download)."
    exit 0
}

$headers = @{
    "User-Agent" = "Kino-Build-Script/1.0"
    "Accept"     = "application/vnd.github+json"
}
if ($env:GITHUB_TOKEN) {
    $headers["Authorization"] = "Bearer $env:GITHUB_TOKEN"
}

Write-Output "Querying latest shinchiro/mpv-winbuild-cmake release..."
$release = Invoke-RestMethod -Uri "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest" -Headers $headers
$asset = $release.assets |
    Where-Object { $_.name -match '^mpv-x86_64-[0-9].*\.7z$' } |
    Select-Object -First 1

if (-not $asset) {
    throw "Could not find an mpv-x86_64-*.7z asset in latest shinchiro/mpv-winbuild-cmake release ($($release.tag_name))."
}

$sevenZip = (Get-Command "7z" -ErrorAction SilentlyContinue)?.Source
if (-not $sevenZip -and (Test-Path "C:\Program Files\7-Zip\7z.exe")) {
    $sevenZip = "C:\Program Files\7-Zip\7z.exe"
}
if (-not $sevenZip) {
    throw "7-Zip ('7z') is required to extract $($asset.name). Install via 'winget install 7zip.7zip'."
}

$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("kino-mpv-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $tmpDir | Out-Null

try {
    $archivePath = Join-Path $tmpDir $asset.name
    Write-Output "Downloading $($asset.name) ($([math]::Round($asset.size / 1MB, 1)) MB)..."
    Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $archivePath -Headers $headers

    $extractDir = Join-Path $tmpDir "extracted"
    & $sevenZip x $archivePath "-o$extractDir" -y | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "7z extraction failed with exit code $LASTEXITCODE"
    }

    $foundExe = Get-ChildItem -Path $extractDir -Recurse -Filter "mpv.exe" | Select-Object -First 1
    if (-not $foundExe) {
        throw "mpv.exe not found inside extracted archive $($asset.name)"
    }

    Copy-Item -Force $foundExe.FullName $mpvExe
    Write-Output "Installed mpv.exe ($($release.tag_name)) -> $mpvExe"

    $foundD3d = Get-ChildItem -Path $extractDir -Recurse -Filter "d3dcompiler_43.dll" | Select-Object -First 1
    if ($foundD3d) {
        Copy-Item -Force $foundD3d.FullName (Join-Path $OutDir "d3dcompiler_43.dll")
        Write-Output "Installed d3dcompiler_43.dll -> $(Join-Path $OutDir 'd3dcompiler_43.dll')"
    }
} finally {
    Remove-Item -Recurse -Force $tmpDir -ErrorAction SilentlyContinue
}
