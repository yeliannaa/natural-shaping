# PS2020 RetouchRuntime 1.0.7

[ps_retouch_runtime.jsx](../scripts/ps_retouch_runtime.jsx) runs under Photoshop ExtendScript ES3. Use [the production guide](production-retouch.md) for visual decisions.

## Load and execute

Resolve the [skill and authorized job roots](portability.md). Load only the vetted runtime with `$.evalFile(new File(runtimePath))`, pass a plain object to `RetouchRuntime.run(plan)` and never evaluate user text. The caller supplies the exact open document name, source-pixel ROI and a curve chosen for this image.

```javascript
function runPortraitExample(skillRootPath, authorizedJobPath, documentName) {
var skillRoot = new Folder(skillRootPath);
var jobRoot = new Folder(authorizedJobPath);
var runtimeFile = new File(skillRoot.fsName + "/scripts/ps_retouch_runtime.jsx");
if (!runtimeFile.exists || !jobRoot.exists) throw new Error("Resolve existing skill and job roots first");
$.evalFile(runtimeFile);
return RetouchRuntime.run({
    jobId: "portrait_light_01",
    mode: "edit",
    documentName: documentName,
    outputDir: jobRoot.fsName,
    allowlistedOutputDirs: [jobRoot.fsName],
    workingDocumentName: "Portrait_Working",
    operations: [
        { type: "group", name: "Light_01" },
        { type: "curve", name: "Elbow_Light_01", parent: {name: "Light_01"},
          points: [[0,0],[64,70],[128,140],[192,200],[255,255]],
          roi: [500,700,900,1150], feather: 45, opacity: 70 },
        { type: "checks", name: "CHECK_01" },
        { type: "preview", file: "overall.png", maxDimension: 1200 },
        { type: "preview", file: "elbow.png", roi: [450,650,950,1200], maxDimension: 1200 },
        { type: "checkPreview", target: {name: "CHECK_01"}, file: "gray-contrast.png" }
    ]
});
}
```

## Plan and continuation

| Field | Contract |
| --- | --- |
| `jobId` | 1–64 ASCII letters, digits, underscores or hyphens. Start with a letter or digit. Each job gets a new `outputDir/jobId/manifest.json` and artifacts. Existing job or output paths fail. |
| `mode` | `probe` reads session and API state. `edit` duplicates the layered document by default. |
| `documentName` | Exact unique name of an open document. No implicit active-document selection. |
| `outputDir`, `allowlistedOutputDirs` | Explicit absolute paths with an exact authorized root match. Reject traversal and aliases. |
| `workingDocumentName` | Defaults to `RT_<jobId>`. Stays open on success unless `keepWorkingDocument: false`. |
| `reuseWorkingDocument: true` | Continue only a working document with the `__RET_RUNTIME_WORK__` marker. Name it explicitly, assign a fresh job ID and include the original in `protectedOriginalNames`. |
| `operations` | Ordered list. Name new layers uniquely across the document. Refer to existing layers by `{id: 123}` or an exact unique name. |

Failed initial edits close their duplicate. A failed continuation attempts a history rollback. Read `rollback.attempted`, `rollback.succeeded`, `rollback.error` and `cleanupErrors` separately. If rollback fails, stop writes and recover a stable source. Cleanup closes temporary documents and restores active document, units and dialog mode. Inspect the session manually after a crash.

## Operations

| type | Required fields | Optional fields / behavior |
|---|---|---|
| `group` | `name` | `parent`; `mask: white/black/roi`, ROI and feather for roi mask |
| `curve` | `name`, `points: [[x,y],...]` | `parent`, `roi`, `feather`, `opacity`, `channel`; default composite channel and luminosity blending; `blend: normal` explicitly enables color-changing channel corrections |
| `color` | `name`, `rgb: [r,g,b]` | `parent`, ROI/feather/opacity, `clipTo` selector; creates editable solid-color layer in COLOR blend mode, clipped directly above specified donor when supplied |
| `mask` | `target`, `kind: white/black/roi` | ROI/feather; target must not already have a user mask |
| `importMask` | `target`, `path` | Grayscale image matching canvas dimensions exactly; imported through an alpha channel and selection, preserving main RGB channels; refuses an already open input mask or pre-existing target mask |
| `liquifyFace` | `name`, `faceWidth` | Requires loaded native module; only the measured faceWidth control, not a complete face API |
| `liquifyMesh` | `name`, `meshPath` | Requires loaded native module; measured inline `LqMe` v4 format, matching current full-canvas geometry |
| `checks` | `name` | Creates hidden group with gray COLOR layer and contrast curve; caller must keep this group hidden for ordinary preview/final export |
| `preview` | `file` ending `.png` | ROI and `maxDimension` (64–4096; default 1200), never upscales; merged temporary duplicate is cropped/resized/converted to sRGB8 |
| `checkPreview` | `target` check group, `file` | Same preview options; group temporarily shown and restored |
| `export` | `variants` or `psd`/`png` | Native PSD and/or PNG, optional exact integer crop derived from full master |

RGB8 and RGB16 share a 0–255 curve scale. Increase x strictly. Channel IDs are `Cmps`, `Rd  `, `Grn ` and `Bl  `. Feather may reach half the shorter ROI edge. The runtime checks canvas, mode, depth and profile after each operation. Use the listed actions only. Check imported masks against visible hair, lace, props and contact edges.

## Optional native Liquify in 1.0.7

