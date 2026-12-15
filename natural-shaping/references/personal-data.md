# 私人偏好与训练配对

`cases-index.json` 记版本和配对，`feedback.jsonl` 记原话，`preferences.md` 按证据 ID 和适用条件整理。无库或无 Python 直接继续修图。

## 配置与隐私

可选配置 `~/.codex/natural-shaping.local.json` 使用私有目录绝对路径。获持续收集授权才开启 `collection_enabled`。显式登记按本次授权执行。

```json
{"personal_store": "<PRIVATE_STORE>", "collection_enabled": false}
```

运行 `init` 创建上述三份文件和 `store-config.json`，保留已有内容。后者按本机绝对路径映射媒体根。

```json
{"schema_version": 1, "media_roots": {"photos": "<LOCAL_PHOTO_ROOT>", "work": "<LOCAL_WORK_ROOT>"}}
```

用根名和相对路径引用 PNG/JPEG，核尺寸和 SHA-256。原图留原位，PSD 不作训练图像资产。私库与导出不得在技能包内。获分享授权时另建白名单副本，只含问题、目标、适用条件和公开链接。[公开参考](aesthetic-reference/README.md)不含私库反馈、排序、身份、路径或配对凭证。

## 日常调用

技能根目录，Python 3.8+ 标准库。配置后可省 `--store` 或传 `--config`。

```powershell
$privateStore = '<PRIVATE_STORE>'
python scripts/personal_data.py --store "$privateStore" init
python scripts/personal_data.py --store "$privateStore" query --tags 袖口 手腕 --limit 3
python scripts/personal_data.py --store "$privateStore" query --summary --style highp --tags 脸部 妆面 --limit 3
python scripts/personal_data.py --store "$privateStore" query --summary --style natural --status any --tags 肤色 --limit 2
python scripts/personal_data.py --store "$privateStore" record-case --file '<CASE_RECORD.json>'
python scripts/personal_data.py --store "$privateStore" record-feedback --file '<FEEDBACK_RECORD.json>'
python scripts/personal_data.py --store "$privateStore" validate
python scripts/personal_data.py --store "$privateStore" export --output '<NEW_PRIVATE_EXPORT_DIR>'
```

| 查询 | 规则 |
| --- | --- |
| `query` | 案例标签匹配，完整返回 1–10 条。附偏好和最近至多 8 条通用反馈，无命中也可返回通用反馈。 |
| `query --summary` | 取 1–3 个具体版本，默认有效认可。仅摘要可选 `--style natural` 或 `--style highp`、`--status any`。后者可含待验收或待修。 |

标签须与 `case.tags` 或 `variant.tags` 相交。风格由 `variant.style` 或 `context.current_finals_by_style` 明示，缺失或矛盾时排除。先比标签命中数，同分优先该风格已认可当前版。每来源组每风格至多一版。摘要只查元数据，选中后要看实图、确认版本和修改条件。

### 可选的版本与比较字段

```json
{
  "variants": {
    "natural-final": {"asset_id": "natural-final-image", "style": "natural", "tags": ["脸部", "肤色"], "acceptance": {"status": "accepted", "scope": {"kind": "full"}, "feedback_ids": ["actual-natural-acceptance"]}},
    "highp-final": {"asset_id": "highp-final-image", "style": "highp", "tags": ["脸部", "妆面"], "acceptance": {"status": "accepted", "scope": {"kind": "full"}, "feedback_ids": ["actual-highp-acceptance"]}}
  },
  "context": {
    "subject_group_id": "user-confirmed-person-group",
    "current_finals_by_style": {"natural": {"variant": "natural-final"}, "highp": {"variant": "highp-final"}},
    "preference_comparisons": [{"id": "comparison-001", "preferred_variant": "highp-final", "other_variant": "earlier-trial", "statement_type": "user_statement", "status": "tentative", "tags": ["妆面"], "note": "保留原话中的可能等限定", "scope": {"kind": "local", "region_id": "makeup"}, "feedback_ids": ["actual-comparison-feedback"], "summary": "仅概括该条真实反馈，不扩大为全局偏好"}],
    "revision_examples": [{"variant": "earlier-trial", "feedback_ids": ["actual-revision-feedback"], "tags": ["妆面"]}]
  }
}
```

`context.preference_comparisons` 接受列表或 `{"records": [...]}`，兼容 `compared_variant`。摘要含最近至多三条相关比较和两条 `context.revision_examples`，保留限定和对应反馈。用 `compared_variants` 记实际比较对象，`conditions` 记光位、机位、姿态、材质和景别，`scope` 记区域。

`outcome` 可为 `preferred`、`tie`、`neither` 或 `undecided`。有明确胜者才填 `preferred_variant`。用户原话放 `quote`，助手解释放 `interpretation`，标 `statement_type: assistant_interpretation`。比较本身不改变认可或训练状态。评估检索时固定输入、目标和候选预算，另记错配、遗漏、返修和总耗时。

## 案例与反馈

模板须换成真实文件、哈希、尺寸和证据。`record-case` 每次收一个对象。已有资产 ID、哈希、`source_asset`、`source_group_id` 和版本绑定保持不变。改图另增版本。

