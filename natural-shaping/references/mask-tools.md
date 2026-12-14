# 可选的本地主体蒙版

[build_subject_mask.py](../scripts/build_subject_mask.py)只生成可见主体的覆盖率蒙版，不重写源照片 RGB、不上传照片、不恢复遮挡后的身体或服装。它用于局部调整和背景处理的起稿；已有可靠蒙版时无需重复推理。

## 环境重建

本包不包含 Python 环境、模型权重或模型缓存。先按[移植说明](portability.md)解析当前技能根、授权任务根和缓存位置。在任务目录建立独立环境，避免改系统 Python 包。

- [mask-requirements-lock.txt](../scripts/mask-requirements-lock.txt)是历史 Windows / Python 3.13.2 / CPU 环境的完整版本快照，主要依赖为 `rembg==2.0.85` 与 `onnxruntime==1.30.0`。它是复现起点，不代表所有平台都可安装或这些版本永远最新。
- 同平台可先使用锁文件；其他平台或 Python 版本若无兼容 wheel，按官方支持范围重新解析依赖，在新环境验证后记录自己的锁文件，不能宣称沿用原验证结果。
- 默认明确选择 `birefnet-general-lite`，历史权重约 214 MiB，SHA-256 为 `5600024376f572a557870a5eb0afb1e5961636bef4e1e22132025467d0f03333`。首次使用可能下载权重；随后推理在本机进行。下载、许可及缓存位置按当前环境处理。
- 不安装 CUDA、不使用默认云后端。脚本也支持 `birefnet-portrait` 与 `u2netp`，但不能把 lite 的质量和耗时证据归给其他模型。

下面安装示例存为任务目录中的 `.ps1`，通过参数传入目录；运行前确认安装和下载属于当前授权范围。不要每次修图重复安装。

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

