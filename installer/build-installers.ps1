<#
.SYNOPSIS
    Builds GTA6HUST Launcher Windows installers:
      1. Pure-Native Per-User Setup EXE (GTA6HUST-Launcher-<Version>-Setup.exe)
      2. Per-User WiX v4 MSI Package   (GTA6HUST-Launcher-<Version>-x64.msi)

.DESCRIPTION
    Works identically on local developer machines (Windows PowerShell 5.1 / pwsh 7+)
    and GitHub Actions windows-latest runners. If WiX Toolset v4 (`wix.exe`) is not
    installed locally, the MSI step is cleanly skipped unless -RequireWix is passed.

.EXAMPLE
    powershell -NoProfile -ExecutionPolicy Bypass -File installer/build-installers.ps1 -Version 1.2.0

.EXAMPLE
    pwsh -NoProfile -ExecutionPolicy Bypass -File installer/build-installers.ps1 -Version 1.2.0 -LauncherExe target\release\GTA6HUST-Launcher.exe -OutDir dist -RequireWix
#>
[CmdletBinding()]
param(
    [string]$Version = "1.2.0",
    [string]$LauncherExe = "",
    [string]$OutDir = "dist",
    [switch]$SkipLauncherBuild,
    [switch]$SkipExe,
    [switch]$SkipMsi,
    [switch]$RequireWix
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = (Resolve-Path (Join-Path $ScriptDir "..")).Path

Push-Location $RepoRoot
try {
    $ResolvedOutDir = if ([System.IO.Path]::IsPathRooted($OutDir)) {
        $OutDir
    } else {
        Join-Path $RepoRoot $OutDir
    }
    New-Item -ItemType Directory -Force -Path $ResolvedOutDir | Out-Null

    if ([string]::IsNullOrWhiteSpace($LauncherExe)) {
        $LauncherExe = Join-Path $RepoRoot "target\release\GTA6HUST-Launcher.exe"
    } elseif (-not [System.IO.Path]::IsPathRooted($LauncherExe)) {
        $LauncherExe = Join-Path $RepoRoot $LauncherExe
    }

    if (-not (Test-Path -LiteralPath $LauncherExe)) {
        if ($SkipLauncherBuild) {
            throw "Launcher binary not found at '$LauncherExe' and -SkipLauncherBuild was specified."
        }
        Write-Host "[1/3] Building release GTA6HUST-Launcher.exe..." -ForegroundColor Cyan
        & cargo build --release --bin GTA6HUST-Launcher
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release --bin GTA6HUST-Launcher failed with exit code $LASTEXITCODE"
        }
        if (-not (Test-Path -LiteralPath $LauncherExe)) {
            throw "Expected launcher binary was not produced at '$LauncherExe'"
        }
    } else {
        Write-Host "[1/3] Using existing launcher binary: $LauncherExe" -ForegroundColor Green
    }

    $LauncherExe = (Resolve-Path -LiteralPath $LauncherExe).Path
    $Produced = @()

    # --- 2. Pure-Native Per-User Setup .exe ---
    if (-not $SkipExe) {
        Write-Host "[2/3] Building Pure-Native Setup EXE (v$Version)..." -ForegroundColor Cyan
        $PrevPayload = $env:GTA6HUST_PAYLOAD_EXE
        $PrevVersion = $env:GTA6HUST_VERSION
        try {
            $env:GTA6HUST_PAYLOAD_EXE = $LauncherExe
            $env:GTA6HUST_VERSION = $Version
            & cargo build --release --manifest-path (Join-Path $ScriptDir "Cargo.toml")
            if ($LASTEXITCODE -ne 0) {
                throw "cargo build --release --manifest-path installer/Cargo.toml failed with exit code $LASTEXITCODE"
            }
        } finally {
            $env:GTA6HUST_PAYLOAD_EXE = $PrevPayload
            $env:GTA6HUST_VERSION = $PrevVersion
        }

        $BuiltSetup = Join-Path $ScriptDir "target\release\GTA6HUST-Launcher-Setup.exe"
        if (-not (Test-Path -LiteralPath $BuiltSetup)) {
            throw "Expected setup executable not found at '$BuiltSetup'"
        }
        $SetupDest = Join-Path $ResolvedOutDir "GTA6HUST-Launcher-$Version-Setup.exe"
        Copy-Item -LiteralPath $BuiltSetup -Destination $SetupDest -Force
        $Produced += $SetupDest
        Write-Host "      -> $SetupDest" -ForegroundColor Green
    } else {
        Write-Host "[2/3] Skipping Setup EXE (-SkipExe)." -ForegroundColor Yellow
    }

    # --- 3. WiX v4 Per-User .msi ---
    if (-not $SkipMsi) {
        $WixCmd = Get-Command wix -ErrorAction SilentlyContinue
        if (-not $WixCmd) {
            if ($RequireWix) {
                throw "WiX v4 ('wix') was not found on PATH and -RequireWix was set. Install via: dotnet tool install --global wix --version 4.0.5 && wix extension add -g WixToolset.UI.wixext/4.0.5"
            }
            Write-Host "[3/3] WiX v4 ('wix') not installed locally — skipping .msi build." -ForegroundColor Yellow
            Write-Host "      Install with: dotnet tool install --global wix --version 4.0.5 ; wix extension add -g WixToolset.UI.wixext/4.0.5" -ForegroundColor DarkGray
        } else {
            Write-Host "[3/3] Building WiX v4 MSI package (v$Version)..." -ForegroundColor Cyan
            $WxsPath = Join-Path $ScriptDir "wix\GTA6HUST-Launcher.wxs"
            $LicenseRtf = Join-Path $ScriptDir "wix\License.rtf"
            $LicenseTxt = Join-Path $RepoRoot "LICENSE"
            $IconPath = Join-Path $RepoRoot "assets\icon.ico"
            $MsiDest = Join-Path $ResolvedOutDir "GTA6HUST-Launcher-$Version-x64.msi"

            & wix build $WxsPath `
                -arch x64 `
                -ext WixToolset.UI.wixext `
                -d "Version=$Version" `
                -d "LauncherExe=$LauncherExe" `
                -d "LicenseTxt=$LicenseTxt" `
                -d "LicenseRtf=$LicenseRtf" `
                -d "IconPath=$IconPath" `
                -out $MsiDest
            if ($LASTEXITCODE -ne 0) {
                throw "wix build failed with exit code $LASTEXITCODE"
            }
            $Produced += $MsiDest
            Write-Host "      -> $MsiDest" -ForegroundColor Green
        }
    } else {
        Write-Host "[3/3] Skipping WiX MSI (-SkipMsi)." -ForegroundColor Yellow
    }

    if ($Produced.Count -gt 0) {
        Write-Host ""
        Write-Host "Installer Artifacts & SHA-256:" -ForegroundColor Cyan
        foreach ($File in $Produced) {
            $Hash = (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant()
            $SizeMB = [Math]::Round((Get-Item -LiteralPath $File).Length / 1MB, 2)
            Write-Host ("  {0}  {1} ({2} MB)" -f $Hash, (Split-Path -Leaf $File), $SizeMB)
        }
    }
} finally {
    Pop-Location
}
