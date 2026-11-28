param(
    [string]$Python = 'python',
    [string]$ToolchainRoot,
    [string]$TargetDirectory,
    [string]$PhotoCraftCli,
    [string]$CoreDirectory,
    [string]$Destination,
    [string]$HostConfig,
    [string]$UpstreamDirectory,
    [string]$LicenseDirectory,
    [string]$PublicSourceCommit,
    [ValidateRange(1, 32)]
    [int]$Jobs = 4,
    [switch]$Offline,
    [switch]$Release
)
$ErrorActionPreference = 'Stop'
$moduleRoot = Split-Path $PSScriptRoot -Parent
$upstream = if ($UpstreamDirectory) { (Resolve-Path -LiteralPath $UpstreamDirectory).Path } else { Join-Path $moduleRoot 'vendor\photocraft' }
if ($HostConfig) { $HostConfig = (Resolve-Path -LiteralPath $HostConfig).Path }
if ($LicenseDirectory) { $LicenseDirectory = (Resolve-Path -LiteralPath $LicenseDirectory).Path }
Push-Location $moduleRoot
try {
    $profile = if ($Release) { 'release' } else { 'debug' }
    $configPath = if ($HostConfig) { $HostConfig } else { 'integration/upstream.json' }
    $config = Get-Content -LiteralPath $configPath -Raw | ConvertFrom-Json
    if (-not $Destination) {
        $Destination = Join-Path $moduleRoot "dist/PhotoCraft-Natural-Shaping-$($config.module_version)-$($config.tag)-$profile"
    }
    if (Test-Path -LiteralPath $Destination) { throw 'Choose a new package destination.' }
    if ($CoreDirectory -and -not (Test-Path -LiteralPath (Join-Path $CoreDirectory 'natural-shaping-core.exe'))) {
        throw 'Supply the directory of a verified standalone core.'
    }
    if ($PhotoCraftCli -and -not (Test-Path -LiteralPath $PhotoCraftCli -PathType Leaf)) {
        throw 'Supply a compatible PhotoCraft CLI executable.'
    }
    if ($ToolchainRoot) {
        $env:CARGO_HOME = Join-Path $ToolchainRoot 'cargo'
        $env:RUSTUP_HOME = Join-Path $ToolchainRoot 'rustup'
        $env:PATH = (Join-Path $env:CARGO_HOME 'bin') + ';' + $env:PATH
    }
    if ($TargetDirectory) { $env:CARGO_TARGET_DIR = $TargetDirectory }
    $env:CARGO_PROFILE_DEV_DEBUG = '0'
    if (($HostConfig -or $PublicSourceCommit) -and -not $PhotoCraftCli) {
        throw 'Supply the verified official CLI when making a split package.'
    }
    & $Python scripts/prepare_upstream.py --config $configPath --upstream $upstream --apply
    if ($LASTEXITCODE -ne 0) { throw 'PhotoCraft integration check failed' }
    $cargoArgs = @('build', '--locked', '-p', 'photocraft', '--manifest-path', (Join-Path $upstream 'Cargo.toml'), '--jobs', "$Jobs")
    if (-not $PhotoCraftCli) { $cargoArgs += @('-p', 'photocraft-cli') }
    if ($Offline) { $cargoArgs += '--offline' }
    if ($Release) { $cargoArgs += '--release' }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'PhotoCraft build failed' }
    if (-not $CoreDirectory) {
        $oldPythonPath = $env:PYTHONPATH
        try {
            if (Test-Path (Join-Path $moduleRoot '.build-deps')) { $env:PYTHONPATH = (Join-Path $moduleRoot '.build-deps') }
            & $Python -m PyInstaller --noconfirm --onedir --console --name natural-shaping-core --paths . --exclude-module psutil --exclude-module torch --exclude-module tkinter --distpath dist --workpath build/pyinstaller --specpath build scripts/core_entry.py
            if ($LASTEXITCODE -ne 0) { throw 'Core packaging failed' }
        } finally { $env:PYTHONPATH = $oldPythonPath }
        $CoreDirectory = Join-Path $moduleRoot 'dist/natural-shaping-core'
    }
    $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $upstream 'target' }
    if (-not $PhotoCraftCli) { $PhotoCraftCli = Join-Path $target "$profile\photocraft-cli.exe" }
    if (-not (Test-Path -LiteralPath $PhotoCraftCli)) { throw 'Supply -PhotoCraftCli with a compatible PhotoCraft CLI executable' }
    $assemble = @('scripts/assemble_bundle.py', '--photocraft', (Join-Path $target "$profile\photocraft.exe"),
                  '--cli', $PhotoCraftCli, '--core-directory', $CoreDirectory, '--destination', $Destination,
                  '--upstream-source', $upstream)
    if ($HostConfig) { $assemble += @('--host-config', $HostConfig) }
    if ($LicenseDirectory) { $assemble += @('--license-directory', $LicenseDirectory) }
    if ($PublicSourceCommit) { $assemble += @('--public-source-commit', $PublicSourceCommit) }
    & $Python @assemble
    if ($LASTEXITCODE -ne 0) { throw 'Runtime assembly failed' }
    Write-Output "Built: $Destination"
} finally { Pop-Location }
