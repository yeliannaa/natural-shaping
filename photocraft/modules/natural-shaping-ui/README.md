# Natural Shaping native UI

The [egui crate](src/lib.rs) renders the workbench. The [JSON core](../../natural_shaping/) owns pixels, project versions, validation and delivery. PhotoCraft's `ui-egui/src/natural_shaping.rs` connects the native host. WebAssembly builds omit the feature. See [build and tests](../../BUILD.md).

## Host integration

1. Pass a `HostDocument` snapshot to `Workbench::show` and drain `take_actions()`.
2. For `Checkpoint` export the live canvas, including unsaved changes, to the temporary path without renaming the document. Call `host_finished` with the request after the write completes. `OpenImage` opens an explicit asset in a new tab.
3. Call `shutdown()` on exit. Only the owned core process is terminated.

The worker invokes `natural-shaping-core.exe request` beside the host, with structured arguments and one UTF-8 JSON request and response on stdin/stdout. Operations have bounded output and timeouts. PSD export has a longer timeout and cooperative cancellation for CLI cleanup.

## Panels

| Menu | Responsibility |
| --- | --- |
| [`naturalShaping.quality`](src/quality.rs) | Draw, inspect and restore masks. After plan confirmation run `prepare_patch` → `region_mask` → `plan_preview`. Use “保存到所选局部任务” for existing candidates. [Alignment and edge checks](../../docs/adaptive-patch.md) produce staged versions. |
| [`naturalShaping.retouch`](src/retouch.rs) | Start tone adjustments at neutral or reuse a mask. Select actual source and target points for blemish repair. Adopt a version before preparing repairs on it. |
| [`naturalShaping.geometry`](src/geometry.rs) | Choose face, body or scene scope. Pair native arrows, radius, strength, protection and feather with a named linkage region. Check adjacent clothing, joints, props and floor lines. Review displacement separately from candidate pixels. |
| [Model tasks](src/models.rs) | Configure adapters and poll queues. Recipes carry portable task intent and blend settings. Applying one neither confirms the plan nor starts generation. |

Use native master coordinates throughout. Wheel zoom follows the pointer. Middle-drag pans. Letterbox clicks are ignored. Protection wins regardless of stroke order. A change of master or project clears cached marks, textures and evidence.

## Review

Compare against the parent for this stage or a stable reference for cumulative changes. Stage evidence cannot clear cumulative checks. Default to the after view, switch with “对照看图”. Whole-frame comparison uses 720 physical pixels by default. Detail views use one image pixel per physical pixel with scrolling.

Bind each pair to actual versioned assets. Inspect whole, native and context views, including derived edit regions. Tone-edited portraits need a face region. Scene-only work needs a reason. Record observations and decisions per pair. Failures open version-bound issues. Technical checks, visual findings, acceptance and training permission are independent.

## Automation and settings

`MENU_ITEMS` and `handles` define IDs. Call `authorize_automation` before `invoke` with the host's actual read/write roots. Paths must also stay within the project root. `naturalShaping.execute` accepts typed requests. `naturalShaping.inspect` exposes coordinates, evidence, diagnostics and control rectangles. Only image operations replace review images. Reserve `naturalShaping.configure` for trusted native callers.

Resolve settings via `$NATURAL_SHAPING_CONFIG`, then `$PHOTOCRAFT_CONFIG_DIR`, then `%LOCALAPPDATA%/NaturalShaping`. A missing profile uses generic rules. Automation may read only the enabled profile beneath the host read root. The bridge restricts reference reads to its parent directory and rejects caller-supplied roots before decoding. Keep machine paths, credentials, profiles and assets out of portable recipes.
