//! Source-coordinate responsibility masks, controlled patch fitting and local review.
//! All image writes, mask rasterization and project rules remain in the JSON core.
use super::{PreviewPixels, s};
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

// These only populate editable controls. They never change a mask or render a version.
#[derive(Clone, Copy)]
struct PatchStart {
    label: &'static str,
    kind: &'static str,
    feather: f32,
    opacity: f32,
    needs_source: bool,
}

const PATCH_STARTS: &[PatchStart] = &[
    PatchStart { label: "平底去点", kind: "strand", feather: 1., opacity: 1., needs_source: false },
    PatchStart { label: "淡化交叉亮丝", kind: "fine_light", feather: 1., opacity: 1., needs_source: false },
    PatchStart { label: "压刺绣碎亮点", kind: "fine_light", feather: 1., opacity: 0.5, needs_source: false },
    PatchStart { label: "保织纹调光", kind: "relight", feather: 2., opacity: 1., needs_source: true },
    PatchStart { label: "薄纱保纹提亮", kind: "sheer", feather: 5., opacity: 1., needs_source: true },
    PatchStart { label: "织物补光（试验）", kind: "fabric_light", feather: 5., opacity: 1., needs_source: true },
    PatchStart { label: "原位恢复署名", kind: "lettering", feather: 1., opacity: 1., needs_source: true },
    PatchStart { label: "反光微调色", kind: "chroma", feather: 2., opacity: 0.5, needs_source: true },
];

const DRAFT_PREVIEW_WARNING: &str = "草稿叠图显示自画标记及可能的默认责任区，可能未显示任务强制保护或可编辑范围限制；另存为新蒙版后，请在该已保存蒙版原尺寸检查。";

fn draft_canvas_height(height: u32, pixels_per_point: f32, remaining: f32, editing_protection: bool) -> f32 {
    let ordinary = (height.clamp(240, 1000) as f32 / pixels_per_point.max(0.5))
        .min(remaining.max(120.0)).min(400.0);
    if editing_protection { ordinary.max(400.0) } else { ordinary }
}

fn comparison_provenance(reference: &str, target: &str) -> Option<(String, bool)> {
    if reference.is_empty() || target.is_empty() {
        return None;
    }
    Some((format!("参照版本：{reference}；待验收版本：{target}"), reference == target))
}
use sha2::{Digest, Sha256};

// A v1 status can legitimately omit both treatment collections, but that is
// indistinguishable from a truncated response. The core's status normalizes
// verified legacy-empty projects; the UI never guesses from missing arrays.
pub(crate) fn same_project_path(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {return false;}
    if a == b {return true;}
    match (std::fs::canonicalize(a),std::fs::canonicalize(b)) {
        (Ok(a),Ok(b)) => a == b,
        _ => false,
    }
}
pub(crate) fn plan_authority(status: &Value, project: &str, base: &str, source_sha: &str) -> Option<Value> {
    if status["schema_version"].as_u64() != Some(1)
        || status["plan_authority_complete"] != true
        || !same_project_path(s(status,"project_path"),project)
        || s(status,"project_id").is_empty() || s(status,"current_version") != base
        || base.is_empty() || source_sha.len()!=64 {
        return None;
    }
    let versions=status["versions"].as_array()?;
    let plans=status["plans"].as_array()?;
    let treatments=status["treatments"].as_array()?;
    let confirmations=status["treatment_confirmations"].as_array()?;
    let current=versions.iter().find(|v|s(v,"id")==base)?;
    if s(&current["image"],"sha256") != source_sha {return None;}
    let mut lineage=Vec::new();let mut id=base;
    while !id.is_empty() {
        if lineage.contains(&id) {return None;}
        lineage.push(id);
        let version=versions.iter().find(|v|s(v,"id")==id)?;
        id=s(version,"parent_id");
    }
    let applicable:Vec<&Value>=treatments.iter().filter(|t|lineage.contains(&s(t,"source_version"))).collect();
    let plan=plans.iter().rev().find(|p|s(p,"state")=="confirmed" && lineage.contains(&s(p,"base_version")));
    let valid_confirmation=|t:&&Value| confirmations.iter().any(|c| {
        !s(t,"id").is_empty() && !s(t,"content_sha256").is_empty()
            && !s(t,"source_sha256").is_empty() && s(c,"treatment_id")==s(t,"id")
            && s(c,"treatment_sha256")==s(t,"content_sha256") && s(c,"plan_id")==s(t,"plan_id")
            && s(c,"source_version")==s(t,"source_version") && s(c,"source_sha256")==s(t,"source_sha256")
    });
    if applicable.last().is_some_and(|t|!valid_confirmation(t)) {return None;}
    let treatment=plan.and_then(|p|applicable.iter().rev().find(|t|s(t,"plan_id")==s(p,"id")).copied());
    if treatment.is_some_and(|t|!valid_confirmation(&t)) {return None;}
    // Hash the complete authority-bearing collections as well as identifying
    // the active records; edits to earlier records also invalidate the image.
    let authority=json!({"plans":plans,"treatments":treatments,"confirmations":confirmations});
    let bytes=serde_json::to_vec(&authority).ok()?;
    Some(json!({"source_sha256":source_sha,"plan_id":plan.map(|p|s(p,"id")),
        "plan_hash":plan.map(|p|format!("{:x}",Sha256::digest(serde_json::to_vec(p).unwrap_or_default()))),
        "treatment_id":treatment.map(|t|s(t,"id")),"treatment_hash":treatment.map(|t|s(t,"content_sha256")),
        "authority_hash":format!("{:x}",Sha256::digest(bytes))}))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Rect,
    Ellipse,
    Polygon,
    Brush,
    Pan,
    Issue,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    #[default]
    Target,
    Protect,
}
impl Mode {
    fn color(self) -> Color32 {
        match self {
            Self::Target => Color32::from_rgb(65, 200, 250),
            Self::Protect => Color32::from_rgb(250, 150, 70),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Region {
    mode: Mode,
    shape: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    rect: Option<[i32; 4]>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    points: Vec<[f32; 2]>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Brush {
    mode: Mode,
    points: Vec<[f32; 2]>,
    radius: f32,
}

/// The list and the on-photo badge use this same source-order identifier.
fn protection_rect_label(index: usize, region: &Region) -> Option<String> {
    if region.mode == Mode::Protect && region.shape == "rect" && region.rect.is_some() {
        Some(format!("保护框 {}", index + 1))
    } else { None }
}

/// One transform is shared by drawing, hit tests, overlays and native-coordinate output.
#[derive(Clone, Copy)]
pub(super) struct CanvasTransform {
    pub(super) image: [f32; 2],
    pub(super) viewport: Rect,
    pub(super) zoom: f32,
    pub(super) pan: Vec2,
}
fn locator_size_matches(native: [u32; 2], width: usize, height: usize) -> bool {
    if width == 0
        || height == 0
        || width > 2048
        || height > 2048
        || width > native[0] as usize
        || height > native[1] as usize
    {
        return false;
    }
    let longest = native[0].max(native[1]) as usize;
    if longest <= 2048 {
        return [width, height] == [native[0] as usize, native[1] as usize];
    }
    let actual_long = if native[0] >= native[1] {
        width
    } else {
        height
    };
    if actual_long != 2048 {
        return false;
    }
    // Pillow rounds the shorter side to an integer, with a minimum of 1.
    let lhs = (width as u64) * u64::from(native[1]);
    let rhs = (height as u64) * u64::from(native[0]);
    lhs.abs_diff(rhs) <= u64::from(native[0].max(native[1]))
}
impl CanvasTransform {
    fn fit(self) -> f32 {
        (self.viewport.width() / self.image[0])
            .min(self.viewport.height() / self.image[1])
            .max(0.0001)
    }
    fn scale(self) -> f32 {
        self.fit() * self.zoom
    }
    pub(super) fn image_rect(self) -> Rect {
        Rect::from_center_size(
            self.viewport.center() + self.pan,
            vec2(self.image[0], self.image[1]) * self.scale(),
        )
    }
    fn screen(self, p: [f32; 2]) -> Pos2 {
        self.image_rect().min + vec2(p[0], p[1]) * self.scale()
    }
    fn native(self, p: Pos2) -> Option<[f32; 2]> {
        if !self.viewport.contains(p) || !self.image_rect().contains(p) {
            return None;
        }
        Some(self.native_clamped(p))
    }
    fn native_clamped(self, p: Pos2) -> [f32; 2] {
        let q = (p - self.image_rect().min) / self.scale();
        [
            q.x.clamp(0.0, (self.image[0] - 1.0).max(0.0)),
            q.y.clamp(0.0, (self.image[1] - 1.0).max(0.0)),
        ]
    }
    fn native_boundary_clamped(self, p: Pos2) -> [f32; 2] {
        let q = (p - self.image_rect().min) / self.scale();
        [q.x.clamp(0.0, self.image[0]), q.y.clamp(0.0, self.image[1])]
    }
    fn native_rect(self, r: [i32; 4]) -> Rect {
        Rect::from_min_size(
            self.screen([r[0] as f32, r[1] as f32]),
            vec2(r[2] as f32, r[3] as f32) * self.scale(),
        )
    }
}

fn bounded_rect(a: [f32; 2], b: [f32; 2], size: [u32; 2]) -> [i32; 4] {
    let x = a[0]
        .min(b[0])
        .floor()
        .clamp(0.0, size[0].saturating_sub(1) as f32) as i32;
    let y = a[1]
        .min(b[1])
        .floor()
        .clamp(0.0, size[1].saturating_sub(1) as f32) as i32;
    let right = a[0].max(b[0]).ceil().clamp((x + 1) as f32, size[0] as f32) as i32;
    let bottom = a[1].max(b[1]).ceil().clamp((y + 1) as f32, size[1] as f32) as i32;
    [x, y, right - x, bottom - y]
}

#[derive(Clone)]
struct PersonalPresetDraft {
    id: String,
    label: String,
    recipe: Value,
}

struct PatchProbe {
    request: Value,
    structure: Vec<Value>,
    hash: String,
    areas: Vec<Value>,
    images: [TextureHandle; 2],
    crop: [u32; 4],
    whole: bool,
}

impl PatchProbe {
    fn read(q:Value, r:&Value, panel:&QualityPanel, ctx:&egui::Context)->Option<Self> {
        use base64::Engine;
        let n=super::patch_binding::normalized(&q)?;
        let p=&r["parameters"];
        if q.get("review_goal") != r.get("review_goal") {return None;}
        if q.get("review_tracks")!=r.get("review_tracks")
            || q.get("registered_review")!=r.get("registered_review") {return None;}
        let structure = if let Some(tracks) = q.get("review_tracks") {
            let reports = r["structure"]["tracks"].as_array()?;
            if reports.len()!=tracks.as_array()?.len()
                || r["structure"]["compared_reference"]!=q["registered_review"]
                || reports.iter().any(|a| !a["warnings"].is_array()) {return None;}
            reports.clone()
        } else {Vec::new()};
        if panel.source_sha256.is_empty() || s(r,"base_sha256")!=panel.source_sha256
            || s(r,"base_version")!=panel.base || s(r,"job_id")!=panel.job_id
            || r["mask_id"]!=q["mask_id"] || r.get("candidate_id")!=q.get("candidate_id")
            || r["staged"]!=false || r["outside_mask_rgba_exact"]!=true
            || r["review_required"]!=true {return None;}
        for key in ["alignment","tone","adaptive","feather","opacity","mask_id","repair_kind","sample_offset","detail_mode","repair_cores"] {
            if n.get(key)!=p.get(key) {return None;}
        }
        let crop:[u32;4]=serde_json::from_value(r["crop"].clone()).ok()?;
        let [x,y,w,h]=crop;
        if !(1..=224).contains(&w) || !(1..=224).contains(&h)
            || x.checked_add(w)?>panel.dimensions[0] || y.checked_add(h)?>panel.dimensions[1] {return None;}
        let areas=r["areas"].as_array()?;
        if areas.is_empty() || areas.len()>33 {return None;}
        let load=|key:&str|->Option<TextureHandle>{
            let data=r[key].as_str()?;
            if data.len()>270000{return None;}
            let rgba=base64::engine::general_purpose::STANDARD.decode(data).ok()?;
            if rgba.len()!=(4*w*h) as usize{return None;}
            let im=egui::ColorImage::from_rgba_unmultiplied([w as usize,h as usize],&rgba);
            Some(ctx.load_texture(format!("probe-{key}"),im,egui::TextureOptions::NEAREST))
        };
        Some(Self{request:q,hash:panel.source_sha256.clone(),areas:areas.clone(),structure,
            images:[load("before")?,load("after")?],crop,whole:r["all_in_crop"].as_bool()?})
    }
    fn show(&self,ui:&mut egui::Ui)->Option<&'static str>{
        let [x,y,w,h]=self.crop;
        ui.small(format!("左侧为底图，右侧为试算。原图坐标 ({x}, {y})，{w} × {h} 像素。"));
        let scale=((ui.available_width()-ui.spacing().item_spacing.x).max(2.)/(2.*w as f32)).min(2.);
        ui.horizontal(|ui|{
            for tx in &self.images {ui.image((tx.id(),vec2(w as f32*scale,h as f32*scale)));}
        });
        let incomplete = !self.whole || self.areas.iter().any(|a| {
            a["warnings"].as_array().is_none_or(|warnings| {
                warnings.iter().any(|w| s(w, "code") == "unmeasured")
            })
        });
        if incomplete {
            ui.label("自动检查未覆盖全部区域。请分块复查其余位置和两端。");
        }
        let mut notes=0;
        let mut suggestion=None;
        for track in &self.structure {
            for warning in track["warnings"].as_array().into_iter().flatten() {
                notes+=1;
                if notes<=5 {ui.label(s(warning,"note"));}
            }
        }
        if !self.structure.is_empty() && self.request["registered_review"]!=true {
            ui.small("已核对标记的覆盖情况。未做同位参考比较，仍需目视检查亮带和纹样。");
        }
        for a in &self.areas {
            for warning in a["warnings"].as_array().into_iter().flatten(){
                notes+=1;
                if notes <= 5
                    && let Some(xy) = a["inspect_xy"].as_array().or_else(|| a["rect"].as_array())
                    && xy.len() >= 2
                {
                    ui.label(format!("({}, {}) {}", xy[0], xy[1], s(warning, "note")));
                }
            }
            if self.areas.len()==1 {
                suggestion=match (s(&self.request,"repair_kind"),s(a,"suggested_kind")) {
                    ("strand","fine_light")=>Some(("fine_light","改为淡化交叉亮丝")),
                    ("gloss","relight")=>Some(("relight","改为保纹理调光")),
                    _=>None,
                };
            }
        }
        if notes>5 {ui.label(format!("另有 {} 条提示，建议分块复查。",notes-5));}
        if notes == 0 && !incomplete {
            ui.small("本次局部检查未发现异常。请目视复核原有细节和连接后再采用。");
        }
        if notes > 0 && self.request["opacity"].as_f64().is_some_and(|v| v > 0.5)
            && self.areas.iter().any(|a| a["warnings"].as_array().is_some_and(|items|
                items.iter().any(|item| matches!(s(item, "code"), "chroma_spike" | "highlight_drop" | "flat_detail" | "tint_reversal")))) {
            ui.small("先核对指示位置。确有色块或发乌时，保留选区，将强度降至 50% 再试算。");
        }
        match s(&self.request, "repair_kind") {
            "chroma" => { ui.small("核对最亮处和暗部的交界。出现孤立蓝斑或色块时减小强度。"); }
            "gloss" | "relight" => { ui.small("沿反光横向看一遍。网孔、皮纹需连续，亮带两端不能突然断开。"); }
            "sheer" => { ui.small("对照亮带起止点和下方织纹。检查高光是否覆盖褶面，纱孔与接缝有无变化。"); }
            "fabric_light" => { ui.small("检查亮带两端和透明叠层。若接缝发白，降低强度或退回薄纱模式。"); }
            "lettering" => { ui.small("逐字核对来源、字心和边界。无提示仍需检查字符。"); }
            "fine_light" => { ui.small("对照相邻未选中的亮线。小段明显发乌时先降低强度。"); }
            _ => {}
        }
        suggestion.and_then(|(kind,label)| ui.button(label).clicked().then_some(kind))
    }
}

pub struct QualityPanel {
    review_goal: &'static str,
    review_tracks: Vec<(&'static str,Vec<[u32;2]>)>,
    registered_candidate: Option<String>,
    coverage: Option<(Value, Option<Vec<String>>)>,
    selection_pending: Option<(Value,Value)>,
    probe_pending: Option<Value>,
    probe: Option<PatchProbe>,
    project: String,
    base: String,
    dimensions: [u32; 2],
    base_texture: Option<TextureHandle>,
    locator_texture: Option<TextureHandle>,
    last_regular_texture: Option<egui::TextureId>,
    stale_regular_textures: std::collections::HashSet<egui::TextureId>,
    source_sha256: String,
    source_is_locator: bool,
    source_assumed_srgb: bool,
    mask_inspect: super::mask_inspect::MaskInspectPanel,
    mask_refine: super::mask_refine::Refinement,
    refine_reinspect: bool,
    state: Value,
    response: Value,
    pub message: String,
    pub error: bool,
    tool: Tool,
    mode: Mode,
    brush_radius: f32,
    regions: Vec<Region>,
    strokes: Vec<Brush>,
    mark_history: Vec<bool>,
    protection_undo: Vec<super::protection_rect::Edit>,
    protection_redo: Vec<super::protection_rect::Edit>,
    /// Index of an explicitly added example; never eligible for saving until
    /// the user has reviewed the location on this specific source image.
    pending_protection_example: Option<usize>,
    example_protection_indices: Vec<usize>,
    confirmed_example_draft: Option<Value>,
    polygon: Vec<[f32; 2]>,
    drawing_start: Option<[f32; 2]>,
    drawing_end: Option<[f32; 2]>,
    pending_start: Option<[f32; 2]>,
    gesture: Option<(Tool, Mode)>,
    active_stroke: Option<Brush>,
    zoom: f32,
    pan: Vec2,
    canvas_rect: Option<[f32; 4]>,
    source_viewport_height: f32,
    source_content_top: f32,
    job_id: String,
    mask_id: String,
    mask_dirty: bool,
    saved_snapshot: bool,
    padding: [u32; 4],
    long_edge: u32,
    selected_candidate: String,
    alignment: [f32; 3],
    feather: f32,
    opacity: f32,
    tone_enabled: bool,
    adaptive_patch: bool,
    detail_mode: bool,
    repair_kind: &'static str,
    sample_offset: [i32; 2],
    repair_cores: String,
    keep_patch_color: bool,
    tone_strength: f32,
    tone_max_shift: f32,
    pipeline: String,
    followup: Option<Value>,
    assets: Vec<(String, String, TextureHandle)>,
    plan_epoch: u64,
    plan_pending: Option<(u64, Value)>,
    plan_binding: Option<Value>,
    plan_authority: Option<Value>,
    preview_version: String,
    report_id: String,
    report_version: String,
    report_reference: String,
    crop_index: usize,
    detail: bool,
    compare_mode: String,
    compare_show_before: bool,
    blend: f32,
    issue_rect: [i32; 4],
    issue_rect_active: bool,
    issue_label: String,
    issue_notes: String,
    selected_issue: String,
    preset_id: String,
    preset_label: String,
    preset_prompt: String,
    preset_protect: String,
    preset_risks: String,
    preset_mode: String,
    preset_scope: String,
    personal_preset_id: String,
    personal_subject_kind: String,
    personal_loaded: Option<(String, String)>,
    local_task_draft: bool,
    personal_pending_apply: Option<(String, String)>,
    personal_drafts: std::collections::HashMap<String, PersonalPresetDraft>,
    response_is_personal: bool,
    controls: Value,
}
impl Default for QualityPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            base_texture: None,
            locator_texture: None,
            last_regular_texture: None,
            stale_regular_textures: std::collections::HashSet::new(),
            source_sha256: String::new(),
            source_is_locator: false,
            source_assumed_srgb: false,
            mask_inspect: super::mask_inspect::MaskInspectPanel::default(),
            mask_refine: super::mask_refine::Refinement::default(),
            refine_reinspect: false,
            state: Value::Null,
            response: Value::Null,
            message: String::new(),
            error: false,
            tool: Tool::Rect,
            mode: Mode::Target,
            brush_radius: 24.0,
            regions: Vec::new(),
            strokes: Vec::new(),
            mark_history: Vec::new(),
            protection_undo: Vec::new(),
            protection_redo: Vec::new(),
            pending_protection_example: None,
            example_protection_indices: Vec::new(),
            confirmed_example_draft: None,
            polygon: Vec::new(),
            drawing_start: None,
            drawing_end: None,
            pending_start: None,
            gesture: None,
            active_stroke: None,
            zoom: 1.0,
            pan: Vec2::ZERO,
            canvas_rect: None,
            source_viewport_height: 720.0,
            source_content_top: 0.0,
            job_id: String::new(),
            mask_id: String::new(),
            mask_dirty: false,
            saved_snapshot: false,
            padding: [96; 4],
            long_edge: 768,
            selected_candidate: String::new(),
            alignment: [0.0, 0.0, 1.0],
            feather: 6.0,
            opacity: 1.0,
            tone_enabled: false,
            adaptive_patch: false,
            detail_mode: false,
            review_goal: "",
            review_tracks: Vec::new(),
            registered_candidate: None,
            coverage: None,
            selection_pending: None,
            probe_pending: None,
            probe: None,
            repair_kind: "",
            sample_offset: [0; 2],
            repair_cores: String::new(),
            keep_patch_color: false,
            tone_strength: 0.5,
            tone_max_shift: 16.0,
            pipeline: String::new(),
            followup: None,
            assets: Vec::new(),
            plan_epoch: 0,
            plan_pending: None,
            plan_binding: None,
            plan_authority: None,
            preview_version: String::new(),
            report_id: String::new(),
            report_version: String::new(),
            report_reference: String::new(),
            crop_index: 0,
            detail: false,
            compare_mode: "切换".into(),
            compare_show_before: false,
            blend: 0.5,
            issue_rect: [0, 0, 128, 128],
            issue_rect_active: false,
            issue_label: String::new(),
            issue_notes: String::new(),
            selected_issue: String::new(),
            preset_id: "natural".into(),
            preset_label: String::new(),
            preset_prompt: String::new(),
            preset_protect: String::new(),
            preset_risks: String::new(),
            preset_mode: "natural".into(),
            preset_scope: "local".into(),
            personal_preset_id: String::new(),
            personal_subject_kind: "portrait".into(),
            personal_loaded: None,
            local_task_draft: false,
            personal_pending_apply: None,
            personal_drafts: std::collections::HashMap::new(),
            response_is_personal: false,
            controls: json!({}),
        }
    }
}

impl QualityPanel {
    pub(crate) fn apply_workflow_recipe(&mut self, recipe: &Value, subject: &str) {
        self.switch_personal_subject(subject);
        self.personal_loaded = None;
        self.personal_pending_apply = None;
        self.apply_recipe(recipe);
        self.local_task_draft = true;
        self.clear_plan();
        self.clear_review();
    }
    pub(crate) fn clear_review(&mut self) {
        self.coverage = None;
        self.probe_pending = None;
        self.probe = None;
        self.report_id.clear();
        self.report_version.clear();
        self.report_reference.clear();
        self.compare_show_before = false;
        self.crop_index = 0;
        self.assets.retain(|(role, _, _)| !role.starts_with("report-") && !role.starts_with("crop-"));
    }

    fn review_provenance(&self) -> Option<(String, bool)> {
        if self.report_id.is_empty() || self.preview_version != self.report_version {
            return None;
        }
        comparison_provenance(&self.report_reference, &self.report_version)
    }

