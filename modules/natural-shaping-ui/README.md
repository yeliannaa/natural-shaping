# Natural Shaping native UI

This crate contains the native egui workbench and has no PhotoCraft engine or document
dependency. It can be reused by another compatible native host. The JSON project core
owns all project rules, validation, candidate mapping and delivery.

## Host boundary

- Provide a `HostDocument` snapshot when rendering `Workbench::show`.
- Drain `take_actions()` after rendering. `Checkpoint` means export the **live** canvas,
  including unsaved changes, to the requested temporary path without renaming the host
  document. Call `host_finished` with the returned request only after the file is complete.
- `OpenImage` opens an explicit project asset in a new host tab.
- Call `shutdown()` before host exit to terminate an outstanding owned core process.
- The UI never calls PhotoCraft engine internals or scans personal aesthetic archives.
  Explicit configured profile reads and pixel operations are delegated to the JSON core;
  model services remain owned by their independent adapters.

`MENU_ITEMS` and `handles` expose stable menu ids. Programmatic equivalents are
`naturalShaping.execute` and `naturalShaping.inspect` within the configured project
root and the host's explicit automation read/write roots. `naturalShaping.configure`
is limited to trusted native callers; token-scoped automation cannot reconfigure executables.
Native menu/forms and external skill requests use the same JSON operations.

For token-scoped host automation, call `authorize_automation` before `invoke`, passing
the host's actual read/write roots. Automation cannot change executable settings;
project/file paths must stay inside both those roots and the configured project root.
The PhotoCraft bridge derives its roots from the explicit launch flags. Native user
forms remain available through their normal file/folder dialogs.

## Runtime

Default executable: `natural-shaping-core.exe` beside the host executable, arguments
`["request"]`. Requests go through stdin as UTF-8 JSON; stdout must contain one JSON
response. Arguments are structured and no shell is used. Work happens on a worker thread.
Core output is bounded and operations have a timeout; exporting gets a longer timeout.
PSD export uses a cooperative cancellation sentinel so its owned CLI process can be
stopped and temporary output cleaned before a forced timeout fallback.

Version comparisons retain source pixels for detail inspection and fit the complete
photos into the window at default zoom. The default 720-pixel display limit accounts
for monitor DPI. A selected version never reuses another version's cached preview.

Settings are stored at `$NATURAL_SHAPING_CONFIG`, otherwise below
`$PHOTOCRAFT_CONFIG_DIR`, otherwise `%LOCALAPPDATA%/NaturalShaping`.
The settings file contains executable/project paths, preview preferences and an optional
local aesthetic-profile pointer. Personal preferences and reference images are not bundled.

The narrow host bridge lives in PhotoCraft's `ui-egui/src/natural_shaping.rs`; engine
pixel algorithms and normal document saving are unchanged. The `natural-shaping` feature
and all host hooks are omitted on WebAssembly.

## Quality and local repair

`quality.rs` adds `naturalShaping.quality` without another host hook or image-editing
dependency. Rectangles, ellipses, polygons and brush marks use native master coordinates;
letterboxing, zoom and pan share the same screen-to-source transform. Protection has
priority over edits in the core, independent of drawing order. Middle-button dragging
pans, the wheel zooms around the pointer, and a brush click creates a single-point stroke.

The draft plan preview accepts the marks before any job is prepared. After explicit plan
confirmation, saving regions runs `prepare_patch` → `region_mask` → `plan_preview` through
the existing asynchronous transport. Existing job candidates can reuse a newly drawn
mask through “保存到所选局部任务”. Saved masks can be restored from the project's quality
records. Switching project or master clears cached scope, geometry, fitting and evidence.

Candidate translation/scale and bounded edge tone matching create staged versions only.
The workbench displays the precise inner-boundary pixel difference and keeps diagnostic
JSON behind a collapsed detail panel. Full-frame and native-detail before/after views are
limited to the configured display height; this display limit never resamples project
assets. Version changes invalidate old comparison evidence.

Local issues carry version, rectangle, notes and report evidence. Preparing repair on
another staged version requires adopting that version first. Resolving an issue uses the
core's repaired-version/evidence checks rather than a cosmetic checkbox. Basic natural,
high-P, hair and floor recipes are portable JSON task intent and bounded blend settings;
they cannot set model executables, credentials or machine paths. Applying a recipe never
confirms a plan or submits generation. The prompt can be copied into model tasks.

