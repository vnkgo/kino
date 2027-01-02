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
$libmpvDll = Join-Path $OutDir "libmpv-2.dll"
$needMpvExe = $Force -or -not (Test-Path $mpvExe)
$needLibmpv = $Force -or -not (Test-Path $libmpvDll)

if (-not $needMpvExe -and -not $needLibmpv) {
    Write-Output "mpv.exe and libmpv-2.dll already present at $OutDir (pass -Force to re-download)."
    exit 0
}

function Find-SevenZip {
    $candidates = @()
    foreach ($cmdName in @("7z", "7zr")) {
        $cmd = Get-Command $cmdName -ErrorAction SilentlyContinue
        if ($cmd -and $cmd.Source) {
            $candidates += $cmd.Source
        }
    }
    $candidates += @(
        "C:\Program Files\7-Zip\7z.exe",
        "C:\Program Files\NVIDIA Corporation\NVIDIA app\7z.exe",
        "C:\Program Files\Docker\Docker\7zr.exe"
    )
    foreach ($path in $candidates) {
        if ($path -and (Test-Path $path)) {
            return $path
        }
    }
    return $null
}

function Get-InstalledMpvHint {
    param([string]$ExePath)
    if (-not (Test-Path $ExePath)) {
        return $null
    }
    $raw = (& $ExePath --no-config --version 2>&1 | Out-String)
    $gitHash = $null
    if ($raw -match 'mpv\s+v[^\s]*-g([0-9a-fA-F]{7,})') {
        $gitHash = $Matches[1].ToLowerInvariant()
    }
    $buildTag = $null
    if ($raw -match 'built on\s+([A-Za-z]{3}\s+\d{1,2}\s+\d{4})') {
        $normDate = ($Matches[1] -replace '\s+', ' ').Trim()
        try {
            $dt = [datetime]::ParseExact(
                $normDate,
                "MMM d yyyy",
                [System.Globalization.CultureInfo]::InvariantCulture
            )
            $buildTag = $dt.ToString("yyyyMMdd")
        } catch {
            $buildTag = $null
        }
    }
    return [pscustomobject]@{
        GitHash  = $gitHash
        BuildTag = $buildTag
    }
}

function Invoke-SevenZipExtract {
    param(
        [string]$SevenZipPath,
        [string]$ArchivePath,
        [string]$DestinationDir
    )
    New-Item -ItemType Directory -Force $DestinationDir | Out-Null
    & $SevenZipPath x $ArchivePath "-o$DestinationDir" -y | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "7z extraction failed for '$ArchivePath' with exit code $LASTEXITCODE"
    }
}

$sevenZip = Find-SevenZip
if (-not $sevenZip) {
    throw "7-Zip ('7z.exe' or '7zr.exe') is required. Checked PATH, C:\Program Files\7-Zip\7z.exe, C:\Program Files\NVIDIA Corporation\NVIDIA app\7z.exe, and C:\Program Files\Docker\Docker\7zr.exe."
}
Write-Output "Using archive extractor: $sevenZip"

$headers = @{
    "User-Agent" = "Kino-Build-Script/1.0"
    "Accept"     = "application/vnd.github+json"
}
if ($env:GITHUB_TOKEN) {
    $headers["Authorization"] = "Bearer $env:GITHUB_TOKEN"
}

$release = $null
if (-not $Force -and (Test-Path $mpvExe)) {
    $hint = Get-InstalledMpvHint -ExePath $mpvExe
    if ($hint -and $hint.BuildTag) {
        Write-Output "Detected installed mpv.exe build tag '$($hint.BuildTag)' (git '$($hint.GitHash)'); querying matching shinchiro/mpv-winbuild-cmake release..."
        try {
            $candidateRelease = Invoke-RestMethod -Uri "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/tags/$($hint.BuildTag)" -Headers $headers
            if ($candidateRelease -and $candidateRelease.assets) {
                $release = $candidateRelease
            }
        } catch {
            Write-Warning "Could not fetch release tag '$($hint.BuildTag)' directly: $($_.Exception.Message)"
        }
    }
    if (-not $release -and $hint -and $hint.GitHash) {
        Write-Output "Searching recent shinchiro/mpv-winbuild-cmake releases for git '$($hint.GitHash)'..."
        $recentReleases = Invoke-RestMethod -Uri "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases?per_page=30" -Headers $headers
        $release = $recentReleases | Where-Object {
            $_.assets | Where-Object { $_.name -match "^mpv-dev-x86_64-.*$([regex]::Escape($hint.GitHash)).*\.7z$" }
        } | Select-Object -First 1
    }
}

