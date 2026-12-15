# Photoshop production

Use this guide for a Photoshop master or a hybrid finish. Follow [the confirmed scope](../SKILL.md), including composition review for new photos and full reworks. Continue an authorized Photoshop or editable-PSD route through the verified MCP/ExtendScript connection. JSX works without a UXP panel. Keep the original file and an untouched source layer. Get separate scope for another subject, unrelated changes or overwriting an original.

## Choose the smallest change that solves the visible problem

First check [framing, perspective, pose and occlusion](composition-and-capture.md). Map each visible problem to a cause, region, protected anchors, operation and acceptance check.

| Symptom | Try first | Inspect |
| --- | --- | --- |
| Dark elbow, hard nose shadow | Local curves or dodge and burn | Joint volume, folds, nostril edge and surrounding skin |
| Magenta spill or gray hair | Color correction by material, retaining luminance | Actual light source, face, neck, arms and costume |
| Broken contour or requested reshaping | Reversible displacement on visible pixels | Jaw through collar, shoulder through wrist, hips through foot. Preserve seams, joints, hand and prop |
| Cut hair, halo, detached edge | Toggle suspect layers and repair the responsible mask | Entire edge, both endpoints and receiving surface |
| Foreground hiding anatomy | Test framing first, then a compatible real frame or authorized reconstruction | Pose, direction, lighting and newly inferred area |

Set the light and background balance early. Keep color, geometry, reconstructed pixels and contact light on separate layers. Checkpoint stable stages. Rebuild any merged blur, tone or geometry layer that captured a corrected donor or mask. Hiding an earlier layer leaves the pixels baked into later snapshots.

### Native geometry and optional body reference

For RetouchRuntime **1.0.7**, load [ps_liquify_runtime.jsx](../scripts/ps_liquify_runtime.jsx) before [ps_retouch_runtime.jsx](../scripts/ps_retouch_runtime.jsx). See the [API](ps-runtime.md) and [Photoshop 21.2.9 validation](../assets/evidence/native-liquify-validation.json).

- `liquifyFace` exposes only `faceWidth`. `liquifyMesh` accepts embedded v4 `LqMe` with the correct canvas dimensions. Reject `LqMD` and v3. Rebuild [custom meshes](../scripts/build_liquify_mesh.py) from this image’s contour and protection.
- `source: "mergedVisible"` creates a topmost root snapshot, including visible earlier edits. Omit `parent`. Require a visible root Photoshop Background at 100% opacity and fill, Normal blend, no masks or effects. Layer bounds alone cannot establish opacity. Liquify runs across the canvas. The ROI mask applies afterward, so check changes beyond feathered edges.
- `source: "target"` copies and hides the donor. Allow only omitted or `white` mask, 100 opacity and true visibility. The copy sits immediately above its donor unless you explicitly change the parent. For comparison hide the copy, restore the donor’s original visibility, then restore the edited state. Bind actual source hashes separately from the layer manifest.
- Optional [body reference](../scripts/build_body_reference.py) takes a local `--model-path`. Missing model, dependencies or detection means manual placement. Check sitting and occluded joints against the photo. Define anchors and protective masks yourself. [Limits](shape-and-pose.md#可选身体参考只辅助定位)
- When code or environment changes, run a reversible synthetic test including zero values. Reuse that result for the same environment. On each photo inspect actual displacement, direction, protection, continuity and texture. File success and a nonfolding mesh still require [visual review](quality-review.md#三道采用与交付门槛).

## Occlusion and compositing

1. Preserve framing elements when they support the pose. Protect the face, fingers, grip, costume marks and footwear. Label inferred details. [Choose which candidate regions to use](cos-retouch-engines.md#候选如何采用).
2. Place the donor from the [crop, scale and padding](cos-retouch-engines.md#局部输入与原生映射). Check separated anchors. Include the occluder’s blurred or translucent footprint and inspect the mask. For an optional [subject matte](../scripts/build_subject_mask.py), check the [environment](mask-tools.md), dimensions and edges. Keep the original RGB.
3. Trace floor and grid lines across the join, checking both ends, direction, spacing and perspective. Avoid stretching a narrow strip across multiple lines. Match texture scale, focus, rim color, contact shadows and reflections to the scene.
4. Review the donor and reopen the actual export. If a patch fails, return to the last stable master and follow the retry limits in the main skill.

## Review and delivery

| Scope | Fit to screen | At native size |
| --- | --- | --- |
| Tone | Face, neck and costume harmony | Neighboring skin, makeup and midtones. Toggle a temporary grayscale check if useful |
| Shape or edge | Whole silhouette and pose | Joints, crease direction, hair ends, seams, material and both sides of the transition |
| Reconstruction | Resolve framing, perspective, anatomy and light before polishing | Scan the full perimeter, contacts and every new surface for repeated texture, smear and inconsistent reflections |

Only claim zero change outside a region after comparing its entire complement. Otherwise name the sampled rectangles.

## 生成候选的PS等比放大

交付确需更大尺寸时，保留候选，在独立副本试 PS「保留细节 2.0」。原机 21.2.9 可用，新环境须先核对。RetouchRuntime 无 `upscale` 操作。

Action Manager 的 `ImgS` 只设 `Hght` 或 `Wdth` 之一（`#Pxl`），`CnsP=true`，`Intr/Intp=deepUpscale`。按材质调降噪。不可用时换已验证的等比缩放方法并记录。核对输入与输出尺寸、ICC、位深，检查眼唇、发丝和饰边。只用可靠映射补细节，避免覆盖已成立的妆造。放大不会恢复缺失的原生纹理。

## Execution and verification

- Serialize Photoshop writes, including saves and previews. Independent reads can overlap. Use short stages with unique layer names. After timeout, check completion records, layers and actual files before retrying. Verify rollback results. If rollback failed, stop writes until a stable state is available.
- Review changed regions with a lightweight whole view. Derive approved crops once from the stable master. Record crop rectangles, placement and intentional exceptions. Save the editable PSD and requested raster files. Make a separate sRGB sharing copy when needed.
- Confirm dimensions, bit depth and embedded profile on disk. Report missing ICC. For [lossless PNG checks](native-file-checks.md), verify decoded pixels and profile before and after recompression. Preserve the layered master.
- Log visible improvements, uncertain areas, failed attempts, repairs, checks and destinations. Compare routes on the same input and acceptance criteria. Include analysis, model loading, mask work, alignment, review, repairs and saves. Separate time waiting for the user.