All quality operations also use `naturalShaping.execute`; `naturalShaping.inspect` exposes
scope, marks, previews and control rectangles for native acceptance tests. The automation
allowlist requires both the configured project root and actual host read/write roots.
Model panel configuration, task state and background polling remain separately owned.

## Finishing and version-bound inspection

`retouch.rs` adds `naturalShaping.retouch` without another PhotoCraft document or engine
dependency. The finishing form starts with neutral exposure, shadows, highlights, contrast,
warmth, tint and saturation. It can reuse a saved responsibility/protection mask. Local
blemish repair picks a real source point and target point on the current master using the
same native-coordinate transform that draws the complete image. Its bounded radius,
feather, opacity and optional color match preserve texture. Both operations stage new
versions; adopting a candidate is a separate explicit action.

The default comparison shows the after image, with a single “对照看图” button switching
before/after in the same frame. Whole-image review is 720 physical pixels high. Native
inspection crops use one image pixel per physical screen pixel and both-axis scrolling.
Overlay and difference views are explicit secondary choices. The source editor fits the
space remaining below the form instead of extending beyond the window.

Inspection combines a natural/high-P direction, translated tags and named native-coordinate
regions. Each immutable pack binds actual before/after image assets to the exact target
and reference versions. The default reference is the parent version; any source/version
can be selected for cumulative-change review. A tone-edited portrait needs a face region;
scene-only work can provide a concrete nonportrait reason. Operation-derived edit regions
also have to be inspected. No checkbox, score, or image metric marks an image acceptable.

The reviewer switches before/after evidence, explicitly confirms having inspected each
evidence pair, and records a concrete observation with a decision. Required whole/native/
context coverage is enforced by the core. Recorded states are restored from observations;
failed observations create version-bound repair issues. Project or master changes clear
cached points, regions, private images, errors and reports. Technical, visual, user and
training decisions remain separate.

An optional profile is selected and enabled in native settings. A missing profile uses
generic rules; a present profile contributes a bounded local context, never automatic
acceptance. Native configured profiles may use their explicit trusted local references.
Automation can use only the exact enabled profile under the host's read root; the bridge
injects its containing directory as the narrower reference-read root. Caller-supplied
reference-read roots are rejected. Automation references outside that directory fail
before decoding. Profiles, test images, model data and personal project outputs stay
outside the software bundle and portable presets.

All finishing/inspection requests use the existing asynchronous core transport and are
also available through structured JSON. `naturalShaping.inspect` exposes the retouch panel,
actual source/target coordinates, evidence identities and real control rectangles for
installed application tests. Only typed image-producing operations load raster assets;
an export or PSD path cannot overwrite the review images.

## Controllable geometry

`geometry.rs` adds `naturalShaping.geometry` through the same independent workbench.
Native source/target clicks and editable coordinates create labeled displacement arrows.
Their radius, shared strength, optional project-bound protection mask and feather are
explicit. The source editor uses the native current-master coordinates, draws support
circles/arrows, fits the remaining window and ignores clicks in letterboxing. Controls
can be removed or reset without mutating image assets. No face/body detector, automatic
beauty score or model call is implied.

Every preview specifies a face/body/scene scope and a corresponding named linkage region.
Additional drawn regions identify adjacent costume, joints, prop axes and floor lines to
inspect. The core checks interpolation bounds and sampling protection, creates an immutable
candidate and returns before/after evidence plus a separate displacement illustration.
The after view is the default; one button switches between before and after in the same
720-physical-pixel frame. Alpha overlay is optional. Adoption remains explicit and changing
the project or master clears old controls, masks, textures and evidence.

Geometry acceptance in the finishing/inspection tab distinguishes this-stage evidence
from cumulative comparison against the stable reference. A stage-only set cannot clear
a stable-reference check. These are actual visual observations with notes and scoped
assets, separate from the core's topology/pixel bounds. The bridge only accepts typed
geometry operations inside the configured project and host read/write roots; no external
image or executable path is introduced. `naturalShaping.inspect` includes native arrows,
linkage regions, candidate identity, diagnostics and actual UI control rectangles for
installed application acceptance tests.