Load [ps_liquify_runtime.jsx](../scripts/ps_liquify_runtime.jsx) **first**. Skip it for jobs without Liquify. `probe` reports loaded interfaces only. Verified `executeAction("LqFy", ...)` paths use `faceMesh` with `faceWidth` or inline v4 `LqMe`. Other facial controls, multiple-face selection and `LqMD` playback remain unverified. A successful call may leave pixels unchanged.

```javascript
function runReviewedGeometry(skillRootPath, jobRootPath, meshFolderPath, documentName, meshPath) {
    $.evalFile(new File(skillRootPath + "/scripts/ps_liquify_runtime.jsx"));
    $.evalFile(new File(skillRootPath + "/scripts/ps_retouch_runtime.jsx"));
    return RetouchRuntime.run({
        jobId: "reviewed_geometry_01", mode: "edit", documentName: documentName,
        outputDir: jobRootPath, allowlistedOutputDirs: [jobRootPath],
        allowlistedInputDirs: [meshFolderPath],
        operations: [{type: "liquifyMesh", name: "Reviewed_Local_Shape", meshPath: meshPath}]
    });
}
```

Supply fresh coordinates and a mesh for the current image. To test face width, substitute `{type: "liquifyFace", name: "Reviewed_Face", faceWidth: amount}`. Measure the actual output. A value of `-0.1` has no fixed percentage interpretation.

| Source | Input | Output and comparison |
| --- | --- | --- |
| `mergedVisible` (default) | Visible root Photoshop Background, Normal, 100% opacity and fill, no masks or effects. Omit `parent` and `target`. Full bounds alone cannot establish opacity. | Topmost root snapshot includes all visible edits. Record dependencies. May set `opacity`, `visible`, `mask` (white, black or roi), `roi: [left,top,right,bottom]` and bounded `feather`. |
| `target` | Identify an ordinary full-canvas pixel layer, Normal, 100%, no masks, effects or clipping. | Copy above donor, hide donor. Visible 100% replacement only, mask omitted or white. Encode local changes in the mesh. To compare, hide result and restore donor visibility. Explicit `parent` changes the compositing context and needs separate checks. |

Filtering runs over the whole canvas with no selection. ROI masking comes afterward. Measure actual support and protection at final opacity, especially beyond feathered edges.

### Mesh validation

- Provide an absolute local `.msh` inside the job directory or an existing `allowlistedInputDirs` root. Limit 128 MiB. Reject traversal, aliases, UNC/URI paths, unknown headers, canvas mismatch, bad row runs, non-finite floats and trailers.
- The measured v4 path requires both canvas dimensions divisible by four. Keep the master size. Use another verified technique if needed.
- [build_liquify_mesh.py](../scripts/build_liquify_mesh.py) uses the Python standard library. `--spec` JSON takes `width`, `height`, reviewed `regions` with `center`, `radius` and `sample_offset_pixels`, plus optional `protected_rois` and `source_sha256`. Point `--output` to a new job file. The JSON sidecar hash requires caller verification.
- Review landmarks manually. The grid spacing is four source pixels. Inverse sampling moves the visible feature opposite the offset. The builder checks the Jacobian at all four cell corners after float32 quantization. Still inspect actual movement, anatomy and edges.
- Check `manifest.nativeLiquify` for parameters, mesh, dependencies, masks, timing and outcome. `commandExecuted` and `complete` still require pixel checks (`pixelEffectUnverified`). Match [validation evidence](../assets/evidence/native-liquify-validation.json) to host and script hashes. Retest changed deployments on a reversible synthetic document with zero and nonzero controls, depth, profile, layers and rollback. Fall back to a verified route if needed.

## Final export example

Continue the reviewed master. Supply the working and original names and replace the sample crop.

```javascript
function exportPortraitExample(authorizedJobPath, workingName, originalName) {
var jobRoot = new Folder(authorizedJobPath);
if (!jobRoot.exists) throw new Error("Resolve the existing authorized job root first");
return RetouchRuntime.run({
    jobId: "portrait_final_02", mode: "edit",
    documentName: workingName, reuseWorkingDocument: true,
    protectedOriginalNames: [originalName],
    outputDir: jobRoot.fsName,
    allowlistedOutputDirs: [jobRoot.fsName],
    operations: [{type: "export", variants: [
        {name: "full", psd: "full.psd", png: "full.png"},
        {name: "medium", crop: [200,100,2200,2600], psd: "medium.psd", png: "medium.png"}
    ]}]
});
}
```

Hide all check groups, including manually renamed ones. `checkPreview` restores the previous visibility. PSD keeps layers even after integer-pixel cropping and requests embedded profiles and alpha channels. `PNGSaveOptions` uses a merged duplicate at the existing profile, depth and scale. Use the sRGB8 preview for review only. Reopen exports and verify crop pixels, depth and ICC. Use the [container compressor](native-file-checks.md) separately after verification.

## Timing, completion and limits

Read the manifest’s per-operation timings, assets, total elapsed time and terminal state. After a timeout inspect progress before retrying. A failed job may leave partial files. Deliver only after `complete` and visual acceptance.

Earlier Photoshop 21.2.9 tests of 1.0.6 covered ROI curves, color, hidden check groups, native export, exact crop, P3 mask import and continuation rollback. For white and black group masks the runtime uses full selection and `revealSelection`, then fills black on the mask channel if needed. Direct `hideAll` failed in that session. Recheck changed environments.