if (-not $release) {
    Write-Output "Querying latest shinchiro/mpv-winbuild-cmake release..."
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest" -Headers $headers
}

Write-Output "Selected release tag: $($release.tag_name)"

$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("kino-mpv-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force $tmpDir | Out-Null

try {
    if ($needMpvExe) {
        $mpvAsset = $release.assets |
            Where-Object { $_.name -match '^mpv-x86_64-[0-9].*\.7z$' } |
            Select-Object -First 1
        if (-not $mpvAsset) {
            throw "Could not find an mpv-x86_64-*.7z asset in shinchiro/mpv-winbuild-cmake release ($($release.tag_name))."
        }

        $archivePath = Join-Path $tmpDir $mpvAsset.name
        Write-Output "Downloading $($mpvAsset.name) ($([math]::Round($mpvAsset.size / 1MB, 1)) MB)..."
        Invoke-WebRequest -Uri $mpvAsset.browser_download_url -OutFile $archivePath -Headers $headers

        $extractDir = Join-Path $tmpDir "extracted-mpv"
        Invoke-SevenZipExtract -SevenZipPath $sevenZip -ArchivePath $archivePath -DestinationDir $extractDir

        $foundExe = Get-ChildItem -Path $extractDir -Recurse -Filter "mpv.exe" | Select-Object -First 1
        if (-not $foundExe) {
            throw "mpv.exe not found inside extracted archive $($mpvAsset.name)"
        }
        Copy-Item -Force $foundExe.FullName $mpvExe
        Write-Output "Installed mpv.exe ($($release.tag_name)) -> $mpvExe"

        $foundD3d = Get-ChildItem -Path $extractDir -Recurse -Filter "d3dcompiler_43.dll" | Select-Object -First 1
        if ($foundD3d) {
            Copy-Item -Force $foundD3d.FullName (Join-Path $OutDir "d3dcompiler_43.dll")
            Write-Output "Installed d3dcompiler_43.dll -> $(Join-Path $OutDir 'd3dcompiler_43.dll')"
        }
    }

    if ($needLibmpv) {
        $devAsset = $release.assets |
            Where-Object { $_.name -match '^mpv-dev-x86_64-[0-9].*\.7z$' } |
            Select-Object -First 1
        if (-not $devAsset) {
            throw "Could not find an mpv-dev-x86_64-*.7z asset in shinchiro/mpv-winbuild-cmake release ($($release.tag_name))."
        }

        $devArchivePath = Join-Path $tmpDir $devAsset.name
        Write-Output "Downloading $($devAsset.name) ($([math]::Round($devAsset.size / 1MB, 1)) MB)..."
        Invoke-WebRequest -Uri $devAsset.browser_download_url -OutFile $devArchivePath -Headers $headers

        $devExtractDir = Join-Path $tmpDir "extracted-dev"
        Invoke-SevenZipExtract -SevenZipPath $sevenZip -ArchivePath $devArchivePath -DestinationDir $devExtractDir

        $foundLibmpv = Get-ChildItem -Path $devExtractDir -Recurse -Filter "libmpv-2.dll" | Select-Object -First 1
        if (-not $foundLibmpv) {
            throw "libmpv-2.dll not found inside extracted archive $($devAsset.name)"
        }
        Copy-Item -Force $foundLibmpv.FullName $libmpvDll
        Write-Output "Installed libmpv-2.dll ($($release.tag_name)) -> $libmpvDll"
    }
} finally {
    Remove-Item -Recurse -Force $tmpDir -ErrorAction SilentlyContinue
}
