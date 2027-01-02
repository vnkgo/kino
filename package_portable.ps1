param(
    [switch]$NoShortcut,
    [switch]$Zip,
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$cargoToml = Get-Content -LiteralPath (Join-Path $root "Cargo.toml") -Raw
if ($cargoToml -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"\s*$') {
    throw "Could not parse strict MAJOR.MINOR.PATCH version from Cargo.toml"
}
$cargoVersion = $Matches[1]
if ([string]::IsNullOrWhiteSpace($Version)) {
    $Version = $cargoVersion
} else {
    $cleanRequested = $Version.TrimStart("v")
    if ($cleanRequested -ne $cargoVersion) {
        throw "Strict version gate failed: requested package version '$cleanRequested' does not match Cargo.toml version '$cargoVersion'."
    }
    $Version = $cleanRequested
}
$out = Join-Path $root "release\Kino"

Push-Location $root
try {
    cargo build --release --manifest-path (Join-Path $root "Cargo.toml")
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

$staleDir = Join-Path $root "target\release"
Get-ChildItem -Path $staleDir -Filter ".prev-locked-*" -Force -ErrorAction SilentlyContinue | ForEach-Object {
    Remove-Item -Force $_.FullName -ErrorAction SilentlyContinue
}

$script:lockedFiles = @()

function Copy-PortableFile {
    param(
        [Parameter(Mandatory = $true)][string]$Source,
        [Parameter(Mandatory = $true)][string]$Destination
    )
    $destParent = Split-Path -Parent $Destination
    if ($destParent -and -not (Test-Path $destParent)) {
        New-Item -ItemType Directory -Force $destParent | Out-Null
    }
    try {
        Copy-Item -Force $Source $Destination -ErrorAction Stop
    } catch {
        $copyError = $_
        if (Test-Path $Destination) {
            if (-not (Test-Path $staleDir)) {
                New-Item -ItemType Directory -Force $staleDir | Out-Null
            }
            $leaf = Split-Path -Leaf $Destination
            $stash = Join-Path $staleDir (".prev-locked-" + [guid]::NewGuid().ToString("N") + "-" + $leaf)
            $movedToStash = $false
            try {
                Move-Item -Force $Destination $stash -ErrorAction Stop
                $movedToStash = $true
                Copy-Item -Force $Source $Destination -ErrorAction Stop
            } catch {
                $fallbackError = $_
                if ($movedToStash -and (Test-Path $stash) -and -not (Test-Path $Destination)) {
                    Move-Item -Force $stash $Destination -ErrorAction SilentlyContinue
                }
                $script:lockedFiles += $Destination
                Write-Warning "LOCKED_BY_EXTERNAL_PROCESS: '$Destination' is locked by an external process; skipped overwrite (Copy-Item: $($copyError.Exception.Message); Move-Item/Copy-Item fallback: $($fallbackError.Exception.Message))"
                return
            }
        } else {
            throw
        }
    }
}

New-Item -ItemType Directory -Force (Join-Path $out "resources\mpv") | Out-Null
$exeDest = Join-Path $out "Kino.exe"
Copy-PortableFile (Join-Path $root "target\release\Kino.exe") $exeDest

# Copy gnullvm runtime DLL (libunwind.dll) when building with LLVM-MinGW toolchain
$rustcHost = (& rustc -vV 2>$null | Select-String "^host:").ToString()
$needsUnwind = $rustcHost -match "gnullvm"
if ($needsUnwind) {
    $unwindSearchRoots = @(
        (Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Packages"),
        (Join-Path $env:USERPROFILE ".rustup\toolchains"),
        "C:\Program Files\Rust"
    ) | Where-Object { $_ -and (Test-Path $_) }

    $unwind = $null
    foreach ($searchRoot in $unwindSearchRoots) {
        $unwind = Get-ChildItem -Path $searchRoot -Recurse -Filter "libunwind.dll" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match "x86_64.*\\bin\\libunwind\.dll$" } |
            Select-Object -First 1
        if ($unwind) { break }
    }
    if (-not $unwind) {
        $cmdUnwind = Get-Command "libunwind.dll" -ErrorAction SilentlyContinue
        if ($cmdUnwind) { $unwind = Get-Item $cmdUnwind.Source }
    }
    if ($unwind) {
        Copy-PortableFile $unwind.FullName (Join-Path $out "libunwind.dll")
    } else {
        Write-Warning "libunwind.dll was not found automatically; ensure it is available on PATH or next to Kino.exe."
    }
}

# Clean old shaders directory first to avoid stale files, then recursively copy resources/mpv/*
$outShaders = Join-Path $out "resources\mpv\shaders"
if (Test-Path $outShaders) {
    try {
        Remove-Item -Recurse -Force $outShaders -ErrorAction Stop
    } catch {
        Write-Warning "LOCKED_BY_EXTERNAL_PROCESS: Could not clean stale shaders directory '$outShaders' ($($_.Exception.Message))."
    }
}
$mpvSrcRoot = (Resolve-Path (Join-Path $root "resources\mpv")).Path
foreach ($requiredSrc in @("mpv.exe", "libmpv-2.dll", "d3dcompiler_43.dll")) {
    $srcPath = Join-Path $mpvSrcRoot $requiredSrc
    if (-not (Test-Path $srcPath)) {
        throw "Required mpv asset missing at '$srcPath'. Run 'pwsh -NoProfile -File .\scripts\fetch-mpv.ps1' first."
    }
}
Get-ChildItem -Path $mpvSrcRoot -Recurse -File | ForEach-Object {
    $rel = $_.FullName.Substring($mpvSrcRoot.Length).TrimStart('\', '/')
    Copy-PortableFile $_.FullName (Join-Path (Join-Path $out "resources\mpv") $rel)
}

# Copy icon, license, and third-party notices into portable package
$iconSrc = Join-Path $root "assets\icon.ico"
$iconLocation = "$exeDest,0"
if (Test-Path $iconSrc) {
    Copy-PortableFile $iconSrc (Join-Path $out "icon.ico")
    $iconLocation = (Join-Path $out "icon.ico") + ",0"
}
foreach ($doc in @("LICENSE", "THIRD_PARTY_NOTICES.md")) {
    $docSrc = Join-Path $root $doc
    if (Test-Path $docSrc) {
        Copy-PortableFile $docSrc (Join-Path $out $doc)
    }
}

if (-not $NoShortcut) {
    $desktopDir = [Environment]::GetFolderPath("Desktop")
    if (-not $desktopDir) {
        $desktopDir = Join-Path $env:USERPROFILE "Desktop"
    }
    $shortcutPath = Join-Path $desktopDir "Kino.lnk"
    $wsh = New-Object -ComObject WScript.Shell
    $shortcut = $wsh.CreateShortcut($shortcutPath)
    $shortcut.TargetPath = $exeDest
    $shortcut.WorkingDirectory = $out
    $shortcut.Description = "Kino - Pure Rust GPU Emby Player"
    $shortcut.IconLocation = $iconLocation
    $shortcut.Save()
    Write-Output "DESKTOP_SHORTCUT_READY: $shortcutPath"
}

if ($Zip) {
    $cleanVer = $Version.TrimStart("v")
    $zipName = "Kino-v$cleanVer-windows-x64.zip"
    $zipPath = Join-Path $root "release\$zipName"
    if (Test-Path $zipPath) { Remove-Item -Force $zipPath }
    Compress-Archive -Path $out -DestinationPath $zipPath -CompressionLevel Optimal
    $hash = (Get-FileHash -Algorithm SHA256 -Path $zipPath).Hash.ToLowerInvariant()
    $shaPath = Join-Path $root "release\SHA256SUMS.txt"
    [System.IO.File]::WriteAllText($shaPath, "$hash  $zipName`n", [System.Text.Encoding]::ASCII)
    Write-Output "PORTABLE_ZIP_READY: $zipPath"
    Write-Output "PORTABLE_ZIP_SHA256: $hash"
}

# Validate portable bundle completeness before reporting READY
$requiredBundleFiles = @(
    $exeDest,
    (Join-Path $out "resources\mpv\mpv.exe"),
    (Join-Path $out "resources\mpv\libmpv-2.dll"),
    (Join-Path $out "resources\mpv\d3dcompiler_43.dll")
)
if ($needsUnwind) {
    $requiredBundleFiles += (Join-Path $out "libunwind.dll")
}
$missingBundleFiles = @($requiredBundleFiles | Where-Object { -not (Test-Path $_) })
if ($missingBundleFiles.Count -gt 0) {
    throw ("Portable bundle validation failed; missing required file(s): " + ($missingBundleFiles -join ", "))
}
$bundledShaders = @(Get-ChildItem -Path (Join-Path $out "resources\mpv\shaders") -Filter "*.glsl" -File -ErrorAction SilentlyContinue)
if ($bundledShaders.Count -lt 16) {
    throw "Portable bundle validation failed; expected at least 16 Anime4K .glsl shaders in '$out\resources\mpv\shaders', found $($bundledShaders.Count)."
}

Get-ChildItem -Recurse $out | Select-Object FullName, Length
$uniqueLocked = @($script:lockedFiles | Select-Object -Unique)
if ($uniqueLocked.Count -gt 0) {
    $lockedSummary = $uniqueLocked -join "; "
    Write-Warning "LOCKED_BY_EXTERNAL_PROCESS: $($uniqueLocked.Count) file(s) could not be overwritten while in use: $lockedSummary"
    Write-Output "PORTABLE_RELEASE_STATUS: PARTIAL_LOCKED ($lockedSummary)"
    if ($uniqueLocked -notcontains $exeDest) {
        Write-Output "PORTABLE_RELEASE_READY: $exeDest"
    }
} else {
    Write-Output "PORTABLE_RELEASE_STATUS: READY ($exeDest)"
    Write-Output "PORTABLE_RELEASE_READY: $exeDest"
}