    #[cfg(test)]
    pub(crate) fn tick_reinspection_fixture(project:&str, core:&super::GuardedCoreIdentity, guarded:bool) -> (Self,Value,Vec<(String,PreviewPixels)>) {
        let (inspect,response,assets,binding)=super::mask_inspect::tests::pending_callback_fixture(project);
        let refine=super::mask_refine::Refinement::pending_reinspection_fixture(&binding,core,guarded);
        let panel=Self {project:project.into(),base:"v1".into(),dimensions:[16,16],source_sha256:"sourcehash".into(),job_id:"job1".into(),mask_id:"mask1".into(),mask_inspect:inspect,mask_refine:refine,..Default::default()};
        (panel,response,assets)
    }
    pub fn sync(
        &mut self,
        project: &str,
        base: &str,
        dimensions: [u32; 2],
        texture: Option<&TextureHandle>,
    ) {
        if self.project != project || self.base != base {
            let refine=std::mem::take(&mut self.mask_refine);
            *self = Self::default();
            self.mask_refine=refine;
            self.project = project.into();
            self.base = base.into();
            // A changed master is the new review starting point. This does not retain
            // another version's report, masks or textures and needs no operation side effect.
            self.preview_version = base.into();
        }
        let dimensions=[dimensions[0].max(1), dimensions[1].max(1)];
        if self.dimensions != dimensions {self.clear_source_locator();}
        self.dimensions = dimensions;
        if let Some(texture) = texture && !self.stale_regular_textures.contains(&texture.id()) {
            self.base_texture = Some(texture.clone());
            self.last_regular_texture = Some(texture.id());
            self.source_is_locator = false;
            self.source_assumed_srgb = false;
        }
    }
    pub fn bind_source_hash(&mut self, hash: &str) {
        if !self.source_sha256.is_empty() && self.source_sha256 != hash {
            // A same-ID asset change invalidates every image-coordinate draft.
            // Never carry an unconfirmed example to pixels from a new source.
            self.new_blank_draft();
            if let Some(id)=self.last_regular_texture {self.stale_regular_textures.insert(id);}
            self.clear_source_locator();
            self.base_texture = None;
            self.source_is_locator = false;
            self.source_assumed_srgb = false;
        }
        self.source_sha256 = hash.into();
    }
    pub fn clear_source_locator(&mut self) {
        self.locator_texture = None;
        self.assets.retain(|(role,_,_)|role!="quality-source-locator");
        if self.source_is_locator {
            self.base_texture = None;
            self.source_is_locator = false;
            self.source_assumed_srgb = false;
        }
    }
    pub fn sync_mask_inspection(&mut self, status: &Value) {
        self.sync_plan_authority(status);
        let draft = json!({"regions":self.regions,"strokes":self.strokes,"polygon":self.polygon});
        let active = self.pending_start.is_some()
            || self.drawing_start.is_some()
            || self.active_stroke.is_some()
            || !self.polygon.is_empty();
        self.mask_inspect.bind(
            status,
            &self.project,
            &self.base,
            &self.source_sha256,
            self.dimensions,
            &self.job_id,
            &self.mask_id,
            self.mask_dirty,
            &draft,
            active,
        );
        self.mask_refine.guard(self.mask_inspect.refinement_snapshot(),self.plan_authority.as_ref());
    }
    pub fn invalidate_mask_inspection(&mut self) {
        self.mask_inspect.invalidate();
    }
    pub fn set_large_refine_capability(&mut self, available: bool) {
        self.mask_refine.set_large_guard_available(available);
    }
    pub fn reset(&mut self) {
        self.mask_refine.guard(None,None);
        let refine=std::mem::take(&mut self.mask_refine);
        *self = Self::default();
        self.mask_refine=refine;
    }
    pub fn inspect(&self) -> Value {
        let mut public_state = self.state.clone();
        if let Some(state) = public_state.as_object_mut() { state.remove("personal_presets"); }
        let response = if self.response_is_personal { Value::Null } else { self.response.clone() };
        json!({"project":self.project,"base_version":self.base,"dimensions":self.dimensions,"job_id":self.job_id,"mask_id":self.mask_id,"mask_dirty":self.mask_dirty,"pending_protection_example":self.pending_protection_example,"regions":self.regions,"strokes":self.strokes,"draft_polygon":self.polygon,"zoom":self.zoom,"pan":[self.pan.x,self.pan.y],"canvas_rect":self.canvas_rect,"state":public_state,"response":response,"preview_version":self.preview_version,"report_id":self.report_id,"selected_candidate":self.selected_candidate,"alignment":{"dx":self.alignment[0],"dy":self.alignment[1],"scale":self.alignment[2]},"assets":self.assets.iter().map(|(role,path,_)|json!({"role":role,"path":path})).collect::<Vec<_>>(),"message":self.message,"error":self.error,"controls":self.controls,"mask_inspect":self.mask_inspect.inspect(),"mask_refine":self.mask_refine.inspect()})
    }
    pub fn aborted(&mut self, message: &str) {
        self.selection_pending=None;
        self.coverage = None;
        self.probe_pending = None;
        self.probe = None;
        self.mask_inspect.aborted(message);
        if self.mask_refine.inspect()["inflight"] == true { self.mask_refine.failed(message); }
        self.clear_plan();
        self.pipeline.clear();
        self.followup = None;
        self.message = message.into();
        self.error = true;
    }
    fn reset_detail(&mut self) {
        self.registered_candidate=None;
        self.review_goal = "";
        self.repair_kind = "";
        self.sample_offset = [0; 2];
        self.detail_mode = false;
        self.repair_cores.clear();
    }
    fn apply_patch_start(&mut self, start: PatchStart) {
        if !self.adaptive_patch || self.keep_patch_color ||
            (start.needs_source && self.selected_candidate.is_empty()) {
            return;
        }
        self.reset_detail();
        self.repair_kind = start.kind;
        self.feather = start.feather;
        self.opacity = start.opacity;
        self.clear_review();
        self.preview_version.clear();
    }
    fn record_track(&mut self, kind: &'static str) {
        let points:Vec<[u32;2]>=self.polygon.iter().map(|p| std::array::from_fn(|i| {
            (p[i].round() as u32).min(self.dimensions[i].saturating_sub(1))
        })).collect();
        let minimum=match kind {"points"=>1,"band"=>2,"loop"=>3,_=>return};
        if self.review_tracks.len()>=24 || points.len()>256
            || points.iter().collect::<std::collections::HashSet<_>>().len()<minimum {return;}
        self.review_tracks.push((kind,points));
        self.polygon.clear();
        self.probe_pending=None;
        self.probe=None;
    }
    fn track_json(&self) -> Value {
        Value::Array(self.review_tracks.iter().map(|(kind,pts)|
            json!({"kind":kind,"points":pts})).collect())
    }
    fn selection_request(&self) -> Option<Value> {
        if self.saved_snapshot || self.source_sha256.is_empty() || self.review_tracks.is_empty()
            || !self.polygon.is_empty() || !(1.0..=96.0).contains(&self.brush_radius)
            || !self.plan_authority.as_ref()?["plan_id"].is_string()
            || self.regions.iter().any(|r| r.mode==Mode::Target)
            || self.strokes.iter().any(|r| r.mode==Mode::Target) { return None; }
        Some(json!({"op":"quality_selection_draft","project":self.project,
            "expected_version":self.base,"review_tracks":self.track_json(),
            "radius":self.brush_radius,"protect_regions":self.regions,"protect_strokes":self.strokes}))
    }
    fn accept_selection(&mut self, r:&Value) -> Option<String> {
        let (scope,q)=self.selection_pending.take()?;
        let authority=self.plan_authority.as_ref()?;
        if self.plan_scope()!=scope || self.selection_request().as_ref()!=Some(&q)
            || r["plan_id"]!=authority["plan_id"] || r["treatment_id"]!=authority["treatment_id"]
            || r["base_version"]!=q["expected_version"] || s(r,"base_sha256")!=self.source_sha256
            || r["staged"]!=false || r["review_required"]!=true
            || r["review_tracks"]!=q["review_tracks"] || r["radius"].as_f64()!=q["radius"].as_f64()
            || r["coverage"]["screening"]["status"]!="no_flag" {return None;}
        let marks:Vec<Brush>=serde_json::from_value(r["add_strokes"].clone()).ok()?;
        let expected:usize=self.review_tracks.iter().map(|(k,p)|if *k=="points"{p.len()}else{1}).sum();
        if marks.len()!=expected || expected+self.strokes.len()+self.regions.len()>2048
            || marks.iter().any(|b|b.mode!=Mode::Target || b.radius!=self.brush_radius
                || b.points.is_empty() || b.points.len()>10000 || b.points.iter().any(|p|
                    p.iter().enumerate().any(|(i,&v)| !(0.0..self.dimensions[i] as f32).contains(&v)))) {
            return None;
        }
        let trace=r["trace"].as_array()?;
        if trace.len()!=self.review_tracks.len() || !r["intersects_protection"].is_boolean()
            || !matches!(s(r,"route"),"quick"|"preflight"){return None;}
        for b in marks {self.strokes.push(b);self.mark_history.push(true);}
        self.mask_dirty=true;
        self.clear_plan();
        self.clear_review();
        self.preview_version.clear();
        let note=if r["intersects_protection"]==true {"有保护区相交，核对边缘和遮挡。"}
            else if trace.iter().any(|t| t!="pins" && t!="traced") {"部分路径沿用标记，请检查低对比区域。"}
            else if r["route"]=="quick" {"单个小点可直接试算并目视确认。"}
            else {"保存后建议先预查选区遗漏。"};
        Some(format!("已加 {} 笔草稿，尚未保存。{}",expected,note))
    }
    fn coverage_request(&self) -> Option<Value> {
        if self.mask_dirty || self.mask_id.is_empty() || self.job_id.is_empty()
            || self.source_sha256.is_empty() || self.review_tracks.is_empty()
            || !self.polygon.is_empty() { return None; }
        Some(json!({"op":"quality_coverage_check","project":self.project,
            "expected_version":self.base,"job_id":self.job_id,
            "mask_id":self.mask_id,"review_tracks":self.track_json()}))
    }
    fn coverage_notes(&self, q:&Value, r:&Value) -> Option<Vec<String>> {
        if self.coverage_request().as_ref()!=Some(q)
            || r["base_version"]!=q["expected_version"] || s(r,"base_sha256")!=self.source_sha256
            || r["job_id"]!=q["job_id"] || r["mask_id"]!=q["mask_id"]
            || r["staged"]!=false || r["review_required"]!=true
            || r["final_effective_mask"]!=false || r["review_tracks"]!=q["review_tracks"]
            || r["tracks"].as_array()?.len()!=self.review_tracks.len() {return None;}
        let mut notes=Vec::new();
        for track in r["tracks"].as_array()? {
            for w in track["warnings"].as_array()? {
                let note=w["note"].as_str()?;
                if note.is_empty(){return None;}
                notes.push(note.to_owned());
            }
        }
        let status=if notes.is_empty() {"no_flag"} else {"inspect"};
        if r["screening"]["status"]!=status {return None;}
        Some(notes)
    }
    fn probe_binding(&self) -> Value {
        let mut q = self.patch_request();
        if self.adaptive_patch && !self.review_tracks.is_empty() {
            q["review_tracks"]=self.track_json();
            q["registered_review"]=json!(q["candidate_id"].is_string()
                && self.registered_candidate.as_ref()==Some(&self.selected_candidate));
        }
        if self.adaptive_patch && self.repair_kind.is_empty() && !self.review_goal.is_empty() {
            q["review_goal"] = json!(self.review_goal);
        }
        q
    }
    fn patch_request(&self) -> Value {
        let mut q = self.request("patch_preview");
        q["candidate_id"] = json!(self.selected_candidate);
        if !self.mask_id.is_empty() {
            q["mask_id"] = json!(self.mask_id);
        }
        q["alignment"] = json!({"dx":self.alignment[0],"dy":self.alignment[1],"scale":self.alignment[2]});
        if self.adaptive_patch {
            q["adaptive"] = json!(true);
            if self.keep_patch_color {
                q["tone"] = json!({"enabled":false});
            } else if !self.repair_kind.is_empty() {
                q["repair_kind"] = json!(self.repair_kind);
                if matches!(self.repair_kind, "strand" | "sample" | "fine_light" | "soft_print") {
                    q["candidate_id"] = Value::Null;
                    q["alignment"] = json!({"dx":0,"dy":0,"scale":1});
                    if self.repair_kind == "sample" {
                        q["sample_offset"] = json!(self.sample_offset);
                    }
                }
            } else if self.detail_mode {
                q["detail_mode"] = json!(true);
                if !self.repair_cores.trim().is_empty() {
                    // Fail closed: a malformed focus must not silently become a broad patch.
                    let boxes = serde_json::from_str::<Vec<[u32;4]>>(&self.repair_cores);
                    q["repair_cores"] = json!(boxes.unwrap_or_default());
                }
            }
        } else {
            q["tone"] = json!({"enabled":self.tone_enabled,"strength":self.tone_strength,"max_shift":self.tone_max_shift});
        }
        q["feather"] = json!(self.feather);
        q["opacity"] = json!(self.opacity);
        q
    }

    fn request(&self, op: &str) -> Value {
        let mut q = json!({"op":op,"project":self.project});
        if matches!(
            op,
            "prepare_patch"
                | "region_mask"
                | "plan_preview"
                | "quality_source_preview"
                | "quality_patch_probe"
                | "quality_mask_inspect"
                | "quality_mask_refine"
                | "quality_mask_refine_guarded"
                | "patch_preview"
                | "issue_add"
                | "issue_update"
                | "issue_prepare"
                | "preset_apply"
                | "personal_preset_apply"
        ) {
            q["expected_version"] = json!(self.base);
        }
        if matches!(op, "personal_preset_list" | "personal_preset_save" | "personal_preset_apply") {
            q["library_root"] = json!(super::settings_path().parent().unwrap_or_else(|| std::path::Path::new(".")).join("personal-presets"));
        }
        q
    }
    pub fn take_followup(&mut self) -> Option<Value> {
        self.followup.take()
    }
    fn plan_scope(&self) -> Value {
        json!({"project":self.project,"base":self.base,"job":self.job_id,"mask":self.mask_id,
            "saved":self.saved_snapshot,"regions":self.regions,"strokes":self.strokes,"polygon":self.polygon,
            "authority":self.plan_authority})
    }
    fn sync_plan_authority(&mut self, status: &Value) {
        let next=plan_authority(status,&self.project,&self.base,&self.source_sha256);
        if next != self.plan_authority {
            self.clear_plan();
            self.plan_authority=next;
        }
    }
    fn clear_plan(&mut self) {
        self.plan_epoch = self.plan_epoch.wrapping_add(1);
        self.plan_pending = None;
        self.plan_binding = None;
        self.assets.retain(|(role, _, _)| role != "plan");
    }
    fn begin_plan(&mut self) {
        self.clear_plan();
        if self.plan_authority.is_some() {
            self.plan_pending = Some((self.plan_epoch, self.plan_scope()));
        }
    }
    fn discard_stale_plan(&mut self) {
        let current = self.plan_scope();
        if self.plan_binding.as_ref().is_some_and(|scope| *scope != current)
            || self.plan_pending.as_ref().is_some_and(|(_, scope)| *scope != current)
        {
            self.clear_plan();
        }
    }
    #[cfg(test)]
    pub fn completed(&mut self, op: &str, response: &Value, assets: Vec<(String, PreviewPixels)>, ctx: &egui::Context) {
        self.completed_with_core(op, response, assets, ctx, None);
    }
    pub(crate) fn completed_with_core(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
        inspection_core: Option<&super::GuardedCoreIdentity>,
    ) {
        if op=="quality_selection_draft" {
            let note=self.accept_selection(&response["result"]);
            self.error=note.is_none();
            self.message=note.unwrap_or_else(||"未加入笔画，请检查当前草稿、保护区和标记位置。".into());
            return;
        }
        if op == "quality_coverage_check" {
            self.coverage=self.coverage.take().and_then(|(q,past)|{
                if past.is_some() {return None;}
                self.coverage_notes(&q,&response["result"]).map(|notes| (q,Some(notes)))
            });
            self.error=self.coverage.is_none();
            self.message=if self.error {"覆盖结果与当前选区或标记不一致，请重新检查。"}
                else {"覆盖预查完成，未改动选区。"} .into();
            return;
        }
        if op == "quality_patch_probe" {
            self.probe = self.probe_pending.take()
                .filter(|q| *q==self.probe_binding() && !self.mask_dirty)
                .and_then(|q| PatchProbe::read(q, &response["result"], self, ctx));
            self.error = self.probe.is_none();
            self.message = if self.error {"试算结果与当前选区、参数或底图不一致，请重试。"}
                else {"试算完成，尚未生成版本。"} .into();
            return;
        }
        if op == "quality_mask_inspect" {
            self.mask_inspect.complete(response, assets, ctx);
            self.mask_refine.verified(self.mask_inspect.refinement_snapshot(), inspection_core);
            return;
        }
        if matches!(op, "quality_mask_refine" | "quality_mask_refine_guarded") {
            if let Some(mask)=self.mask_refine.complete(response) {
                self.upsert("masks",&mask);
                self.restore_mask(&mask);
                self.refine_reinspect=true;
            }
            return;
        }
        self.response = response.clone();
        self.response_is_personal = op.starts_with("personal_preset_");
        self.error = false;
        let r = response.get("result").unwrap_or(&Value::Null);
        if op == "quality_report" && (self.preview_version.is_empty()
            || s(&r["report"], "version_id") != self.preview_version
            || s(&r["report"], "id").is_empty()
            || s(&r["report"], "reference_version").is_empty()) {
            self.clear_review();
            self.aborted("对照结果与当前所选版本不一致或信息缺失，请重新生成对照。");
            return;
        }
        let locator_asset = assets
            .iter()
            .find(|(role, _)| role == "quality-source-locator");
        if op == "quality_source_preview"
            && (s(r, "source_version") != self.base
                || self.source_sha256.is_empty()
                || s(r, "source_sha256") != self.source_sha256
                || r.get("native_size") != Some(&json!(self.dimensions))
                || r.get("display_only") != Some(&json!(true))
                || !matches!(
                    s(r, "color_policy"),
                    "embedded_icc_to_srgb" | "untagged_assumed_srgb"
                )
                || locator_asset.is_none_or(|(_, p)| {
                    p.path != s(r, "path")
                        || r.get("preview_size") != Some(&json!([p.width, p.height]))
                        || !locator_size_matches(self.dimensions, p.width, p.height)
                }))
        {
            self.clear_source_locator();
            self.aborted("缩略底图与当前母版不一致，已丢弃；请重新加载。");
            return;
        }
        if r.get("report").is_some() {
            self.assets.retain(|(role, _, _)| role == "plan");
            self.crop_index = 0;
            self.compare_show_before = false;
        }
        let accept_plan = if op == "plan_preview" {
            let pending = self.plan_pending.take();
            let valid = pending.is_some_and(|(epoch, scope)| {
                epoch == self.plan_epoch && scope == self.plan_scope()
                    && s(r, "version_id") == self.base
                    && (if self.mask_id.is_empty() { r["mask_id"].is_null() } else { s(r,"mask_id") == self.mask_id })
                    && assets.iter().any(|(role,p)| role == "plan" && p.path == s(r,"path"))
            });
            if valid { self.plan_binding = Some(self.plan_scope()); } else { self.clear_plan(); }
            valid
        } else { false };
        if op == "quality_state" {
            self.state = r.clone();
        }
        if op == "preset_list" {
            self.state["presets"] = r.get("presets").cloned().unwrap_or_else(|| json!([]));
        }
        if op == "personal_preset_list" {
            self.state["personal_presets"] = r.get("presets").cloned().unwrap_or_else(|| json!([]));
        }
        if op == "personal_preset_apply" {
            let pending = self.personal_pending_apply.take();
            let preset = &r["preset"];
            let valid = pending.as_ref().is_some_and(|(id, subject)| {
                id == &self.personal_preset_id && subject == &self.personal_subject_kind
                    && s(preset, "id") == id && s(preset, "subject_kind") == subject
                    && !s(preset, "label").is_empty() && r["recipe"].is_object()
            });
            if !valid {
                self.personal_loaded = None;
                self.response = Value::Null;
                self.error = true;
                self.message = "个人配方与当前选择不一致，请重新载入。".into();
                return;
            }
            self.preset_label = s(preset, "label").into();
            self.personal_loaded = pending;
        }
        if matches!(op, "personal_preset_save" | "personal_preset_apply")
            && let Some(preset) = r.get("preset")
            && let Some(id) = preset.get("id").and_then(Value::as_str)
        {
            self.personal_preset_id = id.into();
        }
        if op == "personal_preset_save" && let Some(preset) = r.get("preset") {
            self.upsert("personal_presets", preset);
        }
        if !op.starts_with("personal_preset_") && let Some(preset) = r.get("preset")
            && let Some(id) = preset.get("id").and_then(Value::as_str)
        {
            self.preset_id = id.into();
        }
        if matches!(op, "preset_apply" | "personal_preset_apply")
            && let Some(recipe) = r.get("recipe")
        {
            self.apply_recipe(recipe);
            self.local_task_draft = op == "personal_preset_apply";
        }
        if let Some(job) = r.get("job") {
            let job_id = s(job, "id");
            if self.job_id != job_id {
                self.clear_plan();
                self.mask_inspect.invalidate_binding();
                self.mask_id.clear();
                self.selected_candidate.clear();
                self.adaptive_patch = false;
                self.reset_detail();
                self.keep_patch_color = false;
                self.alignment = [0.0, 0.0, 1.0];
            }
            if !self.job_id.is_empty() && self.job_id!=job_id {
                if self.pipeline!="save" || op!="prepare_patch" {
                    self.review_tracks.clear();
                }
                self.registered_candidate=None;
            }
            self.job_id = job_id.into();
        }
        if let Some(mask) = r.get("mask") {
            if self.mask_id != s(mask, "id") {
                self.reset_detail();
                self.clear_plan();
                self.mask_inspect.invalidate_binding();
            }
            self.mask_id = s(mask, "id").into();
            self.mask_dirty = false;
            self.saved_snapshot = true;
            self.upsert("masks", mask);
        }
        if op != "issue_update"
            && let Some(version) = r.get("version")
        {
            self.preview_version = s(version, "id").into();
        }
        if op == "quality_report" {
            // A partial or failed asset load must never mix a new report with
            // the previous report's before/after textures.
            self.assets.retain(|(role, _, _)| !role.starts_with("report-") && !role.starts_with("crop-"));
            self.compare_show_before = false;
        }
        if let Some(report) = r.get("report") {
            self.report_id = s(report, "id").into();
            self.preview_version = s(report, "version_id").into();
            self.report_version = s(report, "version_id").into();
            self.report_reference = s(report, "reference_version").into();
        }
        if let Some(issue) = r.get("issue") {
            self.selected_issue = s(issue, "id").into();
            self.upsert("issues", issue);
        }
        if !op.starts_with("personal_preset_") && let Some(preset) = r.get("preset") {
            self.upsert("presets", preset);
        }
        for (role, p) in assets {
            if role == "plan" && !accept_plan { continue; }
            self.assets.retain(|(r, _, _)| r != &role);
            let tex = ctx.load_texture(
                format!("ns-quality-{role}"),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::LINEAR,
            );
            if role == "quality-source-locator" && op == "quality_source_preview" {
                self.locator_texture = Some(tex.clone());
                if self.base_texture.is_none() || self.source_is_locator {
                    self.base_texture = Some(tex.clone());
                    self.source_is_locator = true;
                    self.source_assumed_srgb = s(r, "color_policy") == "untagged_assumed_srgb";
                }
            }
            self.assets.push((role, p.path, tex));
        }
        if self.pipeline == "save" && op == "prepare_patch" {
            self.followup = Some(self.mask_request());
        } else if self.pipeline == "save" && op == "region_mask" {
            let mut q = self.request("plan_preview");
            q["job_id"] = json!(self.job_id);
            q["mask_id"] = json!(self.mask_id);
            q["max_height"] = json!(720);
            self.begin_plan();
            self.followup = Some(q);
        } else if self.pipeline == "save" && op == "plan_preview" {
            self.pipeline.clear();
            self.message = "修改范围已保存，可在“模型与任务”中生成候选。".into();
        } else {
            self.message = "质量操作完成".into();
        }
    }
    fn upsert(&mut self, key: &str, item: &Value) {
        let mut records = self
            .state
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        records.retain(|old| s(old, "id") != s(item, "id"));
        records.push(item.clone());
        self.state[key] = json!(records);
    }
    fn accept_margin_hint(&mut self, index: usize) -> bool {
        if self.saved_snapshot || self.plan_authority.is_none()
            || self.plan_binding.as_ref() != Some(&self.plan_scope())
            || self.regions.len() + self.strokes.len() >= 2048
            || !self.mask_id.is_empty() || !self.polygon.is_empty()
        {
            return false;
        }
        let hint = &self.response["result"]["margin_hints"][index];
        let Some(parent) = hint["region_index"].as_u64().and_then(|i| self.regions.get(i as usize)) else {return false};
        let Some(side) = hint["side_index"].as_u64().and_then(|i| usize::try_from(i).ok()) else {return false};
        if parent.shape != "polygon" || parent.mode != Mode::Target || side >= parent.points.len() {return false}
        let Ok(region) = serde_json::from_value::<Region>(hint["region"].clone()) else {return false};
        if region.shape != "polygon" || region.mode != Mode::Target || region.rect.is_some() || region.points.len() != 4 {
            return false;
        }
        for (i, xy) in region.points.iter().enumerate() {
            let anchor = parent.points[(side + usize::from(i == 1 || i == 2)) % parent.points.len()];
            if xy.iter().enumerate().any(|(axis, pos)| !pos.is_finite() || *pos < 0.0
                || *pos >= self.dimensions[axis] as f32 || (*pos - anchor[axis]).abs() > 56.0) {return false}
        }
        self.regions.push(region);
        self.mark_history.push(false);
        self.mask_dirty = true;
        self.clear_plan();
        self.clear_review();
        self.preview_version.clear();
        true
    }

