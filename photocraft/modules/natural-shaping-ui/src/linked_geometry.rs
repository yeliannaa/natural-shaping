//! Explicitly located beauty groups. The core owns sampling, bounds and immutable recipes.
use super::{PreviewPixels, s};
use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const KINDS: &[(&str, &str, &str)] = &[
    ("face_head", "脸型／假发／颈肩", "face"),
    ("expression", "神情／眼睑／面颊／唇缝", "face"),
    ("waist_hip", "腰髋／衣装", "body"),
    ("leg_balance", "腿／膝踝／接地", "body"),
];
const ROLES: &[(&str, &str, &str)] = &[
    ("face", "完整脸部", "face"),
    ("eyelid", "可见眼睑", "face"),
    ("cheek", "相邻面颊", "face"),
    ("lip_seam", "唇缝与两侧嘴角", "face"),
    ("hair", "假发与头饰", "hair"),
    ("neck_shoulder", "颈肩连接", "body"),
    ("waist_hip", "腰髋轮廓", "body"),
    ("cloth", "关联衣装", "body"),
    ("leg", "完整腿部", "body"),
    ("knee_ankle", "膝踝连接", "body"),
    ("ground", "接地点与地板线", "floor"),
    ("context", "其他完整上下文", "edge"),
];
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Drag {
    id: String,
    label: String,
    source: [i32; 2],
    target: [i32; 2],
    radius: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor {
    id: String,
    label: String,
    point: [i32; 2],
    radius: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Region {
    id: String,
    label: String,
    kind: String,
    role: String,
    rect: [i32; 4],
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    id: String,
    label: String,
    kind: String,
    scope: String,
    strength: f64,
    drags: Vec<Drag>,
    stable_anchors: Vec<Anchor>,
    control_regions: Vec<Region>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tool {
    #[default]
    Move,
    Anchor,
    Region,
}
#[derive(Clone, Copy)]
struct Transform {
    dimensions: [u32; 2],
    image: Rect,
    clip: Rect,
}
impl Transform {
    fn native(self, p: Pos2) -> Option<[i32; 2]> {
        (self.image.contains(p) && self.clip.contains(p)).then(|| self.clamped(p))
    }
    fn clamped(self, p: Pos2) -> [i32; 2] {
        [
            ((p.x - self.image.min.x) / self.image.width() * self.dimensions[0] as f32)
                .floor()
                .clamp(0.0, self.dimensions[0].saturating_sub(1) as f32) as i32,
            ((p.y - self.image.min.y) / self.image.height() * self.dimensions[1] as f32)
                .floor()
                .clamp(0.0, self.dimensions[1].saturating_sub(1) as f32) as i32,
        ]
    }
    fn screen(self, p: [i32; 2]) -> Pos2 {
        self.image.min
            + vec2(
                p[0] as f32 / self.dimensions[0].max(1) as f32 * self.image.width(),
                p[1] as f32 / self.dimensions[1].max(1) as f32 * self.image.height(),
            )
    }
}

pub struct LinkedGeometryPanel {
    project: String,
    base: String,
    stable_base: String,
    dimensions: [u32; 2],
    texture: Option<TextureHandle>,
    groups: Vec<Group>,
    index: usize,
    next: u64,
    kind: String,
    tool: Tool,
    radius: f64,
    point_label: String,
    role: String,
    drag_start: Option<[i32; 2]>,
    defaults: Value,
    masks: Vec<Value>,
    mask: String,
    assist: Vec<Value>,
    assist_index: usize,
    import_reviewed: bool,
    advanced: String,
    preview_version: String,
    report: Value,
    diagnostics: Value,
    assets: BTreeMap<String, (String, TextureHandle)>,
    comparison: bool,
    blend: f32,
    native: bool,
    crop_index: usize,
    crop_overlay: bool,
    crop_blend: f32,
    message: String,
    error: bool,
    controls: Value,
    scroll_top: bool,
    navigate: Option<String>,
    pending_fence: Option<Value>,
    pending_source: String,
    preflight: super::mixed_preflight::Panel,
    preflight_status: Value,
}
impl Default for LinkedGeometryPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            stable_base: String::new(),
            dimensions: [1, 1],
            texture: None,
            groups: vec![],
            index: 0,
            next: 1,
            kind: "face_head".into(),
            tool: Tool::Move,
            radius: 48.0,
            point_label: String::new(),
            role: "face".into(),
            drag_start: None,
            defaults: Value::Null,
            masks: vec![],
            mask: String::new(),
            assist: vec![],
            assist_index: 0,
            import_reviewed: false,
            advanced: "[]".into(),
            preview_version: String::new(),
            report: Value::Null,
            diagnostics: Value::Null,
            assets: BTreeMap::new(),
            comparison: false,
            blend: 1.0,
            native: true,
            crop_index: 0,
            crop_overlay: true,
            crop_blend: 0.5,
            message: String::new(),
            error: false,
            controls: json!({}),
            scroll_top: false,
            navigate: None,
            pending_fence: None,
            pending_source: String::new(),
            preflight: super::mixed_preflight::Panel::default(),
            preflight_status: Value::Null,
        }
    }
}
impl LinkedGeometryPanel {
    pub fn reset(&mut self) {
        let mut preflight=std::mem::take(&mut self.preflight);
        preflight.reset_authority();
        *self = Self::default();
        self.preflight=preflight;
    }
    pub fn bind_preflight_status(&mut self, status:&Value) {
        self.preflight_status=status.clone();
        self.sync_preflight();
    }
    fn sync_preflight(&mut self) {
        self.preflight.bind((&self.project,&self.base,&self.stable_base,self.dimensions,json!(self.groups),&self.mask),&self.preflight_status);
    }
    pub fn preflight_failed(&mut self, message:&str) { self.preflight.failed(message); }
    pub fn hide_preflight_controls(&mut self) { self.preflight.clear_controls(); }
    pub fn preflight_completed(&mut self,response:&Value,status:&Value) {
        self.bind_preflight_status(status);
        self.preflight.completed(response,status);
    }
    pub fn sync(
        &mut self,
        project: &str,
        base: &str,
        dimensions: [u32; 2],
        texture: Option<&TextureHandle>,
    ) {
        if self.project != project || self.base != base || self.dimensions != dimensions {
            self.reset();
            self.project = project.into();
            self.base = base.into();
            self.stable_base = base.into();
            self.dimensions = dimensions;
        }
        // A prior linked recipe can point to an older, immutable raster. Never
        // overwrite that source with a host texture of the current mother version.
        if self.stable_base == self.base
            && let Some(texture) = texture
        {
            self.texture = Some(texture.clone());
        }
        if self.texture.is_none() {
            self.invalidate();
        }
    }
    pub fn take_scroll_to_top(&mut self) -> bool {
        std::mem::take(&mut self.scroll_top)
    }
    pub fn take_tab(&mut self) -> Option<String> {
        self.navigate.take()
    }
    pub fn load_assisted_recipe(&mut self, recipe: &Value) -> Result<(), String> {
        self.invalidate();
        if recipe["confirmed"] != true
            || s(recipe, "source_version") != self.base
            || s(recipe, "base_version") != self.base
            || recipe["native_size"] != json!(self.dimensions)
            || s(recipe, "mask_id").is_empty()
            || s(recipe, "confirmation_id").is_empty()
            || s(recipe, "suggestion_id").is_empty()
        {
            return Err("请先确认当前源图的美型建议，关联保护蒙版后再载入。".into());
        }
        let mut raw = recipe["groups"].clone();
        // Core coordinates are canonical JSON floats; this editor uses native
        // integer controls. Preserve exact integral coordinates, reject rather
        // than silently rounding a proposal drawn at a subpixel location.
        if let Some(groups) = raw.as_array_mut() {
            for group in groups {
                for (list, fields) in [
                    ("drags", &["source", "target"][..]),
                    ("stable_anchors", &["point"][..]),
                ] {
                    if let Some(controls) = group[list].as_array_mut() {
                        for control in controls {
                            for field in fields {
                                if let Some(point) = control[*field].as_array_mut() {
                                    for value in point {
                                        let n = value.as_f64().ok_or("建议坐标不是有限数值。")?;
                                        if !n.is_finite()
                                            || n.fract() != 0.0
                                            || n < 0.0
                                            || n > i32::MAX as f64
                                        {
                                            return Err("建议含小数或越界控制点，请在原图坐标中修正后重新确认。".into());
                                        }
                                        *value = json!(n as i32);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        let groups: Vec<Group> =
            serde_json::from_value(raw).map_err(|e| format!("已确认建议的联动格式无效：{e}"))?;
        if groups.is_empty()
            || groups.len() > 6
            || groups.iter().any(|g| {
                !KINDS
                    .iter()
                    .any(|(kind, _, scope)| *kind == g.kind && *scope == g.scope)
                    || !(0.0..=1.0).contains(&g.strength)
                    || g.drags.len() < 2
                    || g.stable_anchors.is_empty()
            })
        {
            return Err("建议缺少完整联动组、移动点或稳定锚点。".into());
        }
        if self.stable_base != self.base {
            self.texture = None;
        }
        self.stable_base = self.base.clone();
        self.groups = groups;
        self.mask = s(recipe, "mask_id").into();
        self.index = 0;
        self.next = self.next.max(1000);
        self.drag_start = None;
        self.pending_fence = None;
        self.pending_source.clear();
        self.advanced = serde_json::to_string_pretty(&self.groups).unwrap_or_default();
        self.invalidate();
        self.message =
            "已载入本张已确认建议及硬保护蒙版；可编辑控制点与强度，再预览实际效果。".into();
        self.error = false;
        Ok(())
    }
    pub fn is_comparison(&self) -> bool {
        self.comparison && self.ready()
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"expected_version":self.base,"base_version":self.stable_base,
        "dimensions":self.dimensions,"groups":self.groups,"group_index":self.index,"kind":self.kind,
        "tool":match self.tool{Tool::Move=>"move",Tool::Anchor=>"anchor",Tool::Region=>"region"},
        "radius":self.radius,"point_label":self.point_label,"role":self.role,"mask_id":self.mask,
        "assist_regions":self.assist,"assist_index":self.assist_index,"import_reviewed":self.import_reviewed,
        "preview_version":self.preview_version,"comparison":self.comparison,"report":self.report,"diagnostics":self.diagnostics,
        "message":self.message,"error":self.error,"controls":self.controls,"mixed_preflight":self.preflight.inspect(),
        "source_ready":self.texture.is_some(),"assets":self.assets.iter().map(|(k,(p,t))|json!({"role":k,"path":p,"size":t.size()})).collect::<Vec<_>>()})
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn recipe(&self) -> Value {
        json!({"base_version":self.stable_base,"groups":self.groups,"mask_id":self.mask})
    }
    fn invalidate(&mut self) {
        self.preview_version.clear();
        self.report = Value::Null;
        self.diagnostics = Value::Null;
        self.assets.retain(|role, _| role == "source");
        self.comparison = false;
        self.crop_index = 0;
    }
    pub fn aborted(&mut self, message: &str) {
        self.pending_fence = None;
        self.pending_source.clear();
        self.invalidate();
        self.error = true;
        self.message = message.into();
    }
    pub fn submitted(&mut self, request: &Value) {
        self.preflight.submitted(request);
        if matches!(
            s(request, "op"),
            "linked_geometry_preview" | "linked_geometry_defaults"
        ) {
            self.pending_fence = Some(self.recipe());
            self.pending_source = s(request, "base_version").into();
        }
    }
    fn ready(&self) -> bool {
        !self.preview_version.is_empty()
            && self.assets.contains_key("linked-before")
            && self.assets.contains_key("linked-after")
    }
    fn identifier(&mut self, prefix: &str) -> String {
        loop {
            let candidate = format!("{prefix}-{}", self.next);
            self.next += 1;
            if !self.groups.iter().any(|g| {
                g.id == candidate
                    || g.drags.iter().any(|d| d.id == candidate)
                    || g.stable_anchors.iter().any(|a| a.id == candidate)
                    || g.control_regions.iter().any(|r| r.id == candidate)
            }) {
                return candidate;
            }
        }
    }
    fn new_group(&mut self) {
        if self.groups.len() >= 6 {
            self.aborted("一轮最多6个联动组。");
            return;
        }
        let (kind, label, scope) = KINDS
            .iter()
            .find(|(k, _, _)| *k == self.kind)
            .copied()
            .unwrap_or(KINDS[0]);
        let id = self.identifier("group");
        self.groups.push(Group {
            id,
            label: label.into(),
            kind: kind.into(),
            scope: scope.into(),
            strength: 0.5,
            drags: vec![],
            stable_anchors: vec![],
            control_regions: vec![],
        });
        self.index = self.groups.len() - 1;
        self.role = required_roles(kind)[0].into();
        self.drag_start = None;
        self.invalidate();
    }
    fn add_move(&mut self, a: [i32; 2], b: [i32; 2]) -> Result<(), String> {
        self.validate_point(a)?;
        self.validate_point(b)?;
        if a == b {
            return Err("拖动需有实际位移；固定位置请使用稳定锚点。".into());
        }
        let id = self.identifier("move");
        let label = if self.point_label.trim().is_empty() {
            id.clone()
        } else {
            self.point_label.trim().into()
        };
        let g = self.groups.get_mut(self.index).ok_or("请先添加联动组。")?;
        if g.drags.iter().any(|d| d.source == a) || g.stable_anchors.iter().any(|d| d.point == a) {
            return Err("同一位置已有控制点，请先调整或移除。".into());
        }
        g.drags.push(Drag {
            id,
            label,
            source: a,
            target: b,
            radius: self.radius,
        });
        self.invalidate();
        Ok(())
    }
    fn add_anchor(&mut self, a: [i32; 2]) -> Result<(), String> {
        self.validate_point(a)?;
        let id = self.identifier("anchor");
        let label = if self.point_label.trim().is_empty() {
            id.clone()
        } else {
            self.point_label.trim().into()
        };
        let g = self.groups.get_mut(self.index).ok_or("请先添加联动组。")?;
        if g.drags.iter().any(|d| d.source == a) || g.stable_anchors.iter().any(|d| d.point == a) {
            return Err("稳定锚点需放在独立的保留位置。".into());
        }
        if g.stable_anchors.len() >= 12 {
            return Err("每组最多12个稳定锚点。".into());
        }
        g.stable_anchors.push(Anchor {
            id,
            label,
            point: a,
            radius: self.radius,
        });
        self.invalidate();
        Ok(())
    }
    fn validate_point(&self, p: [i32; 2]) -> Result<(), String> {
        let edge = p[0]
            .min(p[1])
            .min(self.dimensions[0] as i32 - 1 - p[0])
            .min(self.dimensions[1] as i32 - 1 - p[1]);
        if edge < 0 {
            return Err("控制点超出当前底图。".into());
        }
        if self.radius > f64::from(edge) {
            return Err(format!("该位置半径最多{edge}px，请缩小半径或移动控制点。"));
        }
        Ok(())
    }
    fn add_region(&mut self, r: [i32; 4]) -> Result<(), String> {
        let (_, label, kind) = ROLES
            .iter()
            .find(|(role, _, _)| *role == self.role)
            .copied()
            .ok_or("请指定关联范围用途。")?;
        let id = self.identifier("region");
        let g = self.groups.get_mut(self.index).ok_or("请先添加联动组。")?;
        if g.control_regions.len() >= 24 {
            return Err("每组最多24个关联范围。".into());
        }
        g.control_regions.push(Region {
            id,
            label: label.into(),
            kind: kind.into(),
            role: self.role.clone(),
            rect: r,
        });
        self.invalidate();
        Ok(())
    }
    fn preview_request(&self) -> Result<Value, String> {
        if self.texture.is_none() {
            return Err("等待当前固定底图解码完成后再预览。".into());
        }
        if self.groups.is_empty() {
            return Err("请先添加并定位本图联动组。".into());
        }
        for g in &self.groups {
            if g.drags.len() < 2 || g.stable_anchors.is_empty() {
                return Err(format!("{}需要至少2个移动控制与1个稳定锚点。", g.label));
            }
            let missing: Vec<_> = required_roles(&g.kind)
                .iter()
                .filter(|role| !g.control_regions.iter().any(|r| r.role == **role))
                .map(|role| role_label(role))
                .collect();
            if !missing.is_empty() {
                return Err(format!("{}还缺关联范围：{}。", g.label, missing.join("、")));
            }
        }
        let mut q = self.request("linked_geometry_preview");
        q["base_version"] = json!(self.stable_base);
        q["groups"] = json!(self.groups);
        if !self.mask.is_empty() {
            q["mask_id"] = json!(self.mask);
        }
        Ok(q)
    }
    fn apply_advanced(&mut self) -> Result<(), String> {
        let groups: Vec<Group> =
            serde_json::from_str(&self.advanced).map_err(|e| format!("联动组JSON无效：{e}"))?;
        if groups.len() > 6 {
            return Err("一轮最多6组。".into());
        }
        for g in &groups {
            if !KINDS
                .iter()
                .any(|(k, _, scope)| *k == g.kind && *scope == g.scope)
                || !(0.0..=1.0).contains(&g.strength)
            {
                return Err("组类型、范围或强度无效。".into());
            }
        }
        self.groups = groups;
        self.index = 0;
        self.next = self.next.max(1000);
        self.drag_start = None;
        self.invalidate();
        Ok(())
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        let r = &response["result"];
        let pending_source = if matches!(op, "linked_geometry_preview" | "linked_geometry_defaults")
        {
            std::mem::take(&mut self.pending_source)
        } else {
            String::new()
        };
        if matches!(op, "linked_geometry_preview" | "linked_geometry_defaults")
            && let Some(fence) = self.pending_fence.take()
            && fence != self.recipe()
        {
            self.invalidate();
            self.message = "参数已改变，未显示旧参数的联动结果；请按当前草稿重新预览。".into();
            self.error = false;
            return;
        }
        if op == "quality_state" {
            self.masks = r["masks"].as_array().cloned().unwrap_or_default();
            if !self.mask.is_empty()
                && !self
                    .masks
                    .iter()
                    .any(|m| s(m, "id") == self.mask && s(m, "base_version") == self.stable_base)
            {
                self.mask.clear();
                self.invalidate();
            }
        }
        if op == "region_assist_state" {
            self.assist = r["region_suggestions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|suggestion| s(suggestion, "source_version") == self.stable_base)
                .flat_map(|suggestion| {
                    suggestion["regions"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                })
                .collect();
            self.assist_index = 0;
            self.import_reviewed = false;
        }
        if op == "linked_geometry_defaults" {
            self.invalidate();
            self.defaults = r.clone();
            let stable = s(r, "base_version");
            if !stable.is_empty() {
                if self.stable_base != stable {
                    self.texture = None;
                }
                self.stable_base = stable.into();
            }
            match serde_json::from_value::<Vec<Group>>(r["groups"].clone()) {
                Ok(groups) => {
                    self.groups = groups;
                    self.index = 0;
                    self.next = self.next.max(1000);
                }
                Err(_) => {
                    self.groups.clear();
                }
            }
            self.mask = s(r, "mask_id").into();
            self.assist.clear();
            self.import_reviewed = false;
        }
        if op == "linked_geometry_preview" {
            self.invalidate();
            let expected_stable = if pending_source.is_empty() {
                &self.stable_base
            } else {
                &pending_source
            };
            if s(&r["stable_base"], "id") != expected_stable {
                self.aborted("结果固定底图与当前联动方案不一致，请重新读取。");
                return;
            }
            self.stable_base = s(&r["stable_base"], "id").into();
            if let Ok(groups) = serde_json::from_value::<Vec<Group>>(r["groups"].clone()) {
                self.groups = groups;
                self.index = self.index.min(self.groups.len().saturating_sub(1));
                self.mask = s(r, "mask_id").into();
            }
            self.preview_version = s(&r["version"], "id").into();
            self.report = r["report"].clone();
            self.diagnostics = r["diagnostics"].clone();
            self.scroll_top = true;
        }
        for (role, p) in assets {
            let valid = p.width > 0
                && p.height > 0
                && p.width.checked_mul(p.height).and_then(|n| n.checked_mul(4))
                    == Some(p.pixels.len());
            if !valid {
                self.assets.remove(&role);
                if role == "source" {
                    self.texture = None;
                }
                continue;
            }
            let tex = ctx.load_texture(
                format!("linked-{role}-{}", p.path),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::LINEAR,
            );
            if role == "source" || role == "linked-before" {
                self.texture = Some(tex.clone());
            }
            self.assets.insert(role, (p.path, tex));
        }
        if op == "linked_geometry_preview" {
            let dimensions = self.dimensions.map(|v| v as usize);
            if !["linked-before", "linked-after"].iter().all(|role| {
                self.assets
                    .get(*role)
                    .is_some_and(|(_, t)| t.size() == dimensions)
            }) {
                self.aborted("本轮完整对照图未成功解码；已清除旧候选，请重新预览。");
                return;
            }
            self.comparison = true;
        }
        if handles_response(op) {
            self.message = "已更新。各组从同一固定底图重算，请联看轮廓与连接细节。".into();
            self.error = false;
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        viewport_height: f32,
        content_top: f32,
    ) -> Option<Value> {
        self.preflight.clear_controls();
        self.controls = json!({});
        self.controls["panel_clip_rect"] = rect(ui.clip_rect());
        let mut request = None;
        if self.project.is_empty() || self.base.is_empty() {
            ui.label("请先打开自然美型项目。");
            return None;
        }
        let old = self.recipe();
        if self.is_comparison() {
            self.comparison_ui(ui);
            return None;
        }
        ui.strong("可控美型 · 联动组");
        ui.small(format!(
            "当前母版 {} · 固定底图 {} · {}×{}",
            self.base, self.stable_base, self.dimensions[0], self.dimensions[1]
        ));
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("读取本版联动配方");
            self.controls["defaults_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("linked_geometry_defaults"));
            }
            let b = ui.button("读取保护蒙版");
            self.controls["masks_refresh_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("quality_state"));
            }
            let b = egui::ComboBox::from_id_salt("linked-mask")
                .selected_text(if self.mask.is_empty() {
                    "控制范围内处理".into()
                } else {
                    format!("蒙版 {}", self.mask)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.mask, String::new(), "控制范围内处理");
                    for m in &self.masks {
                        if s(m, "base_version") == self.stable_base {
                            let id = s(m, "id");
                            let b = ui.selectable_value(&mut self.mask, id.into(), id);
                            self.controls[format!("mask_{id}_rect")] = rect(b.rect);
                        }
                    }
                });
            self.controls["mask_picker_rect"] = rect(b.response.rect);
        });
        ui.horizontal_wrapped(|ui| {
            let b = egui::ComboBox::from_id_salt("linked-kind")
                .selected_text(
                    KINDS
                        .iter()
                        .find(|(k, _, _)| *k == self.kind)
                        .map_or("联动类型", |(_, l, _)| *l),
                )
                .show_ui(ui, |ui| {
                    for (k, l, _) in KINDS {
                        let b = ui.selectable_value(&mut self.kind, (*k).into(), *l);
                        self.controls[format!("kind_{k}_rect")] = rect(b.rect);
                    }
                });
            self.controls["kind_picker_rect"] = rect(b.response.rect);
            let b = ui.button("添加空白联动组");
            self.controls["new_group_rect"] = rect(b.rect);
            if b.clicked() {
                self.new_group();
            }
            if !self.groups.is_empty() {
                let b = ui.button("移除当前组");
                self.controls["remove_group_rect"] = rect(b.rect);
                if b.clicked() {
                    self.groups.remove(self.index.min(self.groups.len() - 1));
                    self.index = self.index.min(self.groups.len().saturating_sub(1));
                    self.drag_start = None;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (index, g) in self.groups.iter().enumerate() {
                let b = ui.selectable_value(&mut self.index, index, &g.label);
                self.controls[format!("group_{index}_rect")] = rect(b.rect);
                if b.clicked() {
                    self.drag_start = None;
                }
            }
        });
        self.index = self.index.min(self.groups.len().saturating_sub(1));
        if let Some(g) = self.groups.get_mut(self.index) {
            ui.horizontal_wrapped(|ui| {
                let b = ui.add(egui::TextEdit::singleline(&mut g.label).desired_width(210.0));
                self.controls["group_label_rect"] = rect(b.rect);
                let b = ui.add(egui::Slider::new(&mut g.strength, 0.0..=1.0).text("同组一起调"));
                if b.is_pointer_button_down_on() {
                    b.request_focus();
                }
                self.controls["strength_rect"] = rect(b.rect);
            });
            ui.small(format!(
                "{} · {}个移动控制／{}个稳定锚点／{}个关联范围",
                kind_label(&g.kind),
                g.drags.len(),
                g.stable_anchors.len(),
                g.control_regions.len()
            ));
        }
        ui.horizontal_wrapped(|ui| {
            for (tool, label, key) in [
                (Tool::Move, "拖动移动控制", "move_tool"),
                (Tool::Anchor, "点稳定锚点", "anchor_tool"),
                (Tool::Region, "框完整关联范围", "region_tool"),
            ] {
                let b = ui.selectable_value(&mut self.tool, tool, label);
                self.controls[format!("{key}_rect")] = rect(b.rect);
                if b.clicked() {
                    self.drag_start = None;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let b = ui.add(
                egui::DragValue::new(&mut self.radius)
                    .range(8.0..=2048.0)
                    .prefix("影响半径 ")
                    .suffix(" px"),
            );
            self.controls["radius_rect"] = rect(b.rect);
            let b = ui.add(
                egui::TextEdit::singleline(&mut self.point_label)
                    .hint_text("控制／锚点名称")
                    .desired_width(190.0),
            );
            self.controls["point_label_rect"] = rect(b.rect);
            let b = egui::ComboBox::from_id_salt("linked-role")
                .selected_text(role_label(&self.role))
                .show_ui(ui, |ui| {
                    for (role, label, _) in ROLES {
                        let b = ui.selectable_value(&mut self.role, (*role).into(), *label);
                        self.controls[format!("role_{role}_rect")] = rect(b.rect);
                    }
                });
            self.controls["role_picker_rect"] = rect(b.response.rect);
        });
        ui.small("青色箭头一起改变，金色锚点保持位置。关联范围需覆盖完整影响圆与相邻结构；锚点从本图定位。");
        self.group_controls(ui);
        self.import_ui(ui, &mut request);
        self.advanced_ui(ui);
        ui.horizontal_wrapped(|ui| {
            let b = ui.add_enabled(
                !self.groups.is_empty() && self.texture.is_some(),
                egui::Button::new("从固定底图重算联动候选"),
            );
            self.controls["preview_rect"] = rect(b.rect);
            if b.clicked() {
                match self.preview_request() {
                    Ok(q) => request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
            if self.ready() {
                let b = ui.button("查看候选叠图");
                self.controls["compare_rect"] = rect(b.rect);
                if b.clicked() {
                    self.comparison = true;
                    self.scroll_top = true;
                }
            }
        });
        if !self.message.is_empty() {
            ui.colored_label(
                if self.error {
                    Color32::LIGHT_RED
                } else {
                    Color32::LIGHT_GREEN
                },
                &self.message,
            );
        }
        self.canvas(ui, viewport_height, content_top);
        self.sync_preflight();
        if request.is_none() { request=self.preflight.ui(ui); } else { let _=self.preflight.ui(ui); }
        if self.recipe() != old {
            self.invalidate();
        }
        request
    }
    fn group_controls(&mut self, ui: &mut egui::Ui) {
        let Some(g) = self.groups.get_mut(self.index) else {
            return;
        };
        let header = egui::CollapsingHeader::new("控制点、稳定锚点与关联范围")
            .id_salt("linked-controls")
            .show(ui, |ui| {
                let mut remove = None;
                for (i, d) in g.drags.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&d.label);
                        for (axis, value) in d.target.iter_mut().enumerate() {
                            let b = ui.add(egui::DragValue::new(value).prefix(if axis == 0 {
                                "终点X "
                            } else {
                                "Y "
                            }));
                            self.controls[format!("drag_{i}_target_{axis}_rect")] = rect(b.rect);
                        }
                        let b = ui.add(
                            egui::DragValue::new(&mut d.radius)
                                .range(8.0..=2048.0)
                                .prefix("半径 "),
                        );
                        self.controls[format!("drag_{i}_radius_rect")] = rect(b.rect);
                        let b = ui.button("移除");
                        self.controls[format!("drag_{i}_remove_rect")] = rect(b.rect);
                        if b.clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    g.drags.remove(i);
                }
                let mut remove = None;
                for (i, a) in g.stable_anchors.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(Color32::GOLD, &a.label);
                        for (axis, value) in a.point.iter_mut().enumerate() {
                            let b = ui.add(egui::DragValue::new(value).prefix(if axis == 0 {
                                "X "
                            } else {
                                "Y "
                            }));
                            self.controls[format!("anchor_{i}_{axis}_rect")] = rect(b.rect);
                        }
                        let b = ui.button("移除锚点");
                        self.controls[format!("anchor_{i}_remove_rect")] = rect(b.rect);
                        if b.clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    g.stable_anchors.remove(i);
                }
                let mut remove = None;
                for (i, r) in g.control_regions.iter_mut().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(role_label(&r.role));
                        for (axis, v) in r.rect.iter_mut().enumerate() {
                            let b = ui.add(
                                egui::DragValue::new(v).prefix(["X ", "Y ", "宽 ", "高 "][axis]),
                            );
                            self.controls[format!("region_{i}_{axis}_rect")] = rect(b.rect);
                        }
                        let b = ui.button("移除范围");
                        self.controls[format!("region_{i}_remove_rect")] = rect(b.rect);
                        if b.clicked() {
                            remove = Some(i);
                        }
                    });
                }
                if let Some(i) = remove {
                    g.control_regions.remove(i);
                }
            });
        self.controls["controls_section_rect"] = rect(header.header_response.rect);
    }
    fn import_ui(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        let h = egui::CollapsingHeader::new("导入本图已校正区域").show(ui, |ui| {
            let b = ui.button("读取区域助手结果");
            self.controls["assist_load_rect"] = rect(b.rect);
            if b.clicked() {
                *request = Some(self.request("region_assist_state"));
            }
            if self.assist.is_empty() {
                ui.small("读取后只列出固定底图对应的区域；控制点与稳定锚点仍需在照片上定位。");
                return;
            }
            self.assist_index = self.assist_index.min(self.assist.len() - 1);
            let b = egui::ComboBox::from_id_salt("linked-assist")
                .selected_text(s(&self.assist[self.assist_index], "label"))
                .show_ui(ui, |ui| {
                    for (i, r) in self.assist.iter().enumerate() {
                        let b = ui.selectable_value(&mut self.assist_index, i, s(r, "label"));
                        self.controls[format!("assist_region_{i}_rect")] = rect(b.rect);
                        if b.changed() {
                            self.import_reviewed = false;
                        }
                    }
                });
            self.controls["assist_picker_rect"] = rect(b.response.rect);
            let b = ui.checkbox(
                &mut self.import_reviewed,
                "已对照本图检查此上下文，并指定上方关联用途",
            );
            self.controls["assist_reviewed_rect"] = rect(b.rect);
            let b = ui.add_enabled(
                self.import_reviewed && !self.groups.is_empty(),
                egui::Button::new("导入该上下文为关联范围"),
            );
            self.controls["assist_import_rect"] = rect(b.rect);
            if b.clicked() {
                let r = &self.assist[self.assist_index];
                let raw = r.get("context_rect").unwrap_or(&r["rect"]);
                match serde_json::from_value::<[i32; 4]>(raw.clone()) {
                    Ok(rect) => match self.add_region(rect) {
                        Ok(()) => self.import_reviewed = false,
                        Err(e) => self.aborted(&e),
                    },
                    Err(_) => self.aborted("区域坐标无效，请回到区域助手校正。"),
                }
            }
        });
        self.controls["assist_section_rect"] = rect(h.header_response.rect);
    }
    fn advanced_ui(&mut self, ui: &mut egui::Ui) {
        let h = egui::CollapsingHeader::new("高级 · 完整联动配方 JSON").show(ui, |ui| {
            let b = ui.button("载入当前组参数");
            self.controls["advanced_load_rect"] = rect(b.rect);
            if b.clicked() {
                self.advanced = serde_json::to_string_pretty(&self.groups).unwrap_or_default();
            }
            let b = ui.add(
                egui::TextEdit::multiline(&mut self.advanced)
                    .desired_rows(5)
                    .desired_width(f32::INFINITY),
            );
            self.controls["advanced_json_rect"] = rect(b.rect);
            let b = ui.button("应用编辑后的组参数");
            self.controls["advanced_apply_rect"] = rect(b.rect);
            if b.clicked() {
                match self.apply_advanced() {
                    Ok(()) => {
                        self.message = "已更新参数，旧候选已清除。".into();
                        self.error = false;
                    }
                    Err(e) => self.aborted(&e),
                }
            }
        });
        self.controls["advanced_section_rect"] = rect(h.header_response.rect);
    }
    fn canvas(&mut self, ui: &mut egui::Ui, viewport_height: f32, content_top: f32) {
        let Some(texture) = &self.texture else {
            ui.label("当前固定底图正在加载，或解码失败。请重新读取本版联动配方。");
            return;
        };
        let ppp = ui.ctx().pixels_per_point().max(0.5);
        // Keep the source large enough to locate a visible native drag. The
        // parent editor scrolls; squeezing the photograph below all controls
        // can reduce a deliberate native move to less than egui's drag slop.
        let h = (viewport_height - (ui.cursor().top() - content_top) - 32.0)
            .clamp(360.0 / ppp, 720.0 / ppp);
        let (canvas, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.0), h),
            Sense::click_and_drag(),
        );
        let native = vec2(
            self.dimensions[0].max(1) as f32,
            self.dimensions[1].max(1) as f32,
        );
        let scale = (canvas.width() / native.x).min(canvas.height() / native.y);
        let image = Rect::from_center_size(canvas.center(), native * scale);
        let t = Transform {
            dimensions: self.dimensions,
            image,
            clip: ui.clip_rect(),
        };
        self.controls["canvas_rect"] = rect(canvas);
        self.controls["image_rect"] = rect(image);
        self.controls["canvas_height_physical"] = json!(h * ppp);
        ui.painter()
            .rect_filled(canvas, 0.0, Color32::from_gray(22));
        ui.painter().image(
            texture.id(),
            image,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        for (index, g) in self.groups.iter().enumerate() {
            let color = if index == self.index {
                Color32::LIGHT_BLUE
            } else {
                Color32::GRAY
            };
            for r in &g.control_regions {
                let area = Rect::from_min_size(
                    t.screen([r.rect[0], r.rect[1]]),
                    vec2(r.rect[2] as f32, r.rect[3] as f32) * scale,
                );
                ui.painter()
                    .rect_stroke(area, 0.0, Stroke::new(1.0, color), StrokeKind::Inside);
            }
            for d in &g.drags {
                let a = t.screen(d.source);
                let effective = [
                    (d.source[0] as f64 + f64::from(d.target[0] - d.source[0]) * g.strength).round()
                        as i32,
                    (d.source[1] as f64 + f64::from(d.target[1] - d.source[1]) * g.strength).round()
                        as i32,
                ];
                ui.painter().circle_stroke(
                    a,
                    d.radius as f32 * scale,
                    Stroke::new(0.8, color.gamma_multiply(0.6)),
                );
                ui.painter()
                    .arrow(a, t.screen(effective) - a, Stroke::new(2.0, color));
                ui.painter().circle_filled(a, 3.0, color);
            }
            for a in &g.stable_anchors {
                let p = t.screen(a.point);
                ui.painter().circle_stroke(
                    p,
                    a.radius as f32 * scale,
                    Stroke::new(0.7, Color32::GOLD.gamma_multiply(0.5)),
                );
                ui.painter().circle_filled(p, 4.0, Color32::GOLD);
            }
        }
        if self.groups.is_empty() {
            return;
        }
        if response.drag_started() {
            self.drag_start = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|p| t.native(p));
        }
        if response.drag_stopped() {
            let drag = self.drag_start.take().zip(
                response
                    .interact_pointer_pos()
                    .filter(|p| t.clip.contains(*p))
                    .map(|p| t.clamped(p)),
            );
            if let Some((a, b)) = drag {
                let result = match self.tool {
                    Tool::Move => self.add_move(a, b),
                    Tool::Region => self.add_region(bounds(a, b)),
                    Tool::Anchor => Ok(()),
                };
                if let Err(e) = result {
                    self.aborted(&e);
                }
            }
        }
        if response.clicked()
            && self.tool == Tool::Anchor
            && let Some(p) = response.interact_pointer_pos().and_then(|p| t.native(p))
            && let Err(e) = self.add_anchor(p)
        {
            self.aborted(&e);
        }
    }
    fn comparison_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("联动组 · 全图与连接复核");
            let b = ui.button("返回调整联动组");
            self.controls["editor_rect"] = rect(b.rect);
            if b.clicked() {
                self.comparison = false;
                self.scroll_top = true;
            }
            let b = ui.button("进入验收与采用");
            self.controls["review_rect"] = rect(b.rect);
            if b.clicked() {
                self.navigate = Some("review".into());
            }
            let b = ui.add(egui::Slider::new(&mut self.blend, 0.0..=1.0).text("结果不透明度"));
            self.controls["blend_rect"] = rect(b.rect);
        });
        ui.small(format!(
            "固定底图 {} → 候选 {} · 全图限高720物理像素",
            self.stable_base, self.preview_version
        ));
        let (Some((_, a)), Some((_, b))) = (
            self.assets.get("linked-before"),
            self.assets.get("linked-after"),
        ) else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point().max(0.5);
        let scale = (720.0 / ppp / b.size_vec2().y)
            .min(ui.available_width() / b.size_vec2().x)
            .min(1.0);
        let (r, _) = ui.allocate_exact_size(b.size_vec2() * scale, Sense::hover());
        self.controls["comparison_rect"] = rect(r);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().image(a.id(), r, uv, Color32::WHITE);
        ui.painter()
            .image(b.id(), r, uv, Color32::WHITE.gamma_multiply(self.blend));
        self.detail_ui(ui);
        if let Some(messages) = self.diagnostics["deformation_review"]["warnings"].as_array() {
            for message in messages.iter().filter_map(Value::as_str) {
                ui.colored_label(Color32::YELLOW, message);
            }
        }
        let h = egui::CollapsingHeader::new("稳定锚点与保护诊断").show(ui, |ui| {
            ui.monospace(serde_json::to_string_pretty(&self.diagnostics).unwrap_or_default());
        });
        self.controls["diagnostics_rect"] = rect(h.header_response.rect);
    }
    fn detail_ui(&mut self, ui: &mut egui::Ui) {
        let crops = self.report["crops"].as_array().cloned().unwrap_or_default();
        if crops.is_empty() {
            ui.label("本轮未获得原尺寸细节，请在验收页检查完整关联范围。");
            return;
        }
        self.crop_index = self.crop_index.min(crops.len() - 1);
        ui.horizontal_wrapped(|ui| {
            for (index, crop) in crops.iter().enumerate() {
                let label = if s(crop, "label").is_empty() {
                    format!("关联细节 {}", index + 1)
                } else {
                    s(crop, "label").into()
                };
                let b = ui.selectable_value(&mut self.crop_index, index, label);
                self.controls[format!("crop_{index}_rect")] = rect(b.rect);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let b = ui.checkbox(&mut self.native, "原尺寸1:1");
            self.controls["native_rect"] = rect(b.rect);
            let b = ui.checkbox(&mut self.crop_overlay, "细节叠图");
            self.controls["crop_overlay_rect"] = rect(b.rect);
            let b = ui.add(egui::Slider::new(&mut self.crop_blend, 0.0..=1.0).text("细节结果"));
            self.controls["crop_blend_rect"] = rect(b.rect);
        });
        let key = self.crop_index;
        let (Some((_, a)), Some((_, b))) = (
            self.assets.get(&format!("linked-crop-{key}-before")),
            self.assets.get(&format!("linked-crop-{key}-after")),
        ) else {
            ui.colored_label(Color32::LIGHT_RED, "本处细节未成功解码；请重新预览后复核。");
            return;
        };
        let ppp = ui.ctx().pixels_per_point().max(0.5);
        let max_h = 600.0 / ppp;
        let view = egui::ScrollArea::both()
            .id_salt("linked-native-pan")
            .max_height(max_h)
            .min_scrolled_height(360.0 / ppp)
            .show(ui, |ui| {
                let fit = if self.native {
                    1.0 / ppp
                } else {
                    (ui.available_width()
                        / b.size_vec2().x
                        / if self.crop_overlay { 1.0 } else { 2.0 })
                    .min(max_h / b.size_vec2().y)
                    .min(1.0)
                };
                if self.crop_overlay {
                    let (r, _) = ui.allocate_exact_size(b.size_vec2() * fit, Sense::hover());
                    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                    ui.painter().image(a.id(), r, uv, Color32::WHITE);
                    ui.painter().image(
                        b.id(),
                        r,
                        uv,
                        Color32::WHITE.gamma_multiply(self.crop_blend),
                    );
                    self.controls["crop_image_rect"] = rect(r);
                } else {
                    ui.horizontal_top(|ui| {
                        for (key, t) in [("before", a), ("after", b)] {
                            let r = ui.add(
                                egui::Image::from_texture(t).fit_to_exact_size(t.size_vec2() * fit),
                            );
                            self.controls[format!("crop_{key}_image_rect")] = rect(r.rect);
                        }
                    });
                }
            });
        self.controls["crop_scroll_rect"] = rect(view.inner_rect);
        self.controls["crop_viewport_rect"] = rect(view.inner_rect.intersect(ui.clip_rect()));
    }
}
fn required_roles(kind: &str) -> &'static [&'static str] {
    match kind {
        "face_head" => &["face", "hair", "neck_shoulder"],
        "expression" => &["face", "eyelid", "cheek", "lip_seam"],
        "waist_hip" => &["waist_hip", "cloth"],
        "leg_balance" => &["leg", "knee_ankle", "ground"],
        _ => &[],
    }
}
fn kind_label(kind: &str) -> &str {
    KINDS
        .iter()
        .find(|(k, _, _)| *k == kind)
        .map_or(kind, |(_, l, _)| *l)
}
fn role_label(role: &str) -> &str {
    ROLES
        .iter()
        .find(|(r, _, _)| *r == role)
        .map_or(role, |(_, l, _)| *l)
}
fn bounds(a: [i32; 2], b: [i32; 2]) -> [i32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        (a[0] - b[0]).abs() + 1,
        (a[1] - b[1]).abs() + 1,
    ]
}
fn rect(r: Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "linked_geometry_defaults"
            | "linked_geometry_preview"
            | "quality_state"
            | "region_assist_state"
    )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    match op {
        "linked_geometry_defaults" => Some(&[]),
        "linked_geometry_preview" => Some(&["base_version", "groups", "mask_id"]),
        _ => None,
    }
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !matches!(op, "linked_geometry_defaults" | "linked_geometry_preview") {
        return vec![];
    }
    let r = &response["result"];
    let mut out = vec![];
    if let Some(p) = r.pointer("/stable_base/image_path").and_then(Value::as_str) {
        out.push((
            if op == "linked_geometry_preview" {
                "linked-before"
            } else {
                "source"
            }
            .into(),
            p.into(),
        ));
    }
    if op == "linked_geometry_preview" {
        if let Some(p) = r.pointer("/version/image_path").and_then(Value::as_str) {
            out.push(("linked-after".into(), p.into()));
        }
        if let Some(crops) = r.pointer("/report/crops").and_then(Value::as_array) {
            for (i, crop) in crops.iter().enumerate() {
                for side in ["before", "after"] {
                    if let Some(p) = crop.get(format!("{side}_path")).and_then(Value::as_str) {
                        out.push((format!("linked-crop-{i}-{side}"), p.into()));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_preflight_failure_does_not_clear_linked_candidate_or_recipe() {
        let mut p = LinkedGeometryPanel {
            preview_version: "old-candidate".into(),
            report: json!({"retained":true}),
            ..Default::default()
        };
        let before=p.recipe();p.preflight_failed("test error");
        assert_eq!(p.preview_version,"old-candidate");assert_eq!(p.report,json!({"retained":true}));assert_eq!(p.recipe(),before);
    }
    fn texture(ctx: &egui::Context, size: [usize; 2]) -> TextureHandle {
        ctx.load_texture(
            "linked-source",
            egui::ColorImage::from_rgba_unmultiplied(size, &vec![255; size[0] * size[1] * 4]),
            egui::TextureOptions::LINEAR,
        )
    }
    fn panel(ctx: &egui::Context) -> LinkedGeometryPanel {
        let mut p = LinkedGeometryPanel::default();
        let t = texture(ctx, [800, 600]);
        p.sync("p", "v1", [800, 600], Some(&t));
        p
    }
    fn populate(p: &mut LinkedGeometryPanel) {
        p.kind = "waist_hip".into();
        p.new_group();
        p.radius = 30.0;
        p.add_move([300, 250], [304, 250]).unwrap();
        p.add_move([500, 250], [496, 250]).unwrap();
        p.add_anchor([400, 400]).unwrap();
        for role in ["waist_hip", "cloth"] {
            p.role = role.into();
            p.add_region([150, 150, 500, 350]).unwrap();
        }
    }
    fn assisted_recipe(p: &LinkedGeometryPanel) -> Value {
        let mut groups = json!(p.groups);
        for group in groups.as_array_mut().unwrap() {
            for (list, fields) in [
                ("drags", &["source", "target"][..]),
                ("stable_anchors", &["point"][..]),
            ] {
                for control in group[list].as_array_mut().unwrap() {
                    for field in fields {
                        for coordinate in control[*field].as_array_mut().unwrap() {
                            *coordinate = json!(coordinate.as_f64().unwrap());
                        }
                    }
                }
            }
        }
        json!({"confirmed":true,"source_version":"v1","base_version":"v1","native_size":[800,600],
            "source_sha256":"actual-python-source-hash","mask_id":"m-protected","suggestion_id":"s-confirmed",
            "confirmation_id":"c-confirmed","groups":groups})
    }
    #[test]
    fn assisted_python_float_recipe_loads_exact_controls_and_saved_protection_mask() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        let expected = json!(p.groups);
        let recipe = assisted_recipe(&p);
        assert!(
            recipe["groups"][0]["drags"][0]["source"][0]
                .as_i64()
                .is_none()
        );
        p.preview_version = "old-preview".into();
        p.load_assisted_recipe(&recipe).unwrap();
        assert_eq!(json!(p.groups), expected);
        assert_eq!(p.mask, "m-protected");
        assert!(p.preview_version.is_empty());
        assert_eq!(p.preview_request().unwrap()["mask_id"], "m-protected");
    }
    #[test]
    fn assisted_stale_or_unconfirmed_recipe_clears_previous_preview() {
        let ctx = egui::Context::default();
        for (field, wrong) in [
            ("source_version", json!("old")),
            ("native_size", json!([800, 601])),
            ("confirmed", json!(false)),
            ("mask_id", json!("")),
            ("confirmation_id", json!("")),
        ] {
            let mut p = panel(&ctx);
            populate(&mut p);
            let mut recipe = assisted_recipe(&p);
            recipe[field] = wrong;
            p.preview_version = "stale-preview".into();
            assert!(p.load_assisted_recipe(&recipe).is_err());
            assert!(p.preview_version.is_empty());
        }
    }
    #[test]
    fn assisted_fractional_controls_are_rejected_without_rounding() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        let before = json!(p.groups);
        let mut recipe = assisted_recipe(&p);
        recipe["groups"][0]["drags"][0]["source"][0] = json!(300.5);
        assert!(p.load_assisted_recipe(&recipe).is_err());
        assert_eq!(json!(p.groups), before);
    }
    fn pixels(path: &str, size: [usize; 2]) -> PreviewPixels {
        PreviewPixels {
            slot: 0,
            path: path.into(),
            width: size[0],
            height: size[1],
            pixels: vec![255; size[0] * size[1] * 4],
        }
    }
    fn response() -> Value {
        json!({"result":{"stable_base":{"id":"v1","image_path":"stable.png"},"version":{"id":"v2","image_path":"after.png"},"report":{"crops":[{"label":"连接","rect":[200,200,400,300],"before_path":"before-crop.png","after_path":"after-crop.png"}]},"diagnostics":{"joint_field_count":1}}})
    }
    fn candidate(p: &mut LinkedGeometryPanel, ctx: &egui::Context) {
        p.completed(
            "linked_geometry_preview",
            &response(),
            vec![
                ("linked-before".into(), pixels("stable.png", [800, 600])),
                ("linked-after".into(), pixels("after.png", [800, 600])),
                (
                    "linked-crop-0-before".into(),
                    pixels("before-crop.png", [400, 300]),
                ),
                (
                    "linked-crop-0-after".into(),
                    pixels("after-crop.png", [400, 300]),
                ),
            ],
            ctx,
        );
        assert!(p.ready());
    }
    fn r(v: &Value) -> Rect {
        let a = v.as_array().unwrap();
        Rect::from_min_max(
            pos2(a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32),
            pos2(a[2].as_f64().unwrap() as f32, a[3].as_f64().unwrap() as f32),
        )
    }
    fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    fn frame(
        ctx: &egui::Context,
        p: &mut LinkedGeometryPanel,
        events: Vec<egui::Event>,
        height: f32,
    ) {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1050.0, height))),
                events,
                ..Default::default()
            },
            |ui| {
                let top = ui.cursor().top();
                let _ = p.ui(ui, height, top);
            },
        );
        out.textures_delta.clear();
    }
    #[test]
    fn hidden_preflight_controls_clear_and_refresh_after_returning_to_editor() {
        let ctx=egui::Context::default();let mut p=panel(&ctx);populate(&mut p);
        frame(&ctx,&mut p,vec![],1200.0);let before=p.preflight.inspect();
        assert!(before["controls"]["run_rect"].is_array());let recipe=p.recipe();
        candidate(&mut p,&ctx);frame(&ctx,&mut p,vec![],1200.0);
        assert!(p.is_comparison());assert_eq!(p.preflight.inspect()["controls"],json!({}));
        assert_eq!(p.preflight.inspect()["form"],before["form"]);assert_eq!(p.recipe(),recipe);
        let editor=r(&p.controls["editor_rect"]).center();
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(editor),pointer(editor,true)],1200.0);
        frame(&ctx,&mut p,vec![pointer(editor,false)],1200.0);
        assert!(!p.is_comparison());assert_eq!(p.preflight.inspect()["controls"],json!({}));
        frame(&ctx,&mut p,vec![],1200.0);
        assert!(p.preflight.inspect()["controls"]["run_rect"].is_array());assert_eq!(p.preflight.inspect()["form"],before["form"]);assert_eq!(p.recipe(),recipe);assert_eq!(p.preview_version,"v2");
    }
    #[test]
    fn templates_have_no_guessed_coordinates() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        for (kind, _, _) in KINDS {
            p.kind = (*kind).into();
            p.new_group();
            let g = p.groups.last().unwrap();
            assert!(g.drags.is_empty());
            assert!(g.stable_anchors.is_empty());
            assert!(g.control_regions.is_empty());
            assert!(p.preview_request().is_err());
        }
    }
    #[test]
    fn one_request_contains_joint_groups_fixed_source_and_no_adoption() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        populate(&mut p);
        p.mask = "m1".into();
        let q = p.preview_request().unwrap();
        assert_eq!(q["op"], "linked_geometry_preview");
        assert_eq!(q["expected_version"], "v1");
        assert_eq!(q["base_version"], "v1");
        assert_eq!(q["groups"].as_array().unwrap().len(), 2);
        assert_eq!(q["mask_id"], "m1");
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn missing_required_related_parts_prevent_preview() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        p.groups[0].control_regions.pop();
        assert!(p.preview_request().unwrap_err().contains("关联衣装"));
        p.groups[0].stable_anchors.clear();
        assert!(p.preview_request().is_err());
    }
    #[test]
    fn changed_source_or_dimensions_clears_coordinates_masks_and_candidate() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        candidate(&mut p, &ctx);
        p.mask = "mask-v1".into();
        p.sync("p", "v3", [800, 600], None);
        assert!(p.groups.is_empty() && p.mask.is_empty() && !p.ready() && p.texture.is_none());
        p.sync("p", "v3", [1600, 1200], None);
        assert_eq!(p.stable_base, "v3");
        assert!(p.groups.is_empty());
    }
    #[test]
    fn failed_decode_cannot_show_previous_candidate_and_missing_host_thumbnail_is_transient() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        candidate(&mut p, &ctx);
        p.completed(
            "linked_geometry_preview",
            &response(),
            vec![("linked-before".into(), pixels("stable.png", [800, 600]))],
            &ctx,
        );
        assert!(!p.ready());
        assert!(p.preview_version.is_empty());
        assert!(p.error);
        candidate(&mut p, &ctx);
        p.sync("p", "v1", [800, 600], None);
        // Staging a new version makes the host's selected preview differ from
        // the mother version. That temporarily supplies no host texture; the
        // immutable source and the newly staged comparison must remain usable.
        assert!(p.ready());
        assert!(p.texture.is_some());
        p.aborted("解码失败");
        assert!(!p.ready());
    }
    #[test]
    fn malformed_pixels_and_wrong_dimensions_fail_closed() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        candidate(&mut p, &ctx);
        let mut invalid = pixels("bad.png", [800, 600]);
        invalid.pixels.pop();
        p.completed(
            "linked_geometry_preview",
            &response(),
            vec![
                ("linked-before".into(), pixels("stable.png", [800, 600])),
                ("linked-after".into(), invalid),
            ],
            &ctx,
        );
        assert!(!p.ready());
        p.completed(
            "linked_geometry_preview",
            &response(),
            vec![
                ("linked-before".into(), pixels("stable.png", [800, 600])),
                ("linked-after".into(), pixels("after.png", [80, 60])),
            ],
            &ctx,
        );
        assert!(!p.ready());
    }
    #[test]
    fn fixed_older_source_is_not_replaced_by_current_host_texture() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        let groups = json!(p.groups);
        p.completed(
            "linked_geometry_defaults",
            &json!({"result":{"base_version":"stable-old","groups":groups,"mask_id":"m-old"}}),
            vec![("source".into(), pixels("old.png", [800, 600]))],
            &ctx,
        );
        let id = p.texture.as_ref().unwrap().id();
        let host = texture(&ctx, [800, 600]);
        p.sync("p", "v1", [800, 600], Some(&host));
        assert_eq!(p.texture.as_ref().unwrap().id(), id);
        assert_eq!(p.preview_request().unwrap()["base_version"], "stable-old");
    }
    #[test]
    fn asset_paths_only_read_actual_native_outputs() {
        let r = response();
        let paths = asset_paths("linked_geometry_preview", &r);
        assert!(paths.contains(&("linked-before".into(), "stable.png".into())));
        assert!(paths.contains(&("linked-after".into(), "after.png".into())));
        assert_eq!(paths.len(), 4);
        assert!(asset_paths("export_psd", &r).is_empty());
        assert_eq!(
            asset_paths("linked_geometry_defaults", &r),
            vec![("source".into(), "stable.png".into())]
        );
    }
    #[test]
    fn actual_drag_uses_press_origin_and_anchor_click_uses_native_coordinates() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.new_group();
        p.radius = 20.0;
        let frame_canvas = |p: &mut LinkedGeometryPanel, events| {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| p.canvas(ui, 650.0, 0.0),
            );
            o.textures_delta.clear();
        };
        frame_canvas(&mut p, vec![]);
        let image = r(&p.controls["image_rect"]);
        let at = |x: f32, y: f32| {
            image.min + vec2(x / 800.0 * image.width(), y / 600.0 * image.height())
        };
        let a = at(300.0, 250.0);
        let b = at(328.0, 250.0);
        frame_canvas(&mut p, vec![egui::Event::PointerMoved(a), pointer(a, true)]);
        frame_canvas(&mut p, vec![egui::Event::PointerMoved(b)]);
        frame_canvas(&mut p, vec![pointer(b, false)]);
        let d = &p.groups[0].drags[0];
        assert!((d.source[0] - 300).abs() <= 1);
        assert!((d.target[0] - 328).abs() <= 1);
        p.tool = Tool::Anchor;
        let c = at(400.0, 400.0);
        frame_canvas(&mut p, vec![egui::Event::PointerMoved(c), pointer(c, true)]);
        frame_canvas(&mut p, vec![pointer(c, false)]);
        assert_eq!(p.groups[0].stable_anchors.len(), 1);
        assert!((p.groups[0].stable_anchors[0].point[1] - 400).abs() <= 1);
        p.tool = Tool::Region;
        let a = at(100.0, 120.0);
        let b = at(600.0, 500.0);
        frame_canvas(&mut p, vec![egui::Event::PointerMoved(a), pointer(a, true)]);
        frame_canvas(&mut p, vec![egui::Event::PointerMoved(b)]);
        frame_canvas(&mut p, vec![pointer(b, false)]);
        let region = p.groups[0].control_regions[0].rect;
        assert!((region[0] - 100).abs() <= 1);
        assert!((region[1] - 120).abs() <= 1);
    }
    #[test]
    fn keyboard_edits_strength_and_invalidates_old_candidate() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        candidate(&mut p, &ctx);
        p.comparison = false;
        frame(&ctx, &mut p, vec![], 900.0);
        frame(&ctx, &mut p, vec![], 900.0);
        let slider = r(&p.controls["strength_rect"]);
        let at = pos2(slider.min.x + 12.0, slider.center().y);
        frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(at), pointer(at, true)],
            900.0,
        );
        frame(&ctx, &mut p, vec![pointer(at, false)], 900.0);
        assert!(!p.ready());
        let old = p.groups[0].strength;
        let key = egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: Some(egui::Key::ArrowRight),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut p, vec![key], 900.0);
        assert!(p.groups[0].strength > old);
    }
    #[test]
    fn full_comparison_is_limited_and_detail_is_physical_one_to_one() {
        for dpi in [1.0, 1.25, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(dpi);
            let mut p = panel(&ctx);
            populate(&mut p);
            candidate(&mut p, &ctx);
            for _ in 0..2 {
                frame(&ctx, &mut p, vec![], 1600.0);
            }
            assert!(r(&p.controls["comparison_rect"]).height() * dpi <= 720.1);
            let detail = r(&p.controls["crop_image_rect"]);
            assert!((detail.width() * dpi - 400.0).abs() < 0.1);
            assert!((detail.height() * dpi - 300.0).abs() < 0.1);
            assert!(r(&p.controls["crop_scroll_rect"]).height() * dpi >= 299.0);
        }
    }
    #[test]
    fn source_bound_assist_import_does_not_invent_control_points() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.completed("region_assist_state",&json!({"result":{"region_suggestions":[{"source_version":"v0","regions":[{"id":"wrong","label":"旧版"}]},{"source_version":"v1","regions":[{"id":"actual","label":"本图","rect":[10,10,100,100],"context_rect":[0,0,400,400]}]}]}}),vec![],&ctx);
        assert_eq!(p.assist.len(), 1);
        assert_eq!(p.assist[0]["id"], "actual");
        p.new_group();
        assert!(p.groups[0].drags.is_empty() && p.groups[0].stable_anchors.is_empty());
        assert!(!p.import_reviewed);
    }
    #[test]
    fn identifiers_do_not_collide_after_import_or_deletion() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        p.groups[0].id = "group-1000".into();
        p.next = 1000;
        p.new_group();
        assert_eq!(p.groups[1].id, "group-1001");
        let removed = p.groups.pop().unwrap().id;
        p.new_group();
        assert_ne!(p.groups[1].id, removed);
    }
    #[test]
    fn bounds_and_conflicting_anchors_are_rejected_before_request() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.new_group();
        assert!(p.add_anchor([1, 1]).is_err());
        p.radius = 20.0;
        p.add_move([400, 300], [405, 300]).unwrap();
        assert!(p.add_anchor([400, 300]).is_err());
        assert!(p.add_move([400, 300], [410, 300]).is_err());
        assert!(p.add_move([300, 300], [300, 300]).is_err());
    }
    #[test]
    fn unknown_advanced_fields_are_not_silently_accepted() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        let mut groups = json!(p.groups);
        groups[0]["auto_adopt"] = json!(true);
        p.advanced = groups.to_string();
        assert!(p.apply_advanced().is_err());
    }
    #[test]
    fn external_request_restores_actual_groups_mask_only_when_live_recipe_unchanged() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        let mut q = p.preview_request().unwrap();
        q["groups"][0]["strength"] = json!(0.3);
        q["mask_id"] = json!("actual-mask");
        p.submitted(&q);
        let mut r = response();
        r["result"]["groups"] = q["groups"].clone();
        r["result"]["mask_id"] = q["mask_id"].clone();
        p.completed(
            "linked_geometry_preview",
            &r,
            vec![
                ("linked-before".into(), pixels("stable.png", [800, 600])),
                ("linked-after".into(), pixels("after.png", [800, 600])),
            ],
            &ctx,
        );
        assert!(p.ready());
        assert_eq!(p.groups[0].strength, 0.3);
        assert_eq!(p.mask, "actual-mask");
    }
    #[test]
    fn late_preview_never_restores_old_groups_over_a_new_ui_draft() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        populate(&mut p);
        let q = p.preview_request().unwrap();
        p.submitted(&q);
        p.groups[0].strength = 0.2;
        p.invalidate();
        let mut r = response();
        r["result"]["groups"] = q["groups"].clone();
        p.completed(
            "linked_geometry_preview",
            &r,
            vec![
                ("linked-before".into(), pixels("stable.png", [800, 600])),
                ("linked-after".into(), pixels("after.png", [800, 600])),
            ],
            &ctx,
        );
        assert_eq!(p.groups[0].strength, 0.2);
        assert!(!p.ready() && p.preview_version.is_empty());
        assert!(p.message.contains("参数已改变"));
    }
}
