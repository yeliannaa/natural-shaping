//! Model-free finishing and version-bound inspection. Pixel operations live in the core.
use super::{PreviewPixels, s};
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextureHandle, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const LIGHT_FIELDS: [(&str, &str, f32, f32); 7] = [
    ("exposure", "曝光 EV", -1.5, 1.5),
    ("shadows", "暗部", -1.0, 1.0),
    ("highlights", "高光", -1.0, 1.0),
    ("contrast", "对比", -1.0, 1.0),
    ("warmth", "冷暖", -1.0, 1.0),
    ("tint", "绿／洋红", -1.0, 1.0),
    ("saturation", "饱和", -1.0, 1.0),
];
const REGION_KINDS: [(&str, &str); 9] = [
    ("face", "脸部／眼妆／唇妆"),
    ("body", "颈肩／腰髋／腿部"),
    ("hand", "手背／腕袖"),
    ("cord", "带子／受力连接"),
    ("prop", "道具结构"),
    ("hair", "发丝／头饰"),
    ("floor", "地板／接缝"),
    ("edge", "人物轮廓"),
    ("canvas", "整体光色／构图"),
];
const TAGS: [(&str, &str); 12] = [
    ("lighting", "整体光线"),
    ("skin", "肤质与肤色"),
    ("makeup", "妆容"),
    ("expression", "表情联动"),
    ("shape", "整体美型"),
    ("hand", "手背与腕袖"),
    ("cord", "带子受力"),
    ("prop", "道具结构"),
    ("hair", "发丝"),
    ("floor", "地板接缝"),
    ("background", "背景氛围"),
    ("resize", "尺寸缩放"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum PointTool {
    #[default]
    Source,
    Target,
    Region,
}

/// The exact same fit transform draws the master and interprets mouse positions.
#[derive(Clone, Copy)]
struct Transform {
    image: [u32; 2],
    viewport: Rect,
}
impl Transform {
    fn image_rect(self) -> Rect {
        let scale = (self.viewport.width() / self.image[0].max(1) as f32)
            .min(self.viewport.height() / self.image[1].max(1) as f32);
        Rect::from_center_size(
            self.viewport.center(),
            vec2(self.image[0] as f32, self.image[1] as f32) * scale,
        )
    }
    fn native(self, p: Pos2) -> Option<[i32; 2]> {
        let r = self.image_rect();
        if !self.viewport.contains(p) || !r.contains(p) {
            return None;
        }
        Some(self.clamped(p))
    }
    fn clamped(self, p: Pos2) -> [i32; 2] {
        let r = self.image_rect();
        [
            ((p.x - r.min.x) / r.width() * self.image[0] as f32)
                .floor()
                .clamp(0.0, self.image[0].saturating_sub(1) as f32) as i32,
            ((p.y - r.min.y) / r.height() * self.image[1] as f32)
                .floor()
                .clamp(0.0, self.image[1].saturating_sub(1) as f32) as i32,
        ]
    }
    fn screen(self, p: [i32; 2]) -> Pos2 {
        let r = self.image_rect();
        r.min
            + vec2(
                p[0] as f32 / self.image[0].max(1) as f32 * r.width(),
                p[1] as f32 / self.image[1].max(1) as f32 * r.height(),
            )
    }
}
fn bounds(a: [i32; 2], b: [i32; 2]) -> [i32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        (a[0] - b[0]).abs().max(1),
        (a[1] - b[1]).abs().max(1),
    ]
}
fn rect_value(r: Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Region {
    id: String,
    kind: String,
    label: String,
    rect: [i32; 4],
}

pub struct RetouchPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    texture: Option<TextureHandle>,
    section: String,
    light: [f32; 7],
    mask_id: String,
    masks: Vec<Value>,
    feather: f32,
    opacity: f32,
    radius: i32,
    heal_feather: f32,
    heal_opacity: f32,
    color_match: bool,
    source: Option<[i32; 2]>,
    target: Option<[i32; 2]>,
    tool: PointTool,
    regions: Vec<Region>,
    region_kind: String,
    region_label: String,
    drag_start: Option<[i32; 2]>,
    style: String,
    tags: String,
    inspection_target: String,
    reference: String,
    nonportrait_reason: String,
    pack: Value,
    check_index: usize,
    evidence_index: usize,
    decision: String,
    note: String,
    evidence_seen: BTreeSet<(String, bool)>,
    evidence_acknowledged: BTreeSet<String>,
    report: Value,
    preview_version: String,
    assets: BTreeMap<String, (String, TextureHandle)>,
    show_before: bool,
    compare_mode: String,
    blend: f32,
    pub message: String,
    pub error: bool,
    controls: Value,
    response: Value,
}
impl Default for RetouchPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            texture: None,
            section: "finish".into(),
            light: [0.0; 7],
            mask_id: String::new(),
            masks: vec![],
            feather: 0.0,
            opacity: 1.0,
            radius: 8,
            heal_feather: 3.0,
            heal_opacity: 1.0,
            color_match: false,
            source: None,
            target: None,
            tool: PointTool::Source,
            regions: vec![],
            region_kind: "face".into(),
            region_label: String::new(),
            drag_start: None,
            style: "natural".into(),
            tags: String::new(),
            inspection_target: String::new(),
            reference: String::new(),
            nonportrait_reason: String::new(),
            pack: Value::Null,
            check_index: 0,
            evidence_index: 0,
            decision: "uninspected".into(),
            note: String::new(),
            evidence_seen: BTreeSet::new(),
            evidence_acknowledged: BTreeSet::new(),
            report: Value::Null,
            preview_version: String::new(),
            assets: BTreeMap::new(),
            show_before: false,
            compare_mode: "切换".into(),
            blend: 0.5,
            message: String::new(),
            error: false,
            controls: json!({}),
            response: Value::Null,
        }
    }
}
impl RetouchPanel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(
        &mut self,
        project: &str,
        base: &str,
        dimensions: [u32; 2],
        texture: Option<&TextureHandle>,
    ) {
        if self.project != project || self.base != base {
            self.reset();
            self.project = project.into();
            self.base = base.into();
            self.inspection_target = base.into();
        }
        self.dimensions = dimensions;
        if let Some(texture) = texture {
            self.texture = Some(texture.clone());
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"base_version":self.base,"dimensions":self.dimensions,"section":self.section,
            "parameters":self.parameters(),"mask_id":self.mask_id,"source":self.source,"target":self.target,
            "radius":self.radius,"tool":format!("{:?}",self.tool),"regions":self.regions,"style":self.style,"tags":self.tags,
            "inspection_target":self.inspection_target,"inspection":self.pack,"report":self.report,"preview_version":self.preview_version,
            "show_before":self.show_before,"compare_mode":self.compare_mode,"observed_assets":self.observed_assets(),
            "assets":self.assets.iter().map(|(role,(path,_))|json!({"role":role,"path":path})).collect::<Vec<_>>(),
            "message":self.message,"error":self.error,"response":self.response,"controls":self.controls})
    }
    fn parameters(&self) -> Value {
        let mut v = json!({});
        for (i, (key, _, _, _)) in LIGHT_FIELDS.iter().enumerate() {
            v[key] = json!(self.light[i]);
        }
        v
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn light_request(&self) -> Value {
        let mut q = self.request("retouch_preview");
        q["parameters"] = self.parameters();
        q["feather"] = json!(self.feather);
        q["opacity"] = json!(self.opacity);
        if !self.mask_id.is_empty() {
            q["mask_id"] = json!(self.mask_id);
        }
        q
    }
    fn heal_request(&self) -> Result<Value, String> {
        let source = self.source.ok_or("请先在图上选择采样点")?;
        let target = self.target.ok_or("请在图上选择修复点")?;
        if source == target {
            return Err("采样点与修复点需要不同".into());
        }
        let mut q = self.request("retouch_heal");
        q["source"] = json!(source);
        q["target"] = json!(target);
        q["radius"] = json!(self.radius);
        q["feather"] = json!(self.heal_feather.min(self.radius as f32));
        q["opacity"] = json!(self.heal_opacity);
        q["color_match"] = json!(self.color_match);
        if !self.mask_id.is_empty() {
            q["mask_id"] = json!(self.mask_id);
        }
        Ok(q)
    }
    fn prepare_request(&self, profile: Option<&str>) -> Value {
        let mut q = self.request("inspection_prepare");
        q["version_id"] = json!(self.inspection_target);
        q["style"] = json!(self.style);
        q["tags"] = json!(
            self.tags
                .split([' ', ',', '，', '\n'])
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        );
        q["regions"] = json!(self.regions);
        if !self.nonportrait_reason.trim().is_empty() {
            q["nonportrait_reason"] = json!(self.nonportrait_reason);
        }
        if !self.reference.is_empty() {
            q["reference_version"] = json!(self.reference);
        }
        if let Some(path) = profile.filter(|p| !p.trim().is_empty()) {
            q["profile_path"] = json!(path);
        }
        q
    }
    pub fn aborted(&mut self, message: &str) {
        self.message = message.into();
        self.error = true;
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        self.response = response.clone();
        self.error = false;
        self.message.clear();
        let r = response.get("result").unwrap_or(&Value::Null);
        if op == "quality_state" {
            self.masks = r
                .get("masks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
        }
        if matches!(op, "retouch_preview" | "retouch_heal") {
            self.assets.retain(|role, _| !role.starts_with("retouch-"));
            self.preview_version = s(r.get("version").unwrap_or(&Value::Null), "id").into();
            self.report = r.get("report").cloned().unwrap_or(Value::Null);
            self.inspection_target = self.preview_version.clone();
            self.invalidate_inspection();
            self.show_before = false;
        }
        if op == "inspection_prepare"
            && let Some(pack) = r.get("inspection")
        {
            // A structured Codex request may explicitly select another staged version.
            // Transport has already rejected a changed project; native inputs are disabled
            // during the request, so this identifies the actual returned evidence target.
            self.inspection_target = s(pack, "version_id").into();
            self.load_pack(pack);
        }
        if op == "inspection_status"
            && let Some(pack) = r
                .get("inspections")
                .and_then(Value::as_array)
                .and_then(|v| v.last())
        {
            self.load_pack(pack);
        }
        if op == "inspection_record"
            && let Some(pack) = r.get("inspection")
        {
            // Keep the evidence view selection and actual observations while updating decisions.
            if s(pack, "id") == s(&self.pack, "id") {
                self.pack = pack.clone();
                self.restore_decision();
            }
        }
        for (role, p) in assets {
            // Evidence can legitimately share immutable content-addressed files (a
            // whole-frame edit also has a whole-frame native/context pair). Reuse the
            // same GPU texture rather than allocating it once for every semantic role.
            let texture = self
                .assets
                .values()
                .find(|(path, _)| path == &p.path)
                .map(|(_, texture)| texture.clone())
                .unwrap_or_else(|| {
                    ctx.load_texture(
                        format!("natural-shaping-retouch-{role}"),
                        egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                        egui::TextureOptions::LINEAR,
                    )
                });
            if role == "retouch-before" {
                self.texture = Some(texture.clone());
            }
            self.assets.insert(role, (p.path, texture));
        }
    }
    fn invalidate_inspection(&mut self) {
        self.pack = Value::Null;
        self.evidence_seen.clear();
        self.evidence_acknowledged.clear();
        self.check_index = 0;
        self.evidence_index = 0;
        self.decision = "uninspected".into();
        self.note.clear();
        self.assets.retain(|k, _| !k.starts_with("evidence-"));
    }
    fn load_pack(&mut self, pack: &Value) {
        if s(pack, "version_id") != self.inspection_target {
            self.aborted("复核结果属于其他版本，请重新准备当前版本证据");
            return;
        }
        self.invalidate_inspection();
        self.pack = pack.clone();
        self.restore_decision();
        self.show_before = false;
    }
    fn restore_decision(&mut self) {
        let check = self
            .checks()
            .get(self.check_index)
            .cloned()
            .unwrap_or(Value::Null);
        self.decision = check
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("uninspected")
            .into();
        self.note = s(&check, "note").into();
    }
    fn checks(&self) -> Vec<Value> {
        let mut checks = self
            .pack
            .get("checks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for c in &mut checks {
            if let Some(observation) = self
                .pack
                .get("observations")
                .and_then(Value::as_array)
                .and_then(|all| all.iter().find(|o| s(o, "id") == s(c, "id")))
            {
                c["state"] = observation["state"].clone();
                c["note"] = observation["note"].clone();
            }
        }
        checks
    }
    fn evidence(&self) -> Vec<Value> {
        self.pack
            .get("evidence")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }
    fn observed_assets(&self) -> Vec<String> {
        self.evidence()
            .iter()
            .filter_map(|e| {
                let id = s(e, "id");
                self.evidence_acknowledged.contains(id).then(|| id.into())
            })
            .collect()
    }
    fn record_request(&self) -> Result<Value, String> {
        if s(&self.pack, "version_id") != self.inspection_target || s(&self.pack, "id").is_empty() {
            return Err("请先为当前版本生成复核证据".into());
        }
        let checks = self.checks();
        let check = checks.get(self.check_index).ok_or("请选择检查项")?;
        if self.decision != "uninspected" && self.note.trim().chars().count() < 8 {
            return Err("请填写至少 8 个字的具体观察，再保存结论".into());
        }
        let observed = self.observed_assets();
        if self.decision != "uninspected" && observed.is_empty() {
            return Err("请先切换查看证据的修前与修后".into());
        }
        if matches!(self.decision.as_str(), "passed" | "failed") {
            let evidence = self.evidence();
            let seen_views = evidence
                .iter()
                .filter(|e| observed.iter().any(|id| id == s(e, "id")))
                .filter(|e| comparison_kind(e) == required_comparison(check))
                .filter(|e| e.get("region_id") == check.get("region_id") || s(e, "view") == "whole")
                .map(|e| s(e, "view"))
                .collect::<BTreeSet<_>>();
            let missing = check
                .get("required_views")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|view| !seen_views.contains(view))
                .map(|view| match view {
                    "whole" => "整体",
                    "native" => "原尺寸细节",
                    "context" => "连接上下文",
                    _ => view,
                })
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                return Err(format!(
                    "此项还需查看并确认{}：{}",
                    comparison_label(required_comparison(check)),
                    missing.join("、")
                ));
            }
        }
        let mut q = self.request("inspection_record");
        q["inspection_id"] = json!(s(&self.pack, "id"));
        q["reviewer"] = json!("user");
        q["observed_assets"] = json!(observed);
        q["items"] = json!([{"id":s(check,"id"),"state":self.decision,"note":self.note,"evidence_ids":self.observed_assets()}]);
        Ok(q)
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        viewport_height: f32,
        content_top: f32,
        profile: Option<&str>,
    ) -> Option<Value> {
        self.controls = json!({});
        if self.base.is_empty() {
            ui.label("请先创建或打开自然美型项目。");
            return None;
        }
        let mut request = None;
        let previous_section = self.section.clone();
        ui.horizontal(|ui| {
            let b = ui.selectable_value(&mut self.section, "finish".into(), "补光与瑕疵");
            self.controls["finish_tab_rect"] = rect_value(b.rect);
            let b = ui.selectable_value(&mut self.section, "inspection".into(), "结构与细节复核");
            self.controls["inspection_tab_rect"] = rect_value(b.rect);
        });
        if previous_section != self.section {
            self.show_before = false;
            self.compare_mode = "切换".into();
            if self.section == "finish" {
                self.tool = PointTool::Source;
            }
        }
        ui.small(format!(
            "当前母版 {} · {}×{} · 所有处理先保存候选版本",
            self.base, self.dimensions[0], self.dimensions[1]
        ));
        if self.section == "finish" {
            egui::Grid::new("ns-retouch-light")
                .num_columns(4)
                .show(ui, |ui| {
                    for (i, (_, label, min, max)) in LIGHT_FIELDS.iter().enumerate() {
                        ui.label(*label);
                        let slider = ui.add(
                            egui::Slider::new(&mut self.light[i], *min..=*max).fixed_decimals(2),
                        );
                        self.controls[format!("slider_{}", LIGHT_FIELDS[i].0)] =
                            rect_value(slider.rect);
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                    ui.end_row();
                });
            ui.horizontal_wrapped(|ui| {
                if ui.button("归零").clicked() {
                    self.light = [0.0; 7];
                }
                self.mask_picker(ui);
                let b = ui.button("生成光色候选");
                self.controls["light_preview_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    request = Some(self.light_request());
                }
                if ui.button("刷新蒙版").clicked() {
                    request = Some(self.request("quality_state"));
                }
            });
            egui::CollapsingHeader::new("光色蒙版边缘").show(ui, |ui| {
                ui.add(egui::Slider::new(&mut self.feather, 0.0..=256.0).text("羽化 px"));
                ui.add(egui::Slider::new(&mut self.opacity, 0.0..=1.0).text("强度"));
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let b = ui.selectable_value(&mut self.tool, PointTool::Source, "选择采样点");
                self.controls["source_tool_rect"] = rect_value(b.rect);
                let b = ui.selectable_value(&mut self.tool, PointTool::Target, "选择修复点");
                self.controls["target_tool_rect"] = rect_value(b.rect);
                ui.add(
                    egui::DragValue::new(&mut self.radius)
                        .range(1..=128)
                        .prefix("半径 ")
                        .suffix(" px"),
                );
                let b = ui.add_enabled(
                    self.source.is_some() && self.target.is_some(),
                    egui::Button::new("生成瑕疵候选"),
                );
                self.controls["heal_preview_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    match self.heal_request() {
                        Ok(q) => request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
            });
            let point_label = |point: Option<[i32; 2]>| {
                point
                    .map(|[x, y]| format!("({x}, {y})"))
                    .unwrap_or_else(|| "未选择".into())
            };
            ui.small(format!(
                "采样 {} → 修复 {}；只搬移小范围原有纹理",
                point_label(self.source),
                point_label(self.target)
            ));
            self.heal_feather = self.heal_feather.min(self.radius as f32);
            egui::CollapsingHeader::new("局部修复参数").show(ui, |ui| {
                ui.add(
                    egui::Slider::new(&mut self.heal_feather, 0.0..=self.radius as f32)
                        .text("羽化 px"),
                );
                ui.add(egui::Slider::new(&mut self.heal_opacity, 0.0..=1.0).text("强度"));
                ui.checkbox(&mut self.color_match, "匹配附近色调");
            });
        } else {
            let old = self.inspection_target.clone();
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("ns-inspect-style")
                    .selected_text(if self.style == "highp" {
                        "高P精修"
                    } else {
                        "自然美型"
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.style, "natural".into(), "自然美型");
                        ui.selectable_value(&mut self.style, "highp".into(), "高P精修");
                    });
                egui::ComboBox::from_id_salt("ns-inspect-version")
                    .selected_text(format!("复核 {}", self.inspection_target))
                    .show_ui(ui, |ui| {
                        for v in status
                            .get("versions")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            let id = s(v, "id");
                            ui.selectable_value(&mut self.inspection_target, id.into(), id);
                        }
                    });
                egui::ComboBox::from_id_salt("ns-inspect-reference")
                    .selected_text(if self.reference.is_empty() {
                        "参考：父版本".into()
                    } else {
                        format!("参考 {}", self.reference)
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.reference, String::new(), "父版本");
                        for v in status
                            .get("versions")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            let id = s(v, "id");
                            ui.selectable_value(&mut self.reference, id.into(), id);
                        }
                    });
            });
            if old != self.inspection_target {
                self.invalidate_inspection();
            }
            egui::CollapsingHeader::new("检查重点（选中局部项时需框出对应区域）").show(ui, |ui| {
                let mut tags = self
                    .tags
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<BTreeSet<_>>();
                ui.horizontal_wrapped(|ui| {
                    for (key, label) in TAGS {
                        let mut selected = tags.contains(key);
                        if ui.checkbox(&mut selected, label).changed() {
                            if selected {
                                tags.insert(key.into());
                            } else {
                                tags.remove(key);
                            }
                        }
                    }
                });
                self.tags = tags.into_iter().collect::<Vec<_>>().join(" ");
            });
            ui.horizontal_wrapped(|ui| {
                self.tool = PointTool::Region;
                egui::ComboBox::from_id_salt("ns-inspect-regionkind")
                    .selected_text(
                        REGION_KINDS
                            .iter()
                            .find(|(k, _)| *k == self.region_kind)
                            .map(|(_, l)| *l)
                            .unwrap_or("区域"),
                    )
                    .show_ui(ui, |ui| {
                        for (k, l) in REGION_KINDS {
                            ui.selectable_value(&mut self.region_kind, k.into(), l);
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut self.region_label)
                        .desired_width(170.0)
                        .hint_text("区域名称"),
                );
                if ui.button("撤回上个框").clicked() {
                    self.regions.pop();
                }
                let b = ui.button("准备复核证据");
                self.controls["inspection_prepare_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    request = Some(self.prepare_request(profile));
                }
                if ui.button("读取复核记录").clicked() {
                    let mut q = self.request("inspection_status");
                    q["version_id"] = json!(self.inspection_target);
                    request = Some(q);
                }
            });
            ui.small("调光人像请至少框出脸部；手部、道具等另框对应区域。证据采用所选版本，联看整体、原尺寸细节与连接上下文。");
            egui::CollapsingHeader::new("非人像／仅场景处理理由").show(ui, |ui| {
                ui.small("有人像时请标记脸部。仅处理场景或没有人像时，填写具体理由。");
                ui.add(
                    egui::TextEdit::singleline(&mut self.nonportrait_reason).desired_width(500.0),
                );
            });
        }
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
        if !self.regions.is_empty() && self.section == "inspection" {
            ui.label(
                self.regions
                    .iter()
                    .map(|r| format!("{} {:?}", r.label, r.rect))
                    .collect::<Vec<_>>()
                    .join("；"),
            );
        }
        if self.section == "finish" && !self.preview_version.is_empty() {
            ui.separator();
            ui.strong(format!("候选 {} · 尚未采用", self.preview_version));
            self.comparison(ui, "retouch-before", "retouch-after", None, false);
            if ui.button("采用此候选为母版").clicked() {
                let mut q = self.request("adopt");
                q["version_id"] = json!(self.preview_version);
                request = Some(q);
            }
            if let Some(diag) = self.response.pointer("/result/diagnostics") {
                egui::CollapsingHeader::new("像素保护与光色诊断").show(ui, |ui| {
                    ui.monospace(serde_json::to_string_pretty(diag).unwrap_or_default());
                });
            }
        }
        if self.section == "inspection" && !self.pack.is_null() {
            self.inspection_ui(ui, &mut request);
        }
        request
    }
    fn mask_picker(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("ns-retouch-mask")
            .selected_text(if self.mask_id.is_empty() {
                "范围：全图".into()
            } else {
                format!("蒙版 {}", self.mask_id)
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.mask_id, String::new(), "全图");
                for m in &self.masks {
                    if s(m, "base_version").is_empty() || s(m, "base_version") == self.base {
                        let id = s(m, "id");
                        ui.selectable_value(&mut self.mask_id, id.into(), id);
                    }
                }
            });
    }
    fn canvas(&mut self, ui: &mut egui::Ui, viewport_height: f32, content_top: f32) {
        let above = (ui.cursor().top() - content_top).max(0.0);
        let remaining = (viewport_height - above - 64.0).max(80.0);
        let height = remaining.min(420.0);
        let (response, painter) = ui.allocate_painter(
            vec2(ui.available_width().max(120.0), height),
            Sense::click_and_drag(),
        );
        self.controls["canvas_rect"] = rect_value(response.rect);
        painter.rect_filled(response.rect, 4.0, Color32::from_gray(20));
        let t = Transform {
            image: self.dimensions,
            viewport: response.rect,
        };
        self.controls["image_rect"] = rect_value(t.image_rect());
        let Some(texture) = &self.texture else {
            painter.text(
                response.rect.center(),
                egui::Align2::CENTER_CENTER,
                "请刷新项目加载当前母版",
                egui::FontId::proportional(15.0),
                Color32::WHITE,
            );
            return;
        };
        painter.image(
            texture.id(),
            t.image_rect(),
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if self.tool == PointTool::Region {
            if response.drag_started()
                && let Some(p) = ui
                    .input(|i| i.pointer.press_origin())
                    .and_then(|p| t.native(p))
            {
                self.drag_start = Some(p);
            }
            if response.drag_stopped()
                && let (Some(a), Some(p)) =
                    (self.drag_start.take(), response.interact_pointer_pos())
            {
                let b = t.clamped(p);
                let rect = bounds(a, b);
                if rect[2] > 1 && rect[3] > 1 {
                    let id = format!("region-{}", self.regions.len() + 1);
                    let label = if self.region_label.trim().is_empty() {
                        REGION_KINDS
                            .iter()
                            .find(|(k, _)| *k == self.region_kind)
                            .map(|(_, l)| l.to_string())
                            .unwrap_or_else(|| self.region_kind.clone())
                    } else {
                        self.region_label.clone()
                    };
                    self.regions.push(Region {
                        id,
                        kind: self.region_kind.clone(),
                        label,
                        rect,
                    });
                }
            }
        } else if response.clicked()
            && let Some(p) = response.interact_pointer_pos().and_then(|p| t.native(p))
        {
            match self.tool {
                PointTool::Source => self.source = Some(p),
                PointTool::Target => self.target = Some(p),
                PointTool::Region => {}
            }
        }
        for (p, color, label) in [
            (self.source, Color32::LIGHT_GREEN, "采样"),
            (self.target, Color32::LIGHT_RED, "修复"),
        ] {
            if let Some(p) = p {
                let point = t.screen(p);
                painter.circle_stroke(point, 7.0, Stroke::new(2.0, color));
                painter.text(
                    point + vec2(9.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(12.0),
                    color,
                );
            }
        }
        for r in &self.regions {
            let rect = Rect::from_min_max(
                t.screen([r.rect[0], r.rect[1]]),
                t.screen([r.rect[0] + r.rect[2], r.rect[1] + r.rect[3]]),
            );
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.5, Color32::LIGHT_BLUE),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.min,
                egui::Align2::LEFT_TOP,
                &r.label,
                egui::FontId::proportional(12.0),
                Color32::WHITE,
            );
        }
    }
    fn comparison(
        &mut self,
        ui: &mut egui::Ui,
        before: &str,
        after: &str,
        evidence: Option<&str>,
        native: bool,
    ) {
        if evidence.is_some() && self.compare_mode == "变化热图" {
            self.compare_mode = "切换".into();
        }
        ui.horizontal(|ui| {
            let b = ui.button("对照看图");
            self.controls["compare_toggle_button_rect"] = rect_value(b.rect);
            if b.clicked() {
                self.show_before = !self.show_before;
            }
            ui.label(if self.show_before {
                "当前显示：修前"
            } else {
                "当前显示：修后"
            });
            egui::ComboBox::from_id_salt("ns-retouch-comparison")
                .selected_text(&self.compare_mode)
                .show_ui(ui, |ui| {
                    for mode in ["切换", "叠图", "变化热图"] {
                        if mode != "变化热图" || evidence.is_none() {
                            ui.selectable_value(&mut self.compare_mode, mode.into(), mode);
                        }
                    }
                });
            if self.compare_mode == "叠图" {
                ui.add(egui::Slider::new(&mut self.blend, 0.0..=1.0).text("修后透明度"));
            }
        });
        let key = if self.show_before { before } else { after };
        let asset = self.assets.get(key).or_else(|| self.assets.get(after));
        if let Some((_, tex)) = asset.filter(|_| native && self.compare_mode == "切换") {
            ui.small("原尺寸细节 · 1 个照片像素对应 1 个屏幕物理像素，可横向／纵向滚动检查。");
            let texture = tex.clone();
            let height = 720.0 / ui.ctx().pixels_per_point();
            egui::ScrollArea::both()
                .id_salt(("ns-native-evidence", evidence))
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let size = texture.size_vec2() / ui.ctx().pixels_per_point();
                    let response = ui.image((texture.id(), size));
                    self.controls["comparison_rect"] = rect_value(response.rect);
                    if let Some(id) = evidence
                        && ui.is_rect_visible(response.rect)
                        && self.compare_mode == "切换"
                    {
                        self.evidence_seen.insert((id.into(), self.show_before));
                    }
                });
        } else if let Some((_, tex)) = asset {
            let height = 720.0 / ui.ctx().pixels_per_point();
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            self.controls["comparison_rect"] = rect_value(rect);
            let size = tex.size_vec2();
            let scale = (rect.width() / size.x).min(rect.height() / size.y);
            let image_rect = Rect::from_center_size(rect.center(), size * scale);
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().rect_filled(rect, 3.0, Color32::from_gray(18));
            if self.compare_mode == "叠图" {
                if let Some((_, b)) = self.assets.get(before) {
                    ui.painter().image(b.id(), image_rect, uv, Color32::WHITE);
                }
                if let Some((_, a)) = self.assets.get(after) {
                    ui.painter().image(
                        a.id(),
                        image_rect,
                        uv,
                        Color32::WHITE.gamma_multiply(self.blend),
                    );
                }
            } else if self.compare_mode == "变化热图" {
                if let Some((_, d)) = self.assets.get("retouch-difference") {
                    ui.painter().image(d.id(), image_rect, uv, Color32::WHITE);
                } else {
                    ui.painter().image(tex.id(), image_rect, uv, Color32::WHITE);
                }
            } else {
                ui.painter().image(tex.id(), image_rect, uv, Color32::WHITE);
            }
            if let Some(id) = evidence
                && ui.is_rect_visible(rect)
                && self.compare_mode == "切换"
            {
                self.evidence_seen.insert((id.into(), self.show_before));
            }
        } else {
            ui.label("当前证据图片未加载，请重新准备证据。");
        }
    }
    fn inspection_ui(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        ui.separator();
        ui.strong(format!(
            "版本 {} 的复核 · {}",
            s(&self.pack, "version_id"),
            s(&self.pack, "status")
        ));
        if let Some(context) = self.pack.get("aesthetic_context") {
            egui::CollapsingHeader::new(format!("审美参考 · {}", s(context, "label"))).show(
                ui,
                |ui| {
                    for preference in context
                        .get("preferences")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        ui.label(s(preference, "guidance"));
                        if let Some(avoid) = preference.get("avoid").and_then(Value::as_array) {
                            for item in avoid {
                                if let Some(text) = item.as_str() {
                                    ui.small(format!("留意：{text}"));
                                }
                            }
                        }
                    }
                },
            );
        }
        let checks = self.checks();
        let old = self.check_index;
        egui::ComboBox::from_id_salt("ns-inspect-check")
            .selected_text(
                checks
                    .get(self.check_index)
                    .map(|c| format!("{} · {}", s(c, "label"), s(c, "state")))
                    .unwrap_or_else(|| "选择检查项".into()),
            )
            .show_ui(ui, |ui| {
                for (i, c) in checks.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.check_index,
                        i,
                        format!("{} · {}", s(c, "label"), s(c, "state")),
                    );
                }
            });
        if old != self.check_index {
            self.restore_decision();
            if let Some(check) = checks.get(self.check_index)
                && let Some(index) = self.evidence().iter().position(|e| {
                    comparison_kind(e) == required_comparison(check)
                        && (e.get("region_id") == check.get("region_id") || s(e, "view") == "whole")
                })
            {
                self.evidence_index = index;
                self.show_before = false;
            }
        }
        if let Some(c) = checks.get(self.check_index)
            && let Some(criteria) = c.get("criteria")
        {
            ui.label(match criteria {
                Value::String(s) => s.clone(),
                _ => serde_json::to_string(criteria).unwrap_or_default(),
            });
            ui.small(format!(
                "本项需要：{}",
                comparison_label(required_comparison(c))
            ));
        }
        let evidence = self.evidence();
        let old_evidence = self.evidence_index;
        egui::ComboBox::from_id_salt("ns-inspect-evidence")
            .selected_text(
                evidence
                    .get(self.evidence_index)
                    .map(evidence_label)
                    .unwrap_or_else(|| "选择证据".into()),
            )
            .show_ui(ui, |ui| {
                for (i, e) in evidence.iter().enumerate() {
                    ui.selectable_value(&mut self.evidence_index, i, evidence_label(e));
                }
            });
        if old_evidence != self.evidence_index {
            self.show_before = false;
        }
        if let Some(e) = evidence.get(self.evidence_index) {
            let id = s(e, "id");
            self.comparison(
                ui,
                &format!("evidence-{id}-before"),
                &format!("evidence-{id}-after"),
                Some(id),
                s(e, "view") == "native",
            );
            let viewed = self.evidence_seen.contains(&(id.into(), false))
                && self.evidence_seen.contains(&(id.into(), true));
            let b = ui.add_enabled(
                viewed,
                egui::Button::new(if self.evidence_acknowledged.contains(id) {
                    "已记录此组证据"
                } else {
                    "确认已检查此组修前与修后"
                }),
            );
            self.controls["evidence_acknowledge_button_rect"] = rect_value(b.rect);
            if b.clicked() {
                self.evidence_acknowledged.insert(id.into());
            }
        }
        ui.label("实际观察（描述改善、遗留问题及关联结构）");
        ui.add(
            egui::TextEdit::multiline(&mut self.note)
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal_wrapped(|ui| {
            for (state, label) in [
                ("uninspected", "尚未检查"),
                ("failed", "需要返修"),
                ("passed", "检查通过"),
                ("not_applicable", "不适用"),
            ] {
                ui.selectable_value(&mut self.decision, state.into(), label);
            }
            let b = ui.button("保存此项结论");
            self.controls["inspection_record_button_rect"] = rect_value(b.rect);
            if b.clicked() {
                match self.record_request() {
                    Ok(q) => *request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
        });
        ui.small(format!(
            "已实际切换查看 {} 组证据；结论与当前版本绑定。",
            self.observed_assets().len()
        ));
    }
}

fn comparison_kind(evidence: &Value) -> &str {
    evidence
        .get("comparison")
        .and_then(Value::as_str)
        .unwrap_or("stage")
}
fn required_comparison(check: &Value) -> &str {
    check
        .get("required_comparison")
        .and_then(Value::as_str)
        .unwrap_or("stage")
}
fn comparison_label(kind: &str) -> &str {
    if kind == "stable" {
        "与稳定参考的累计对照"
    } else {
        "本轮修前后对照"
    }
}
fn evidence_label(evidence: &Value) -> String {
    let view = match s(evidence, "view") {
        "whole" => "整体",
        "native" => "原尺寸细节",
        "context" => "连接上下文",
        other => other,
    };
    format!(
        "{} · {} · {}",
        comparison_label(comparison_kind(evidence)),
        view,
        s(evidence, "region_id")
    )
}

pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "retouch_defaults"
            | "retouch_preview"
            | "retouch_heal"
            | "quality_state"
            | "inspection_guide"
            | "inspection_prepare"
            | "inspection_record"
            | "inspection_status"
    )
}