来源：[rembg 固定版本说明](https://github.com/danielgatis/rembg/blob/v2.0.85/README.md)、[rembg 2.0.85](https://pypi.org/project/rembg/2.0.85/)、[BiRefNet 许可证](https://github.com/ZhengPeng7/BiRefNet/blob/main/LICENSE)、[ONNX SessionOptions](https://onnxruntime.ai/docs/api/python/api_summary.html#onnxruntime.SessionOptions)。链接供核对，打包不等于当前会话已经访问来源。

## 调用与验收

先用 `--help` 查看参数；正常任务 `--repeat 1`，只在测同进程 session 复用时设为 2。多张输入可同一次 `--input` 传入；两次 CLI 调用不会共享 session。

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

输出为按源 EXIF 方向对齐的原尺寸 `L` / 8 位软蒙版，以及小尺寸、色彩管理后的检查预览和 `mask-run.json`。蒙版表示覆盖率，不是颜色，不嵌 ICC，也不得套用色彩转换。源文件的 EXIF、ICC 与像素只读。需要原尺寸细部证据时，用 `--roi name:left,top,right,bottom` 提供实际画布坐标。

首份蒙版和报告在重复推理前写盘；后续 warm 测试失败时可保留首份结果，但整体运行会报告失败。默认 bounded 策略关闭 ONNX arena/pattern 缓存并采用顺序执行，以减少与大型 PSD 同开时的内存竞争；不保证任意机器均无内存问题。

历史单张 3072×4080 测试中，lite 的默认 bounded / 2线程首遍约 10.8 秒；这些秒数不包含下载、导入、预览、PS 补边和验收，也不是朋友机器上的性能承诺。原始测试记录不随共享包分发；迁移后应记录自己的完整耗时与结果。

采用前检查头发、蕾丝、服装缎带、手、道具、鞋底和接地。近零背景残余、灰色纸片误选、边缘色污染都可能存在；软 alpha 不等于真实半透明发丝，不能自动二值化整张蒙版。导入 PS 时验证尺寸、方向与坐标，把蒙版放到可撤销图层或 Alpha 通道，保留源图。

## 沿线抽查和留空检查

已有主体蒙版、且细环、衣带或缝隙反复漏选时，可选用[只读路径检查](../scripts/audit_mask_paths.py)。它读取源图的字节指纹与几何元数据，以及同画布的单张 8 位灰度 PNG 蒙版。依赖 Python 3 和 Pillow，不联网、不重跑模型、不写照片。没有可靠蒙版或坐标时，直接按[细结构验收](cos-series-review.md#细结构验收)目视检查。

这里假定白色代表主体覆盖，黑色代表背景。先确认所用蒙版的含义。表示待重画区域的编辑蒙版、反相蒙版或带透明通道的图片不直接代用。

先在按 EXIF 转正后的源图上沿**应当可见**的位置标出路径，左上像素中心为零点，向右、向下为正。先看原图再看蒙版，避免只标已经选中的部分。不要按缩略图像素或交付裁框猜原生位置。曲线用足够多的折点贴着弧线走，工具不拟合椭圆。完整的环才用闭合路径。被发束遮住的环按可见段分开。另在中空区域或指缝里安排留空路径，防止整片填白也被当作结构完整。

在任务目录写小型 JSON。以下为虚构坐标，替换来源指纹、尺寸及路径后再用。传入真实的 `mask-run.json` 时脚本按源图与蒙版双指纹查找记录，不会打开报告中写的文件路径。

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

- 无生成报告的手工蒙版，在计划顶层另填实际 `mask_sha256` 并省略 `--report`。此时只确认文件与提供的记录相符，来源和空间配准由执行者核实。源图、尺寸或蒙版指纹不符要先找回正确版本，不能仅替换散列强行沿用坐标。更换候选时按实际来源重新核对。
- `keep` 在中心或容差内找覆盖，`clear` 检查容差内有无误入的主体。建议先用默认半径 0，确认标点偏差才加少量容差，避开邻近头发、手指和衣料。可选 `radius` 为 0–16 的整数像素，`level` 为 1–255 的覆盖门限，默认 128。薄纱、反光、半透明毛发不宜直接用固定门限定性。
- `flagged` 和 `longest_flagged` 给出报警样本数与最长连续段的两端，闭合路径跨起点也会合并。`nearby_only` 表示中心未中、只在邻近找到覆盖，可能拾取错对象。样本数按折线像素步进统计，不能解释为精确弧长、真实物体完整率或人物相似度。
- 退出码 0 仅表示检查完成，仍须看实景。2 表示输入或绑定无效。若整次蒙版任务失败但已有完整核对的首份记录，`report_status` 保留原状态，不能据此把整次推理改记成功。检查报告与实际生成版本、模型和预处理是否可用后再决定是否复用。

报警后把路径叠回对应原图，先看整段与两端究竟落在哪里。确有标错才另存修正路径并重查，保留原记录和依据。路径正确而蒙版漏选时，修蒙版并检查邻近留空。不要为了消除报警而缩短检查范围、扩大容差或改门限。

### 已有实验的边界

在一批 36 张 Cos 输入上，已有精细蒙版与额外语义区域直接取并集，七点全过的照片由 34 张变为 33 张，三张独立光环的沿圈覆盖都没增加。另一次快速蒙版的七点全过也留下了大块衣袖和道具差异。用分区提示定位问题，不默认合并，也不把点测通过当作交付。此前光环实验采用拟合椭圆和邻域查找，本脚本改用人工折线，不能沿用旧采样数或把旧结果列作新脚本的照片验证。

另用本脚本复核了八张能匹配原图与蒙版的 Cos 照。31 条路径中，快速版初查有 12 条报警，精细版有 1 条。一条发束下方的留空线末端误入黑袖，核实后另存路径复查。快速版仍有 11 条报警，精细版在所查路径上为 0。另一张先导图的精细蒙版通过七点抽查，但光环实体沿线 462 个位置里仍有 245 个覆盖不足。抽查范围外要回看实景。以上蒙版只用于诊断，未送入 Image，也不能解释生成候选优劣。