    fn mask_request(&self) -> Value {
        let mut q = self.request("region_mask");
        q["job_id"] = json!(self.job_id);
        q["base_mask"] = json!("empty");
        q["strokes"] = json!(self.strokes);
        q["regions"] = json!(self.regions);
        q
    }
    fn report_request(&self) -> Value {
        let mut q = self.request("quality_report");
        q["version_id"] = json!(self.preview_version);
        if self.issue_rect_active {
            q["rects"] = json!([self.issue_rect]);
        }
        q
    }
    fn restore_mask(&mut self, mask: &Value) {
        self.clear_plan();
        self.mask_inspect.invalidate_binding();
        self.mask_id = s(mask, "id").into();
        self.saved_snapshot = true;
        self.pending_protection_example = None;
        self.example_protection_indices.clear(); self.confirmed_example_draft=None;
        self.protection_undo.clear();
        self.protection_redo.clear();
        if !self.job_id.is_empty() && self.job_id!=s(mask,"job_id") {
            self.review_tracks.clear();
            self.registered_candidate=None;
        }
        self.job_id = s(mask, "job_id").into();
        self.regions =
            serde_json::from_value(mask.get("regions").cloned().unwrap_or_else(|| json!([])))
                .unwrap_or_default();
        self.strokes =
            serde_json::from_value(mask.get("strokes").cloned().unwrap_or_else(|| json!([])))
                .unwrap_or_default();
        self.mark_history = std::iter::repeat_n(false, self.regions.len())
            .chain(std::iter::repeat_n(true, self.strokes.len()))
            .collect();
        self.polygon.clear();
        self.active_stroke = None;
        self.drawing_start = None;
        self.drawing_end = None;
        self.pending_start = None;
        self.gesture = None;
        self.mask_dirty = false;
        self.selected_candidate.clear();
        self.adaptive_patch = false;
        self.reset_detail();
        self.keep_patch_color = false;
        self.alignment = [0.0, 0.0, 1.0];
    }
    /// Starting over is explicit: saved pixels stay in the project; no part
    /// of their stored raster is claimed to be represented by this empty draft.
    fn new_blank_draft(&mut self) {
        self.clear_plan();
        self.mask_inspect.invalidate_binding();
        self.mask_id.clear();
        self.saved_snapshot = false;
        self.pending_protection_example = None;
        self.example_protection_indices.clear(); self.confirmed_example_draft=None;
        self.job_id.clear();
        self.review_tracks.clear();
        self.registered_candidate=None;
        self.regions.clear();
        self.strokes.clear();
        self.mark_history.clear();
        self.protection_undo.clear();
        self.protection_redo.clear();
        self.polygon.clear();
        self.active_stroke = None;
        self.pending_start = None;
        self.gesture = None;
        self.drawing_start = None;
        self.drawing_end = None;
        self.mask_dirty = false;
        self.selected_candidate.clear();
        self.adaptive_patch = false;
        self.reset_detail();
        self.keep_patch_color = false;
        self.alignment = [0.0, 0.0, 1.0];
    }
    /// An explicit starting mark, never a claimed facial/semantic selection.
    /// It stays pending until the person checks its location on this image.
    fn add_protection_example(&mut self, source_bound: bool) -> bool {
        if !source_bound || self.project.is_empty() || self.base.is_empty() || self.saved_snapshot
            || self.pending_protection_example.is_some() || self.base_texture.is_none()
            || self.source_sha256.len()!=64 || !self.source_sha256.bytes().all(|c|c.is_ascii_hexdigit())
            || self.pending_start.is_some() || self.drawing_start.is_some()
            || self.active_stroke.is_some() || !self.polygon.is_empty() { return false; }
        let (Ok(width),Ok(height))=(i32::try_from(self.dimensions[0]),i32::try_from(self.dimensions[1])) else {return false;};
        if width < 2 || height < 2 {return false;}
        let w=(width/6).max(1); let h=(height/6).max(1);
        let rect=[(width-w)/2,(height-h)/2,w,h];
        if !super::protection_rect::valid(rect,self.dimensions) {return false;}
        let index=self.regions.len();
        self.regions.push(Region{mode:Mode::Protect,shape:"rect".into(),rect:Some(rect),points:vec![]});
        self.mark_history.push(false);
        self.protection_undo.clear(); self.protection_redo.clear();
        self.pending_protection_example=Some(index);
        self.example_protection_indices.push(index); self.confirmed_example_draft=None;
        self.mode=Mode::Protect;
        self.mask_dirty=true;
        self.clear_plan(); self.mask_inspect.invalidate_binding(); self.clear_review(); self.preview_version.clear();
        true
    }
    fn example_draft_identity(&self) -> Value {
        json!({"project":self.project,"base":self.base,"source_sha256":self.source_sha256,
            "dimensions":self.dimensions,"regions":self.regions,"strokes":self.strokes,"polygon":self.polygon})
    }
    fn example_ready(&self) -> bool {
        self.example_protection_indices.is_empty() || (self.pending_protection_example.is_none()
            && self.pending_start.is_none() && self.drawing_start.is_none()
            && self.active_stroke.is_none() && self.polygon.is_empty()
            && self.confirmed_example_draft.as_ref()==Some(&self.example_draft_identity()))
    }
    fn refresh_example_confirmation(&mut self) {
        self.example_protection_indices.retain(|&i|i<self.regions.len());
        if self.example_protection_indices.is_empty() {
            self.pending_protection_example=None; self.confirmed_example_draft=None;
        } else if !self.example_ready() {
            self.pending_protection_example=self.example_protection_indices.first().copied();
            self.confirmed_example_draft=None;
        }
    }
    fn confirm_protection_example(&mut self, source_bound: bool) -> bool {
        let Some(index)=self.pending_protection_example else {return false;};
        if !source_bound || self.saved_snapshot || self.project.is_empty() || self.base.is_empty()
            || self.base_texture.is_none() || self.source_sha256.len()!=64
            || !self.source_sha256.bytes().all(|c|c.is_ascii_hexdigit())
            || self.pending_start.is_some() || self.drawing_start.is_some()
            || self.active_stroke.is_some() || !self.polygon.is_empty() {return false;}
        let valid=self.example_protection_indices.contains(&index) && self.example_protection_indices.iter().all(|&i|
            self.regions.get(i).is_some_and(|r|r.mode==Mode::Protect && r.shape=="rect"
                && r.rect.is_some_and(|rect|super::protection_rect::valid(rect,self.dimensions))));
        if !valid {return false;}
        self.pending_protection_example=None;
        self.confirmed_example_draft=Some(self.example_draft_identity());
        true
    }
    /// Change only an existing rectangular protection mark in the current
    /// unsaved draft. The saved mask and the core's confirmed protections are
    /// never modified by this UI operation.
    fn apply_protection_rect(&mut self, index: usize, expected: [i32; 4], next: [i32; 4]) -> bool {
        if self.saved_snapshot || !super::protection_rect::valid(next, self.dimensions) { return false; }
        let Some(region) = self.regions.get_mut(index) else { return false; };
        if region.mode != Mode::Protect || region.shape != "rect" || region.rect != Some(expected) { return false; }
        region.rect = Some(next);
        self.refresh_example_confirmation();
        self.mask_dirty = true;
        self.active_stroke = None;
        self.pending_start = None;
        self.drawing_start = None;
        self.drawing_end = None;
        self.gesture = None;
        self.clear_plan();
        self.mask_inspect.invalidate_binding();
        self.clear_review();
        self.preview_version.clear();
        true
    }
    fn change_protection_rect(&mut self, index: usize, expected: [i32; 4], next: [i32; 4]) -> bool {
        if expected == next || !self.apply_protection_rect(index, expected, next) { return false; }
        if self.protection_undo.len() >= 64 { self.protection_undo.remove(0); }
        self.protection_undo.push(super::protection_rect::Edit { index, before: expected, after: next });
        self.protection_redo.clear();
        true
    }
    fn undo_protection_rect(&mut self) -> bool {
        let Some(edit) = self.protection_undo.pop() else { return false; };
        if !self.apply_protection_rect(edit.index, edit.after, edit.before) {
            self.protection_undo.clear(); self.protection_redo.clear(); return false;
        }
        self.protection_redo.push(edit);
        true
    }
    fn redo_protection_rect(&mut self) -> bool {
        let Some(edit) = self.protection_redo.pop() else { return false; };
        if !self.apply_protection_rect(edit.index, edit.before, edit.after) {
            self.protection_undo.clear(); self.protection_redo.clear(); return false;
        }
        self.protection_undo.push(edit);
        true
    }
    fn protection_rect_editor(&mut self, ui: &mut egui::Ui, source_bound: bool) {
        let rects: Vec<_> = self.regions.iter().enumerate().filter_map(|(index, region)| {
            protection_rect_label(index, region).zip(region.rect).map(|(label, rect)| (index, label, rect))
        }).collect();
        if rects.is_empty() { return; }
        let title = egui::CollapsingHeader::new("逐个调整本图草稿保护框")
            .id_salt("ns-quality-protection-rect-editor")
            .open(self.pending_protection_example.map(|_| true))
            .show(ui, |ui| {
                ui.small("仅调整本图未保存草稿中自己画的矩形；改动会更新橙色叠图并需重新保存。已保存蒙版及已确认硬保护不会被改动。");
                if let Some(index)=self.pending_protection_example {
                    ui.colored_label(Color32::YELLOW,format!("保护框 {} 等示例不是自动识别。请在本图检查并调整全部保护框，确认前不能生成草图或保存；更改任一标记后需再次检查。",index+1));
                    let ready=source_bound && self.pending_start.is_none() && self.drawing_start.is_none()
                        && self.active_stroke.is_none() && self.polygon.is_empty();
                    let confirm=ui.add_enabled(ready,egui::Button::new("已检查本图全部示例保护框"));
                    self.controls["protection_rect_confirm"]=json!([confirm.rect.min.x,confirm.rect.min.y,confirm.rect.max.x,confirm.rect.max.y]);
                    if confirm.clicked(){self.confirm_protection_example(source_bound);}
                }
                let width = i32::try_from(self.dimensions[0]).unwrap_or(i32::MAX).max(1);
                let height = i32::try_from(self.dimensions[1]).unwrap_or(i32::MAX).max(1);
                let mut rows = Vec::new();
                for (index, label, before) in rects {
                    if !super::protection_rect::valid(before, self.dimensions) {
                        ui.colored_label(Color32::YELLOW, format!("保护框 {} 的范围无效，不能调整；请重画。", index + 1));
                        continue;
                    }
                    let mut rect = before;
                    let mut field_rects = Vec::new();
                    ui.push_id(("protection-rect", index), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(&label);
                            let x = ui.add(egui::DragValue::new(&mut rect[0]).range(0..=width - 1).prefix("左 ").suffix(" px"));
                            let y = ui.add(egui::DragValue::new(&mut rect[1]).range(0..=height - 1).prefix("上 ").suffix(" px"));
                            rect[2] = rect[2].min(width - rect[0]).max(1);
                            rect[3] = rect[3].min(height - rect[1]).max(1);
                            let max_width = width - rect[0];
                            let max_height = height - rect[1];
                            let w = ui.add(egui::DragValue::new(&mut rect[2]).range(1..=max_width).prefix("宽 ").suffix(" px"));
                            let h = ui.add(egui::DragValue::new(&mut rect[3]).range(1..=max_height).prefix("高 ").suffix(" px"));
                            for r in [x.rect, y.rect, w.rect, h.rect] {
                                field_rects.push(json!([r.min.x, r.min.y, r.max.x, r.max.y]));
                            }
                        });
                    });
                    if rect != before { self.change_protection_rect(index, before, rect); }
                    rows.push(json!({"index": index, "fields":field_rects}));
                }
                self.controls["protection_rect_rows"] = json!(rows);
                ui.horizontal(|ui| {
                    let undo = ui.add_enabled(!self.protection_undo.is_empty(), egui::Button::new("撤销保护框调整"));
                    self.controls["protection_rect_undo"] = json!([undo.rect.min.x,undo.rect.min.y,undo.rect.max.x,undo.rect.max.y]);
                    if undo.clicked() { self.undo_protection_rect(); }
                    let redo = ui.add_enabled(!self.protection_redo.is_empty(), egui::Button::new("恢复保护框调整"));
                    self.controls["protection_rect_redo"] = json!([redo.rect.min.x,redo.rect.min.y,redo.rect.max.x,redo.rect.max.y]);
                    if redo.clicked() { self.redo_protection_rect(); }
                });
            });
        self.controls["protection_rect_header"] = json!([title.header_response.rect.min.x,title.header_response.rect.min.y,title.header_response.rect.max.x,title.header_response.rect.max.y]);
    }
    fn target_bounds(&self) -> Option<[i32; 4]> {
        let mut bounds: Option<[f32; 4]> = None;
        let mut add = |x: f32, y: f32, r: f32| {
            let next = [x - r, y - r, x + r, y + r];
            bounds = Some(bounds.map_or(next, |b| {
                [
                    b[0].min(next[0]),
                    b[1].min(next[1]),
                    b[2].max(next[2]),
                    b[3].max(next[3]),
                ]
            }));
        };
        for r in self.regions.iter().filter(|r| r.mode == Mode::Target) {
            if let Some([x, y, w, h]) = r.rect {
                add(x as f32, y as f32, 0.0);
                add((x + w) as f32, (y + h) as f32, 0.0);
            }
            for p in &r.points {
                add(p[0], p[1], 0.0);
            }
        }
        for stroke in self.strokes.iter().filter(|r| r.mode == Mode::Target) {
            for p in &stroke.points {
                add(p[0], p[1], stroke.radius);
            }
        }
        bounds.map(|b| bounded_rect([b[0], b[1]], [b[2], b[3]], self.dimensions))
    }
    fn apply_recipe(&mut self, r: &Value) {
        self.adaptive_patch = false;
        self.reset_detail();
        self.keep_patch_color = false;
        self.preset_mode = s(r, "mode").into();
        self.preset_scope = s(r, "scope").into();
        self.preset_prompt = s(r, "prompt").into();
        self.preset_protect = r
            .get("protect")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        self.preset_risks = r
            .get("risks")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|v| s(v, "label"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if let Some(v) = r.get("feather").and_then(Value::as_f64) {
            self.feather = v as f32;
        }
        if let Some(v) = r.get("opacity").and_then(Value::as_f64) {
            self.opacity = v as f32;
        }
        if let Some(a) = r.get("alignment") {
            for (i, key) in ["dx", "dy", "scale"].iter().enumerate() {
                if let Some(v) = a.get(key).and_then(Value::as_f64) {
                    self.alignment[i] = v as f32;
                }
            }
        }
        if let Some(t) = r.get("tone") {
            self.tone_enabled = t.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            if let Some(v) = t.get("strength").and_then(Value::as_f64) {
                self.tone_strength = v as f32;
            }
            if let Some(v) = t.get("max_shift").and_then(Value::as_f64) {
                self.tone_max_shift = v as f32;
            }
        }
    }
    fn recipe(&self) -> Value {
        json!({"mode":self.preset_mode,"scope":self.preset_scope,"prompt":self.preset_prompt,"protect":self.preset_protect.lines().filter(|v|!v.trim().is_empty()).map(str::trim).collect::<Vec<_>>(),"risks":self.preset_risks.lines().filter(|v|!v.trim().is_empty()).enumerate().map(|(i,v)|json!({"id":format!("preset-risk-{}",i+1),"label":v.trim()})).collect::<Vec<_>>(),"feather":self.feather,"opacity":self.opacity,"alignment":{"dx":self.alignment[0],"dy":self.alignment[1],"scale":self.alignment[2]},"tone":{"enabled":self.tone_enabled,"strength":self.tone_strength,"max_shift":self.tone_max_shift}})
    }

    /// Only used to verify that the user-selected combined starting point is still current.
    pub(crate) fn workflow_draft_identity(&self) -> Value {
        json!({"subject_kind":self.personal_subject_kind,"recipe":self.recipe(),"local_task_draft":self.local_task_draft})
    }
    pub(crate) fn workflow_scope_matches(&self, project:&str, base:&str) -> bool {
        self.project==project && self.base==base && !project.is_empty() && !base.is_empty()
    }

    fn switch_personal_subject(&mut self, subject: &str) {
        if subject == self.personal_subject_kind || !matches!(subject, "portrait" | "figurine") { return; }
        // Switching restores a per-subject form, not a verified project preset ID.
        self.local_task_draft = true;
        self.personal_loaded = None;
        self.personal_pending_apply = None;
        let draft = PersonalPresetDraft { id: self.personal_preset_id.clone(), label: self.preset_label.clone(), recipe: self.recipe() };
        self.personal_drafts.insert(self.personal_subject_kind.clone(), draft);
        let next = self.personal_drafts.get(subject).cloned().unwrap_or_else(|| {
            let defaults = QualityPanel::default();
            PersonalPresetDraft { id: String::new(), label: String::new(), recipe: defaults.recipe() }
        });
        self.personal_subject_kind = subject.to_string();
        self.personal_preset_id = next.id;
        self.preset_label = next.label;
        self.apply_recipe(&next.recipe);
    }

    fn personal_save_request(&self, replace: bool) -> Value {
        let mut q = self.request("personal_preset_save");
        q["id"] = json!(self.personal_preset_id);
        q["label"] = json!(self.preset_label);
        q["subject_kind"] = json!(self.personal_subject_kind);
        let mut recipe = self.recipe();
        // Alignment belongs to one image, not to a portable preset.
        recipe["alignment"] = json!({"dx":0,"dy":0,"scale":1});
        q["recipe"] = recipe;
        q["replace"] = json!(replace);
        q
    }

    /// Returns at most one request per frame; the host runs it asynchronously.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        height: u32,
        viewport_height: f32,
        content_top: f32,
        source_bound: bool,
        settings: &super::Settings,
        guarded_core: &mut Option<super::GuardedCoreIdentity>,
    ) -> Option<Value> {
        self.sync_plan_authority(status);
        self.refresh_example_confirmation();
        let mut request = None;
        self.controls = json!({});
        self.canvas_rect = None;
        self.source_viewport_height = viewport_height;
        self.source_content_top = content_top;
        if self.base.is_empty() {
            ui.label("请先打开项目，再刷新当前母版。");
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("责任区 · 对齐融合 · 定点返修");
            if ui.button("刷新质量记录").clicked() {
                request = Some(self.request("quality_state"));
            }
            ui.label(format!("母版 {}", self.base));
        });
        if !self.message.is_empty() {
            ui.colored_label(
                if self.error {
                    Color32::LIGHT_RED
                } else {
                    ui.visuals().text_color()
                },
                &self.message,
            );
        }
        let section1=egui::CollapsingHeader::new("1 · 在原片上标出修改与保护范围").default_open(true).show(ui,|ui|{
            if self.plan_authority.is_none() {
                ui.colored_label(Color32::YELLOW,"方案状态不完整，草图预览已停用；可能存在尚未完成的记录，请刷新状态或检查项目恢复情况。");
            }
            if self.saved_snapshot {
                ui.colored_label(Color32::YELLOW,"当前是已保存蒙版快照，可检查或用于操作；标记并不代表完整栅格，不能在此续画。新建空白草稿不会修改原蒙版。");
                let blank=ui.button("新建空白草稿");
                self.controls["new_blank_draft"]=json!([blank.rect.min.x,blank.rect.min.y,blank.rect.max.x,blank.rect.max.y]);
                if blank.clicked(){self.new_blank_draft();}
            }
            ui.add_enabled_ui(!self.saved_snapshot, |ui| {
            ui.horizontal_wrapped(|ui|{for(tool,label,key)in[(Tool::Rect,"矩形","tool_rect"),(Tool::Ellipse,"椭圆","tool_ellipse"),(Tool::Polygon,"多边形","tool_polygon"),(Tool::Brush,"笔刷","tool_brush"),(Tool::Pan,"平移","tool_pan"),(Tool::Issue,"问题框","tool_issue")]{let r=ui.selectable_value(&mut self.tool,tool,label);self.controls[key]=json!([r.rect.min.x,r.rect.min.y,r.rect.max.x,r.rect.max.y]);}ui.separator();for(mode,label,key)in[(Mode::Target,"蓝：修改","mode_target"),(Mode::Protect,"橙：保护","mode_protect")]{let r=ui.selectable_value(&mut self.mode,mode,label);self.controls[key]=json!([r.rect.min.x,r.rect.min.y,r.rect.max.x,r.rect.max.y]);}});
            let add_enabled=source_bound && self.base_texture.is_some() && self.pending_protection_example.is_none()
                && self.source_sha256.len()==64 && self.source_sha256.bytes().all(|c|c.is_ascii_hexdigit())
                && self.dimensions[0]>=2 && self.dimensions[1]>=2 && self.pending_start.is_none()
                && self.drawing_start.is_none() && self.active_stroke.is_none() && self.polygon.is_empty();
            let add=ui.add_enabled(add_enabled,egui::Button::new("新增本图草稿保护框"));
            self.controls["protection_rect_add"]=json!([add.rect.min.x,add.rect.min.y,add.rect.max.x,add.rect.max.y]);
            if add.clicked(){self.add_protection_example(source_bound);}
            ui.horizontal_wrapped(|ui|{ui.add(egui::DragValue::new(&mut self.brush_radius).range(1.0..=512.0).prefix("笔刷半径 ").suffix(" px"));if ui.button("闭合多边形").clicked()&&self.polygon.len()>=3{self.regions.push(Region{mode:self.mode,shape:"polygon".into(),rect:None,points:std::mem::take(&mut self.polygon)});self.mark_history.push(false);self.mask_dirty=true;}
if ui.button("撤销一个标记").clicked(){if !self.polygon.is_empty(){self.polygon.pop();}else if let Some(stroke)=self.mark_history.pop(){if stroke{self.strokes.pop();}else{self.regions.pop();}}self.refresh_example_confirmation();self.protection_undo.clear();self.protection_redo.clear();self.mask_dirty=true;}
if ui.button("清空标记").clicked(){self.regions.clear();self.strokes.clear();self.mark_history.clear();self.protection_undo.clear();self.protection_redo.clear();self.pending_protection_example=None;self.example_protection_indices.clear();self.confirmed_example_draft=None;self.polygon.clear();self.mask_dirty=true;}
if ui.button("适合窗口").clicked(){self.zoom=1.0;self.pan=Vec2::ZERO;}ui.add(egui::Slider::new(&mut self.zoom,0.5..=12.0).logarithmic(true).text("缩放"));});
            if !self.polygon.is_empty() || !self.review_tracks.is_empty() {
                ui.horizontal_wrapped(|ui|{
                    ui.label(format!("独立验收标记 {} 组",self.review_tracks.len()));
                    for (kind,label,min) in [("points","存为必修点",1),("band","存为亮带",2),("loop","存为闭环",3)] {
                        let ready=(min..=256).contains(&self.polygon.len()) && self.review_tracks.len()<24;
                        if ui.add_enabled(ready,egui::Button::new(label)).clicked(){self.record_track(kind);}
                    }
                    if !self.review_tracks.is_empty() && ui.button("撤回一组验收标记").clicked() {
                        self.review_tracks.pop();
                        self.probe=None;
                        self.probe_pending=None;
                        self.registered_candidate=None;
                    }
                });
                ui.small("用多边形工具点选目标后另存为验收标记。仅本次会话使用，标记不写入蒙版。");
                let suggestion=self.selection_request();
                if ui.add_enabled(suggestion.is_some(),egui::Button::new("由标记生成选区草稿")).clicked()
                    && let Some(q)=suggestion {
                    self.selection_pending=Some((self.plan_scope(),q.clone()));
                    request=Some(q);
                }
                ui.small("先确认方案，保留保护区，使用 1–96 像素笔刷半径。已有修改笔画时请先撤回。");
            }
            self.protection_rect_editor(ui,source_bound);
            });
            ui.small("左键绘制；中键或“平移”工具拖动。滚轮围绕鼠标缩放。坐标始终为母版像素，橙色保护区优先于所有蓝色修改区。");
            let examples_safe=self.example_protection_indices.is_empty() || (source_bound && self.example_ready());
            if !self.saved_snapshot {ui.colored_label(Color32::YELLOW,DRAFT_PREVIEW_WARNING);}
            if !self.saved_snapshot && self.mask_id.is_empty() && self.polygon.is_empty()
                && self.regions.iter().any(|r| r.shape == "polygon" && r.mode == Mode::Target)
            {
                if ui.add_enabled(examples_safe && self.plan_authority.is_some(), egui::Button::new("检查多边形漏边")).clicked() {
                    let mut q = self.request("plan_preview");
                    q["regions"] = json!(self.regions);
                    q["strokes"] = json!(self.strokes);
                    q["inspect_margins"] = json!(true);
                    self.begin_plan();
                    request = Some(q);
                }
                if self.plan_binding.as_ref() == Some(&self.plan_scope())
                    && let Some(rows) = self.response.pointer("/result/margin_hints").and_then(Value::as_array)
                {
                    let mut selected = None;
                    if rows.is_empty() {
                        ui.small("附近未检出连续的高反差长边。仍需检查短笔画与遮挡。");
                    } else {
                        ui.small("粉线标出可能漏选的窄边。加入草稿后请核对范围，再保存蒙版。");
                        for (i, hint) in rows.iter().enumerate() {
                            let pixels = hint["extra_pixels"].as_u64().unwrap_or(0);
                            let region = hint["region_index"].as_u64().unwrap_or(0).saturating_add(1);
                            if ui.add_enabled(examples_safe, egui::Button::new(format!("把第 {region} 区的建议窄边加入草稿（{pixels} 像素）"))).clicked() {
                                selected = Some(i);
                            }
                        }
                    }
                    if let Some(i) = selected { self.accept_margin_hint(i); }
                }
            }
            ui.horizontal_wrapped(|ui|{let preview=ui.add_enabled(!self.saved_snapshot&&examples_safe&&self.plan_authority.is_some()&&self.target_bounds().is_some(),egui::Button::new("生成责任区草图（确认前）"));self.controls["plan_preview"]=json!([preview.rect.min.x,preview.rect.min.y,preview.rect.max.x,preview.rect.max.y]);if preview.clicked(){let mut q=self.request("plan_preview");q["regions"]=json!(self.regions);q["strokes"]=json!(self.strokes);q["max_height"]=json!(720);self.begin_plan();request=Some(q);}let save=ui.add_enabled(!self.saved_snapshot&&examples_safe&&self.target_bounds().is_some(),egui::Button::new("保存区域并生成确认图"));self.controls["save_regions"]=json!([save.rect.min.x,save.rect.min.y,save.rect.max.x,save.rect.max.y]);if save.clicked()&& let Some(rect)=self.target_bounds(){let target=super::fit_target_size(rect,self.padding,self.long_edge);let mut q=self.request("prepare_patch");q["rect"]=json!(rect);q["padding"]=json!(self.padding);q["target_size"]=json!(target);self.pipeline="save".into();request=Some(q);}});
            let jobs=status.get("jobs").and_then(Value::as_array).cloned().unwrap_or_default();
            let job_base=self.base.clone();
            ui.add_enabled_ui(!self.saved_snapshot,|ui|{ui.horizontal_wrapped(|ui|{egui::ComboBox::from_id_salt("ns-quality-existing-job").selected_text(if self.job_id.is_empty(){"或选择已有局部任务"}else{&self.job_id}).width(360.0).show_ui(ui,|ui|{for job in jobs.iter().filter(|j|s(j,"base_version")==job_base){if ui.selectable_value(&mut self.job_id,s(job,"id").into(),s(job,"id")).changed(){self.clear_plan();self.mask_inspect.invalidate_binding();self.selected_candidate.clear();}}});let save=ui.add_enabled(examples_safe&&!self.job_id.is_empty()&&self.target_bounds().is_some(),egui::Button::new("保存到所选局部任务"));self.controls["save_existing_mask"]=json!([save.rect.min.x,save.rect.min.y,save.rect.max.x,save.rect.max.y]);if save.clicked(){self.pipeline="save".into();request=Some(self.mask_request());}});});
            let masks=self.state.get("masks").and_then(Value::as_array).cloned().unwrap_or_default();
            egui::ComboBox::from_id_salt("ns-quality-saved-mask").selected_text(if self.mask_id.is_empty(){"载入已保存的责任区"}else{&self.mask_id}).width(480.0).show_ui(ui,|ui|{for mask in &masks{if s(mask,"base_version")!=self.base{continue;}
if ui.selectable_label(self.mask_id==s(mask,"id"),s(mask,"id")).clicked(){self.restore_mask(mask);}}});
            if self.base_texture.is_none(){
                let b=ui.button("加载当前母版缩略定位图");
                self.controls["load_source_locator"]=json!([b.rect.min.x,b.rect.min.y,b.rect.max.x,b.rect.max.y]);
                if b.clicked(){let mut q=self.request("quality_source_preview");q["max_side"]=json!(2048);request=Some(q);}
            }
            if self.source_is_locator {ui.colored_label(Color32::YELLOW,"缩略图仅用于范围定位，坐标仍为原图像素；不能用于原尺寸边缘检查。");}
            if self.source_is_locator && self.source_assumed_srgb {ui.colored_label(Color32::YELLOW,"原图未标注 ICC，定位预览按 sRGB 假定；原始色彩无法确认。");}
            ui.add_enabled_ui(!self.saved_snapshot,|ui|self.canvas(ui,height));
            ui.horizontal_wrapped(|ui|{ui.label("上下文边距");for n in &mut self.padding{ui.add(egui::DragValue::new(n).range(0..=4096));}ui.add(egui::DragValue::new(&mut self.long_edge).range(128..=4096).prefix("输入长边 "));});
            if !self.mask_id.is_empty(){ui.label(format!("蒙版 {}{}",self.mask_id,if self.mask_dirty{"（标记已改，需重新保存）"}else{""}));}
            let coverage=self.coverage_request();
            if self.coverage.as_ref().is_some_and(|(q,_)|Some(q)!=coverage.as_ref()) {
                self.coverage=None;
            }
            if let Some(q)=coverage {
                if ui.button("预查选区遗漏（无需候选）").clicked() {
                    self.coverage=Some((q.clone(),None));
                    request=Some(q);
                }
                if let Some((_,Some(notes)))=&self.coverage {
                    if notes.is_empty() {ui.small("已标位置均在选区内。仍需核对边缘和实际回贴效果。");}
                    for note in notes {ui.colored_label(Color32::YELLOW,note);}
                }
            }
            ui.small("先生成草图、确认计划，再保存区域和准备生成输入。");
            let record_plan=ui.button("记录区域精修计划");
            #[cfg(test)] {self.controls["test_record_plan"]=json!([record_plan.rect.min.x,record_plan.rect.min.y,record_plan.rect.max.x,record_plan.rect.max.y]);}
            if record_plan.clicked(){let mut q=self.request("plan");q["summary"]=json!(if self.preset_prompt.trim().is_empty(){"按责任区草图局部精修，保护标记区域，验收接缝与结构。"}else{&self.preset_prompt});q["risks"]=self.recipe()["risks"].clone();request=Some(q);}
            for plan in status.get("plans").and_then(Value::as_array).cloned().unwrap_or_default(){if s(&plan,"base_version")==self.base&&s(&plan,"state")=="draft"{ui.horizontal_wrapped(|ui|{ui.label(s(&plan,"summary"));if ui.button("确认此计划").clicked(){let mut q=self.request("confirm_plan");q["plan_id"]=plan["id"].clone();request=Some(q);}});}}
            self.discard_stale_plan();
            if let Some((_,_,tex))=self.assets.iter().find(|(role,_,_)|role=="plan"){
                if !self.saved_snapshot {ui.colored_label(Color32::YELLOW,DRAFT_PREVIEW_WARNING);}
                self.fit_image(ui,tex,320.0);
            }
        });
        self.record_header("section_1", section1.header_response.rect);
        self.sync_mask_inspection(status);
        let may_change_crop = !self.refine_reinspect && self.mask_refine.can_change_crop(&self.project);
        let may_read_crop = !self.refine_reinspect && self.mask_refine.can_read_crop();
        let locator = self.locator_texture.as_ref();
        if let Some(q) = self.mask_inspect.ui(ui, &mut self.controls, locator, may_change_crop, may_read_crop) {
            request = Some(q);
        }
        if self.mask_inspect.take_recovery_crop_request() {
            let crop=self.mask_refine.pending_recovery_crop(&self.project,self.mask_inspect.current_binding(),self.plan_authority.as_ref());
            self.mask_inspect.apply_recovery_crop(crop);
        }
        if self.refine_reinspect && request.is_none()
            && let Some(q)=self.mask_inspect.request_inspect() {self.refine_reinspect=false;request=Some(q);}
        self.mask_refine.sync(self.mask_inspect.refinement_snapshot(),self.plan_authority.as_ref(),&self.project,ui.ctx());
        if let Some(q)=self.mask_refine.ui(ui, settings, guarded_core) {request=Some(q);}
        let section2=egui::CollapsingHeader::new("2 · 候选对齐、边缘融合与接缝检查").default_open(true).show(ui,|ui|{
            let candidates=status.get("candidates").and_then(Value::as_array).cloned().unwrap_or_default();
            let previous_candidate=self.selected_candidate.clone();
            egui::ComboBox::from_id_salt("ns-quality-candidate").selected_text(if self.selected_candidate.is_empty(){"选择本母版的候选"}else{&self.selected_candidate}).width(400.0).show_ui(ui,|ui|{for c in &candidates{let job=status.get("jobs").and_then(Value::as_array).and_then(|jobs|jobs.iter().find(|j|s(j,"id")==s(c,"job_id")));if job.is_some_and(|j|s(j,"base_version")==self.base)&&(self.mask_id.is_empty()||s(c,"job_id")==self.job_id){ui.selectable_value(&mut self.selected_candidate,s(c,"id").into(),format!("{} · {}",s(c,"id"),s(c,"note")));}}});
            if previous_candidate!=self.selected_candidate{self.reset_detail();self.alignment=[0.0,0.0,1.0];self.clear_review();self.preview_version.clear();self.assets.retain(|(role,_,_)|role=="plan");}
            ui.horizontal_wrapped(|ui|{ui.label("平移（母版 px）");ui.add(egui::DragValue::new(&mut self.alignment[0]).range(-256.0..=256.0).prefix("X "));ui.add(egui::DragValue::new(&mut self.alignment[1]).range(-256.0..=256.0).prefix("Y "));ui.add(egui::DragValue::new(&mut self.alignment[2]).range(0.8..=1.25).speed(0.001).prefix("缩放 "));if ui.button("重置对齐").clicked(){self.alignment=[0.0,0.0,1.0];}});
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::DragValue::new(&mut self.feather).range(0.0..=256.0).prefix("羽化 ").suffix(" px"));
                ui.add(egui::Slider::new(&mut self.opacity,0.0..=1.0).text("回贴强度"));
                if ui.checkbox(&mut self.adaptive_patch, "自动对齐与局部融合").changed() {
                    self.reset_detail();
                    self.keep_patch_color = false;
                    self.clear_review();
                    self.preview_version.clear();
                }
            });
            if self.adaptive_patch {
                if ui.checkbox(&mut self.keep_patch_color, "保留素材颜色").changed() {
                    self.reset_detail();
                    self.clear_review();
                    self.preview_version.clear();
                }
                if self.keep_patch_color {
                    ui.small("跳过色调匹配，保留对齐和向内羽化。适合补回丢失的面料。请检查材质和亮边。");
                } else {
                    ui.small("分区匹配亮度和色调，沿选区内侧柔化。底图材质错误时可保留素材颜色。");
                    let previous = (self.repair_kind, self.sample_offset);
                    egui::CollapsingHeader::new("按问题选处理方式").show(ui,|ui|{
                        ui.small("载入起始参数会替换方式、取样偏移、细节框、羽化和强度。保留选区与候选对齐。调光、调色请先选同图候选。");
                        ui.horizontal_wrapped(|ui| {
                            for &start in PATCH_STARTS {
                                let label = format!("{} · {:.0}px · {:.0}%", start.label, start.feather, start.opacity * 100.);
                                let ready = !start.needs_source || !self.selected_candidate.is_empty();
                                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                                    self.apply_patch_start(start);
                                }
                            }
                        });
                        ui.small("孤立去点可直接预览。反光、交叉线或刺绣建议先试算，再看亮度和连接。");
                        ui.small("平滑底上多出的笔画与孤立暗点可用去散发。发丝跨过衣边时，先试淡化交叉亮丝。");
                        ui.small("双亮边选合并反光。只调明暗且要留住皮纹，选保纹理调光。");
                        ui.small("刺绣缺线选线纹与字样，只选受损部分。白线还在但太锐时，选柔化白线。");
                        ui.small("同图取样需要干净邻区。只改偏色可选仅匹配颜色。");
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (key, label) in [("", "常规"), ("strand", "去散发"), ("gloss", "合并反光"),
                            ("pattern", "线纹与字样"), ("two_tone","双色纹样（试验）"), ("chroma", "仅匹配颜色"), ("sample", "同图取样"),
                            ("fine_light", "淡化交叉亮丝"), ("relight", "保纹理调光"), ("soft_print", "柔化白线"),
                            ("sheer", "薄纱保纹提亮"), ("fabric_light", "织物补光（试验）"),
                            ("lettering", "原位恢复署名")] {
                            ui.selectable_value(&mut self.repair_kind, key, label);
                        }
                    });
                    if self.repair_kind == "two_tone" {
                        ui.small("仅供深底浅纹且明暗分明的图案。沿用候选轮廓和母版配色，需对照原图检查粘连、细线与负形。请勿用于文字保真或署名恢复。");
                    }
                    if self.repair_kind == "sample" {
                        ui.small("以当前母版为准，输入取样点减去目标点的像素差。忽略外部候选和平移缩放。");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut self.sample_offset[0]).prefix("X "));
                            ui.add(egui::DragValue::new(&mut self.sample_offset[1]).prefix("Y "));
                        });
                    } else if self.repair_kind == "strand" {
                        ui.small("仅用于平滑背景上的细散发。沿发丝勾窄选区，从母版周围补底。");
                    } else if self.repair_kind == "fine_light" {
                        ui.small("只减弱细亮线，保留交叉关系。刺绣只选碎亮点，避开眼神光和金属轮廓。");
                    } else if self.repair_kind == "soft_print" {
                        ui.small("从母版略微加宽白色印线。检查窄间隙是否粘连。");
                    } else if self.repair_kind == "relight" {
                        ui.small("借候选的反光走势，保留母版皮纹。检查反光端点。");
                    } else if self.repair_kind == "sheer" {
                        ui.small("只提亮。织纹吻合时按局部亮度恢复，否则只借宽亮带。请复查反光位置、强度和细纱纹路。");
                    } else if self.repair_kind == "fabric_light" {
                        ui.small("仅在两段织纹同时吻合时扩大取样偏移。重画过的织纹只参考大范围亮度，补光偏强，检查折线和亮带末端。");
                    } else if self.repair_kind == "lettering" {
                        ui.small("用同图原署名，保留手动对齐，禁用自动平移和调色。紧贴细笔时外留一像素，从羽化 1 开始逐字核对。");
                    }
                    if previous != (self.repair_kind, self.sample_offset) {
                        self.detail_mode = false;
                        self.repair_cores.clear();
                        self.clear_review();
                        self.preview_version.clear();
                    }
                    if self.repair_kind.is_empty() && ui.checkbox(&mut self.detail_mode, "保护母版纹理与反光").changed() {
                        self.repair_cores.clear();
                        self.clear_review();
                        self.preview_version.clear();
                    }
                    if self.detail_mode {
                        ui.small("留空只融合细节。要修正明确的点或笔画，填入母版坐标，每个框依次为左、上、宽、高。");
                        let edit = egui::TextEdit::singleline(&mut self.repair_cores)
                            .hint_text("[[100,80,6,5],[128,80,6,5]]");
                        if ui.add(edit).changed() {
                            self.clear_review();
                            self.preview_version.clear();
                        }
                        ui.small("小框必须位于可编辑区内部，四周留出过渡空间。预览后检查笔画和高光。");
                    }
                }
                ui.small("手动平移或缩放时保留手动对齐。请复核字迹、遮挡和边界。");
            } else {
                ui.checkbox(&mut self.tone_enabled, "边缘亮度与颜色融合");
                if self.tone_enabled {ui.horizontal_wrapped(|ui|{ui.add(egui::Slider::new(&mut self.tone_strength,0.0..=1.0).text("融合强度"));ui.add(egui::DragValue::new(&mut self.tone_max_shift).range(0.0..=32.0).prefix("单通道最大偏移 "));});}
            }
            let bad_focus = self.detail_mode && !self.repair_cores.trim().is_empty()
                && serde_json::from_str::<Vec<[u32;4]>>(&self.repair_cores).map_or(true, |v|
                    v.is_empty() || v.len() > 128 || v.iter().any(|r| !(1..=256).contains(&r[2]) || !(1..=256).contains(&r[3])));
            if bad_focus { ui.label("请按示例填写小框，宽高应为 1 到 256 像素。"); }
            let local = matches!(self.repair_kind, "strand" | "sample" | "fine_light" | "soft_print");
            let ready = (local || !self.selected_candidate.is_empty())
                && (self.repair_kind.is_empty() || !self.mask_id.is_empty())
                && (self.repair_kind != "sample" || self.sample_offset != [0; 2]);
            let can_probe = ready && self.adaptive_patch && !self.mask_id.is_empty()
                && !self.mask_dirty && !bad_focus;
            if self.adaptive_patch && self.repair_kind.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("试算时核对");
                    for (key, name) in [("", "常规"), ("clean", "去除残痕"), ("soften", "柔化硬边"),
                                        ("light", "恢复受光"), ("detail", "恢复纹样")] {
                        if ui.selectable_value(&mut self.review_goal, key, name).changed() {
                            self.probe_pending = None;
                            self.probe = None;
                        }
                    }
                });
            } else {
                self.review_goal = "";
            }
            if can_probe && !local && !self.review_tracks.is_empty() {
                let mut checked=self.registered_candidate.as_ref()==Some(&self.selected_candidate);
                if ui.checkbox(&mut checked,"素材与底图已逐像素对齐，按原亮度核对细节").changed(){
                    self.registered_candidate=checked.then(||self.selected_candidate.clone());
                    self.probe_pending=None;
                }
            }
            if self.probe.as_ref().is_some_and(|p| !can_probe || p.request!=self.probe_binding()
                    || p.hash!=self.source_sha256) {
                self.probe=None;
            }
            if self.adaptive_patch {
                if ui.add_enabled(can_probe, egui::Button::new("试算局部（不建版本）")).clicked() {
                    let mut q=self.probe_binding();
                    if super::patch_binding::normalized(&q).is_some() {
                        self.probe=None;
                        self.probe_pending=Some(q.clone());
                        q["op"]=json!("quality_patch_probe");
                        request=Some(q);
                    } else {
                        self.aborted("请检查回贴模式、选区和取样参数。");
                    }
                }
                if let Some(probe)=&self.probe && let Some(kind)=probe.show(ui) {
                    self.clear_review();
                    self.preview_version.clear();
                    self.repair_kind=kind;
                }
            }
            let preview = ui.add_enabled(ready && !self.mask_dirty && !bad_focus,
                egui::Button::new("生成对齐融合版本并检查接缝"));
            self.controls["patch_preview"] = json!([preview.rect.min.x,preview.rect.min.y,preview.rect.max.x,preview.rect.max.y]);
            if preview.clicked() {
                self.clear_review();
                request = Some(self.patch_request());
            }
            if local {
                ui.small("本图取材，无需外部候选。生成后需看图验收，不自动采用。");
            } else {
                ui.small("只生成待验收版本，不自动采用。选择与当前责任区同一局部任务的候选。对齐和融合均需看图验收。");
            }
            if let Some(d)=self.response.pointer("/result/diagnostics"){
                if let Some(total) = d.pointer("/effect/warnings").and_then(Value::as_u64) {
                    if total > 0 {
                        ui.label(format!("{total} 个区域变化很弱、未变化或无法测量。请检查目标是否仍在。"));
                    } else {
                        ui.small("选区有可见像素变化。请核对目标、纹理与接缝。");
                    }
                }
                let before=d.get("seam_before").and_then(Value::as_f64).unwrap_or(0.0);
                let after=d.get("seam_after").and_then(Value::as_f64).unwrap_or(0.0);
                if let Some(local) = d.get("adaptive") {
                    let count = local["components"].as_array().map_or(0, Vec::len);
                    let moved = local["translated"].as_u64().unwrap_or(0);
                    ui.label(format!("局部融合 {count} 区，其中 {moved} 区自动平移。其余沿用输入位置。"));
                }
                ui.label(format!("候选边界像素差异：{before:.2} → {after:.2}"));
                ui.small("比较候选融合前后的责任区内缘；计算发生在羽化与回贴强度之前。");
                if let Some(count)=self.response.pointer("/result/report/metrics/changed_pixels").and_then(Value::as_u64){ui.label(format!("本轮改变像素数：{count}"));}
                egui::CollapsingHeader::new("详细参数").show(ui,|ui|{ui.monospace(serde_json::to_string_pretty(d).unwrap_or_default());});
            }
        });
        self.record_header("section_2", section2.header_response.rect);
        let section3 = egui::CollapsingHeader::new("3 · 固定高度对照与问题返修")
            .default_open(true)
            .show(ui, |ui| {
                let versions = status
                    .get("versions")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let previous_version = self.preview_version.clone();
                egui::ComboBox::from_id_salt("ns-quality-version")
                    .selected_text(if self.preview_version.is_empty() {
                        "选择验收版本"
                    } else {
                        &self.preview_version
                    })
                    .width(400.0)
                    .show_ui(ui, |ui| {
                        for v in &versions {
                            ui.selectable_value(
                                &mut self.preview_version,
                                s(v, "id").into(),
                                format!("{} · {}", s(v, "id"), s(v, "note")),
                            );
                        }
                    });
                if previous_version != self.preview_version {
                    self.clear_review();
                    self.assets.retain(|(role, _, _)| role == "plan");
                }
                ui.horizontal_wrapped(|ui| {
                    let report_button = ui.add_enabled(
                        !self.preview_version.is_empty(),
                        egui::Button::new("生成全图与风险裁片对照"),
                    );
                    self.controls["quality_report"] = json!([
                        report_button.rect.min.x,
                        report_button.rect.min.y,
                        report_button.rect.max.x,
                        report_button.rect.max.y
                    ]);
                    if report_button.clicked() {
                        request = Some(self.report_request());
                        self.clear_review();
                    }
                    ui.checkbox(&mut self.detail, "裁片原尺寸");
                    ui.selectable_value(&mut self.compare_mode, "切换".into(), "切换");
                    ui.selectable_value(&mut self.compare_mode, "并排".into(), "并排");
                    ui.selectable_value(&mut self.compare_mode, "叠图".into(), "叠图");
                    ui.selectable_value(&mut self.compare_mode, "变化热图".into(), "变化热图");
                    if self.compare_mode == "叠图" {
                        ui.add(egui::Slider::new(&mut self.blend, 0.0..=1.0).text("结果不透明度"));
                    }
                });
                self.review_images(ui, height);
                ui.horizontal_wrapped(|ui| {
                    ui.label("问题框（母版 px）");
                    for (i, n) in self.issue_rect.iter_mut().enumerate() {
                        if ui
                            .add(egui::DragValue::new(n).range(if i < 2 {
                                0..=100000
                            } else {
                                1..=100000
                            }))
                            .changed()
                        {
                            self.issue_rect_active = true;
                        }
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.issue_label)
                        .hint_text("问题，例如：地板接缝 / 手腕袖口衔接")
                        .desired_width(f32::INFINITY),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut self.issue_notes)
                        .hint_text("观察依据与本轮修复目标")
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                if ui
                    .add_enabled(
                        !self.preview_version.is_empty() && !self.issue_label.trim().is_empty(),
                        egui::Button::new("保存定点问题与证据"),
                    )
                    .clicked()
                {
                    let mut q = self.request("issue_add");
                    q["version_id"] = json!(self.preview_version);
                    q["rect"] = json!(self.issue_rect);
                    q["label"] = json!(self.issue_label);
                    q["notes"] = json!(self.issue_notes);
                    if !self.report_id.is_empty() {
                        q["evidence_report_id"] = json!(self.report_id);
                    }
                    request = Some(q);
                }
                for issue in self
                    .state
                    .get("issues")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                {
                    ui.group(|ui| {
                        ui.label(format!(
                            "{} · {} · {}",
                            s(&issue, "id"),
                            s(&issue, "state"),
                            s(&issue, "label")
                        ));
                        ui.small(s(&issue, "notes"));
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    s(&issue, "version_id") == self.base
                                        && s(&issue, "state") == "open",
                                    egui::Button::new("从此问题准备局部返修"),
                                )
                                .clicked()
                            {
                                let mut q = self.request("issue_prepare");
                                q["issue_id"] = issue["id"].clone();
                                q["padding"] = json!(self.padding);
                                if let Some(r) = issue
                                    .get("rect")
                                    .and_then(Value::as_array)
                                    .filter(|r| r.len() == 4)
                                {
                                    let rr = [
                                        r[0].as_i64().unwrap_or(0) as i32,
                                        r[1].as_i64().unwrap_or(0) as i32,
                                        r[2].as_i64().unwrap_or(1) as i32,
                                        r[3].as_i64().unwrap_or(1) as i32,
                                    ];
                                    q["target_size"] = json!(super::fit_target_size(
                                        rr,
                                        self.padding,
                                        self.long_edge
                                    ));
                                }
                                request = Some(q);
                            }
                            if ui
                                .add_enabled(
                                    s(&issue, "state") != "dismissed"
                                        && !self.issue_notes.trim().is_empty(),
                                    egui::Button::new("记录原因并忽略"),
                                )
                                .clicked()
                            {
                                let mut q = self.request("issue_update");
                                q["issue_id"] = issue["id"].clone();
                                q["state"] = json!("dismissed");
                                q["notes"] = json!(self.issue_notes);
                                request = Some(q);
                            }
                            if ui
                                .add_enabled(
                                    s(&issue, "state") != "open",
                                    egui::Button::new("重新打开问题"),
                                )
                                .clicked()
                            {
                                let mut q = self.request("issue_update");
                                q["issue_id"] = issue["id"].clone();
                                q["state"] = json!("open");
                                q["notes"] = json!(self.issue_notes);
                                request = Some(q);
                            }
                            if ui
                                .add_enabled(
                                    !self.preview_version.is_empty() && !self.report_id.is_empty(),
                                    egui::Button::new("用当前复核证据标记已修复"),
                                )
                                .clicked()
                            {
                                let mut q = self.request("issue_update");
                                q["issue_id"] = issue["id"].clone();
                                q["state"] = json!("resolved");
                                q["repaired_version"] = json!(self.preview_version);
                                q["evidence_report_id"] = json!(self.report_id);
                                q["notes"] = json!(self.issue_notes);
                                request = Some(q);
                            }
                        });
                        if s(&issue, "version_id") != self.base {
                            ui.small("需先将该问题所属版本设为母版，再准备返修任务。");
                        }
                    });
                }
            });
        self.record_header("section_3", section3.header_response.rect);
        let section4 = egui::CollapsingHeader::new("4 · 基础精修配方").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("读取基础预设").clicked() {
                    request = Some(self.request("preset_list"));
                }
                egui::ComboBox::from_id_salt("ns-quality-preset")
                    .selected_text(&self.preset_id)
                    .show_ui(ui, |ui| {
                        for p in self
                            .state
                            .get("presets")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default()
                        {
                            ui.selectable_value(
                                &mut self.preset_id,
                                s(&p, "id").into(),
                                s(&p, "label"),
                            );
                        }
                    });
                if ui.button("载入配方").clicked() {
                    let mut q = self.request("preset_apply");
                    q["id"] = json!(self.preset_id);
                    request = Some(q);
                }
                if ui
                    .add_enabled(
                        !self.preset_prompt.is_empty(),
                        egui::Button::new("复制提示词"),
                    )
                    .clicked()
                {
                    ui.ctx().copy_text(self.preset_prompt.clone());
                }
                let saved_plan=ui.add_enabled(!self.local_task_draft, egui::Button::new("按已保存配方建立计划"));
                #[cfg(test)] {self.controls["test_saved_plan"]=json!([saved_plan.rect.min.x,saved_plan.rect.min.y,saved_plan.rect.max.x,saved_plan.rect.max.y]);}
                if saved_plan.clicked() {
                    let mut q = self.request("preset_apply");
                    q["id"] = json!(self.preset_id);
                    q["create_plan"] = json!(true);
                    request = Some(q);
                }
            });
            if self.local_task_draft {ui.small("当前是个人或组合草稿；请在上方使用‘记录区域精修计划’，不会套用其他已保存配方。");}
            ui.horizontal_wrapped(|ui| {
                ui.label("预设标识");
                ui.text_edit_singleline(&mut self.preset_id);
                ui.label("显示名称");
                ui.text_edit_singleline(&mut self.preset_label);
            });
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.preset_mode, "natural".into(), "自然美型");
                ui.selectable_value(&mut self.preset_mode, "highp".into(), "高P精修");
                ui.separator();
                ui.selectable_value(&mut self.preset_scope, "local".into(), "局部");
                ui.selectable_value(&mut self.preset_scope, "whole".into(), "全图");
            });
            ui.add(
                egui::TextEdit::multiline(&mut self.preset_prompt)
                    .hint_text("精修目标与模型提示词")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.preset_protect)
                    .hint_text("保留项，每行一项")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.preset_risks)
                    .hint_text("验收重点，每行一项")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY),
            );
            if ui
                .add_enabled(
                    !self.preset_id.is_empty() && !self.preset_label.is_empty(),
                    egui::Button::new("保存本地配方（不含路径或密钥）"),
                )
                .clicked()
            {
                let mut q = self.request("preset_save");
                q["id"] = json!(self.preset_id);
                q["label"] = json!(self.preset_label);
                q["recipe"] = self.recipe();
                request = Some(q);
            }
            ui.separator();
            ui.strong("跨项目个人基础配方");
            ui.small("保存提示词、保护说明和回贴参数；不包含光色参数或完整流程。不复用旧图位移、蒙版或坐标。");
            ui.small("真人与手办分开保留当前表单草稿；切换类别会恢复各自草稿。草稿需保存后才可跨项目使用。");
            ui.horizontal_wrapped(|ui| {
                if ui.selectable_label(self.personal_subject_kind == "portrait", "真人／Cos").clicked() {
                    self.switch_personal_subject("portrait");
                }
                if ui.selectable_label(self.personal_subject_kind == "figurine", "手办").clicked() {
                    self.switch_personal_subject("figurine");
                }
            });
            if self.personal_subject_kind == "figurine" {
                ui.small("手办：不变形，不含旧图坐标；仅作已选任务与回贴的基础配方。");
            }
            let presets = self.state.get("personal_presets").and_then(Value::as_array).cloned().unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                if ui.button("读取个人配方").clicked() {
                    request = Some(self.request("personal_preset_list"));
                }
                egui::ComboBox::from_id_salt("ns-personal-preset")
                    .selected_text(if self.personal_preset_id.is_empty() { "选择个人配方" } else { &self.personal_preset_id })
                    .show_ui(ui, |ui| {
                        for p in presets.iter().filter(|p| s(p, "subject_kind") == self.personal_subject_kind) {
                            ui.selectable_value(&mut self.personal_preset_id, s(p, "id").into(), s(p, "label"));
                        }
                    });
                if ui.add_enabled(!self.personal_preset_id.is_empty(), egui::Button::new("载入个人配方")).clicked() {
                    let mut q = self.request("personal_preset_apply");
                    q["id"] = json!(self.personal_preset_id);
                    q["subject_kind"] = json!(self.personal_subject_kind);
                    self.personal_loaded = None;
                    self.personal_pending_apply = Some((self.personal_preset_id.clone(), self.personal_subject_kind.clone()));
                    request = Some(q);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("个人配方标识");
                ui.text_edit_singleline(&mut self.personal_preset_id);
                if ui.add_enabled(!self.personal_preset_id.is_empty() && !self.preset_label.is_empty(), egui::Button::new("保存为个人配方")).clicked() {
                    request = Some(self.personal_save_request(false));
                }
                let loaded = self.personal_loaded.as_ref().is_some_and(|(id, subject)| id == &self.personal_preset_id && subject == &self.personal_subject_kind);
                if ui.add_enabled(loaded && !self.preset_label.is_empty(), egui::Button::new("更新所选个人配方")).clicked() {
                    request = Some(self.personal_save_request(true));
                }
            });
        });
        self.record_header("section_4", section4.header_response.rect);
        request
    }
    fn record_header(&mut self, key: &str, rect: Rect) {
        self.controls[key] = json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y]);
    }
    fn canvas(&mut self, ui: &mut egui::Ui, height: u32) {
        let Some(tex) = self.base_texture.as_ref() else {
            ui.label("请刷新当前母版，加载原片预览。");
            return;
        };
        // Relative content position cancels the outer scroll offset, keeping canvas
        // height stable while scrolling. Leave room for the editor's parameter footer.
        let above = (ui.cursor().top() - self.source_content_top).max(0.0);
        let remaining = (self.source_viewport_height - above - 76.0).max(120.0);
        // A protection draft needs enough image to inspect its edges.  The
        // enclosing page scrolls, so this does not hide the controls above it.
        let editing_protection = !self.saved_snapshot && self.regions.iter().any(|r|
            r.mode == Mode::Protect && r.shape == "rect" && r.rect.is_some());
        let h = draft_canvas_height(height, ui.ctx().pixels_per_point(), remaining, editing_protection);
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(120.0), h),
            Sense::click_and_drag(),
        );
        self.canvas_rect = Some([rect.min.x, rect.min.y, rect.max.x, rect.max.y]);
        let mut transform = CanvasTransform {
            image: [self.dimensions[0] as f32, self.dimensions[1] as f32],
            viewport: rect,
            zoom: self.zoom,
            pan: self.pan,
        };
        // Keep the mapping fixed while a primary-button stroke/rectangle is
        // in progress, including the short press-to-drag threshold interval.
        if response.hovered()
            && !ui.input(|i| i.pointer.primary_down())
            && self.pending_start.is_none()
        {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta.abs() > 0.0 {
                let next = (self.zoom * (delta * 0.003).exp()).clamp(0.5, 12.0);
                if let Some(p) = response.hover_pos() {
                    let v = p - rect.center() - self.pan;
                    self.pan += v * (1.0 - next / self.zoom);
                }
                self.zoom = next;
                transform.zoom = next;
                transform.pan = self.pan;
            }
        }
        let cancelled = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::PointerGone | egui::Event::WindowFocused(false)))
            || ((i.pointer.primary_down() || self.pending_start.is_some())
                && (i.events.iter().any(|e| matches!(e, egui::Event::PointerButton {button,pressed:true,..} if *button != egui::PointerButton::Primary))
                    || [egui::PointerButton::Middle, egui::PointerButton::Secondary, egui::PointerButton::Extra1,
                        egui::PointerButton::Extra2].iter().any(|button| i.pointer.button_down(*button)))))
            || self.gesture.is_some_and(|(tool, mode)| tool != self.tool || mode != self.mode);
        if cancelled {
            self.pending_start = None;
            self.gesture = None;
            self.drawing_start = None;
            self.drawing_end = None;
            self.active_stroke = None;
        }
        if !cancelled
            && self.tool != Tool::Pan
            && response.hovered()
            && let Some(press) = ui.input(|i| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } => Some(*pos),
                    _ => None,
                })
            })
            && transform.native(press).is_some()
        {
            // Rectangles use half-open boundaries at either end, including
            // reverse drags beginning at the image's right/bottom edge.
            let p = if matches!(self.tool, Tool::Rect | Tool::Ellipse | Tool::Issue) {
                transform.native_boundary_clamped(press)
            } else {
                transform.native_clamped(press)
            };
            self.pending_start = Some(p);
            self.gesture = Some((self.tool, self.mode));
        }
        let pan_drag = (self.tool == Tool::Pan
            && response.dragged_by(egui::PointerButton::Primary))
            || response.dragged_by(egui::PointerButton::Middle);
        if pan_drag {
            self.pan += ui.input(|i| i.pointer.delta());
            transform.pan = self.pan;
        } else if !cancelled {
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = self.pending_start
                && let Some((tool, mode)) = self.gesture
            {
                self.drawing_start = Some(p);
                self.drawing_end = Some(p);
                if tool == Tool::Brush {
                    self.active_stroke = Some(Brush {
                        mode,
                        points: vec![p],
                        radius: self.brush_radius,
                    });
                }
            }
            if response.dragged_by(egui::PointerButton::Primary)
                && self.drawing_start.is_some()
                && let Some(p) = response.interact_pointer_pos()
            {
                let p = if self.gesture.is_some_and(|(tool, _)| {
                    matches!(tool, Tool::Rect | Tool::Ellipse | Tool::Issue)
                }) {
                    transform.native_boundary_clamped(p)
                } else {
                    transform.native_clamped(p)
                };
                self.drawing_end = Some(p);
                if let Some(stroke) = &mut self.active_stroke
                    && stroke
                        .points
                        .last()
                        .is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) >= 1.0)
                {
                    stroke.points.push(p);
                }
            }
            if response.drag_stopped_by(egui::PointerButton::Primary) {
                // The release can be farther away than the final move event,
                // and may be outside the viewport; clamp to source bounds.
                if self.drawing_start.is_some()
                    && let Some(p) = response.interact_pointer_pos()
                {
                    let p = if self.gesture.is_some_and(|(tool, _)| {
                        matches!(tool, Tool::Rect | Tool::Ellipse | Tool::Issue)
                    }) {
                        transform.native_boundary_clamped(p)
                    } else {
                        transform.native_clamped(p)
                    };
                    self.drawing_end = Some(p);
                    if let Some(stroke) = &mut self.active_stroke
                        && stroke
                            .points
                            .last()
                            .is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) >= 1.0)
                    {
                        stroke.points.push(p);
                    }
                }
                if let (Some(a), Some(b)) = (self.drawing_start.take(), self.drawing_end.take()) {
                    let r = bounded_rect(a, b, self.dimensions);
                    match self.gesture.map(|(tool, _)| tool).unwrap_or(self.tool) {
                        Tool::Rect | Tool::Ellipse => {
                            self.regions.push(Region {
                                mode: self.gesture.map(|(_, mode)| mode).unwrap_or(self.mode),
                                shape:
                                    if self.gesture.is_some_and(|(tool, _)| tool == Tool::Rect) {
                                        "rect"
                                    } else {
                                        "ellipse"
                                    }
                                    .into(),
                                rect: Some(r),
                                points: Vec::new(),
                            });
                            self.mark_history.push(false);
                            self.mask_dirty = true;
                        }
                        Tool::Issue => {
                            self.issue_rect = r;
                            self.issue_rect_active = true;
                        }
                        _ => {}
                    }
                }
                if let Some(stroke) = self.active_stroke.take() {
                    self.strokes.push(stroke);
                    self.mark_history.push(true);
                    self.mask_dirty = true;
                }
            }
            if response.clicked()
                && self.tool == Tool::Polygon
                && self.pending_start.is_some()
                && let Some(p) = response
                    .interact_pointer_pos()
                    .and_then(|p| transform.native(p))
            {
                self.polygon.push(p);
            }
            if response.clicked()
                && self.tool == Tool::Brush
                && self.pending_start.is_some()
                && let Some(p) = response
                    .interact_pointer_pos()
                    .and_then(|p| transform.native(p))
            {
                self.strokes.push(Brush {
                    mode: self.mode,
                    points: vec![p],
                    radius: self.brush_radius,
                });
                self.mark_history.push(true);
                self.drawing_start = None;
                self.drawing_end = None;
                self.active_stroke = None;
                self.mask_dirty = true;
            }
        }
        if ui.input(|i| i.pointer.button_released(egui::PointerButton::Primary)) {
            self.pending_start = None;
            self.gesture = None;
            self.drawing_start = None;
            self.drawing_end = None;
            self.active_stroke = None;
        }
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, Color32::from_gray(24));
        painter.image(
            tex.id(),
            transform.image_rect(),
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        for (index, region) in self.regions.iter().enumerate() {
            let color = region.mode.color();
            if let Some(r) = region.rect {
                let rr = transform.native_rect(r);
                if region.shape == "ellipse" {
                    painter.add(egui::Shape::ellipse_filled(
                        rr.center(),
                        rr.size() / 2.0,
                        color.gamma_multiply(0.15),
                    ));
                    painter.add(egui::Shape::ellipse_stroke(
                        rr.center(),
                        rr.size() / 2.0,
                        Stroke::new(2.0, color),
                    ));
                } else {
                    painter.rect_filled(rr, 0.0, color.gamma_multiply(0.13));
                    painter.rect_stroke(rr, 0.0, Stroke::new(2.0, color), egui::StrokeKind::Inside);
                    if let Some(label) = protection_rect_label(index, region) {
                        // A screen-space label keeps the identifier readable at
                        // any photo zoom; this is an overlay, not image pixels.
                        let galley = painter.layout_no_wrap(label, egui::FontId::proportional(13.0), Color32::BLACK);
                        let badge = Rect::from_min_size(rr.min, galley.size() + vec2(6.0, 4.0));
                        painter.rect_filled(badge, 2.0, color);
                        painter.galley(rr.min + vec2(3.0, 2.0), galley, Color32::BLACK);
                    }
                }
            } else if region.points.len() >= 3 {
                let points: Vec<Pos2> =
                    region.points.iter().map(|p| transform.screen(*p)).collect();
                painter.add(egui::Shape::closed_line(points, Stroke::new(2.0, color)));
            }
        }
        for stroke in self.strokes.iter().chain(self.active_stroke.iter()) {
            for point in &stroke.points {
                painter.circle_filled(
                    transform.screen(*point),
                    stroke.radius * transform.scale(),
                    stroke.mode.color().gamma_multiply(0.2),
                );
            }
            if stroke.points.len() > 1 {
                painter.add(egui::Shape::line(
                    stroke.points.iter().map(|p| transform.screen(*p)).collect(),
                    Stroke::new(
                        stroke.radius * 2.0 * transform.scale(),
                        stroke.mode.color().gamma_multiply(0.16),
                    ),
                ));
            }
        }
        for (kind,pts) in &self.review_tracks {
            let color=Color32::from_rgb(255,218,77);
            let mut v:Vec<_>=pts.iter().map(|p|transform.screen([p[0] as f32,p[1] as f32])).collect();
            for pos in &v {painter.circle_stroke(*pos,3.0,Stroke::new(1.5,color));}
            if *kind=="loop" && !v.is_empty() {v.push(v[0]);}
            if *kind!="points" && v.len()>1 {painter.add(egui::Shape::line(v,Stroke::new(1.,color)));}
        }
        if self.polygon.len() > 1 {
            painter.add(egui::Shape::line(
                self.polygon.iter().map(|p| transform.screen(*p)).collect(),
                Stroke::new(2.0, self.mode.color()),
            ));
        }
        if let (Some(a), Some(b)) = (self.drawing_start, self.drawing_end) {
            painter.rect_stroke(
                transform.native_rect(bounded_rect(a, b, self.dimensions)),
                0.0,
                Stroke::new(2.0, self.mode.color()),
                egui::StrokeKind::Inside,
            );
        }
        if self.tool == Tool::Issue {
            painter.rect_stroke(
                transform.native_rect(self.issue_rect),
                0.0,
                Stroke::new(2.0, Color32::LIGHT_RED),
                egui::StrokeKind::Inside,
            );
        }
    }
    fn fit_image(&self, ui: &mut egui::Ui, tex: &TextureHandle, height: f32) {
        let scale = (ui.available_width() / tex.size_vec2().x)
            .min(height / tex.size_vec2().y)
            .min(1.0);
        ui.add(egui::Image::from_texture(tex).fit_to_exact_size(tex.size_vec2() * scale));
    }
    fn review_images(&mut self, ui: &mut egui::Ui, height: u32) {
        self.controls["compare_toggle"] = Value::Null;
        self.controls["compare_image_rect"] = Value::Null;
        self.controls["comparison_provenance"] = Value::Null;
        if let Some((versions, same)) = self.review_provenance() {
            self.controls["comparison_provenance"] = json!({"text": versions, "same_version": same});
            ui.small(versions);
            if same {
                ui.colored_label(Color32::YELLOW, "参照和待验收是同一版本，对照不会显示版本之间的变化；请改选待验收版本或重新生成适用对照。");
            }
        }
        let crop_count = self
            .assets
            .iter()
            .filter(|(r, _, _)| r.starts_with("crop-before-"))
            .count();
        if crop_count > 0 {
            ui.horizontal(|ui| {
                ui.label("检查裁片");
                ui.add(egui::DragValue::new(&mut self.crop_index).range(0..=crop_count - 1));
            });
        }
        let before_role = if self.detail {
            format!("crop-before-{}", self.crop_index)
        } else {
            "report-before".into()
        };
        let after_role = if self.detail {
            format!("crop-after-{}", self.crop_index)
        } else {
            "report-after".into()
        };
        let before = self
            .assets
            .iter()
            .find(|(r, _, _)| r == &before_role)
            .map(|(_, _, t)| t);
        let after = self
            .assets
            .iter()
            .find(|(r, _, _)| r == &after_role)
            .map(|(_, _, t)| t);
        let (Some(before), Some(after)) = (before, after) else {
            ui.small("运行复核后，在固定高度窗口查看全图和原尺寸裁片。");
            return;
        };
        if self.compare_mode == "切换" {
            if before.size() != after.size() {
                ui.small("修前和修后尺寸不一致，不能在同画布切换；请重新生成对照。");
                return;
            }
            ui.horizontal(|ui| {
                let button = ui.button("对照看图");
                self.controls["compare_toggle"] = json!([
                    button.rect.min.x, button.rect.min.y, button.rect.max.x, button.rect.max.y
                ]);
                if button.clicked() {
                    self.compare_show_before = !self.compare_show_before;
                }
                ui.label(if self.compare_show_before { "修前（参照）" } else { "修后（待验收）" });
            });
            ui.small("画布同位置切换；全图预览尚未验证完整色彩管理，请结合原图检查色调。 ");
        }
        let h = height.clamp(240, 1000) as f32 / ui.ctx().pixels_per_point().max(0.5);
        let width = ui.available_width().max(120.0);
        let heat_role = if self.detail {
            format!("crop-difference-{}", self.crop_index)
        } else {
            "report-difference".into()
        };
        let heat = self
            .assets
            .iter()
            .find(|(role, _, _)| role == &heat_role)
            .map(|(_, _, t)| t);
        if self.compare_mode == "变化热图" {
            ui.small("亮色表示像素变化的位置与幅度。");
        }
        egui::ScrollArea::both()
            .id_salt("ns-quality-detail-pan")
            .min_scrolled_height(h)
            .max_height(h)
            .show(ui, |ui| {
                if self.compare_mode == "变化热图" {
                    if let Some(heat) = heat {
                        let scale = if self.detail {
                            1.0 / ui.ctx().pixels_per_point().max(0.5)
                        } else {
                            (width / heat.size_vec2().x)
                                .min(h / heat.size_vec2().y)
                                .min(1.0)
                        };
                        ui.add(
                            egui::Image::from_texture(heat)
                                .fit_to_exact_size(heat.size_vec2() * scale),
                        );
                    }
                } else if self.compare_mode == "并排" {
                    ui.horizontal_top(|ui| {
                        for (title, t) in [("参照", before), ("待验收", after)] {
                            ui.vertical(|ui| {
                                ui.label(title);
                                let scale = if self.detail {
                                    1.0 / ui.ctx().pixels_per_point().max(0.5)
                                } else {
                                    ((width / 2.0 - 12.0) / t.size_vec2().x)
                                        .min((h - 24.0) / t.size_vec2().y)
                                        .min(1.0)
                                };
                                ui.add(
                                    egui::Image::from_texture(t)
                                        .fit_to_exact_size(t.size_vec2() * scale),
                                );
                            });
                        }
                    });
                } else if self.compare_mode == "切换" {
                    let shown = if self.compare_show_before { before } else { after };
                    let scale = if self.detail {
                        1.0 / ui.ctx().pixels_per_point().max(0.5)
                    } else {
                        (width / shown.size_vec2().x)
                            .min(h / shown.size_vec2().y)
                            .min(1.0)
                    };
                    let (rect, _) = ui.allocate_exact_size(shown.size_vec2() * scale, Sense::hover());
                    self.controls["compare_image_rect"] = json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y]);
                    ui.painter().image(shown.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                } else {
                    let scale = if self.detail {
                        1.0 / ui.ctx().pixels_per_point().max(0.5)
                    } else {
                        (width / after.size_vec2().x)
                            .min(h / after.size_vec2().y)
                            .min(1.0)
                    };
                    let (rect, _) =
                        ui.allocate_exact_size(after.size_vec2() * scale, Sense::hover());
                    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                    ui.painter().image(before.id(), rect, uv, Color32::WHITE);
                    ui.painter().image(
                        after.id(),
                        rect,
                        uv,
                        Color32::WHITE.gamma_multiply(self.blend),
                    );
                }
            });
    }
}