/// Typed operations only: an unrelated export/PSD path must never become a raster preview.
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    let mut paths = vec![];
    let r = response.get("result").unwrap_or(&Value::Null);
    if matches!(op, "retouch_preview" | "retouch_heal")
        && let Some(report) = r.get("report")
    {
        for (role, key) in [
            ("retouch-before", "before_path"),
            ("retouch-after", "after_path"),
            ("retouch-overlay", "overlay_path"),
            ("retouch-difference", "difference_path"),
        ] {
            if let Some(path) = report.get(key).and_then(Value::as_str) {
                paths.push((role.into(), path.into()));
            }
        }
    }
    let pack = if op == "inspection_prepare" || op == "inspection_record" {
        r.get("inspection")
    } else if op == "inspection_status" {
        r.get("inspections")
            .and_then(Value::as_array)
            .and_then(|v| v.last())
    } else {
        None
    };
    if let Some(pack) = pack {
        for e in pack
            .get("evidence")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(128)
        {
            let id = s(e, "id");
            if id.is_empty() {
                continue;
            }
            for (side, key) in [("before", "before_path"), ("after", "after_path")] {
                if let Some(path) = e.get(key).and_then(Value::as_str) {
                    paths.push((format!("evidence-{id}-{side}"), path.into()));
                }
            }
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letterboxed_pick_uses_native_pixels() {
        let t = Transform {
            image: [1000, 2000],
            viewport: Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 600.0)),
        };
        assert!(t.native(pos2(11.0, 21.0)).is_none());
        assert_eq!(t.native(t.screen([220, 1330])), Some([220, 1330]));
    }
    #[test]
    fn pick_clamps_edge() {
        let t = Transform {
            image: [800, 400],
            viewport: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
        };
        assert_eq!(t.clamped(pos2(900.0, 600.0)), [799, 399]);
    }
    #[test]
    fn neutral_request_has_no_style_assumptions() {
        let mut p = RetouchPanel::default();
        p.sync("p", "v1", [500, 600], None);
        let q = p.light_request();
        assert_eq!(q["expected_version"], "v1");
        assert_eq!(q["parameters"]["exposure"], 0.0);
        assert!(q.get("profile_path").is_none());
        assert!(q.get("mask_id").is_none());
    }
    #[test]
    fn heal_requires_distinct_source_and_target() {
        let mut p = RetouchPanel::default();
        assert!(p.heal_request().is_err());
        p.source = Some([20, 30]);
        p.target = p.source;
        assert!(p.heal_request().is_err());
        p.target = Some([22, 33]);
        let q = p.heal_request().expect("points");
        assert_eq!(q["source"], json!([20, 30]));
        assert_eq!(q["target"], json!([22, 33]));
    }
    #[test]
    fn master_and_project_switch_clear_all_evidence() {
        let mut p = RetouchPanel::default();
        p.sync("p", "v1", [20, 30], None);
        p.source = Some([1, 2]);
        p.report = json!({"old":true});
        p.pack = json!({"id":"x"});
        p.error = true;
        p.preview_version = "v2".into();
        p.sync("p", "v3", [20, 30], None);
        assert!(p.source.is_none());
        assert!(p.report.is_null());
        assert!(p.pack.is_null());
        assert!(!p.error);
        assert!(p.preview_version.is_empty());
        p.sync("other", "v3", [20, 30], None);
        assert_eq!(p.project, "other");
    }
    #[test]
    fn export_path_is_never_a_preview() {
        assert!(
            asset_paths(
                "export_psd",
                &json!({"result":{"path":"bad.psd","report":{"after_path":"also-bad.psd"}}})
            )
            .is_empty()
        );
    }
    #[test]
    fn actual_pack_paths_are_scoped_by_id() {
        let paths = asset_paths(
            "inspection_prepare",
            &json!({"result":{"inspection":{"evidence":[{"id":"e1","before_path":"a.png","after_path":"b.png"}]}}}),
        );
        assert_eq!(
            paths,
            vec![
                ("evidence-e1-before".into(), "a.png".into()),
                ("evidence-e1-after".into(), "b.png".into())
            ]
        );
    }
    #[test]
    fn inspection_missing_profile_uses_generic() {
        let mut p = RetouchPanel::default();
        p.sync("p", "v1", [100, 100], None);
        let q = p.prepare_request(None);
        assert!(q.get("profile_path").is_none());
        assert_eq!(q["style"], "natural");
        assert_eq!(q["version_id"], "v1");
        assert_eq!(p.prepare_request(Some("")), q);
    }
    #[test]
    fn inspection_decision_needs_note_and_actual_before_after() {
        let mut p = RetouchPanel::default();
        p.sync("p", "v1", [100, 100], None);
        p.pack =
            json!({"id":"i1","version_id":"v1","checks":[{"id":"c1"}],"evidence":[{"id":"e1"}]});
        p.decision = "passed".into();
        assert!(p.record_request().is_err());
        p.note = "观察到手腕与袖口连续".into();
        assert!(p.record_request().is_err());
        p.evidence_seen.insert(("e1".into(), false));
        assert!(p.record_request().is_err());
        p.evidence_seen.insert(("e1".into(), true));
        assert!(p.record_request().is_err());
        p.evidence_acknowledged.insert("e1".into());
        assert_eq!(
            p.record_request().expect("evidence")["observed_assets"],
            json!(["e1"])
        );
    }
    #[test]
    fn stale_pack_cannot_be_recorded() {
        let mut p = RetouchPanel::default();
        p.sync("p", "v2", [100, 100], None);
        p.pack = json!({"id":"i1","version_id":"v1","checks":[{"id":"c1"}]});
        assert!(p.record_request().is_err());
    }
    #[test]
    fn stage_evidence_cannot_clear_stable_geometry_check() {
        let mut p = RetouchPanel::default();
        p.sync("p", "v1", [100, 100], None);
        p.pack = json!({"id":"i1","version_id":"v1","checks":[{"id":"stable-shape","region_id":"face","required_comparison":"stable","required_views":["whole","native","context"]}],"evidence":[
            {"id":"stage-whole","view":"whole","comparison":"stage"},
            {"id":"stage-native","view":"native","comparison":"stage","region_id":"face"},
            {"id":"stage-context","view":"context","comparison":"stage","region_id":"face"}
        ]});
        p.note = "逐项查看完整轮廓和颈肩五官关联".into();
        p.decision = "passed".into();
        for id in ["stage-whole", "stage-native", "stage-context"] {
            p.evidence_acknowledged.insert(id.into());
        }
        assert!(p.record_request().is_err());
        let stable = json!([
            {"id":"stable-whole","view":"whole","comparison":"stable"},
            {"id":"stable-native","view":"native","comparison":"stable","region_id":"face"},
            {"id":"stable-context","view":"context","comparison":"stable","region_id":"face"}
        ]);
        p.pack["evidence"]
            .as_array_mut()
            .unwrap()
            .extend(stable.as_array().unwrap().clone());
        for id in ["stable-whole", "stable-native", "stable-context"] {
            p.evidence_acknowledged.insert(id.into());
        }
        assert!(p.record_request().is_ok());
        assert!(
            evidence_label(&json!({"comparison":"stable","view":"context","region_id":"face"}))
                .contains("累计对照")
        );
    }
    #[test]
    fn geometry_is_bounded_positive() {
        assert_eq!(bounds([90, 100], [10, 20]), [10, 20, 80, 80]);
        assert_eq!(bounds([1, 2], [1, 2]), [1, 2, 1, 1]);
    }
    #[test]
    fn recorded_observations_restore_real_state_and_note() {
        let mut panel = RetouchPanel {
            pack: json!({"checks":[{"id":"face","label":"面部"}],"observations":[{"id":"face","state":"failed","note":"唇部颜色与眼妆不协调，需要降低洋红"}]}),
            ..Default::default()
        };
        panel.restore_decision();
        assert_eq!(panel.decision, "failed");
        assert!(panel.note.contains("唇部"));
    }
    #[test]
    fn source_texture_survives_staged_comparison_but_not_master_change() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "base",
            egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]),
            egui::TextureOptions::LINEAR,
        );
        let mut panel = RetouchPanel::default();
        panel.sync("p", "v1", [500, 700], Some(&tex));
        panel.sync("p", "v1", [500, 700], None);
        assert!(panel.texture.is_some());
        panel.sync("p", "v2", [500, 700], None);
        assert!(panel.texture.is_none());
    }
    #[test]
    fn actual_egui_click_picks_native_source_and_target() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "pick",
            egui::ColorImage::from_rgba_unmultiplied([100, 150], &vec![255; 100 * 150 * 4]),
            egui::TextureOptions::LINEAR,
        );
        let mut panel = RetouchPanel::default();
        panel.sync("p", "v1", [1000, 1500], Some(&tex));
        let screen = Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)));
        let frame = |panel: &mut RetouchPanel, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: screen,
                    events,
                    ..Default::default()
                },
                |ui| panel.canvas(ui, 500.0, 0.0),
            );
            output.textures_delta.clear();
        };
        frame(&mut panel, vec![]);
        let r = panel.controls["image_rect"].as_array().expect("rect");
        let point = pos2(
            (r[0].as_f64().expect("x") + r[2].as_f64().expect("x2")) as f32 * 0.5,
            (r[1].as_f64().expect("y") + r[3].as_f64().expect("y2")) as f32 * 0.5,
        );
        for tool in [PointTool::Source, PointTool::Target] {
            panel.tool = tool;
            frame(
                &mut panel,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            frame(
                &mut panel,
                vec![egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        let source = panel.source.expect("native source");
        let target = panel.target.expect("native target");
        assert!((source[0] - 500).abs() <= 1 && (source[1] - 750).abs() <= 1);
        assert_eq!(source, target);
        panel.tool = PointTool::Region;
        let a = point - vec2(25.0, 35.0);
        let b = point + vec2(25.0, 35.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut panel,
            vec![egui::Event::PointerMoved(a), button(a, true)],
        );
        frame(&mut panel, vec![egui::Event::PointerMoved(b)]);
        frame(&mut panel, vec![button(b, false)]);
        assert_eq!(panel.regions.len(), 1);
        assert!(panel.regions[0].rect[2] > 100 && panel.regions[0].rect[3] > 100);
    }
    #[test]
    fn native_layout_fits_master_and_exposes_actual_controls() {
        for viewport in [480.0, 640.0] {
            let ctx = egui::Context::default();
            let tex = ctx.load_texture(
                "fit",
                egui::ColorImage::from_rgba_unmultiplied([20, 40], &vec![255; 20 * 40 * 4]),
                egui::TextureOptions::LINEAR,
            );
            let mut panel = RetouchPanel::default();
            panel.sync("p", "v1", [1000, 2000], Some(&tex));
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, viewport))),
                        ..Default::default()
                    },
                    |ui| {
                        let top = ui.cursor().top();
                        let _ = panel.ui(ui, &json!({}), viewport, top, None);
                    },
                );
                output.textures_delta.clear();
            }
            let canvas = panel.controls["canvas_rect"].as_array().expect("canvas");
            let image = panel.controls["image_rect"].as_array().expect("image");
            assert!(canvas[3].as_f64().expect("bottom") <= f64::from(viewport) - 20.0);
            assert!(image[1].as_f64().expect("top") >= canvas[1].as_f64().expect("canvas top"));
            assert!(
                image[3].as_f64().expect("bottom") <= canvas[3].as_f64().expect("canvas bottom")
            );
            for control in [
                "light_preview_button_rect",
                "source_tool_rect",
                "target_tool_rect",
                "heal_preview_button_rect",
            ] {
                assert!(panel.controls.get(control).is_some());
            }
        }
    }
    #[test]
    fn comparisons_default_to_after_and_one_toggle_keeps_same_frame() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "comparison",
            egui::ColorImage::from_rgba_unmultiplied([20, 30], &vec![255; 20 * 30 * 4]),
            egui::TextureOptions::LINEAR,
        );
        let mut panel = RetouchPanel::default();
        panel
            .assets
            .insert("a".into(), ("a.png".into(), tex.clone()));
        panel.assets.insert("b".into(), ("b.png".into(), tex));
        assert!(!panel.show_before);
        assert_eq!(panel.compare_mode, "切换");
        let frame = |panel: &mut RetouchPanel, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 900.0))),
                    events,
                    ..Default::default()
                },
                |ui| panel.comparison(ui, "b", "a", None, false),
            );
            output.textures_delta.clear();
        };
        frame(&mut panel, vec![]);
        let before = panel.controls["comparison_rect"].clone();
        let r = panel.controls["compare_toggle_button_rect"]
            .as_array()
            .expect("button");
        let point = pos2(
            (r[0].as_f64().expect("x") + r[2].as_f64().expect("x2")) as f32 / 2.0,
            (r[1].as_f64().expect("y") + r[3].as_f64().expect("y2")) as f32 / 2.0,
        );
        frame(
            &mut panel,
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        frame(
            &mut panel,
            vec![egui::Event::PointerButton {
                pos: point,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(panel.show_before);
        assert_eq!(before, panel.controls["comparison_rect"]);
        assert_eq!(
            before[3].as_f64().expect("bottom") - before[1].as_f64().expect("top"),
            720.0
        );
    }
}
