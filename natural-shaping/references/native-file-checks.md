# PNG integrity and lossless recompression

Resolve roots as in [portability](portability.md). Use new output and report paths. Run these checks for new export routes, protected regions, exact crops and lossless claims.

## Independent PNG checker

[verify_native_png.ps1](../scripts/verify_native_png.ps1) reads the input without editing. Reports use atomic creation and reject existing paths, including input aliases. A write failure or a changed input hash fails the check. The default depth is 16. Set `-ExpectedDepth 8` for 8-bit previews.

```powershell
param(
  [Parameter(Mandatory=$true)][string]$SkillRoot,
  [Parameter(Mandatory=$true)][string]$JobRoot,
  [Parameter(Mandatory=$true)][string]$AfterPng,
  [Parameter(Mandatory=$true)][string]$BeforePng
)
$retouchSkillRoot = (Resolve-Path -LiteralPath $SkillRoot).Path
$retouchJobRoot = (Resolve-Path -LiteralPath $JobRoot).Path
& (Join-Path $retouchSkillRoot 'scripts/verify_native_png.ps1') `
  -Png $AfterPng -Before $BeforePng -AllowedRoi @(500,700,900,1150) `
  -Report (Join-Path $retouchJobRoot 'roi-check.json')
```

- `-AllowedRoi` accepts flattened rectangles. The check covers the entire complement. Omit for full-image equality. For a crop use `-Png $CropPng -CropOf $FullPng -CropRect @(left,top,right,bottom)` with exclusive right and bottom.
- The checker verifies CRC, Adler32, decoded RGB/RGBA samples, depth, color chunks and stable input hashes. For RGB with a tRNS key, convert a separate working copy to RGBA first.
- `-AllowMissingIcc` still reports missing ICC. An XMP label alone cannot establish an embedded profile. Check the saved bytes after Photoshop export.

## Recompression

[recompress_png.py](../scripts/recompress_png.py) uses Python 3.11+ standard library. Supply a noninterlaced 8/16-bit RGB or RGBA PNG and a new destination.

```powershell
param(
  [Parameter(Mandatory=$true)][string]$SkillRoot,
  [Parameter(Mandatory=$true)][string]$JobRoot,
  [Parameter(Mandatory=$true)][string]$InputPng
)
$retouchSkillRoot = (Resolve-Path -LiteralPath $SkillRoot).Path
$retouchJobRoot = (Resolve-Path -LiteralPath $JobRoot).Path
python (Join-Path $retouchSkillRoot 'scripts/recompress_png.py') `
  $InputPng (Join-Path $retouchJobRoot 'full-lossless.png') `
  --report (Join-Path $retouchJobRoot 'compression.json')
if ($LASTEXITCODE -ne 0) { throw 'PNG recompression failed' }
```

Only IDAT is recompressed. The tool checks CRC, complete decompression, filtered scanline hashes and source hashes. Other chunks stay byte-identical. Verify decoded pixels and profile independently before reporting lossless output. Compression savings depend on the image.