/// Only paths produced by the core are loaded here; called from its worker thread.
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    let mut paths = Vec::new();
    if !matches!(
        op,
        "quality_source_preview"
            | "plan_preview"
            | "region_mask"
            | "patch_preview"
            | "quality_report"
    ) {
        return paths;
    }
    let Some(r) = response.get("result") else {
        return paths;
    };
    if op == "quality_source_preview"
        && let Some(path) = r.get("path").and_then(Value::as_str)
    {
        paths.push(("quality-source-locator".into(), path.into()));
    }
    if op == "plan_preview"
        && let Some(path) = r.get("path").and_then(Value::as_str)
    {
        paths.push(("plan".into(), path.into()));
    }
    if op == "region_mask"
        && let Some(mask) = r.get("mask")
    {
        for (role, key) in [
            ("mask-overlay", "overlay_path"),
            ("mask-target", "mask_path"),
            ("mask-protect", "protect_path"),
        ] {
            if let Some(path) = mask.get(key).and_then(Value::as_str) {
                paths.push((role.into(), path.into()));
            }
        }
    }
    if matches!(op, "patch_preview" | "quality_report")
        && let Some(report) = r.get("report")
    {
        for (role, key) in [
            ("report-before", "before_path"),
            ("report-after", "after_path"),
            ("report-overlay", "overlay_path"),
            ("report-difference", "difference_path"),
        ] {
            if let Some(p) = report.get(key).and_then(Value::as_str) {
                paths.push((role.into(), p.into()));
            }
        }
        if let Some(crops) = report.get("crops").and_then(Value::as_array) {
            for (i, c) in crops.iter().take(32).enumerate() {
                for (role, key) in [
                    ("crop-before", "before_path"),
                    ("crop-after", "after_path"),
                    ("crop-difference", "difference_path"),
                ] {
                    if let Some(p) = c.get(key).and_then(Value::as_str) {
                        paths.push((format!("{role}-{i}"), p.into()));
                    }
                }
            }
        }
    }
    paths
}

pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "quality_state"
            | "quality_selection_draft"
            | "quality_coverage_check"
            | "quality_patch_probe"
            | "quality_source_preview"
            | "quality_mask_inspect"
            | "quality_mask_refine"
            | "quality_mask_refine_guarded"
            | "region_mask"
            | "plan_preview"
            | "patch_preview"
            | "quality_report"
            | "issue_add"
            | "issue_update"
            | "issue_prepare"
            | "preset_list"
            | "preset_save"
            | "preset_apply"
            | "personal_preset_list"
            | "personal_preset_save"
            | "personal_preset_apply"
            | "prepare_patch"
            | "import_candidate"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_track_is_probe_only() {
        let mut p=QualityPanel{dimensions:[20,20],adaptive_patch:true,selected_candidate:"c".into(),..Default::default()};
        p.polygon=vec![[1.,2.],[19.9,6.]];
        p.record_track("band");
        assert!(p.polygon.is_empty() && p.regions.is_empty());
        assert_eq!(p.probe_binding()["review_tracks"][0]["points"],json!([[1,2],[19,6]]));
        assert!(p.patch_request().get("review_tracks").is_none());
        p.registered_candidate=Some("c".into());
        assert_eq!(p.probe_binding()["registered_review"],true);
        p.selected_candidate="d".into();
        assert_eq!(p.probe_binding()["registered_review"],false);
        p.sync("project","new",[20,20],None);
        assert!(p.review_tracks.is_empty());
    }
    #[test]
    fn goal_only_affects_general_probe_binding() {
        let mut p = QualityPanel { adaptive_patch:true, review_goal:"light", ..Default::default() };
        assert_eq!(p.probe_binding()["review_goal"], "light");
        assert!(p.patch_request().get("review_goal").is_none());
        p.repair_kind="sheer";
        assert!(p.probe_binding().get("review_goal").is_none());
        p.reset_detail();
        assert!(p.probe_binding().get("review_goal").is_none());
    }
    #[test]
    fn patch_starts_preserve_scope_and_drop_obsolete_review() {
        for &start in PATCH_STARTS {
            let mut p = QualityPanel {
                adaptive_patch: true, mask_id: "mask".into(), mask_dirty: false,
                job_id: "job".into(), base: "base".into(), project: "demo".into(),
                alignment: [2., -1., 1.], opacity: 0.25, feather: 9.,
                preview_version: "old".into(), report_id: "report".into(),
                detail_mode: true, repair_cores: "[[1,2,3,4]]".into(),
                sample_offset: [-2, 5], ..QualityPanel::default()
            };
            p.apply_patch_start(start);
            if start.needs_source {
                assert_eq!(p.preview_version, "old");
                assert_eq!(p.opacity, 0.25);
            }
            p.selected_candidate = "source".into();
            p.apply_patch_start(start);
            let req = p.patch_request();
            assert_eq!(req["candidate_id"], if start.needs_source { json!("source") } else { Value::Null });
            assert_eq!(req["mask_id"], "mask");
            assert_eq!(req["repair_kind"], start.kind);
            assert_eq!(p.alignment, [2., -1., 1.]);
            assert_eq!(p.opacity, start.opacity);
            assert_eq!(p.feather, start.feather);
            assert!(p.report_id.is_empty() && p.preview_version.is_empty());
            assert!(p.repair_cores.is_empty() && !p.detail_mode && !p.mask_dirty);
            assert_eq!(p.sample_offset, [0, 0]);
            assert!(super::super::patch_binding::normalized(&req).is_some());
        }
    }
    #[test]
    fn hints_are_reviewed_once_for_the_unchanged_polygon_only() {
        let mut panel = QualityPanel {dimensions:[300,500], plan_authority:Some(json!({})), ..Default::default()};
        panel.regions.push(Region{shape:"polygon".into(),mode:Mode::Target,rect:None,points:vec![[0.,0.],[200.,0.],[120.,400.],[0.,400.]]});
        panel.response = json!({"result":{"margin_hints":[{"region_index":0,"side_index":1,"region":{"mode":"target","shape":"polygon","points":[[198,0],[119,400],[125,400],[217,0]]}}]}});
        assert!(!panel.accept_margin_hint(0));
        panel.plan_binding = Some(panel.plan_scope());
        panel.regions[0].points[0][0] = 4.0;
        assert!(!panel.accept_margin_hint(0));
        panel.regions[0].points[0][0] = 0.0;
        assert!(panel.accept_margin_hint(0));
        assert!(panel.plan_binding.is_none() && panel.mask_dirty);
        assert!(!panel.accept_margin_hint(0));
        assert_eq!(panel.regions.len(),2);
    }
    #[test]
    fn sample_reads_master_without_candidate_and_resets() {
        let mut p = QualityPanel {
            adaptive_patch: true,
            repair_kind: "sample",
            sample_offset: [7, -3],
            selected_candidate: "ignored".into(),
            ..Default::default()
        };
        let q = p.patch_request();
        assert!(q["candidate_id"].is_null());
        assert_eq!(q["sample_offset"], json!([7,-3]));
        p.reset_detail();
        assert!(p.patch_request().get("repair_kind").is_none());
        assert_eq!(p.sample_offset, [0,0]);
    }
    #[test]
    #[ignore = "requires NS_PROBE_PAIRS captured from the Python core"]
    fn real_patch_probe_roundtrip() {
        let file=std::env::var("NS_PROBE_PAIRS").unwrap();
        let rows: Vec<Value>=serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        assert!(!rows.is_empty());
        for row in rows {
            let q=&row["request"];
            let r=&row["response"]["result"];
            let ctx=egui::Context::default();
            let mut panel=QualityPanel {project:s(q,"project").into(),base:s(q,"expected_version").into(),
                job_id:s(r,"job_id").into(),source_sha256:s(r,"base_sha256").into(),mask_id:s(q,"mask_id").into(),
                dimensions:serde_json::from_value(row["size"].clone()).unwrap(),
                selected_candidate:s(q,"candidate_id").into(),mask_dirty:false,adaptive_patch:true,
                feather:q["feather"].as_f64().unwrap() as f32,opacity:q["opacity"].as_f64().unwrap() as f32,
                ..QualityPanel::default()};
            panel.repair_kind=match s(q,"repair_kind"){
                "strand"=>"strand","gloss"=>"gloss","pattern"=>"pattern","relight"=>"relight",
                "fine_light"=>"fine_light","soft_print"=>"soft_print","chroma"=>"chroma",_=>panic!("mode"),
            };
            let req=panel.patch_request();
            panel.probe_pending=Some(req);
            panel.completed("quality_patch_probe",&row["response"],vec![],&ctx);
            assert!(panel.probe.is_some(),"{}",row["id"]);
            panel.clear_review();
            assert!(panel.probe.is_none());
        }
    }
    #[test]
    fn selection_requires_same_draft_and_keeps_protection() {
        let mut p=QualityPanel {project:"p".into(),base:"v".into(),source_sha256:"abc".into(),
            dimensions:[96,96],brush_radius:5.,plan_authority:Some(json!({"plan_id":"plan","treatment_id":null})),
            ..QualityPanel::default()};
        p.strokes.push(Brush{mode:Mode::Protect,points:vec![[0.,1.]],radius:2.});
        p.polygon=vec![[20.,20.]];
        p.record_track("points");
        let q=p.selection_request().unwrap();
        assert!(handles_response(s(&q,"op")));
        let r=json!({"base_version":"v","base_sha256":"abc","plan_id":"plan","treatment_id":null,
            "review_tracks":q["review_tracks"],"radius":q["radius"],"review_required":true,"staged":false,
            "coverage":{"screening":{"status":"no_flag"}},"trace":["pins"],"route":"quick",
            "intersects_protection":false,"add_strokes":[{"mode":"target","points":[[20,20]],"radius":5}]});
        p.selection_pending=Some((p.plan_scope(),q.clone()));
        p.brush_radius=4.;
        assert!(p.accept_selection(&r).is_none());
        p.brush_radius=5.;
        p.selection_pending=Some((p.plan_scope(),q));
        assert!(p.accept_selection(&r).is_some());
        assert_eq!(p.strokes.len(),2);
        assert_eq!(p.strokes[0].mode,Mode::Protect);
        assert!(p.mask_dirty && p.selection_request().is_none());
    }
    #[test]
    fn coverage_binds_to_marks_without_a_candidate() {
        let mut p=QualityPanel {project:"p".into(),base:"v".into(),job_id:"j".into(),
            source_sha256:"abc".into(),mask_id:"m".into(),dimensions:[96,96],mask_dirty:false,
            ..QualityPanel::default()};
        assert!(p.coverage_request().is_none());
        p.polygon=vec![[20.,20.],[60.,30.]];
        p.record_track("band");
        let q=p.coverage_request().unwrap();
        assert!(handles_response(s(&q,"op")));
        assert!(q.get("candidate_id").is_none());
        let r=json!({"base_sha256":"abc","base_version":"v","mask_id":"m","job_id":"j",
            "staged":false,"review_required":true,"final_effective_mask":false,
            "review_tracks":q["review_tracks"],"screening":{"status":"inspect"},
            "tracks":[{"warnings":[{"note":"missing"}]}]});
        assert_eq!(p.coverage_notes(&q,&r).unwrap(),vec!["missing"]);
        p.mask_dirty=true;
        assert!(p.coverage_notes(&q,&r).is_none());
        p.mask_dirty=false;
        p.review_tracks[0].1[0]=[30,30];
        assert!(p.coverage_notes(&q,&r).is_none());
        p.review_tracks[0].1[0]=[20,20];
        p.mask_id="another".into();
        assert!(p.coverage_notes(&q,&r).is_none());
    }
    #[test]
    fn patch_probe_rejects_changed_scope_parameters_and_bad_crop() {
        use base64::Engine;
        let mut panel=QualityPanel {project:"p".into(),base:"v".into(),job_id:"j".into(),
            source_sha256:"abc".into(),mask_id:"m".into(),dimensions:[96,96],mask_dirty:false,
            adaptive_patch:true,repair_kind:"strand",..QualityPanel::default()};
        let q=panel.patch_request();
        let p=super::super::patch_binding::normalized(&q).unwrap();
        let bytes=base64::engine::general_purpose::STANDARD.encode([255u8;64]);
        let r=json!({"base_sha256":"abc","base_version":"v","mask_id":"m","job_id":"j",
            "candidate_id":null,"staged":false,"outside_mask_rgba_exact":true,"review_required":true,
            "areas":[{"warnings":[]}],"crop":[0,0,4,4],"all_in_crop":true,"parameters":p,
            "before":bytes,"after":bytes});
        let ctx=egui::Context::default();
        panel.probe_pending=Some(q.clone());
        panel.completed("quality_patch_probe",&json!({"result":r}),vec![],&ctx);
        assert!(panel.probe.is_some());
        panel.probe_pending=Some(q.clone());
        panel.feather+=1.;
        panel.completed("quality_patch_probe",&json!({"result":r}),vec![],&ctx);
        assert!(panel.probe.is_none());
        for (k,v) in [("crop",json!([95,0,4,4])),("base_sha256",json!("bad")),("staged",json!(true)),
            ("after",json!("AAA=")),("mask_id",json!("other")),("candidate_id",json!("c"))] {
            let mut bad=r.clone();bad[k]=v;
            assert!(PatchProbe::read(q.clone(),&bad,&panel,&ctx).is_none(),"{k}");
        }
    }
    #[test]
    fn focused_detail_request_resets_and_rejects_bad_input() {
        let mut panel = QualityPanel {
            adaptive_patch: true,
            detail_mode: true,
            ..Default::default()
        };
        assert!(panel.patch_request().get("repair_cores").is_none());
        panel.repair_cores = "[[33,12,5,6]]".into();
        assert_eq!(panel.patch_request()["repair_cores"], json!([[33,12,5,6]]));
        panel.repair_cores = "broken".into();
        assert_eq!(panel.patch_request()["repair_cores"], json!([]));
        panel.keep_patch_color = true;
        assert!(panel.patch_request().get("detail_mode").is_none());
        panel.apply_recipe(&json!({}));
        assert!(!panel.detail_mode && panel.repair_cores.is_empty());
    }
    #[test]
    fn adaptive_blend_is_opt_in_and_resets_on_recipe() {
        let mut panel = QualityPanel {
            mask_id: "current-mask".into(),
            tone_enabled: true,
            ..Default::default()
        };
        assert!(panel.patch_request().get("adaptive").is_none());
        panel.adaptive_patch = true;
        let q = panel.patch_request();
        assert_eq!(q["adaptive"], true);
        assert_eq!(q["mask_id"], "current-mask");
        assert!(q.get("tone").is_none());
        panel.keep_patch_color = true;
        let keep = panel.patch_request();
        assert_eq!(keep["adaptive"], true);
        assert_eq!(keep["tone"], json!({"enabled":false}));
        panel.apply_recipe(&json!({"tone":{"enabled":true}}));
        assert!(!panel.keep_patch_color);
        assert!(panel.patch_request().get("adaptive").is_none());
        assert_eq!(panel.patch_request()["tone"]["enabled"], true);
    }
    #[test]
    fn workflow_preset_fills_task_fields_without_copying_picture_scope() {
        let mut p=QualityPanel::default();
        p.sync("project","v1",[128,96],None);
        p.job_id="this-image-job".into();p.mask_id="this-image-mask".into();
        let recipe=json!({"mode":"natural","scope":"local","prompt":"局部提亮","protect":["眼妆","发丝"],"risks":[{"id":"edge","label":"边缘衔接"}],"feather":7.0,"opacity":0.7,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":true,"strength":0.4,"max_shift":10.0}});
        p.apply_workflow_recipe(&recipe,"portrait");
        assert_eq!(p.preset_prompt,"局部提亮");assert_eq!(p.preset_protect,"眼妆\n发丝");assert_eq!(p.preset_risks,"边缘衔接");
        assert_eq!(p.feather,7.0);assert!((p.opacity-0.7).abs()<0.0001);assert!(p.tone_enabled);assert_eq!(p.alignment,[0.0,0.0,1.0]);
        assert_eq!(p.job_id,"this-image-job");assert_eq!(p.mask_id,"this-image-mask");
    }
    #[test]
    fn workflow_preset_disables_stale_saved_plan_button_after_subject_switch() {
        let ctx=egui::Context::default(); let mut p=QualityPanel::default();p.sync("project","v1",[128,96],None);
        let recipe=json!({"mode":"natural","scope":"local","prompt":"局部提亮","protect":["眼妆"],"risks":[{"id":"edge","label":"边缘衔接"}],"feather":7.0,"opacity":0.7,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.4,"max_shift":10.0}});
        p.apply_workflow_recipe(&recipe,"portrait");p.switch_personal_subject("figurine");p.local_task_draft=false;p.switch_personal_subject("portrait");
        assert!(p.local_task_draft);assert_eq!(p.preset_prompt,"局部提亮");
        fn frame(ctx:&egui::Context,p:&mut QualityPanel,events:Vec<egui::Event>)->Option<Value>{let mut q=None;let mut guard=None;let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.0,3200.0))),events,..Default::default()};let mut out=ctx.run_ui(input,|ui|q=p.ui(ui,&json!({}),720,3200.0,0.0,false,&super::super::Settings::default(),&mut guard));out.textures_delta.clear();q}
        fn point(p:&QualityPanel,key:&str)->egui::Pos2 {let a=p.controls[key].as_array().expect("control");egui::pos2(((a[0].as_f64().unwrap()+a[2].as_f64().unwrap())/2.0) as f32,((a[1].as_f64().unwrap()+a[3].as_f64().unwrap())/2.0) as f32)}
        fn mouse(pos:egui::Pos2,pressed:bool)->egui::Event {egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}}
        frame(&ctx,&mut p,vec![]);
        let h=point(&p,"section_4");frame(&ctx,&mut p,vec![egui::Event::PointerMoved(h),mouse(h,true)]);frame(&ctx,&mut p,vec![mouse(h,false)]);frame(&ctx,&mut p,vec![]);
        let saved=point(&p,"test_saved_plan");frame(&ctx,&mut p,vec![egui::Event::PointerMoved(saved),mouse(saved,true)]);let result=frame(&ctx,&mut p,vec![mouse(saved,false)]);assert!(result.is_none(),"stale project preset must not be invoked");
        frame(&ctx,&mut p,vec![]);
        let record=point(&p,"test_record_plan");frame(&ctx,&mut p,vec![egui::Event::PointerMoved(record),mouse(record,true)]);let request=frame(&ctx,&mut p,vec![mouse(record,false)]).expect("record plan");
        assert_eq!(request["op"],"plan");assert_eq!(request["summary"],"局部提亮");assert_eq!(request["risks"][0]["label"],"边缘衔接");
    }
    #[test]
    fn comparison_provenance_names_reference_and_detects_same_version() {
        assert!(comparison_provenance("", "target").is_none());
        assert!(comparison_provenance("reference", "").is_none());
        let (names, same) = comparison_provenance("reference", "target").unwrap();
        assert!(names.contains("参照版本：reference"));
        assert!(names.contains("待验收版本：target"));
        assert!(!same);
        assert!(comparison_provenance("v-root", "v-root").unwrap().1);
    }
    #[test]
    fn review_provenance_disappears_for_stale_selection_and_failed_report() {
        let ctx = egui::Context::default();
        let mut p = QualityPanel {preview_version:"v2".into(), report_id:"r1".into(),
            report_version:"v2".into(), report_reference:"v1".into(), compare_show_before:true,
            ..Default::default()};
        let frame = |panel: &mut QualityPanel| {
            let mut result = ctx.run_ui(egui::RawInput::default(), |ui| panel.review_images(ui, 720));
            result.textures_delta.clear();
        };
        frame(&mut p);
        assert!(p.controls["comparison_provenance"]["text"].as_str().unwrap().contains("v1"));
        p.preview_version = "v3".into();
        frame(&mut p);
        assert!(p.controls["comparison_provenance"].is_null());
        p.clear_review();
        assert!(p.report_id.is_empty() && p.report_version.is_empty() && p.report_reference.is_empty());
        assert!(!p.compare_show_before);
        frame(&mut p);
        assert!(p.controls["comparison_provenance"].is_null());
        p.report_id = "old".into(); p.report_reference = "v1".into(); p.report_version = "v3".into();
        p.completed("quality_report", &json!({"result":{"report":{"id":"wrong", "version_id":"v2", "reference_version":"v1"}}}), vec![], &ctx);
        assert!(p.report_id.is_empty() && p.report_version.is_empty() && p.report_reference.is_empty());
        frame(&mut p);
        assert!(p.controls["comparison_provenance"].is_null());
    }
    #[test]
    fn quality_toggle_uses_same_rect_and_never_mixes_report_assets() {
        let ctx = egui::Context::default();
        let texture = |name: &str, size: [usize; 2], color: Color32| {
            ctx.load_texture(name, egui::ColorImage::filled(size, color), egui::TextureOptions::LINEAR)
        };
        let before = texture("before", [80, 100], Color32::RED);
        let after = texture("after", [80, 100], Color32::BLUE);
        let mut p = QualityPanel::default();
        assert_eq!(p.compare_mode, "切换");
        p.assets.push(("report-before".into(), "before".into(), before.clone()));
        p.assets.push(("report-after".into(), "after".into(), after.clone()));
        let frame = |panel: &mut QualityPanel, events| {
            let mut result = ctx.run_ui(egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 800.0))),
                events, ..Default::default()
            }, |ui| panel.review_images(ui, 720));
            result.textures_delta.clear();
            result
        };
        let initial = frame(&mut p, vec![]);
        let initial_rect = p.controls["compare_image_rect"].clone();
        let mesh_ids = |output: egui::FullOutput| ctx.tessellate(output.shapes, output.pixels_per_point)
            .into_iter().filter_map(|x| match x.primitive { egui::epaint::Primitive::Mesh(m) => Some(m.texture_id), _ => None }).collect::<Vec<_>>();
        assert!(mesh_ids(initial).contains(&after.id()));
        let button = p.controls["compare_toggle"].as_array().unwrap();
        let pos = pos2((button[0].as_f64().unwrap() + button[2].as_f64().unwrap()) as f32 / 2.0,
                       (button[1].as_f64().unwrap() + button[3].as_f64().unwrap()) as f32 / 2.0);
        let event = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let _ = frame(&mut p, vec![egui::Event::PointerMoved(pos), event(true)]);
        let result = frame(&mut p, vec![event(false)]);
        assert!(p.compare_show_before);
        assert_eq!(p.controls["compare_image_rect"], initial_rect);
        assert!(mesh_ids(result).contains(&before.id()));
        let _ = frame(&mut p, vec![egui::Event::PointerMoved(pos), event(true)]);
        let result = frame(&mut p, vec![event(false)]);
        assert!(!p.compare_show_before);
        assert_eq!(p.controls["compare_image_rect"], initial_rect);
        assert!(mesh_ids(result).contains(&after.id()));
        p.compare_show_before = true;
        p.preview_version = "new-v".into();
        p.completed("quality_report", &json!({"result":{"report":{"id":"new", "version_id":"new-v", "reference_version":"base"}}}), vec![], &ctx);
        assert!(!p.compare_show_before);
        assert!(!p.assets.iter().any(|(role, _, _)| role.starts_with("report-")));
        let _ = frame(&mut p, vec![]);
        assert!(p.controls["compare_toggle"].is_null());
        p.assets.push(("report-before".into(), "before".into(), before));
        p.assets.push(("report-after".into(), "after".into(), texture("mismatch", [70, 100], Color32::BLUE)));
        let _ = frame(&mut p, vec![]);
        assert!(p.controls["compare_toggle"].is_null());
        assert!(p.controls["compare_image_rect"].is_null());
        p.compare_show_before = true;
        p.completed("patch_preview", &json!({"result":{"report":{"id":"patch", "version_id":"patch-v", "reference_version":"base"}}}), vec![], &ctx);
        assert!(!p.compare_show_before);
        p.preview_version = "current-v".into();
        p.report_id = "old-report".into();
        p.completed("quality_report", &json!({"result":{"report":{"id":"stale", "version_id":"old-v", "reference_version":"base"}}}), vec![], &ctx);
        assert!(p.report_id.is_empty());
        assert!(p.error);
    }
    #[test]
    #[ignore = "requires NS_REAL_MASK_METADATA: isolated project.json metadata only"]
    fn real_saved_polygon_mask_binds_after_restore() {
        let path=std::env::var("NS_REAL_MASK_METADATA").unwrap();
        let status:Value=serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mask=status["quality_masks"].as_array().unwrap().iter().find(|m|s(m,"id")=="mask-ea6d148b32e04d8cbd9d6156d8ec9500").unwrap();
        let base=s(mask,"base_version");let version=status["versions"].as_array().unwrap().iter().find(|v|s(v,"id")==base).unwrap();
        let mut panel=QualityPanel::default();panel.sync("isolated-metadata",base,[6144,8160],None);
        panel.bind_source_hash(s(&version["image"],"sha256"));panel.restore_mask(mask);
        panel.sync_mask_inspection(&status);
        if panel.inspect()["mask_inspect"]["available"] == false {
            let restored=json!(panel.regions);
            assert_ne!(restored,mask["regions"]);
            let mut proof=status.clone();let m=proof["quality_masks"].as_array_mut().unwrap().iter_mut().find(|m|s(m,"id")=="mask-ea6d148b32e04d8cbd9d6156d8ec9500").unwrap();
            m["regions"]=restored;
            panel.sync_mask_inspection(&proof);
            assert_eq!(panel.inspect()["mask_inspect"]["available"],true,"only changing JSON number representation must restore binding");
            panic!("real saved polygon integer-to-float representation prevented binding");
        }
        assert_eq!(panel.inspect()["mask_inspect"]["available"],true,"restored polygon must bind");
    }
    #[test]
    fn async_reinspection_callback_requires_original_guarded_core_and_keeps_small_compatibility() {
        use std::time::{SystemTime,UNIX_EPOCH};
        for case in 0..4 {
            let dir=std::env::temp_dir().join(format!("ns-reinspect-{}-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),case));
            std::fs::create_dir(&dir).unwrap();
            let (inspect,response,assets,binding)=super::super::mask_inspect::tests::pending_callback_fixture(&dir.to_string_lossy());
            let original=super::super::GuardedCoreIdentity {configured:"core".into(),canonical:dir.join("core"),arguments:vec!["request".into()],sha256:"a".repeat(64)};
            let mut other=original.clone();other.sha256="b".repeat(64);
            let guarded=case!=3;
            let mut panel=QualityPanel {mask_inspect:inspect,mask_refine:super::super::mask_refine::Refinement::pending_reinspection_fixture(&binding,&original,guarded),..Default::default()};
            let (tx,rx)=std::sync::mpsc::channel();std::thread::spawn(move||tx.send((response,assets)).unwrap()).join().unwrap();
            let (response,assets)=rx.recv().unwrap();
            let actual=match case {0=>None,1=>Some(&other),2=>Some(&original),_=>None};
            panel.completed_with_core("quality_mask_inspect",&response,assets,&egui::Context::default(),actual);
            let journal=dir.join(".natural-shaping-mask-refine-pending.json");
            assert_eq!(journal.exists(),case<2,"case {case}");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    fn completed_job_or_mask_change_immediately_discards_old_snapshot() {
        let ctx = egui::Context::default();
        let mut p = QualityPanel {
            job_id: "job1".into(),
            mask_id: "mask1".into(),
            ..Default::default()
        };
        p.mask_inspect = super::super::mask_inspect::tests::populated_for_callback_test();
        assert!(!p.inspect()["mask_inspect"]["result"].is_null());
        p.completed(
            "prepare_patch",
            &json!({"result":{"job":{"id":"job2"}}}),
            vec![],
            &ctx,
        );
        let snapshot = p.inspect();
        assert!(snapshot["mask_inspect"]["result"].is_null());
        assert_eq!(snapshot["mask_inspect"]["available"], false);
        assert_eq!(snapshot["mask_inspect"]["roles"], json!([]));
        p.job_id = "job1".into();
        p.mask_id = "mask1".into();
        p.mask_inspect = super::super::mask_inspect::tests::populated_for_callback_test();
        p.completed(
            "region_mask",
            &json!({"result":{"mask":{"id":"mask2"}}}),
            vec![],
            &ctx,
        );
        let snapshot = p.inspect();
        assert!(snapshot["mask_inspect"]["result"].is_null());
        assert_eq!(snapshot["mask_inspect"]["available"], false);
        assert_eq!(snapshot["mask_inspect"]["roles"], json!([]));
    }
    fn gesture_frame(ctx: &egui::Context, panel: &mut QualityPanel, events: Vec<egui::Event>) {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                events,
                ..Default::default()
            },
            |ui| panel.canvas(ui, 360),
        );
        out.textures_delta.clear();
    }
    #[test]
    fn project_reset_keeps_write_failed_draft_in_memory_for_recovery() {
        let mut panel=QualityPanel::default();
        panel.mask_refine.fake_failed_draft_for_reset_test();
        panel.reset();
        assert_eq!(panel.mask_refine.inspect()["stranded"],1);
    }
    #[test]
    fn project_reset_preserves_failed_empty_change_for_explicit_abandonment() {
        let mut panel=QualityPanel::default();
        panel.mask_refine.fake_failed_empty_draft_for_reset_test();
        panel.reset();
        assert_eq!(panel.mask_refine.inspect()["stranded"],1);
        assert_eq!(panel.mask_refine.inspect()["enabled"],false);
    }
    fn gesture_panel(ctx: &egui::Context, tool: Tool, zoom: f32) -> QualityPanel {
        let texture = ctx.load_texture(
            "gesture-fixture",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[50, 80, 90, 255]),
            egui::TextureOptions::LINEAR,
        );
        QualityPanel {
            dimensions: [6144, 8160],
            tool,
            zoom,
            base_texture: Some(texture),
            ..Default::default()
        }
    }
    fn plan_status_fixture() -> Value {
        let hash="a".repeat(64);
        json!({"schema_version":1,"plan_authority_complete":true,"project_id":"p1","project_path":"p","current_version":"v",
            "versions":[{"id":"v","parent_id":null,"image":{"sha256":hash}}],
            "plans":[{"id":"plan1","base_version":"v","state":"confirmed","summary":"one"}],
            "treatments":[{"id":"t1","plan_id":"plan1","source_version":"v","source_sha256":"a".repeat(64),"content_sha256":"b".repeat(64)}],
            "treatment_confirmations":[{"id":"c1","treatment_id":"t1","plan_id":"plan1","source_version":"v","source_sha256":"a".repeat(64),"treatment_sha256":"b".repeat(64)}]})
    }
    #[test]
    #[ignore = "requires NS_PLAN_AUTHORITY_FIXTURE produced by the isolated Python core"]
    fn real_core_draft_status_and_pixels_are_accepted_by_plan_panel() {
        let path=std::env::var("NS_PLAN_AUTHORITY_FIXTURE").expect("fixture path");
        let fixture:Value=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let status=&fixture["status"];let response=&fixture["response"];
        assert_eq!(status["treatments"],json!([]));
        assert_eq!(status["treatment_confirmations"],json!([]));
        assert_eq!(status["plans"][0]["state"],"draft");
        let ctx=egui::Context::default();let mut p=gesture_panel(&ctx,Tool::Rect,1.0);
        p.project=s(status,"project_path").into();p.base=s(status,"current_version").into();
        p.source_sha256=s(&status["versions"][0]["image"],"sha256").into();
        p.sync_plan_authority(status);assert!(p.plan_authority.is_some());
        let path=s(&response["result"],"path");
        let rgba=image::open(path).unwrap().to_rgba8();
        let preview=PreviewPixels{slot:0,path:path.into(),width:rgba.width() as usize,height:rgba.height() as usize,pixels:rgba.into_raw()};
        p.begin_plan();p.completed("plan_preview",response,vec![("plan".into(),preview)],&ctx);
        assert!(p.assets.iter().any(|(role,_,_)|role=="plan"));
        let mut changed=status.clone();changed["plans"][0]["state"]=json!("confirmed");
        p.sync_plan_authority(&changed);
        assert!(p.assets.iter().all(|(role,_,_)|role!="plan"));
    }
    #[test]
    fn plan_image_never_survives_snapshot_or_job_changes_and_late_completion() {
        let ctx=egui::Context::default();
        let mut p=gesture_panel(&ctx,Tool::Rect,1.0);
        p.project="p".into();p.base="v".into();
        p.source_sha256="a".repeat(64);
        let status=plan_status_fixture();p.sync_plan_authority(&status);
        let a=json!({"id":"a","job_id":"j1","regions":[],"strokes":[]});
        let b=json!({"id":"b","job_id":"j2","regions":[],"strokes":[]});
        let response=json!({"result":{"path":"a.png","version_id":"v","mask_id":"a"}});
        let pixels=|| vec![("plan".into(),PreviewPixels {slot:0,path:"a.png".into(),width:1,height:1,pixels:vec![0,0,0,255]})];
        p.restore_mask(&a);p.begin_plan();p.completed("plan_preview",&response,pixels(),&ctx);
        assert!(p.assets.iter().any(|(role,_,_)|role=="plan"));
        p.begin_plan();
        p.restore_mask(&b);
        assert!(p.assets.iter().all(|(role,_,_)|role!="plan"));
        p.restore_mask(&a); // A → B → A without an intervening frame.
        p.completed("plan_preview",&response,pixels(),&ctx);
        assert!(p.assets.iter().all(|(role,_,_)|role!="plan"));
        p.begin_plan();p.completed("plan_preview",&response,pixels(),&ctx);
        assert!(p.assets.iter().any(|(role,_,_)|role=="plan"));
        p.restore_mask(&b);
        let mut out=ctx.run_ui(egui::RawInput::default(),|ui| {let _=p.ui(ui,&status,720,1200.0,0.0,false,&super::super::Settings::default(),&mut None);});
        out.textures_delta.clear();
        assert!(p.assets.iter().all(|(role,_,_)|role!="plan"));
        p.restore_mask(&a);p.begin_plan();p.completed("plan_preview",&response,pixels(),&ctx);
        p.new_blank_draft();
        assert!(p.assets.iter().all(|(role,_,_)|role!="plan"));
        p.completed("plan_preview",&response,pixels(),&ctx);
        assert!(p.assets.iter().all(|(role,_,_)|role!="plan"));
        p.restore_mask(&a);p.begin_plan();p.completed("plan_preview",&response,pixels(),&ctx);
        p.completed("prepare_patch",&json!({"result":{"job":{"id":"j2"}}}),vec![],&ctx);
        assert!(p.assets.iter().all(|(role,_,_)|role!="plan"));
    }
    #[test]
    fn plan_authority_change_clears_display_and_rejects_inflight_and_missing_state() {
        let ctx=egui::Context::default();
        let mut p=gesture_panel(&ctx,Tool::Rect,1.0);
        p.project="p".into();p.base="v".into();p.source_sha256="a".repeat(64);
        let status=plan_status_fixture();
        let response=json!({"result":{"path":"a.png","version_id":"v","mask_id":"a"}});
        let pixels=||vec![("plan".into(),PreviewPixels{slot:0,path:"a.png".into(),width:1,height:1,pixels:vec![0,0,0,255]})];
        p.restore_mask(&json!({"id":"a","job_id":"j1","regions":[],"strokes":[]}));
        p.sync_plan_authority(&status);p.begin_plan();p.completed("plan_preview",&response,pixels(),&ctx);
        assert!(p.assets.iter().any(|(r,_,_)|r=="plan"));
        let mut changed_plan=status.clone();changed_plan["plans"].as_array_mut().unwrap().push(json!({"id":"plan2","base_version":"v","state":"confirmed","summary":"two"}));
        p.sync_plan_authority(&changed_plan);
        assert!(p.assets.iter().all(|(r,_,_)|r!="plan"));
        p.sync_plan_authority(&status);p.begin_plan();
        let mut changed_treatment=status.clone();
        changed_treatment["treatments"][0]["content_sha256"]=json!("c".repeat(64));
        changed_treatment["treatment_confirmations"][0]["treatment_sha256"]=json!("c".repeat(64));
        p.sync_plan_authority(&changed_treatment);
        p.completed("plan_preview",&response,pixels(),&ctx);
        assert!(p.assets.iter().all(|(r,_,_)|r!="plan"));
        for key in ["plan_authority_complete","versions","plans","treatments","treatment_confirmations"] {
            let mut missing=status.clone();missing.as_object_mut().unwrap().remove(key);
            p.sync_plan_authority(&missing);assert!(p.plan_authority.is_none());
            p.begin_plan();p.completed("plan_preview",&response,pixels(),&ctx);
            assert!(p.assets.iter().all(|(r,_,_)|r!="plan"));
        }
        let mut legacy=status.clone();legacy.as_object_mut().unwrap().remove("treatments");legacy.as_object_mut().unwrap().remove("treatment_confirmations");
        p.sync_plan_authority(&legacy);assert!(p.plan_authority.is_none());
        let mut unconfirmed=status.clone();unconfirmed["treatment_confirmations"]=json!([]);
        p.sync_plan_authority(&unconfirmed);assert!(p.plan_authority.is_none());
    }
    #[test]
    fn protection_rect_draft_edit_is_reversible_and_does_not_touch_other_marks() {
        let mut p=QualityPanel {project:"photo-a".into(),base:"v-a".into(),dimensions:[200,150],..Default::default()};
        p.regions=vec![
            Region{mode:Mode::Target,shape:"rect".into(),rect:Some([1,2,30,40]),points:vec![]},
            Region{mode:Mode::Protect,shape:"rect".into(),rect:Some([10,20,50,60]),points:vec![]},
            Region{mode:Mode::Protect,shape:"polygon".into(),rect:None,points:vec![[5.0,5.0],[8.0,5.0],[8.0,8.0]]},
            Region{mode:Mode::Protect,shape:"rect".into(),rect:Some([80,90,20,25]),points:vec![]},
        ];
        p.mark_history=vec![false;4];p.plan_binding=Some(json!({"old":true}));p.preview_version="old-preview".into();
        assert_eq!(protection_rect_label(0,&p.regions[0]),None,"target mark gets no protection number");
        assert_eq!(protection_rect_label(1,&p.regions[1]).as_deref(),Some("保护框 2"));
        assert_eq!(protection_rect_label(2,&p.regions[2]),None,"polygon gets no rectangle number");
        assert_eq!(protection_rect_label(3,&p.regions[3]).as_deref(),Some("保护框 4"));
        let before_other=json!([p.regions[0],p.regions[2],p.regions[3]]);
        assert!(!p.change_protection_rect(0,[1,2,30,40],[1,2,20,20]),"target areas are not protection frames");
        assert!(!p.change_protection_rect(1,[10,20,50,60],[10,20,0,60]),"degenerate frame is rejected");
        assert!(!p.change_protection_rect(1,[10,20,50,60],[180,20,30,60]),"out-of-bounds frame is rejected");
        assert!(!p.change_protection_rect(1,[0,0,1,1],[10,20,50,30]),"stale selection is rejected");
        assert!(p.change_protection_rect(1,[10,20,50,60],[10,20,50,40]));
        assert!(p.mask_dirty && p.plan_binding.is_none() && p.preview_version.is_empty());
        assert_eq!(json!([p.regions[0],p.regions[2],p.regions[3]]),before_other);
        assert!(p.change_protection_rect(3,[80,90,20,25],[80,90,20,20]),"another frame can be adjusted independently");
        assert!(p.undo_protection_rect());assert_eq!(p.regions[3].rect,Some([80,90,20,25]));
        assert!(p.undo_protection_rect());assert_eq!(p.regions[1].rect,Some([10,20,50,60]));
        assert!(p.redo_protection_rect());assert_eq!(p.regions[1].rect,Some([10,20,50,40]));
        assert!(p.redo_protection_rect());assert_eq!(p.regions[3].rect,Some([80,90,20,20]));
        assert_eq!(protection_rect_label(1,&p.regions[1]).as_deref(),Some("保护框 2"),"undo/redo must keep list and overlay identifier stable");
        assert_eq!(p.mark_history,vec![false;4],"rectangle adjustment does not reorder draft marks");
        p.sync("photo-b","v-b",[640,480],None);
        assert!(p.regions.is_empty() && p.protection_undo.is_empty() && p.protection_redo.is_empty(),"another photo starts without old rectangles or history");
        assert!(!p.redo_protection_rect());
    }

    fn example_panel(ctx:&egui::Context) -> QualityPanel {
        let texture=ctx.load_texture("example-source",egui::ColorImage::from_rgba_unmultiplied([200,150],&vec![255;200*150*4]),egui::TextureOptions::LINEAR);
        let mut p=QualityPanel::default();
        p.sync("project-a","v-a",[200,150],Some(&texture));
        p.bind_source_hash(&"a".repeat(64));
        p
    }
    #[test]
    fn example_protection_requires_source_and_preserves_saved_snapshots() {
        let ctx=egui::Context::default();let mut p=example_panel(&ctx);
        assert!(!p.add_protection_example(false));
        p.source_sha256.clear();assert!(!p.add_protection_example(true));
        p.source_sha256="a".repeat(64);p.saved_snapshot=true;
        assert!(!p.add_protection_example(true));assert!(p.regions.is_empty());
        p.saved_snapshot=false;
        p.plan_pending=Some((p.plan_epoch,json!({"old":"preview"})));p.plan_binding=Some(json!({"old":"binding"}));
        p.assets.push(("plan".into(),"old-preview".into(),p.base_texture.as_ref().unwrap().clone()));
        assert!(p.add_protection_example(true));
        assert!(p.plan_pending.is_none() && p.plan_binding.is_none() && !p.assets.iter().any(|a|a.0=="plan"),"new draft invalidates any in-flight preview");
        assert_eq!(p.regions[0].mode,Mode::Protect);assert_eq!(p.regions[0].rect,Some([83,62,33,25]));
        assert_eq!(p.pending_protection_example,Some(0));assert!(!p.example_ready());assert!(p.mask_dirty);
        assert!(!p.add_protection_example(true),"cannot create another unreviewed example");
        assert!(!p.confirm_protection_example(false));
        let saved=json!({"id":"old","job_id":"j","base_mask":"unknown","base_version":"v-a","regions":[],"strokes":[]});
        p.restore_mask(&saved);
        assert!(p.saved_snapshot && p.pending_protection_example.is_none() && p.example_protection_indices.is_empty());
        assert!(!p.add_protection_example(true),"saved snapshots stay immutable");
    }
    #[test]
    fn example_confirmation_binds_entire_draft_and_clears_on_source_change() {
        let ctx=egui::Context::default();let mut p=example_panel(&ctx);
        assert!(p.add_protection_example(true));
        p.assets.push(("plan".into(),"old-preview".into(),p.base_texture.as_ref().unwrap().clone()));
        p.preview_version="old-preview".into();
        assert!(p.confirm_protection_example(true));assert!(p.example_ready());
        p.pending_start=Some([10.0,10.0]);assert!(!p.example_ready(),"an active gesture must not be saved");p.pending_start=None;
        let before=p.regions[0].rect.unwrap();let after=[before[0],before[1],before[2],before[3]-3];
        assert!(p.change_protection_rect(0,before,after));
        assert!(!p.example_ready());assert_eq!(p.pending_protection_example,Some(0));
        assert!(!p.assets.iter().any(|a|a.0=="plan"));assert!(p.preview_version.is_empty());
        assert!(p.confirm_protection_example(true));assert!(p.undo_protection_rect());
        assert!(!p.example_ready(),"undo needs a fresh review");
        assert!(p.confirm_protection_example(true));assert!(p.redo_protection_rect());
        assert!(!p.example_ready(),"redo needs a fresh review");
        assert!(p.confirm_protection_example(true));
        p.regions.push(Region{mode:Mode::Target,shape:"rect".into(),rect:Some([5,6,20,25]),points:vec![]});
        assert!(!p.example_ready(),"new marker changes the bound complete draft");
        p.refresh_example_confirmation();assert_eq!(p.pending_protection_example,Some(0));
        assert!(p.confirm_protection_example(true));
        p.strokes.push(Brush{mode:Mode::Target,points:vec![[10.0,10.0],[15.0,15.0]],radius:2.0});
        assert!(!p.example_ready(),"a new brush stroke changes the bound draft");
        p.refresh_example_confirmation();assert!(p.confirm_protection_example(true));
        p.bind_source_hash(&"b".repeat(64));
        assert!(p.regions.is_empty() && p.strokes.is_empty() && p.example_protection_indices.is_empty());
        assert!(p.pending_protection_example.is_none() && p.base_texture.is_none());
        assert!(!p.add_protection_example(true),"new source requires an actual preview");
        p.sync("project-b","v-b",[640,480],None);
        assert!(p.regions.is_empty() && p.pending_protection_example.is_none());
    }
    #[test]
    fn protection_draft_canvas_has_scrollable_readable_height_only_in_its_scope() {
        assert_eq!(draft_canvas_height(720,2.0,120.0,false),120.0);
        assert_eq!(draft_canvas_height(720,2.0,120.0,true),400.0);
        assert_eq!(draft_canvas_height(720,1.0,900.0,false),400.0);
        assert_eq!(draft_canvas_height(240,4.0,10.0,true),400.0);
    }
    #[test]
    fn draft_preview_warning_is_visible_near_controls_and_draft_image() {
        let ctx=egui::Context::default();let mut p=example_panel(&ctx);
        p.assets.push(("plan".into(),"draft".into(),p.base_texture.as_ref().unwrap().clone()));
        let mut output=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1200.0,3200.0))),..Default::default()},
            |ui|{p.ui(ui,&json!({}),720,3200.0,0.0,true,&super::super::Settings::default(),&mut None);});
        let warnings=output.shapes.iter().filter(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text==DRAFT_PREVIEW_WARNING)).count();
        output.textures_delta.clear();
        assert_eq!(warnings,2,"warning must accompany both draft controls and displayed draft preview");
    }
    #[test]
    fn example_ui_requires_explicit_confirmation_before_saving() {
        let ctx=egui::Context::default();let mut p=example_panel(&ctx);
        p.regions.push(Region{mode:Mode::Target,shape:"rect".into(),rect:Some([10,10,60,60]),points:vec![]});
        p.mark_history.push(false);p.job_id="existing-job".into();
        let frame=|p:&mut QualityPanel, events:Vec<egui::Event>| -> Option<Value> {
            let mut request=None;let mut out=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1200.0,3200.0))),events,..Default::default()},
                |ui|request=p.ui(ui,&json!({}),720,3200.0,0.0,true,&super::super::Settings::default(),&mut None));
            out.textures_delta.clear();request
        };
        let point=|v:&Value| {let a=v.as_array().expect("control rect");pos2(((a[0].as_f64().unwrap()+a[2].as_f64().unwrap())/2.0) as f32,((a[1].as_f64().unwrap()+a[3].as_f64().unwrap())/2.0) as f32)};
        frame(&mut p,vec![]);let add=point(&p.controls["protection_rect_add"]);
        frame(&mut p,vec![egui::Event::PointerMoved(add),mouse(add,egui::PointerButton::Primary,true)]);
        assert!(frame(&mut p,vec![mouse(add,egui::PointerButton::Primary,false)]).is_none());
        assert_eq!(p.pending_protection_example,Some(1));assert!(!p.example_ready());
        for key in ["plan_preview","save_regions","save_existing_mask"] {
            frame(&mut p,vec![]);let pos=point(&p.controls[key]);
            frame(&mut p,vec![egui::Event::PointerMoved(pos),mouse(pos,egui::PointerButton::Primary,true)]);
            assert!(frame(&mut p,vec![mouse(pos,egui::PointerButton::Primary,false)]).is_none(),"{key} must not run for an unreviewed example");
        }
        frame(&mut p,vec![]);let confirm=point(&p.controls["protection_rect_confirm"]);
        frame(&mut p,vec![egui::Event::PointerMoved(confirm),mouse(confirm,egui::PointerButton::Primary,true)]);
        assert!(frame(&mut p,vec![mouse(confirm,egui::PointerButton::Primary,false)]).is_none());
        assert!(p.example_ready());
        let unbound=|p:&mut QualityPanel,events:Vec<egui::Event>| -> Option<Value> {
            let mut request=None;let mut out=ctx.run_ui(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1200.0,3200.0))),events,..Default::default()},
                |ui|request=p.ui(ui,&json!({}),720,3200.0,0.0,false,&super::super::Settings::default(),&mut None));
            out.textures_delta.clear();request
        };
        unbound(&mut p,vec![]);let unbound_save=point(&p.controls["save_regions"]);
        unbound(&mut p,vec![egui::Event::PointerMoved(unbound_save),mouse(unbound_save,egui::PointerButton::Primary,true)]);
        assert!(unbound(&mut p,vec![mouse(unbound_save,egui::PointerButton::Primary,false)]).is_none(),"source mismatch or busy host must not save even a reviewed example");
        frame(&mut p,vec![]);let save=point(&p.controls["save_regions"]);
        frame(&mut p,vec![egui::Event::PointerMoved(save),mouse(save,egui::PointerButton::Primary,true)]);
        assert_eq!(frame(&mut p,vec![mouse(save,egui::PointerButton::Primary,false)]).unwrap()["op"],"prepare_patch");
    }

    #[test]
    fn drawing_after_confirmed_example_invalidates_confirmation_until_reviewed_again() {
        let ctx=egui::Context::default();
        let mut panel=example_panel(&ctx);
        assert!(panel.add_protection_example(true));
        assert!(panel.confirm_protection_example(true));
        panel.mode=Mode::Target;
        let frame=|panel:&mut QualityPanel, events:Vec<egui::Event>| {
            let mut request=None;
            let mut out=ctx.run_ui(egui::RawInput {
                screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1200.0,3200.0))),
                events,..Default::default()
            },|ui| request=panel.ui(ui,&json!({}),720,1600.0,0.0,true,&super::super::Settings::default(),&mut None));
            out.textures_delta.clear();
            request
        };
        frame(&mut panel,vec![]);
        let canvas=panel.canvas_rect.unwrap();
        let a=pos2((canvas[0]+canvas[2])/2.0,(canvas[1]+canvas[3])/2.0);
        let b=a+vec2(25.0,25.0);
        frame(&mut panel,vec![egui::Event::PointerMoved(a),mouse(a,egui::PointerButton::Primary,true)]);
        frame(&mut panel,vec![egui::Event::PointerMoved(b)]);
        frame(&mut panel,vec![mouse(b,egui::PointerButton::Primary,false)]);
        assert_eq!(panel.regions.len(),2,"a delivered press, move and release must add a target region");
        assert_eq!(panel.regions[1].mode,Mode::Target);
        frame(&mut panel,vec![]);
        assert!(!panel.example_ready(),"changing the draft invalidates the earlier confirmation");
        assert_eq!(panel.pending_protection_example,Some(0));
        assert!(panel.confirm_protection_example(true));
        assert!(panel.example_ready());
        let saved=panel.regions[0].rect;
        assert!(saved.is_some(),"the example protection remains in the new draft");
    }

    #[test]
    fn protection_rect_ui_changes_only_selected_frame_and_can_undo_redo() {
        let ctx=egui::Context::default();
        let mut p=QualityPanel {dimensions:[200,150],..Default::default()};
        p.regions=vec![
            Region{mode:Mode::Protect,shape:"rect".into(),rect:Some([10,20,50,60]),points:vec![]},
            Region{mode:Mode::Protect,shape:"rect".into(),rect:Some([80,90,20,25]),points:vec![]},
        ];
        let frame=|p:&mut QualityPanel, events:Vec<egui::Event>| {
            p.controls=json!({});
            let mut out=ctx.run_ui(egui::RawInput {screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(1000.0,800.0))),events,..Default::default()},|ui|p.protection_rect_editor(ui,true));
            out.textures_delta.clear();
        };
        let center=|v:&Value| {let a=v.as_array().unwrap();pos2((a[0].as_f64().unwrap()+a[2].as_f64().unwrap()) as f32/2.0,(a[1].as_f64().unwrap()+a[3].as_f64().unwrap()) as f32/2.0)};
        frame(&mut p,vec![]);
        let header=center(&p.controls["protection_rect_header"]);
        frame(&mut p,vec![egui::Event::PointerMoved(header),mouse(header,egui::PointerButton::Primary,true)]);
        frame(&mut p,vec![mouse(header,egui::PointerButton::Primary,false)]);
        frame(&mut p,vec![]);
        assert_eq!(p.controls["protection_rect_rows"].as_array().unwrap().len(),2);
        let field=center(&p.controls["protection_rect_rows"][0]["fields"][3]);
        frame(&mut p,vec![egui::Event::PointerMoved(field),mouse(field,egui::PointerButton::Primary,true)]);
        let moved=field+vec2(12.0,0.0);
        frame(&mut p,vec![egui::Event::PointerMoved(moved)]);
        frame(&mut p,vec![mouse(moved,egui::PointerButton::Primary,false)]);
        let edited=p.regions[0].rect.unwrap();
        assert_ne!(edited,[10,20,50,60],"dragging the height field must update the draft");
        assert_eq!(p.regions[1].rect,Some([80,90,20,25]));
        frame(&mut p,vec![]);
        let undo=center(&p.controls["protection_rect_undo"]);
        frame(&mut p,vec![egui::Event::PointerMoved(undo),mouse(undo,egui::PointerButton::Primary,true)]);
        frame(&mut p,vec![mouse(undo,egui::PointerButton::Primary,false)]);
        assert_eq!(p.regions[0].rect,Some([10,20,50,60]));
        frame(&mut p,vec![]);
        let redo=center(&p.controls["protection_rect_redo"]);
        frame(&mut p,vec![egui::Event::PointerMoved(redo),mouse(redo,egui::PointerButton::Primary,true)]);
        frame(&mut p,vec![mouse(redo,egui::PointerButton::Primary,false)]);
        assert_eq!(p.regions[0].rect,Some(edited));
    }

    #[test]
    fn protection_rect_overlay_numbers_match_list_at_multiple_zooms() {
        fn text(shape:&egui::Shape,out:&mut Vec<String>) {
            match shape {
                egui::Shape::Text(t)=>out.push(t.galley.job.text.clone()),
                egui::Shape::Vec(items)=>for item in items {text(item,out)},
                _=>{},
            }
        }
        let ctx=egui::Context::default();
        let texture=ctx.load_texture("protect-overlay-fixture",egui::ColorImage::from_rgba_unmultiplied([200,150],&vec![255;200*150*4]),egui::TextureOptions::LINEAR);
        let mut p=QualityPanel {dimensions:[200,150],base_texture:Some(texture),..Default::default()};
        p.regions=vec![
            Region{mode:Mode::Target,shape:"rect".into(),rect:Some([1,2,30,40]),points:vec![]},
            Region{mode:Mode::Protect,shape:"rect".into(),rect:Some([10,20,50,60]),points:vec![]},
            Region{mode:Mode::Protect,shape:"rect".into(),rect:Some([80,90,20,25]),points:vec![]},
        ];
        for zoom in [1.0,3.0] {
            p.zoom=zoom;
            let mut out=ctx.run_ui(egui::RawInput {screen_rect:Some(Rect::from_min_size(Pos2::ZERO,vec2(900.0,900.0))),..Default::default()},|ui|p.canvas(ui,720));
            let mut labels=Vec::new();for shape in &out.shapes {text(&shape.shape,&mut labels);}
            out.textures_delta.clear();
            assert!(labels.contains(&"保护框 2".to_string()) && labels.contains(&"保护框 3".to_string()),"both list identifiers must be painted at zoom {zoom}");
            assert!(!labels.contains(&"保护框 1".to_string()),"target frame must not be numbered as protection");
        }
    }

    #[test]
    fn saved_protection_stays_read_only_even_if_edit_history_exists() {
        let mut p=QualityPanel {dimensions:[200,150],..Default::default()};
        p.regions=vec![Region{mode:Mode::Protect,shape:"rect".into(),rect:Some([10,20,50,60]),points:vec![]}];
        assert!(p.change_protection_rect(0,[10,20,50,60],[10,20,50,40]));
        let saved=json!({"id":"mask-old","job_id":"job-old","base_mask":"empty","base_version":"v1","regions":[{"mode":"protect","shape":"rect","rect":[10,20,50,60]}],"strokes":[]});
        p.restore_mask(&saved);
        assert!(p.saved_snapshot && p.protection_undo.is_empty() && p.protection_redo.is_empty());
        assert!(!p.change_protection_rect(0,[10,20,50,60],[10,20,50,40]));
        assert!(!p.undo_protection_rect() && !p.redo_protection_rect());
        assert_eq!(p.regions[0].rect,Some([10,20,50,60]));
        assert_eq!(p.mask_id,"mask-old");
    }

    #[test]
    fn saved_snapshots_require_explicit_blank_before_any_drawing_or_save() {
        for base_mask in ["region_assist", "default", "empty", "unknown"] {
            let ctx = egui::Context::default();
            let mut panel = gesture_panel(&ctx, Tool::Rect, 1.0);
            panel.base = "v1".into();
            let marks = if base_mask == "region_assist" { json!([]) } else {
                json!([{"mode":"target","shape":"rect","rect":[10,20,30,40]}])
            };
            let saved = json!({"id":"m1","job_id":"j1","base_mask":base_mask,"base_version":"v1","regions":marks,"strokes":[]});
            let other = json!({"id":"m2","job_id":"j2","base_mask":"unknown","base_version":"v1","regions":[],"strokes":[]});
            panel.state = json!({"masks":[saved.clone(),other.clone()]});
            panel.restore_mask(&saved);
            // Switching snapshots must remain in read-only mode, including after
            // visiting a second record; it must not erase the project's list.
            panel.restore_mask(&other);
            panel.restore_mask(&saved);
            let before = json!({"regions":panel.regions,"strokes":panel.strokes});
            let frame = |panel: &mut QualityPanel, events: Vec<egui::Event>| {
                let mut request = None;
                let mut out = ctx.run_ui(egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 3000.0))),
                    events, ..Default::default()
                }, |ui| { request = panel.ui(ui, &json!({}), 720, 1600.0, 0.0, false, &super::super::Settings::default(), &mut None); });
                out.textures_delta.clear();
                request
            };
            assert!(frame(&mut panel,vec![]).is_none());
            for key in ["save_regions", "save_existing_mask"] {
                let r = panel.controls[key].as_array().unwrap();
                let pos = pos2((r[0].as_f64().unwrap()+r[2].as_f64().unwrap()) as f32/2.0,
                    (r[1].as_f64().unwrap()+r[3].as_f64().unwrap()) as f32/2.0);
                frame(&mut panel,vec![egui::Event::PointerMoved(pos),mouse(pos,egui::PointerButton::Primary,true)]);
                assert!(frame(&mut panel,vec![mouse(pos,egui::PointerButton::Primary,false)]).is_none());
                assert_eq!(panel.mask_id,"m1");
            }
            let canvas=panel.canvas_rect.unwrap();
            let a=pos2((canvas[0]+canvas[2])/2.0,(canvas[1]+canvas[3])/2.0);
            let b=a+vec2(20.0,20.0);
            frame(&mut panel,vec![egui::Event::PointerMoved(a),mouse(a,egui::PointerButton::Primary,true)]);
            frame(&mut panel,vec![egui::Event::PointerMoved(b)]);
            assert!(frame(&mut panel,vec![mouse(b,egui::PointerButton::Primary,false)]).is_none());
            assert_eq!(json!({"regions":panel.regions,"strokes":panel.strokes}),before);
            assert!(!panel.mask_dirty);
            // A completion from a different job may clear mask_id. It must not
            // silently turn restored vectors into an editable empty-base draft.
            panel.completed("prepare_patch",&json!({"result":{"job":{"id":"other-job"}}}),vec![],&ctx);
            assert!(panel.mask_id.is_empty() && panel.saved_snapshot);
            frame(&mut panel,vec![]);
            let r=panel.controls["save_regions"].as_array().unwrap();
            let pos=pos2((r[0].as_f64().unwrap()+r[2].as_f64().unwrap()) as f32/2.0,
                (r[1].as_f64().unwrap()+r[3].as_f64().unwrap()) as f32/2.0);
            frame(&mut panel,vec![egui::Event::PointerMoved(pos),mouse(pos,egui::PointerButton::Primary,true)]);
            assert!(frame(&mut panel,vec![mouse(pos,egui::PointerButton::Primary,false)]).is_none());
            let r=panel.controls["new_blank_draft"].as_array().unwrap();
            let pos=pos2((r[0].as_f64().unwrap()+r[2].as_f64().unwrap()) as f32/2.0,
                (r[1].as_f64().unwrap()+r[3].as_f64().unwrap()) as f32/2.0);
            frame(&mut panel,vec![egui::Event::PointerMoved(pos),mouse(pos,egui::PointerButton::Primary,true)]);
            frame(&mut panel,vec![mouse(pos,egui::PointerButton::Primary,false)]);
            assert!(panel.mask_id.is_empty() && panel.job_id.is_empty());
            assert!(!panel.saved_snapshot);
            assert!(panel.regions.is_empty() && panel.strokes.is_empty());
            assert_eq!(panel.state["masks"],json!([saved,other]));
            frame(&mut panel,vec![]);
            let canvas=panel.canvas_rect.unwrap();
            let a=pos2((canvas[0]+canvas[2])/2.0,(canvas[1]+canvas[3])/2.0);
            let b=a+vec2(20.0,20.0);
            frame(&mut panel,vec![egui::Event::PointerMoved(a),mouse(a,egui::PointerButton::Primary,true)]);
            frame(&mut panel,vec![egui::Event::PointerMoved(b)]);
            frame(&mut panel,vec![mouse(b,egui::PointerButton::Primary,false)]);
            assert_eq!(panel.regions.len(),1);
            frame(&mut panel,vec![]);
            let r=panel.controls["save_regions"].as_array().unwrap();
            let pos=pos2((r[0].as_f64().unwrap()+r[2].as_f64().unwrap()) as f32/2.0,
                (r[1].as_f64().unwrap()+r[3].as_f64().unwrap()) as f32/2.0);
            frame(&mut panel,vec![egui::Event::PointerMoved(pos),mouse(pos,egui::PointerButton::Primary,true)]);
            assert_eq!(frame(&mut panel,vec![mouse(pos,egui::PointerButton::Primary,false)]).unwrap()["op"],"prepare_patch");
        }
    }
    fn gesture_transform(panel: &QualityPanel) -> CanvasTransform {
        let r = panel.canvas_rect.unwrap();
        CanvasTransform {
            image: [6144.0, 8160.0],
            viewport: Rect::from_min_max(pos2(r[0], r[1]), pos2(r[2], r[3])),
            zoom: panel.zoom,
            pan: panel.pan,
        }
    }
    fn mouse(pos: Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    #[test]
    fn actual_drag_starts_at_press_and_ends_at_release_at_fit_and_zoom() {
        for (tool, zoom) in [(Tool::Rect, 1.0), (Tool::Ellipse, 2.0), (Tool::Issue, 2.0)] {
            let ctx = egui::Context::default();
            let mut p = gesture_panel(&ctx, tool, zoom);
            gesture_frame(&ctx, &mut p, vec![]);
            let t = gesture_transform(&p);
            let (start, end) = if zoom == 1.0 {
                ([1536.0, 2040.0], [4608.0, 6120.0])
            } else {
                ([2200.0, 3000.0], [4000.0, 5000.0])
            };
            let a = t.screen(start);
            let b = t.screen(end);
            gesture_frame(
                &ctx,
                &mut p,
                vec![
                    egui::Event::PointerMoved(a),
                    mouse(a, egui::PointerButton::Primary, true),
                ],
            );
            gesture_frame(
                &ctx,
                &mut p,
                vec![egui::Event::PointerMoved(a + vec2(10.0, 10.0))],
            );
            // Release farther than last move; endpoint must use release position.
            gesture_frame(
                &ctx,
                &mut p,
                vec![mouse(b, egui::PointerButton::Primary, false)],
            );
            let rect = if tool == Tool::Issue {
                p.issue_rect
            } else {
                p.regions[0].rect.unwrap()
            };
            assert!(
                (rect[0] as f32 - start[0]).abs() <= 2.0,
                "{tool:?} {rect:?}"
            );
            assert!(
                (rect[1] as f32 - start[1]).abs() <= 2.0,
                "{tool:?} {rect:?}"
            );
            assert!(
                ((rect[0] + rect[2]) as f32 - end[0]).abs() <= 2.0,
                "{tool:?} {rect:?}"
            );
            assert!(
                ((rect[1] + rect[3]) as f32 - end[1]).abs() <= 2.0,
                "{tool:?} {rect:?}"
            );
        }
    }
    #[test]
    fn actual_brush_drag_retains_press_and_final_point_once() {
        let ctx = egui::Context::default();
        let mut p = gesture_panel(&ctx, Tool::Brush, 1.0);
        gesture_frame(&ctx, &mut p, vec![]);
        let t = gesture_transform(&p);
        let a = t.screen([2000.0, 3000.0]);
        let b = t.screen([4000.0, 5000.0]);
        gesture_frame(
            &ctx,
            &mut p,
            vec![
                egui::Event::PointerMoved(a),
                mouse(a, egui::PointerButton::Primary, true),
            ],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(a + vec2(10.0, 10.0))],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![mouse(b, egui::PointerButton::Primary, false)],
        );
        assert_eq!(p.strokes.len(), 1);
        assert_eq!(p.mark_history, vec![true]);
        let stroke = &p.strokes[0];
        assert!(
            (stroke.points[0][0] - 2000.0).abs() < 2.0
                && (stroke.points[0][1] - 3000.0).abs() < 2.0
        );
        let last = stroke.points.last().unwrap();
        assert!((last[0] - 4000.0).abs() < 2.0 && (last[1] - 5000.0).abs() < 2.0);
    }
    #[test]
    fn actual_frame_drag_outside_covers_last_pixel_without_out_of_bounds_brush() {
        let ctx = egui::Context::default();
        let mut p = gesture_panel(&ctx, Tool::Rect, 1.0);
        gesture_frame(&ctx, &mut p, vec![]);
        let t = gesture_transform(&p);
        let a = t.screen([3000.0, 4000.0]);
        let outside = t.screen([7000.0, 9000.0]);
        gesture_frame(
            &ctx,
            &mut p,
            vec![
                egui::Event::PointerMoved(a),
                mouse(a, egui::PointerButton::Primary, true),
            ],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(a + vec2(10.0, 10.0))],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![mouse(outside, egui::PointerButton::Primary, false)],
        );
        let rect = p.regions[0].rect.unwrap();
        assert_eq!(rect[0] + rect[2], 6144);
        assert_eq!(rect[1] + rect[3], 8160);
        assert_eq!(t.native_clamped(outside), [6143.0, 8159.0]);
    }
    #[test]
    fn actual_canvas_cancels_lost_focus_multibutton_and_changed_tool() {
        for case in 0..8 {
            let ctx = egui::Context::default();
            let mut p = gesture_panel(&ctx, Tool::Brush, 1.0);
            gesture_frame(&ctx, &mut p, vec![]);
            let t = gesture_transform(&p);
            let a = t.screen([2200.0, 3000.0]);
            gesture_frame(
                &ctx,
                &mut p,
                vec![
                    egui::Event::PointerMoved(a),
                    mouse(a, egui::PointerButton::Primary, true),
                ],
            );
            gesture_frame(
                &ctx,
                &mut p,
                vec![egui::Event::PointerMoved(a + vec2(10.0, 10.0))],
            );
            match case {
                0 => gesture_frame(&ctx, &mut p, vec![egui::Event::PointerGone]),
                1 => gesture_frame(&ctx, &mut p, vec![egui::Event::WindowFocused(false)]),
                2 => gesture_frame(
                    &ctx,
                    &mut p,
                    vec![mouse(a, egui::PointerButton::Middle, true)],
                ),
                3 => gesture_frame(
                    &ctx,
                    &mut p,
                    vec![mouse(a, egui::PointerButton::Secondary, true)],
                ),
                4 => gesture_frame(
                    &ctx,
                    &mut p,
                    vec![mouse(a, egui::PointerButton::Extra1, true)],
                ),
                5 => gesture_frame(
                    &ctx,
                    &mut p,
                    vec![mouse(a, egui::PointerButton::Extra2, true)],
                ),
                6 => {
                    p.tool = Tool::Rect;
                    gesture_frame(&ctx, &mut p, vec![]);
                }
                _ => {
                    p.mode = Mode::Protect;
                    gesture_frame(&ctx, &mut p, vec![]);
                }
            }
            gesture_frame(
                &ctx,
                &mut p,
                vec![mouse(
                    a + vec2(20.0, 20.0),
                    egui::PointerButton::Primary,
                    false,
                )],
            );
            assert!(p.strokes.is_empty() && p.regions.is_empty(), "case {case}");
        }
    }
    #[test]
    fn actual_brush_release_outside_clamps_to_last_native_pixel() {
        let ctx = egui::Context::default();
        let mut p = gesture_panel(&ctx, Tool::Brush, 1.0);
        gesture_frame(&ctx, &mut p, vec![]);
        let t = gesture_transform(&p);
        let a = t.screen([3000.0, 4000.0]);
        let outside = t.screen([7000.0, 9000.0]);
        gesture_frame(
            &ctx,
            &mut p,
            vec![
                egui::Event::PointerMoved(a),
                mouse(a, egui::PointerButton::Primary, true),
            ],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(a + vec2(10.0, 10.0))],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![mouse(outside, egui::PointerButton::Primary, false)],
        );
        assert_eq!(*p.strokes[0].points.last().unwrap(), [6143.0, 8159.0]);
    }
    #[test]
    fn actual_reverse_drag_from_final_pixel_emits_full_half_open_mask_rect() {
        let ctx = egui::Context::default();
        let mut p = gesture_panel(&ctx, Tool::Rect, 1.0);
        p.dimensions = [100, 80];
        gesture_frame(&ctx, &mut p, vec![]);
        let r = p.canvas_rect.unwrap();
        let t = CanvasTransform {
            image: [100.0, 80.0],
            viewport: Rect::from_min_max(pos2(r[0], r[1]), pos2(r[2], r[3])),
            zoom: 1.0,
            pan: Vec2::ZERO,
        };
        let a = t.screen([99.9, 79.9]);
        let b = t.screen([20.0, 10.0]);
        gesture_frame(
            &ctx,
            &mut p,
            vec![
                egui::Event::PointerMoved(a),
                mouse(a, egui::PointerButton::Primary, true),
            ],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(a - vec2(10.0, 10.0))],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![mouse(b, egui::PointerButton::Primary, false)],
        );
        let rect = p.regions[0].rect.unwrap();
        assert_eq!(rect[0] + rect[2], 100);
        assert_eq!(rect[1] + rect[3], 80);
        let q = p.mask_request();
        assert_eq!(q["regions"][0]["rect"], json!(rect));
        println!("NS_REVERSE_RECT={}", json!(rect));
    }
    #[test]
    fn actual_clicks_keep_existing_rect_polygon_and_brush_semantics() {
        for tool in [
            Tool::Rect,
            Tool::Ellipse,
            Tool::Issue,
            Tool::Polygon,
            Tool::Brush,
        ] {
            let ctx = egui::Context::default();
            let mut p = gesture_panel(&ctx, tool, 1.0);
            gesture_frame(&ctx, &mut p, vec![]);
            let a = gesture_transform(&p).screen([3000.0, 4000.0]);
            gesture_frame(
                &ctx,
                &mut p,
                vec![
                    egui::Event::PointerMoved(a),
                    mouse(a, egui::PointerButton::Primary, true),
                ],
            );
            gesture_frame(
                &ctx,
                &mut p,
                vec![mouse(a, egui::PointerButton::Primary, false)],
            );
            assert!(p.regions.is_empty(), "{tool:?}");
            assert_eq!(
                p.strokes.len(),
                usize::from(tool == Tool::Brush),
                "{tool:?}"
            );
            assert_eq!(
                p.polygon.len(),
                usize::from(tool == Tool::Polygon),
                "{tool:?}"
            );
            assert!(!p.issue_rect_active);
        }
    }
    #[test]
    fn press_in_letterbox_then_drag_into_image_never_creates_mark() {
        let ctx = egui::Context::default();
        let mut p = gesture_panel(&ctx, Tool::Rect, 1.0);
        gesture_frame(&ctx, &mut p, vec![]);
        let t = gesture_transform(&p);
        let outside = pos2(t.viewport.left() + 10.0, t.viewport.center().y);
        let inside = t.screen([3000.0, 4000.0]);
        assert!(t.viewport.contains(outside) && !t.image_rect().contains(outside));
        gesture_frame(
            &ctx,
            &mut p,
            vec![
                egui::Event::PointerMoved(outside),
                mouse(outside, egui::PointerButton::Primary, true),
            ],
        );
        gesture_frame(&ctx, &mut p, vec![egui::Event::PointerMoved(inside)]);
        gesture_frame(
            &ctx,
            &mut p,
            vec![mouse(inside, egui::PointerButton::Primary, false)],
        );
        assert!(p.regions.is_empty() && p.strokes.is_empty());
    }
    #[test]
    fn wheel_during_primary_press_does_not_move_gesture_transform() {
        let ctx = egui::Context::default();
        let mut p = gesture_panel(&ctx, Tool::Rect, 1.0);
        gesture_frame(&ctx, &mut p, vec![]);
        let t = gesture_transform(&p);
        let a = t.screen([2000.0, 3000.0]);
        let b = t.screen([4000.0, 5000.0]);
        gesture_frame(
            &ctx,
            &mut p,
            vec![
                egui::Event::PointerMoved(a),
                mouse(a, egui::PointerButton::Primary, true),
            ],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, 150.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(p.zoom, 1.0);
        gesture_frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(a + vec2(10.0, 10.0))],
        );
        gesture_frame(
            &ctx,
            &mut p,
            vec![mouse(b, egui::PointerButton::Primary, false)],
        );
        let r = p.regions[0].rect.unwrap();
        assert!((r[0] - 2000).abs() < 3 && (r[1] - 3000).abs() < 3);
    }
    #[test]
    fn locator_uses_native_coordinates_and_rejects_stale_source_response() {
        let ctx = egui::Context::default();
        let mut panel = QualityPanel::default();
        panel.sync("project", "v1", [6144, 8160], None);
        panel.bind_source_hash("hash1");
        assert_eq!(
            panel.request("quality_source_preview")["expected_version"],
            "v1"
        );
        let response = json!({"ok":true,"result":{"path":"locator.png", "source_version":"v1",
            "source_sha256":"hash1", "native_size":[6144,8160], "preview_size":[1542,2048],
            "color_policy":"embedded_icc_to_srgb", "display_only":true}});
        let asset = || PreviewPixels {
            slot: 0,
            path: "locator.png".into(),
            width: 1542,
            height: 2048,
            pixels: vec![255; 1542 * 2048 * 4],
        };
        panel.completed(
            "quality_source_preview",
            &response,
            vec![("quality-source-locator".into(), asset())],
            &ctx,
        );
        assert!(panel.base_texture.is_some() && panel.locator_texture.is_some() && panel.source_is_locator);
        panel.sync("project","v1",[6144,8160],None);
        assert!(panel.base_texture.is_some() && panel.locator_texture.is_some() && panel.source_is_locator);
        let transform = CanvasTransform {
            image: [6144.0, 8160.0],
            viewport: Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 400.0)),
            zoom: 2.0,
            pan: Vec2::ZERO,
        };
        let point = [3000.0, 4000.0];
        let roundtrip = transform.native(transform.screen(point)).unwrap();
        assert!((roundtrip[0] - point[0]).abs() < 0.01 && (roundtrip[1] - point[1]).abs() < 0.01);
        panel.sync("project", "v2", [6144, 8160], None);
        panel.bind_source_hash("hash2");
        panel.completed(
            "quality_source_preview",
            &response,
            vec![("quality-source-locator".into(), asset())],
            &ctx,
        );
        assert!(panel.base_texture.is_none() && panel.locator_texture.is_none() && !panel.source_is_locator && panel.error);
    }
    #[test]
    fn source_locator_survives_next_frame_with_regular_preview() {
        let ctx=egui::Context::default();let mut panel=QualityPanel::default();
        let regular=ctx.load_texture("ordinary-preview",egui::ColorImage::filled([1,1],Color32::GRAY),egui::TextureOptions::NEAREST);
        panel.sync("project","v1",[3000,3000],Some(&regular));panel.bind_source_hash("hash1");
        let response=json!({"ok":true,"result":{"path":"locator.png","source_version":"v1","source_sha256":"hash1","native_size":[3000,3000],"preview_size":[2048,2048],"color_policy":"embedded_icc_to_srgb","display_only":true}});
        let asset=PreviewPixels {slot:0,path:"locator.png".into(),width:2048,height:2048,pixels:vec![255;2048*2048*4]};
        panel.completed("quality_source_preview",&response,vec![("quality-source-locator".into(),asset)],&ctx);
        assert!(panel.locator_texture.is_some());
        assert_eq!(panel.base_texture.as_ref().map(TextureHandle::id),Some(regular.id()));
        panel.sync("project","v1",[3000,3000],Some(&regular));panel.bind_source_hash("hash1");
        assert!(panel.locator_texture.is_some(),"the locator vanished on the next production sync frame");
        assert_eq!(panel.base_texture.as_ref().map(TextureHandle::id),Some(regular.id()));
        panel.clear_source_locator();assert!(panel.locator_texture.is_none());
        assert_eq!(panel.base_texture.as_ref().map(TextureHandle::id),Some(regular.id()));
        let asset=||PreviewPixels {slot:0,path:"locator.png".into(),width:2048,height:2048,pixels:vec![255;2048*2048*4]};
        panel.completed("quality_source_preview",&response,vec![("quality-source-locator".into(),asset())],&ctx);
        panel.sync("project","v1",[3001,3000],Some(&regular));assert!(panel.locator_texture.is_none());
        panel.sync("project","v1",[3000,3000],Some(&regular));
        panel.completed("quality_source_preview",&response,vec![("quality-source-locator".into(),asset())],&ctx);
        panel.sync("other-project","v1",[3000,3000],Some(&regular));assert!(panel.locator_texture.is_none());
        panel.sync("project","v1",[3000,3000],Some(&regular));panel.bind_source_hash("hash1");
        panel.completed("quality_source_preview",&response,vec![("quality-source-locator".into(),asset())],&ctx);
        panel.bind_source_hash("changed");assert!(panel.locator_texture.is_none() && panel.base_texture.is_none());
        panel.sync("project","v1",[3000,3000],Some(&regular));panel.bind_source_hash("changed");
        assert!(panel.base_texture.is_none() && panel.locator_texture.is_none(),"a subsequent frame must not restore the old source texture");
        let refreshed=ctx.load_texture("refreshed-preview",egui::ColorImage::filled([1,1],Color32::WHITE),egui::TextureOptions::NEAREST);
        panel.sync("project","v1",[3000,3000],Some(&refreshed));panel.bind_source_hash("changed");
        assert_eq!(panel.base_texture.as_ref().map(TextureHandle::id),Some(refreshed.id()));
        panel.sync("project","v1",[3000,3000],Some(&regular));
        assert_eq!(panel.base_texture.as_ref().map(TextureHandle::id),Some(refreshed.id()));
        panel.bind_source_hash("changed-again");panel.sync("project","v1",[3000,3000],Some(&refreshed));
        panel.sync("project","v1",[3000,3000],Some(&regular));assert!(panel.base_texture.is_none());
    }
    #[test]
    fn locator_rejects_wrong_hash_and_clear_cannot_leave_old_texture() {
        let ctx = egui::Context::default();
        let mut panel = QualityPanel::default();
        panel.sync("project", "v1", [1, 1], None);
        panel.bind_source_hash("right");
        let asset = || PreviewPixels {
            slot: 0,
            path: "locator.png".into(),
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let mut response = json!({"ok":true,"result":{"path":"locator.png", "source_version":"v1","source_sha256":"wrong",
            "native_size":[1,1],"preview_size":[1,1],"color_policy":"untagged_assumed_srgb","display_only":true}});
        panel.completed(
            "quality_source_preview",
            &response,
            vec![("quality-source-locator".into(), asset())],
            &ctx,
        );
        assert!(panel.base_texture.is_none() && panel.error);
        response["result"]["source_sha256"] = json!("right");
        panel.completed(
            "quality_source_preview",
            &response,
            vec![("quality-source-locator".into(), asset())],
            &ctx,
        );
        assert!(panel.source_is_locator && panel.source_assumed_srgb);
        panel.clear_source_locator();
        assert!(panel.base_texture.is_none() && panel.locator_texture.is_none() && !panel.source_is_locator);
    }
    #[test]
    fn locator_rejects_distorted_aspect_and_handles_extreme_rounding() {
        assert!(locator_size_matches([6144, 8160], 1542, 2048));
        assert!(!locator_size_matches([6144, 8160], 2048, 2048));
        assert!(!locator_size_matches([6144, 8160], 1536, 1536));
        assert!(locator_size_matches([32000, 1], 2048, 1));
        assert!(locator_size_matches([1, 32000], 1, 2048));
        assert!(!locator_size_matches([1000, 900], 1000, 899));
        assert!(!locator_size_matches([1000, 900], 2000, 1800));
    }
    #[test]
    fn transform_letterbox_and_pan_roundtrip() {
        let t = CanvasTransform {
            image: [1000.0, 2000.0],
            viewport: Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 600.0)),
            zoom: 2.0,
            pan: vec2(25.0, -50.0),
        };
        let p = [400.0, 900.0];
        let q = t.native(t.screen(p)).expect("inside");
        assert!((q[0] - p[0]).abs() < 0.001 && (q[1] - p[1]).abs() < 0.001);
        assert!(t.native(pos2(11.0, 21.0)).is_none());
    }
    #[test]
    fn native_rect_clips_both_edges_and_never_empty() {
        assert_eq!(
            bounded_rect([-10.0, 40.0], [200.0, 500.0], [100, 80]),
            [0, 40, 100, 40]
        );
        assert_eq!(
            bounded_rect([100.0, 80.0], [100.0, 80.0], [100, 80]),
            [99, 79, 1, 1]
        );
    }
    #[test]
    fn target_bounds_ignore_protection_include_brush_radius() {
        let mut p = QualityPanel {
            dimensions: [1000, 800],
            ..Default::default()
        };
        p.regions.push(Region {
            mode: Mode::Protect,
            shape: "rect".into(),
            rect: Some([0, 0, 1000, 800]),
            points: Vec::new(),
        });
        p.strokes.push(Brush {
            mode: Mode::Target,
            points: vec![[100.0, 200.0], [150.0, 210.0]],
            radius: 20.0,
        });
        assert_eq!(p.target_bounds(), Some([80, 180, 90, 50]));
    }
    #[test]
    fn master_change_clears_geometry_alignment_and_private_images() {
        let mut p = QualityPanel::default();
        p.sync("p", "v1", [100, 100], None);
        p.mask_id = "old".into();
        p.alignment = [10.0, 20.0, 1.1];
        p.issue_notes = "old".into();
        p.sync("p", "v2", [100, 100], None);
        assert!(p.mask_id.is_empty() && p.issue_notes.is_empty());
        assert_eq!(p.alignment, [0.0, 0.0, 1.0]);
        p.sync("other", "v2", [200, 200], None);
        assert_eq!(p.dimensions, [200, 200]);
    }
    #[test]
    fn adopting_or_checkpointing_master_initializes_review_without_export_side_effects() {
        let mut panel = QualityPanel::default();
        panel.sync("p", "old", [640, 800], None);
        panel.report_id = "old-report".into();
        panel.sync("p", "adopted", [640, 800], None);
        assert_eq!(panel.preview_version, "adopted");
        assert!(panel.report_id.is_empty());
        assert_eq!(panel.report_request()["version_id"], "adopted");
        panel.sync("p", "checkpoint", [640, 800], None);
        assert_eq!(panel.preview_version, "checkpoint");
        assert!(panel.report_request().get("reference_version").is_none());
        assert!(!handles_response("export") && !handles_response("export_psd"));
    }
    #[test]
    fn mask_payload_preserves_native_points_and_protection_mode() {
        let mut p = QualityPanel {
            project: "p".into(),
            base: "v1".into(),
            job_id: "j".into(),
            ..Default::default()
        };
        p.strokes.push(Brush {
            mode: Mode::Protect,
            points: vec![[100.5, 200.25]],
            radius: 12.0,
        });
        let q = p.mask_request();
        assert_eq!(q["strokes"][0]["mode"], "protect");
        assert_eq!(q["strokes"][0]["points"][0], json!([100.5, 200.25]));
        assert_eq!(q["base_mask"], "empty");
    }
    #[test]
    fn recipe_only_contains_portable_parameters() {
        let p = QualityPanel::default();
        let r = p.recipe();
        for k in ["model_root", "api_key", "image", "source", "executable"] {
            assert!(r.get(k).is_none());
        }
        assert_eq!(r["mode"], "natural");
        assert_eq!(r["tone"]["enabled"], false);
    }
    #[test]
    fn personal_presets_have_separate_state_and_request_contract() {
        let mut p = QualityPanel { project: "p".into(), base: "v1".into(), ..Default::default() };
        for op in ["personal_preset_list", "personal_preset_save", "personal_preset_apply"] {
            assert!(handles_response(op));
            let q = p.request(op);
            assert!(q["library_root"].as_str().unwrap().ends_with("personal-presets"));
            assert_eq!(q.get("expected_version").is_some(), op == "personal_preset_apply");
        }
        let ctx = egui::Context::default();
        p.state = json!({"presets":[{"id":"same", "label":"project"}]});
        p.completed("personal_preset_list", &json!({"result":{"presets":[{"id":"same", "label":"personal", "subject_kind":"figurine"}]}}), vec![], &ctx);
        assert_eq!(p.state["presets"][0]["label"], "project");
        assert_eq!(p.state["personal_presets"][0]["label"], "personal");
        p.personal_preset_id = "same".into();
        p.personal_pending_apply = Some(("same".into(), "portrait".into()));
        p.completed("personal_preset_apply", &json!({"result":{"preset":{"id":"same", "subject_kind":"portrait", "label":"我的配方"},"recipe":{"mode":"natural","scope":"local","prompt":"test","protect":[],"risks":[],"feather":3,"opacity":1,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16}}}}), vec![], &ctx);
        assert_eq!(p.preset_prompt, "test");
        assert_eq!(p.preset_label, "我的配方");
        assert_eq!(p.personal_loaded, Some(("same".into(), "portrait".into())));
        assert_eq!(p.state["presets"][0]["label"], "project");
    }
    #[test]
    fn personal_preset_late_or_wrong_subject_is_not_applied() {
        let mut p = QualityPanel { project: "p".into(), base: "v1".into(), ..Default::default() };
        p.personal_preset_id = "a".into();
        p.personal_pending_apply = Some(("a".into(), "portrait".into()));
        p.preset_prompt = "当前草稿".into();
        let ctx = egui::Context::default();
        p.completed("personal_preset_apply", &json!({"result":{"preset":{"id":"a","subject_kind":"figurine","label":"不匹配"},"recipe":{"prompt":"错的"}}}), vec![], &ctx);
        assert_eq!(p.preset_prompt, "当前草稿");
        assert!(p.personal_loaded.is_none());
        assert!(p.error);
    }
    #[test]
    fn personal_subject_drafts_are_kept_separately_and_save_is_explicit() {
        let mut p = QualityPanel {
            personal_preset_id: "person1".into(),
            preset_label: "人像".into(),
            preset_prompt: "真人原始草稿".into(),
            feather: 23.0,
            alignment: [12.0, -5.0, 1.1],
            ..Default::default()
        };
        p.switch_personal_subject("figurine");
        assert_eq!(p.personal_subject_kind, "figurine");
        assert!(!p.preset_prompt.contains("真人原始草稿"));
        assert!(p.personal_preset_id.is_empty());
        p.personal_preset_id = "figure1".into();
        p.preset_label = "手办".into();
        p.preset_prompt = "手办调色草稿".into();
        p.feather = 7.0;
        p.switch_personal_subject("portrait");
        assert_eq!(p.personal_preset_id, "person1");
        assert_eq!(p.preset_prompt, "真人原始草稿");
        assert_eq!(p.feather, 23.0);
        assert_eq!(p.alignment, [12.0, -5.0, 1.1]);
        let create = p.personal_save_request(false);
        assert_eq!(create["replace"], false);
        assert_eq!(create["recipe"]["alignment"], json!({"dx":0,"dy":0,"scale":1}));
        assert_eq!(p.personal_save_request(true)["replace"], true);
        p.switch_personal_subject("figurine");
        assert_eq!(p.personal_preset_id, "figure1");
        assert_eq!(p.preset_prompt, "手办调色草稿");
        assert_eq!(p.feather, 7.0);
    }
    #[test]
    fn personal_preset_content_is_not_exposed_by_quality_inspect() {
        let mut p = QualityPanel::default();
        let ctx = egui::Context::default();
        p.state = json!({"presets":[{"id":"project"}]});
        p.completed("personal_preset_list", &json!({"result":{"presets":[{"id":"private-id", "label":"private-label", "recipe":{"prompt":"private-text"}}]}}), vec![], &ctx);
        assert_eq!(p.state["personal_presets"][0]["label"], "private-label");
        let public = p.inspect().to_string();
        assert!(!public.contains("private-id") && !public.contains("private-text") && !public.contains("private-label"));
        assert!(public.contains("project"));
        p.completed("preset_list", &json!({"result":{"presets":[]}}), vec![], &ctx);
        assert!(!p.response_is_personal);
    }
    #[test]
    fn worker_assets_keep_before_after_and_detail_pairs() {
        let a = asset_paths(
            "quality_report",
            &json!({"result":{"report":{"before_path":"a.png","after_path":"b.png","crops":[{"before_path":"c.png","after_path":"d.png"}]}}}),
        );
        assert!(a.contains(&("report-before".into(), "a.png".into())));
        assert!(a.contains(&("crop-after-0".into(), "d.png".into())));
    }
    #[test]
    fn export_paths_are_never_quality_images_or_panel_mutations() {
        for (op, path) in [("export_psd", "delivery.psd"), ("export", "delivery.png")] {
            assert!(asset_paths(op, &json!({"ok":true,"result":{"path":path}})).is_empty());
            assert!(!handles_response(op));
        }
        assert_eq!(
            asset_paths("plan_preview", &json!({"result":{"path":"plan.png"}})),
            vec![("plan".into(), "plan.png".into())]
        );
        let mask = asset_paths(
            "region_mask",
            &json!({"result":{"mask":{"overlay_path":"overlay.png","mask_path":"mask.png","protect_path":"protect.png"}}}),
        );
        assert_eq!(mask.len(), 3);
        assert!(mask.contains(&("mask-protect".into(), "protect.png".into())));
        assert!(handles_response("region_mask") && handles_response("prepare_patch"));
    }
    #[test]
    fn pointer_at_last_pixel_stays_inside_core_point_bounds() {
        let t = CanvasTransform {
            image: [100.0, 80.0],
            viewport: Rect::from_min_size(Pos2::ZERO, vec2(100.0, 80.0)),
            zoom: 1.0,
            pan: Vec2::ZERO,
        };
        assert_eq!(t.native_clamped(pos2(150.0, 120.0)), [99.0, 79.0]);
    }
    #[test]
    fn request_contract_never_adds_unaccepted_expected_version() {
        let p = QualityPanel {
            project: "p".into(),
            base: "v".into(),
            ..Default::default()
        };
        for op in [
            "quality_state",
            "quality_report",
            "preset_list",
            "preset_save",
            "plan",
            "confirm_plan",
        ] {
            assert!(p.request(op).get("expected_version").is_none());
        }
        for op in [
            "region_mask",
            "plan_preview",
            "patch_preview",
            "issue_add",
            "issue_update",
            "issue_prepare",
            "preset_apply",
        ] {
            assert_eq!(p.request(op)["expected_version"], "v");
        }
    }
    #[test]
    fn review_current_master_uses_parent_reference_instead_of_self() {
        let panel = QualityPanel {
            project: "p".into(),
            base: "v2".into(),
            preview_version: "v2".into(),
            ..Default::default()
        };
        let request = panel.report_request();
        assert_eq!(request["version_id"], "v2");
        assert!(request.get("reference_version").is_none());
        assert!(request.get("rects").is_none());
    }
    #[test]
    fn resolving_or_dismissing_old_issue_preserves_reviewed_version_and_evidence() {
        let ctx = egui::Context::default();
        let mut panel = QualityPanel {
            preview_version: "repaired".into(),
            report_id: "new-evidence".into(),
            report_version: "repaired".into(),
            report_reference: "old".into(),
            ..Default::default()
        };
        panel.completed("issue_update",&json!({"ok":true,"result":{"version":{"id":"old"},"issue":{"id":"i","state":"resolved","repaired_version":"repaired"}}}),Vec::new(),&ctx);
        assert_eq!(panel.preview_version, "repaired");
        assert_eq!(panel.report_id, "new-evidence");
        assert_eq!(panel.report_version, "repaired");
        assert_eq!(panel.state["issues"][0]["state"], "resolved");
        panel.completed("issue_update",&json!({"ok":true,"result":{"version":{"id":"old"},"issue":{"id":"i","state":"dismissed"}}}),Vec::new(),&ctx);
        assert_eq!(panel.preview_version, "repaired");
        assert_eq!(panel.report_id, "new-evidence");
    }
    #[test]
    fn mask_pipeline_preserves_json_operation_response_and_stops_on_error() {
        let ctx = egui::Context::default();
        let mut p = QualityPanel {
            project: "p".into(),
            base: "v".into(),
            pipeline: "save".into(),
            ..Default::default()
        };
        p.completed(
            "prepare_patch",
            &json!({"ok":true,"result":{"job":{"id":"j"}}}),
            Vec::new(),
            &ctx,
        );
        let request = p.take_followup().expect("mask request");
        assert_eq!(request["op"], "region_mask");
        assert_eq!(request["job_id"], "j");
        p.completed(
            "region_mask",
            &json!({"ok":true,"result":{"mask":{"id":"m"}}}),
            Vec::new(),
            &ctx,
        );
        let request = p.take_followup().expect("plan request");
        assert_eq!(request["op"], "plan_preview");
        assert_eq!(request["mask_id"], "m");
        p.aborted("failed");
        assert!(p.take_followup().is_none());
        assert!(p.pipeline.is_empty());
        p.completed(
            "issue_add",
            &json!({"ok":true,"result":{"issue":{"id":"i","label":"joint"}}}),
            Vec::new(),
            &ctx,
        );
        assert!(p.take_followup().is_none());
        assert_eq!(p.response["result"]["issue"]["id"], "i");
        assert_eq!(p.state["issues"][0]["label"], "joint");
    }
    #[test]
    fn saved_mask_restores_scope_and_native_geometry() {
        let mut p = QualityPanel::default();
        p.restore_mask(&json!({"id":"m","job_id":"j","regions":[{"mode":"target","shape":"rect","rect":[10,20,30,40]}],"strokes":[{"mode":"protect","points":[[15,25]],"radius":4}]}));
        assert_eq!(p.job_id, "j");
        assert_eq!(p.regions[0].rect, Some([10, 20, 30, 40]));
        assert_eq!(p.strokes[0].mode, Mode::Protect);
        assert!(!p.mask_dirty);
        assert_eq!(p.mark_history, vec![false, true]);
    }
    #[test]
    fn actual_egui_click_commits_one_native_brush_point() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "fixture",
            egui::ColorImage::from_rgba_unmultiplied([100, 100], &vec![255; 100 * 100 * 4]),
            egui::TextureOptions::LINEAR,
        );
        let mut p = QualityPanel {
            dimensions: [100, 100],
            tool: Tool::Brush,
            base_texture: Some(texture),
            ..Default::default()
        };
        let screen = Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 700.0)));
        let mut frame = |events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: screen,
                    events,
                    ..Default::default()
                },
                |ui| p.canvas(ui, 360),
            );
            output.textures_delta.clear();
        };
        frame(Vec::new());
        let click = pos2(400.0, 188.0);
        frame(vec![
            egui::Event::PointerMoved(click),
            egui::Event::PointerButton {
                pos: click,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        frame(vec![egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(p.strokes.len(), 1);
        assert_eq!(p.strokes[0].points.len(), 1);
        assert!(p.mask_dirty);
        assert_eq!(p.mark_history, vec![true]);
        assert!(
            p.strokes[0].points[0]
                .iter()
                .all(|v| *v >= 0.0 && *v <= 99.0)
        );
    }
    #[test]
    fn source_editor_fits_complete_photo_and_exposes_section_controls() {
        for viewport_height in [480.0, 640.0] {
            let ctx = egui::Context::default();
            let texture = ctx.load_texture(
                "layout-fixture",
                egui::ColorImage::from_rgba_unmultiplied([100, 125], &vec![255; 100 * 125 * 4]),
                egui::TextureOptions::LINEAR,
            );
            let mut panel = QualityPanel {
                project: "p".into(),
                base: "v".into(),
                dimensions: [640, 800],
                base_texture: Some(texture),
                ..Default::default()
            };
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            vec2(1080.0, viewport_height),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        let top = ui.cursor().top();
                        let _ = panel.ui(ui, &json!({}), 720, viewport_height, top, false, &super::super::Settings::default(), &mut None);
                    },
                );
                output.textures_delta.clear();
            }
            let canvas = panel.canvas_rect.expect("source canvas");
            assert!(
                canvas[3] <= viewport_height - 60.0,
                "canvas bottom {} must fit viewport {}",
                canvas[3],
                viewport_height
            );
            let transform = CanvasTransform {
                image: [640.0, 800.0],
                viewport: Rect::from_min_max(
                    pos2(canvas[0], canvas[1]),
                    pos2(canvas[2], canvas[3]),
                ),
                zoom: 1.0,
                pan: Vec2::ZERO,
            };
            assert!(
                transform.image_rect().top() >= canvas[1] - 0.01
                    && transform.image_rect().bottom() <= canvas[3] + 0.01
            );
            for key in ["section_1", "section_2", "section_3", "section_4"] {
                assert!(panel.controls.get(key).is_some());
            }
        }
    }
}
