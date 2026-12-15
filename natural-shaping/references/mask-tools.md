# 主体蒙版与沿线抽查

[build_subject_mask.py](../scripts/build_subject_mask.py) 在本机估计可见主体覆盖率。原片只读，不上传。已有可靠蒙版就跳过推理。

## 环境重建

按[路径约定](portability.md)在任务目录建独立环境。仅在获准安装和下载时运行。Windows / Python 3.13.2 / CPU 的[历史锁文件](../scripts/mask-requirements-lock.txt)含 rembg 2.0.85、onnxruntime 1.30.0。缺兼容 wheel 时另解依赖并重验。

`birefnet-general-lite` 历史权重约 214 MiB，SHA-256 为 `5600024376f572a557870a5eb0afb1e5961636bef4e1e22132025467d0f03333`。首次可能下载。不需 CUDA。另支持 `birefnet-portrait`、`u2netp`，质量与耗时另测。

```powershell
param(
  [Parameter(Mandatory=$true)][string]$SkillRoot,
  [Parameter(Mandatory=$true)][string]$JobRoot
)
$retouchSkillRoot = (Resolve-Path -LiteralPath $SkillRoot).Path
$retouchJobRoot = (Resolve-Path -LiteralPath $JobRoot).Path
$maskEnv = Join-Path $retouchJobRoot '.mask-venv'
python -m venv $maskEnv
if ($LASTEXITCODE -ne 0) { throw 'Python environment creation failed' }
$maskPython = Join-Path $maskEnv 'Scripts/python.exe' # POSIX: bin/python
& $maskPython -m pip install -r (Join-Path $retouchSkillRoot 'scripts/mask-requirements-lock.txt')
if ($LASTEXITCODE -ne 0) { throw 'Mask dependency installation failed' }
```

参考 [rembg 固定版本说明](https://github.com/danielgatis/rembg/blob/v2.0.85/README.md) · [rembg 2.0.85](https://pypi.org/project/rembg/2.0.85/) · [BiRefNet 许可证](https://github.com/ZhengPeng7/BiRefNet/blob/main/LICENSE) · [ONNX SessionOptions](https://onnxruntime.ai/docs/api/python/api_summary.html#onnxruntime.SessionOptions)。

## 调用与验收

多图同次 `--input` 可共用 session。正常 `--repeat 1`，测复用才设 2。不同 CLI 调用不共享。

```powershell
param(
  [Parameter(Mandatory=$true)][string]$SkillRoot,
  [Parameter(Mandatory=$true)][string]$JobRoot,
  [Parameter(Mandatory=$true)][string]$InputPhoto,
  [Parameter(Mandatory=$true)][string]$MaskPython
)
$retouchSkillRoot = (Resolve-Path -LiteralPath $SkillRoot).Path
$retouchJobRoot = (Resolve-Path -LiteralPath $JobRoot).Path
$maskInput = (Resolve-Path -LiteralPath $InputPhoto).Path
$maskOutput = Join-Path $retouchJobRoot 'mask-run-01'
if (Test-Path -LiteralPath $maskOutput) { throw 'Use a new mask run directory' }
& $MaskPython (Join-Path $retouchSkillRoot 'scripts/build_subject_mask.py') `
  --input $maskInput --output-dir $maskOutput `
  --cache-dir (Join-Path $retouchJobRoot 'model-cache') `
  --model birefnet-general-lite --memory-mode bounded --threads 2
if ($LASTEXITCODE -ne 0) { throw 'Mask run failed; inspect its report before retrying' }
```

输出按 EXIF 转正的原尺寸 8 位 L 软蒙版、色彩管理预览和 `mask-run.json`。蒙版是覆盖率，禁做 ICC 转换。原尺寸细节可用 `--roi name:left,top,right,bottom`。导入后查方向、尺寸、发丝染边、蕾丝、手、缎带、道具和接地。保留合理灰阶。

默认 bounded 顺序执行并关闭 ONNX arena/pattern。历史 3072×4080 单图 lite 双线程首遍约 10.8 秒，不含下载、导入、预览、补边和验收。重复推理失败时可留首份结果，整次仍报失败。

## 沿线抽查和留空检查

[只读脚本](../scripts/audit_mask_paths.py)需要 Python 3 与 Pillow、同画布 8 位灰度单张 PNG，白主体黑背景。反相、重画或带透明通道蒙版不能直接代用。无可靠坐标时[目视复核](cos-series-review.md#细结构验收)。

先在转正的原片标路径。左上像素中心为零，向右向下为正。曲线多取折点，完整环才闭合，遮挡分段。内圈或指缝另标留空线。替换示例指纹、尺寸与坐标。

```json
{
  "source_sha256": "<本次实际输入文件的 SHA-256 小写十六进制>",
  "size": [1200, 1500],
  "paths": [
    {"name":"扣环外缘","expect":"keep","closed":true,"radius":1,"points":[[610,302],[623,309],[629,322],[623,335],[610,342],[597,335],[591,322],[597,309]]},
    {"name":"扣环内空隙","expect":"clear","points":[[604,322],[616,322]]}
  ]
}
```

```powershell
python "$SkillRoot/scripts/audit_mask_paths.py" --source "$Source" --mask "$Mask" --report "$Report" --plan "$Plan"
```

- 报告按源图、蒙版双指纹匹配。手工蒙版省 `--report`，计划顶层填 `mask_sha256`，人工核来源和空间对齐。
- `keep` 查覆盖，`clear` 查误入。`radius` 取整数 0–16，默认 0。`level` 取 1–255，默认 128。半透明、反光和毛发回实景判断。
- `flagged` 统计报警数，`longest_flagged` 给最长连续段，闭环跨起点合并。`nearby_only` 可能拾到邻物。将路径叠回源图核两端。标错另存后复查，漏选则修蒙版，不放宽门限凑通过。
- 退出 0 表示完成，2 表示输入或绑定无效。保留原 `report_status`。通过抽查仍要实看。

### 验证边界

36 张 Cos 图把额外语义区并入精细蒙版，七点全过由 34 降至 33 张，三个独立环覆盖未增加。另八张共 31 条路径，快速版与精细版初报 12/1 条。一条留空线误入黑袖，修正后 11/0。先导图虽过七点，光环沿线仍缺 245/462 处。仅作诊断，未送入 Image。
