param(
    [string]$Bundle,
    [string]$PhotoCraftPath,
    [string]$PhotoCraftVersion,
    [string[]]$RequiredOperation = @()
)

$ErrorActionPreference = 'Stop'
$utf8 = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = $utf8
$OutputEncoding = $utf8

function Write-Route($Status, $Tag = $null, $Message = $null) {
    [pscustomobject]@{ status = $Status; photocraft_tag = $Tag; message = $Message } | ConvertTo-Json -Compress
}

function ConvertTo-HostTag($Version) {
    if ($Version -match '^v?(\d+\.\d+\.\d+)(?:\.0)?(-rc\.\d+)?$') {
        return 'v' + $Matches[1] + $Matches[2]
    }
    return $null
}

function Get-ExecutableTag($Path) {
    if (Test-Path -LiteralPath $Path -PathType Container) {
        $Path = Join-Path $Path 'photocraft.exe'
    }
    if (Test-Path -LiteralPath $Path -PathType Leaf) {
        $file = Get-Item -LiteralPath $Path
        $tag = ConvertTo-HostTag $file.VersionInfo.ProductVersion
        if ($tag) { return $tag }
        try {
            $meta = Read-Manifest (Join-Path $file.DirectoryName 'natural-shaping-build.json')
            if ($meta.distribution -eq 'photocraft-split-v1' -and $file.Name -eq 'photocraft.exe' -and
                (Test-FileHash $file.DirectoryName 'photocraft.exe' $meta.files.'photocraft.exe')) {
                return ConvertTo-HostTag $meta.tag
            }
        } catch {}
    }
    return $null
}

function Read-Manifest($Path) {
    $item = Get-Item -LiteralPath $Path
    if ($item.PSIsContainer -or $item.Length -gt 256000 -or
        $item.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) {
        throw 'The manifest is not a regular local file.'
    }
    return Get-Content -LiteralPath $item.FullName -Raw -Encoding utf8 | ConvertFrom-Json
}

function Test-FileHash($Dir, $Name, $Expected) {
    if ($Expected -notmatch '^[0-9a-f]{64}$') { return $false }
    $Path = Join-Path $Dir $Name
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $false }
    $item = Get-Item -LiteralPath $Path
    if ($item.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) { return $false }
    $stream = [IO.File]::OpenRead($item.FullName)
    try {
        $hash = [Security.Cryptography.SHA256]::Create()
        try {
            return [BitConverter]::ToString($hash.ComputeHash($stream)).Replace('-', '') -eq $Expected
        } finally { $hash.Dispose() }
    } finally { $stream.Dispose() }
}

if ($env:OS -ne 'Windows_NT') {
    Write-Route 'unsupported-platform'
    exit 0
}

if (-not $Bundle -and $env:NATURAL_SHAPING_BUNDLE) {
    $Bundle = $env:NATURAL_SHAPING_BUNDLE
}
$requestedTag = $null
if ($PhotoCraftVersion) {
    $requestedTag = ConvertTo-HostTag $PhotoCraftVersion
    if (-not $requestedTag) {
        Write-Route 'unknown-host-version'
        exit 0
    }
}
if ($PhotoCraftPath) {
    $fromFile = Get-ExecutableTag $PhotoCraftPath
    if (-not $fromFile -or ($requestedTag -and $requestedTag -ne $fromFile)) {
        Write-Route 'unknown-host-version' $requestedTag
        exit 0
    }
    $requestedTag = $fromFile
}