```json
{
  "id": "case-001", "source_group_id": "source-001", "split": "unassigned",
  "source_asset": "original", "tags": ["袖口", "手腕"],
  "assets": {
    "original": {"root": "photos", "path": "case-001/original.jpg", "sha256": "<ACTUAL_SHA256>", "size": [3072, 4080]},
    "stage-input": {"root": "work", "path": "case-001/stage-input.png", "sha256": "<ACTUAL_SHA256>", "size": [3072, 4080]},
    "candidate-full": {"root": "work", "path": "case-001/candidate-full.png", "sha256": "<ACTUAL_SHA256>", "size": [3072, 4080]},
    "input-crop": {"root": "work", "path": "case-001/input-crop.png", "sha256": "<ACTUAL_SHA256>", "size": [960, 960],
      "derived_from": {"asset_id": "stage-input", "operations": ["crop"], "mapping": {"crop_xyxy": [900, 1800, 1860, 2760], "output_size": [960, 960]}, "verified": true, "evidence": "<ACTUAL_PREPARATION_REVIEW>"}},
    "target-crop": {"root": "work", "path": "case-001/target-crop.png", "sha256": "<ACTUAL_SHA256>", "size": [960, 960],
      "derived_from": {"asset_id": "candidate-full", "operations": ["crop"], "mapping": {"crop_xyxy": [900, 1800, 1860, 2760], "output_size": [960, 960]}, "verified": true, "evidence": "<ACTUAL_PREPARATION_REVIEW>"}}
  },
  "variants": {
    "v1": {"asset_id": "candidate-full", "acceptance": {"status": "pending", "scope": {"kind": "local", "region_id": "cuff", "bbox_xyxy": [900, 1800, 1860, 2760]}, "feedback_ids": []}}
  },
  "training_pairs": [{
    "id": "pair-001", "status": "pending", "task": "cuff-repair",
    "input_parent_asset": "stage-input", "input_asset": "input-crop", "target_asset": "target-crop", "accepted_variant": "v1",
    "scope": {"kind": "local", "region_id": "cuff", "bbox_xyxy": [900, 1800, 1860, 2760]},
    "instruction": "修复手背与袖口过渡，保留握相机姿态和花边结构。",
    "preserve": ["相机", "握持姿态", "花边"],
    "alignment": {"status": "pending", "method": "prepared_pair", "mapping": {"input_crop_xyxy": [900, 1800, 1860, 2760], "target_crop_xyxy": [900, 1800, 1860, 2760], "output_size": [960, 960]}},
    "color_review": {"status": "pending"}, "review_evidence": ""
  }]
}
```

反馈单独绑定版本、哈希、范围、用户原话、来源与时间。

```json
{
  "id": "feedback-001", "case_id": "case-001", "variant_id": "v1",
  "actor": "user", "decision": "accept", "asset_sha256": "<ACTUAL_CANDIDATE_FULL_SHA256>",
  "scope": {"kind": "local", "region_id": "cuff", "bbox_xyxy": [900, 1800, 1860, 2760]},
  "quote": "<USER_ACTUAL_ACCEPTANCE>", "source": "<THREAD_OR_MESSAGE_REFERENCE>",
  "recorded_at": "<ISO_TIMESTAMP>"
}
```

登记真实 `accept` 后，用 `record-case` 设 `acceptance.status=accepted` 并在 `feedback_ids` 绑定同版、同哈希、同范围事件。局部认可只对局部有效。以后追加的 `revision`、`reject` 或 `withdraw` 若与范围重叠，阻断对应认可和导出，直到绑定新的明确认可。普通再试记 `request`。保存、助手验收和偏好比较均不自动授予或撤销认可。

## 训练配对与导出

有有效认可，再核以下条件，记录 `review_evidence` 后才可标 `ready`。

- `same_canvas` 实看对齐。`prepared_pair` 先备两张独立裁片，分别直接来自实际阶段 `input_parent_asset` 和 `accepted_variant.asset_id`。脚本不代裁。
- `alignment.mapping` 只含 `input_crop_xyxy`、`target_crop_xyxy`、`output_size`，另记 `alignment.evidence`。裁框可不同，原点各在父图左上，右下不含。局部 `scope.bbox_xyxy` 等于目标父图裁框，不能拿整图充当局部。
- 每张 `derived_from` 都要有 `operations`、`verified: true`、`evidence` 和仅含 `crop_xyxy`、`output_size` 的 `mapping`。四个整数界内非空，尺寸两正整数，拒绝布尔值。必含 `crop`，可加 `resize`、`color_convert`，不支持补边、旋转或额外映射。
- 无 `resize` 时尺寸等于裁框。缩放时宽高共用正比例 `s`，满足 `output = floor(crop_length * s + 0.5)`。21×20→10×10 可行，20×20→10×20 会拒绝。`color_review` 记录 `status: verified` 与证据，核 EXIF、方向、ICC 与画质。
- 同原图的所有裁片和版本共用 `source_group_id`，整组只分到 train 或 validation。`context.subject_group_id` 只据用户信息记同人，不替代来源组或证明跨人物隔离。独立验收片不入训练。

`validate` 核文件、映射与资格。`export` 只向新建或空的私有目录写合格配对 `train-pairs.jsonl`、`validation-pairs.jsonl` 和 `export-report.json`。含路径和私人证据。导出不复制图片、不训练。Qwen-Image-2.1、DiffSynth-Studio、LoRA 与 ncnn 兼容性另验。