$roots = @()
if ($Bundle) {
    $roots += [pscustomobject]@{ bundle = $Bundle; manifest_sha256 = $null }
} else {
    $shelf = $env:NATURAL_SHAPING_REGISTRY_DIR
    if (-not $shelf -and $env:LOCALAPPDATA) {
        $shelf = Join-Path $env:LOCALAPPDATA 'NaturalShaping/PhotoCraft/bundles'
    }
    if ($shelf -and (Test-Path -LiteralPath $shelf -PathType Container)) {
        foreach ($entry in Get-ChildItem -LiteralPath $shelf -Filter '*.json' -File) {
            try {
                $record = Read-Manifest $entry.FullName
                if ($record.schema -eq 1 -and [IO.Path]::IsPathRooted($record.bundle) -and
                    $record.manifest_sha256 -match '^[0-9a-f]{64}$') {
                    $roots += $record
                }
            } catch { continue }
        }
    }
    if (-not $requestedTag) {
        $activePaths = @(Get-Process -Name photocraft -ErrorAction SilentlyContinue |
            ForEach-Object { $_.Path } | Where-Object { $_ } | Sort-Object -Unique)
        $active = @($activePaths | ForEach-Object { Get-ExecutableTag $_ } | Where-Object { $_ } | Sort-Object -Unique)
        # A registered running add-on can be identified without a Windows version resource.
        foreach ($record in $roots) {
            if ($activePaths -contains (Join-Path $record.bundle 'photocraft.exe')) {
                $active += $record.tag
            }
        }
        $active = @($active | Where-Object { $_ } | Sort-Object -Unique)
        if ($active.Count -gt 1 -or ($activePaths.Count -and -not $active.Count)) {
            Write-Route 'choose-host' $null 'Specify the process executable, version, or chosen bundle.'
            exit 0
        }
        if ($active.Count -eq 1) { $requestedTag = $active[0] }
    }
}

$candidates = @()
foreach ($item in $roots) {
    try {
        $dir = (Resolve-Path -LiteralPath $item.bundle).Path
        $manifestPath = Join-Path $dir 'natural-shaping-build.json'
        if ($item.manifest_sha256 -and
            -not (Test-FileHash $dir 'natural-shaping-build.json' $item.manifest_sha256)) { continue }
        $meta = Read-Manifest $manifestPath
        if ($meta.distribution -ne 'photocraft-split-v1' -or $meta.official.platform -ne 'windows-x64' -or
            $meta.tag -ne $meta.official.tag -or $meta.core_protocol -ne 1 -or
            ($requestedTag -and $meta.tag -ne $requestedTag)) { continue }
        if (-not (Test-FileHash $dir 'photocraft.exe' $meta.files.'photocraft.exe') -or
            -not (Test-FileHash $dir 'natural-shaping-core.exe' $meta.files.'natural-shaping-core.exe') -or
            -not (Test-FileHash $dir 'photocraft-cli.exe' $meta.official.cli_sha256)) { continue }
        $candidates += [pscustomobject]@{
            dir = $dir; meta = $meta; module_rank = [Version]$meta.module_version
            host_rank = [Version]($meta.tag.TrimStart('v').Split('-')[0])
        }
    } catch { continue }
}

$capabilityMissing = $false
foreach ($candidate in $candidates | Sort-Object -Property module_rank,host_rank -Descending) {
    try {
        $core = Join-Path $candidate.dir 'natural-shaping-core.exe'
        $raw = '{"op":"capabilities"}' | & $core request
        if ($LASTEXITCODE -ne 0) { continue }
        $caps = $raw | ConvertFrom-Json
        if (-not $caps.ok -or $caps.result.schema_version -ne 1) { continue }
        $missing = @($RequiredOperation | Where-Object { $_ -notin $caps.result.operations })
        if ($missing.Count) { $capabilityMissing = $true; continue }
        [pscustomobject]@{
            status = 'ready'
            photocraft_tag = $candidate.meta.tag
            module_version = $candidate.meta.module_version
            core = $core
            cli = Join-Path $candidate.dir 'photocraft-cli.exe'
            launcher = Join-Path $candidate.dir 'Launch-Natural-Shaping.cmd'
            skill = Join-Path $candidate.dir 'skills/photocraft-natural-shaping/SKILL.md'
            operations = $caps.result.operations
        } | ConvertTo-Json -Compress -Depth 4
        exit 0
    } catch { continue }
}
if ($capabilityMissing) {
    Write-Route 'operation-unavailable' $requestedTag
} elseif ($Bundle) {
    Write-Route 'invalid-or-incompatible-bundle' $requestedTag
} elseif ($requestedTag) {
    Write-Route 'no-matching-bundle' $requestedTag
} else {
    Write-Route 'not-installed'
}
