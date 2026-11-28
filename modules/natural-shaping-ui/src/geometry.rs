//! Controllable local geometry. Sampling, topology bounds and immutable versions live in the core.
use super::{PreviewPixels, s};
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextureHandle, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const REGION_KINDS: [(&str, &str); 9] = [
    ("face", "脸型／五官联动"),
    ("body", "颈肩／身体比例"),
    ("hand", "手与腕袖"),
    ("cord", "衣带与受力"),
    ("prop", "道具轴线"),
    ("hair", "发型与头饰"),
    ("floor", "地板与背景线"),
    ("edge", "完整轮廓"),
    ("canvas", "整体协调"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Source,
    Target,
    Region,
}

#[derive(Clone, Copy)]
struct Transform {
    dimensions: [u32; 2],
    viewport: Rect,
}
impl Transform {
    fn image_rect(self) -> Rect {
        let size = vec2(
            self.dimensions[0].max(1) as f32,
            self.dimensions[1].max(1) as f32,
        );
        Rect::from_center_size(
            self.viewport.center(),
            size * (self.viewport.width() / size.x).min(self.viewport.height() / size.y),
        )
    }
    fn native(self, p: Pos2) -> Option<[i32; 2]> {
        self.image_rect().contains(p).then(|| self.clamped(p))
    }
    fn clamped(self, p: Pos2) -> [i32; 2] {
        let r = self.image_rect();
        [
            ((p.x - r.min.x) / r.width() * self.dimensions[0] as f32)
                .floor()
                .clamp(0.0, self.dimensions[0].saturating_sub(1) as f32) as i32,
            ((p.y - r.min.y) / r.height() * self.dimensions[1] as f32)
                .floor()
                .clamp(0.0, self.dimensions[1].saturating_sub(1) as f32) as i32,
        ]
    }
    fn screen(self, p: [i32; 2]) -> Pos2 {
        let r = self.image_rect();
        r.min
            + vec2(
                p[0] as f32 / self.dimensions[0].max(1) as f32 * r.width(),
                p[1] as f32 / self.dimensions[1].max(1) as f32 * r.height(),
            )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Drag {
    id: String,
    label: String,
    source: [i32; 2],
    target: [i32; 2],
    radius: f32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Region {
    id: String,
    kind: String,
    label: String,
    rect: [i32; 4],
}

pub struct GeometryPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    texture: Option<TextureHandle>,
    source: Option<[i32; 2]>,
    target: Option<[i32; 2]>,
    radius: f32,
    strength: f32,
    feather: f32,
    label: String,
    drags: Vec<Drag>,
    scope: String,
    regions: Vec<Region>,
    next_drag: u64,
    next_region: u64,
    tool: Tool,
    region_start: Option<[i32; 2]>,
    region_kind: String,
    region_label: String,
    mask_id: String,
    masks: Vec<Value>,
    preview_version: String,
    report: Value,
    diagnostics: Value,
    assets: BTreeMap<String, (String, TextureHandle)>,
    view: String,
    show_before: bool,
    overlay: bool,
    blend: f32,
    message: String,
    error: bool,
    controls: Value,
    stack: Value,
    stack_operations: Vec<Value>,
    stack_index: usize,
    scroll_to_top: bool,
}
impl Default for GeometryPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            texture: None,
            source: None,
            target: None,
            radius: 64.0,
            strength: 1.0,
            feather: 0.0,
            label: String::new(),
            drags: vec![],
            scope: "body".into(),
            regions: vec![],
            next_drag: 1,
            next_region: 1,
            tool: Tool::Source,
            region_start: None,
            region_kind: "body".into(),
            region_label: String::new(),
            mask_id: String::new(),
            masks: vec![],
            preview_version: String::new(),
            report: Value::Null,
            diagnostics: Value::Null,
            assets: BTreeMap::new(),
            view: "editor".into(),
            show_before: false,
            overlay: false,
            blend: 0.5,
            message: String::new(),
            error: false,
            controls: json!({}),
            stack: Value::Null,
            stack_operations: vec![],
            stack_index: 0,
            scroll_to_top: false,
        }
    }
}
impl GeometryPanel {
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
        }
        self.dimensions = dimensions;
        if let Some(t) = texture {
            self.texture = Some(t.clone());
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"base_version":self.base,"dimensions":self.dimensions,
            "source":self.source,"target":self.target,"radius":self.radius,"strength":self.strength,
            "feather":self.feather,"drags":self.drags,"scope":self.scope,"control_regions":self.regions,"mask_id":self.mask_id,
            "tool":match self.tool {Tool::Source=>"source",Tool::Target=>"target",Tool::Region=>"region"},
            "view":self.view,"show_before":self.show_before,"preview_version":self.preview_version,
            "report":self.report,"diagnostics":self.diagnostics,"message":self.message,"error":self.error,
            "assets":self.assets.iter().map(|(role,(path,_))|json!({"role":role,"path":path})).collect::<Vec<_>>(),
            "controls":self.controls,"render_stack":self.stack,"stack_operations":self.stack_operations,"stack_index":self.stack_index})
    }
    pub fn is_comparison(&self) -> bool {
        self.view == "comparison"
            && !self.preview_version.is_empty()
            && self.assets.contains_key("geometry-after")
    }
    pub fn take_scroll_to_top(&mut self) -> bool {
        std::mem::take(&mut self.scroll_to_top)
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn recipe(&self) -> Value {
        json!({"drags":self.drags,"scope":self.scope,"control_regions":self.regions,
            "strength":self.strength,"feather":self.feather,"mask_id":self.mask_id,
            "stack_base":s(&self.stack,"base_version"),"stack_operations":self.stack_operations})
    }
    fn invalidate_candidate(&mut self) {
        self.preview_version.clear();
        self.report = Value::Null;
        self.diagnostics = Value::Null;
        self.assets.clear();
        self.show_before = false;
        self.overlay = false;
        self.view = "editor".into();
    }
    fn stack_preview_request(&self) -> Result<Value, String> {
        let base = s(&self.stack, "base_version");
        if base.is_empty() || self.stack.get("eligible").and_then(Value::as_bool) != Some(true) {
            return Err("请先读取当前版本可合并的连续几何轮次".into());
        }
        let mut q = self.request("render_stack_preview");
        q["base_version"] = json!(base);
        q["operations"] = json!(self.stack_operations);
        if let Some(mask) = self.stack.get("mask_id").filter(|m| !m.is_null()) {
            q["mask_id"] = mask.clone();
        }
        Ok(q)
    }
    fn preview_request(&self) -> Result<Value, String> {
        if self.drags.is_empty() {
            return Err("请先添加至少一个控制箭头".into());
        }
        let matching_regions = self
            .regions
            .iter()
            .filter(|r| match self.scope.as_str() {
                "face" => r.kind == "face",
                "body" => r.kind == "body",
                "scene" => matches!(r.kind.as_str(), "floor" | "prop" | "edge" | "canvas"),
                _ => false,
            })
            .collect::<Vec<_>>();
        if matching_regions.is_empty() {
            return Err(
                "请先框出与本轮范围对应的脸部、身体或场景关联区域，用于检查整体协调".into(),
            );
        }
        for drag in &self.drags {
            let target = [
                drag.source[0] as f32 + (drag.target[0] - drag.source[0]) as f32 * self.strength,
                drag.source[1] as f32 + (drag.target[1] - drag.source[1]) as f32 * self.strength,
            ];
            for point in [[drag.source[0] as f32, drag.source[1] as f32], target] {
                if !matching_regions.iter().any(|r| {
                    point[0] >= r.rect[0] as f32
                        && point[1] >= r.rect[1] as f32
                        && point[0] < (r.rect[0] + r.rect[2]) as f32
                        && point[1] < (r.rect[1] + r.rect[3]) as f32
                }) {
                    return Err(format!(
                        "请扩大对应关联框，覆盖“{}”的起点和移动后位置",
                        drag.label
                    ));
                }
            }
        }
        let mut q = self.request("geometry_preview");
        q["drags"] = json!(self.drags);
        q["scope"] = json!(self.scope);
        q["strength"] = json!(self.strength);
        q["feather"] = json!(self.feather);
        q["control_regions"] = json!(self.regions);
        if !self.mask_id.is_empty() {
            q["mask_id"] = json!(self.mask_id);
        }
        Ok(q)
    }
    fn add_drag(&mut self) -> Result<(), String> {
        let source = self.source.ok_or("请先选择控制起点")?;
        let target = self.target.ok_or("请再选择控制终点")?;
        if source == target {
            return Err("起点与终点相同，请选择实际移动方向".into());
        }
        if self.drags.len() >= 24 {
            return Err("一轮最多 24 个控制箭头，请先检查并采用当前候选".into());
        }
        if self.drags.iter().any(|d| d.source == source) {
            return Err("同一个起点请保留一个控制箭头，可先撤回再调整".into());
        }
        let edge = source[0]
            .min(source[1])
            .min(self.dimensions[0] as i32 - 1 - source[0])
            .min(self.dimensions[1] as i32 - 1 - source[1]) as f32;
        if self.radius > edge {
            return Err(format!("影响范围超出照片边界；此起点半径最多 {edge:.0} px"));
        }
        let distance = ((target[0] - source[0]) as f32).hypot((target[1] - source[1]) as f32);
        if distance * self.strength > 256.0 {
            return Err("有效位移需在 256 px 内，请降低强度或减少位移并复核整体协调".into());
        }
        let label = if self.label.trim().is_empty() {
            format!("控制 {}", self.next_drag)
        } else {
            self.label.trim().into()
        };
        self.drags.push(Drag {
            id: format!("drag-{}", self.next_drag),
            label,
            source,
            target,
            radius: self.radius,
        });
        self.next_drag += 1;
        self.source = None;
        self.target = None;
        self.tool = Tool::Source;
        Ok(())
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
        self.message.clear();
        self.error = false;
        let r = response.get("result").unwrap_or(&Value::Null);
        if op == "quality_state" {
            self.masks = r
                .get("masks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !self.mask_id.is_empty()
                && !self
                    .masks
                    .iter()
                    .any(|m| s(m, "id") == self.mask_id && s(m, "base_version") == self.base)
            {
                self.mask_id.clear();
            }
        }
        if op == "render_stack_defaults" {
            self.invalidate_candidate();
            self.stack = r.clone();
            self.stack_operations = r
                .get("operations")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            self.stack_index = 0;
        }
        if matches!(op, "geometry_preview" | "render_stack_preview") {
            self.scroll_to_top = true;
            self.assets.clear();
            self.preview_version = s(r.get("version").unwrap_or(&Value::Null), "id").into();
            self.report = r.get("report").cloned().unwrap_or(Value::Null);
            self.diagnostics = r.get("diagnostics").cloned().unwrap_or(Value::Null);
            self.view = "comparison".into();
            self.show_before = false;
            self.overlay = false;
        }
        for (role, p) in assets {
            let texture = ctx.load_texture(
                format!("natural-shaping-geometry-{role}"),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::LINEAR,
            );
            if role == "geometry-before" {
                self.texture = Some(texture.clone());
            }
            self.assets.insert(role, (p.path, texture));
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        viewport_height: f32,
        content_top: f32,
    ) -> Option<Value> {
        self.controls = json!({});
        if self.project.is_empty() || self.base.is_empty() {
            ui.label("请先创建或打开自然美型项目。");
            return None;
        }
        let original_recipe = self.recipe();
        let mut request = None;
        let focused = self.is_comparison();
        if focused {
            ui.horizontal_wrapped(|ui| {
                ui.strong("可控美型 · 候选对照");
                let b = ui.button("调整控制点");
                self.controls["editor_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    self.view = "editor".into();
                }
            });
        } else {
            ui.strong("可控美型 · 局部位移");
            ui.small(format!(
                "当前母版 {} · {}×{}；先暂存候选，再检查完整轮廓与相邻结构。",
                self.base, self.dimensions[0], self.dimensions[1]
            ));
            ui.horizontal_wrapped(|ui| {
                let b = ui.selectable_value(&mut self.view, "editor".into(), "调整控制点");
                self.controls["editor_button_rect"] = rect_value(b.rect);
                if !self.preview_version.is_empty() {
                    let b = ui.selectable_value(&mut self.view, "comparison".into(), "查看候选");
                    self.controls["comparison_button_rect"] = rect_value(b.rect);
                }
                self.mask_picker(ui);
                let b = ui.button("刷新保护蒙版");
                self.controls["refresh_masks_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    request = Some(self.request("quality_state"));
                }
            });
        }
        if self.view == "editor" {
            ui.horizontal_wrapped(|ui| {
                let old_scope = self.scope.clone();
                let b = egui::ComboBox::from_id_salt("ns-geometry-scope")
                    .selected_text(match self.scope.as_str() {
                        "face" => "本轮：脸部美型",
                        "scene" => "本轮：场景结构",
                        _ => "本轮：身体协调",
                    })
                    .show_ui(ui, |ui| {
                        for (k, l) in [
                            ("face", "脸部美型"),
                            ("body", "身体协调"),
                            ("scene", "场景结构"),
                        ] {
                            ui.selectable_value(&mut self.scope, k.into(), l);
                        }
                    });
                self.controls["scope_picker_rect"] = rect_value(b.response.rect);
                if old_scope != self.scope {
                    self.region_kind = match self.scope.as_str() {
                        "face" => "face",
                        "scene" => "floor",
                        _ => "body",
                    }
                    .into();
                }
                let b = egui::ComboBox::from_id_salt("ns-geometry-regionkind")
                    .selected_text(
                        REGION_KINDS
                            .iter()
                            .find(|(k, _)| *k == self.region_kind)
                            .map(|(_, l)| *l)
                            .unwrap_or("关联部位"),
                    )
                    .show_ui(ui, |ui| {
                        for (k, l) in REGION_KINDS {
                            ui.selectable_value(&mut self.region_kind, k.into(), l);
                        }
                    });
                self.controls["region_kind_picker_rect"] = rect_value(b.response.rect);
                ui.add(
                    egui::TextEdit::singleline(&mut self.region_label)
                        .desired_width(170.0)
                        .hint_text("关联区域名称"),
                );
            });
            ui.horizontal_wrapped(|ui| {
                let b = ui.selectable_value(&mut self.tool, Tool::Source, "选择控制起点");
                self.controls["start_tool_rect"] = rect_value(b.rect);
                let b = ui.selectable_value(&mut self.tool, Tool::Target, "选择控制终点");
                self.controls["target_tool_rect"] = rect_value(b.rect);
                let b = ui.selectable_value(&mut self.tool, Tool::Region, "框选关联部位");
                self.controls["region_tool_rect"] = rect_value(b.rect);
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.radius)
                        .range(8.0..=2048.0)
                        .prefix("半径 ")
                        .suffix(" px"),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.label)
                        .desired_width(155.0)
                        .hint_text("控制名称，如整体下颌"),
                );
                let b = ui.add_enabled(
                    self.source.is_some() && self.target.is_some(),
                    egui::Button::new("添加控制箭头"),
                );
                self.controls["add_control_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    match self.add_drag() {
                        Ok(()) => {
                            self.message.clear();
                            self.error = false;
                        }
                        Err(e) => self.aborted(&e),
                    }
                }
                let b = ui.button("清除未添加点");
                self.controls["clear_points_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    self.source = None;
                    self.target = None;
                    self.region_start = None;
                }
            });
            ui.small(format!(
                "起点 {} → 终点 {} · {} 个箭头",
                point_label(self.source),
                point_label(self.target),
                self.drags.len()
            ));
            egui::CollapsingHeader::new("坐标与关联部位").show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    point_fields(ui, "起点", &mut self.source, self.dimensions);
                    point_fields(ui, "终点", &mut self.target, self.dimensions);
                });
                if ui.button("撤回关联框").clicked() {
                    self.regions.pop();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::Slider::new(&mut self.strength, 0.0..=1.0).text("整体强度"));
                let b = ui.add_enabled(!self.drags.is_empty(), egui::Button::new("生成美型候选"));
                self.controls["preview_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    match self.preview_request() {
                        Ok(q) => request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
                let b = ui.button("撤回上个箭头");
                self.controls["remove_control_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    self.drags.pop();
                }
                let b = ui.button("重置控制");
                self.controls["reset_controls_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    self.drags.clear();
                    self.regions.clear();
                    self.source = None;
                    self.target = None;
                }
            });
            egui::CollapsingHeader::new("蒙版羽化与控制清单").show(ui, |ui| {
                ui.add(egui::Slider::new(&mut self.feather, 0.0..=256.0).text("蒙版羽化 px"));
                for d in &self.drags {
                    ui.label(format!(
                        "{}：{} → {}，半径 {:.0} px",
                        d.label,
                        point_label(Some(d.source)),
                        point_label(Some(d.target)),
                        d.radius
                    ));
                }
                for r in &self.regions {
                    ui.label(format!(
                        "关联：{} [{}, {}, {}, {}]",
                        r.label, r.rect[0], r.rect[1], r.rect[2], r.rect[3]
                    ));
                }
            });
            self.stack_ui(ui, &mut request);
            if self.regions.is_empty() {
                ui.small("请用“框选关联部位”标记本轮脸部、身体或场景的完整连接区域，再生成候选。");
            }
            self.canvas(ui, viewport_height, content_top);
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("候选 {} · 尚未采用", self.preview_version));
                let b = ui.button("采用此候选为母版");
                self.controls["adopt_button_rect"] = rect_value(b.rect);
                if b.clicked() {
                    let mut q = self.request("adopt");
                    q["version_id"] = json!(self.preview_version);
                    request = Some(q);
                }
            });
            self.comparison(ui);
            ui.small("复核时联看脸型与颈肩、腰髋与衣料、腿部与关节；相邻道具轴线和背景线也需检查。候选的位移区域与关联框会进入版本复核证据。");
            egui::CollapsingHeader::new("位移范围与像素保护诊断").show(ui, |ui| {
                ui.monospace(serde_json::to_string_pretty(&self.diagnostics).unwrap_or_default());
                if let Some((_, tex)) = self.assets.get("geometry-displacement") {
                    let size = tex.size_vec2();
                    let scale = (ui.available_width() / size.x).min(360.0 / size.y).min(1.0);
                    ui.image((tex.id(), size * scale));
                }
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
        if self.recipe() != original_recipe {
            self.invalidate_candidate();
        }
        request
    }
    fn mask_picker(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("ns-geometry-mask")
            .selected_text(if self.mask_id.is_empty() {
                "范围：控制圆内".into()
            } else {
                format!("保护蒙版 {}", self.mask_id)
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.mask_id, String::new(), "控制圆内（未另加蒙版）");
                for m in &self.masks {
                    if s(m, "base_version") == self.base {
                        let id = s(m, "id");
                        ui.selectable_value(&mut self.mask_id, id.into(), id);
                    }
                }
            });
    }
    fn stack_ui(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        let header=egui::CollapsingHeader::new("连续几何 · 从稳定底图一次重算").show(ui,|ui|{
            ui.small("调整连续几何各轮强度或移除轮次，再从固定底图采样一次；调色、修补、生成和快照作为处理边界保留。");
            let b=ui.button("读取连续轮次");self.controls["stack_defaults_button_rect"]=rect_value(b.rect);
            if b.clicked(){*request=Some(self.request("render_stack_defaults"));}
            if self.stack.is_null(){return;}
            ui.label(format!("稳定底图 {} · {} 轮",s(&self.stack,"base_version"),self.stack_operations.len()));
            if self.stack.get("eligible").and_then(Value::as_bool)==Some(false){
                ui.label("当前链路包含不能合并的处理，请保留对应版本作为边界。");
                egui::CollapsingHeader::new("边界记录").show(ui,|ui|{ui.monospace(serde_json::to_string_pretty(&self.stack["barriers"]).unwrap_or_default());});
                return;
            }
            if !self.stack_operations.is_empty(){
                self.stack_index=self.stack_index.min(self.stack_operations.len()-1);
                let picker=egui::ComboBox::from_id_salt("ns-render-stack-operation").selected_text(format!("第 {} 轮",self.stack_index+1)).show_ui(ui,|ui|{
                    for index in 0..self.stack_operations.len(){let option=ui.selectable_value(&mut self.stack_index,index,format!("第 {} 轮",index+1));self.controls[format!("stack_operation_option_{index}_rect")]=rect_value(option.rect);}
                });
                self.controls["stack_operation_picker_rect"]=rect_value(picker.response.rect);
                if let Some(operation)=self.stack_operations.get_mut(self.stack_index){
                    let mut strength=operation.get("strength").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                    let slider=ui.add(egui::Slider::new(&mut strength,0.0..=1.0).text("此轮强度"));self.controls["stack_strength_slider_rect"]=rect_value(slider.rect);
                    if slider.changed(){operation["strength"]=json!(strength);}
                    ui.small(format!("{} · {} 个控制",match s(operation,"scope"){"face"=>"脸部","scene"=>"场景",_=>"身体"},operation.get("drags").and_then(Value::as_array).map_or(0,Vec::len)));
                }
                let b=ui.button("移除此轮");self.controls["stack_remove_button_rect"]=rect_value(b.rect);
                if b.clicked(){self.stack_operations.remove(self.stack_index);self.stack_index=self.stack_index.min(self.stack_operations.len().saturating_sub(1));}
            }else{ui.small("没有保留的几何轮次；重算候选将恢复这张稳定底图。");}
            if !s(&self.stack,"mask_id").is_empty(){ui.small(format!("统一冻结蒙版 {} · 稳定底图坐标",s(&self.stack,"mask_id")));}
            let b=ui.button("从稳定底图重算候选");self.controls["stack_preview_button_rect"]=rect_value(b.rect);
            if b.clicked(){
                match self.stack_preview_request(){Ok(q)=>*request=Some(q),Err(e)=>self.aborted(&e)}
            }
        });
        self.controls["stack_section_rect"] = rect_value(header.header_response.rect);
    }
    fn canvas(&mut self, ui: &mut egui::Ui, viewport_height: f32, content_top: f32) {
        let above = (ui.cursor().top() - content_top).max(0.0);
        let height = (viewport_height - above - 60.0).clamp(80.0, 470.0);
        let (response, painter) = ui.allocate_painter(
            vec2(ui.available_width().max(120.0), height),
            Sense::click_and_drag(),
        );
        self.controls["canvas_rect"] = rect_value(response.rect);
        painter.rect_filled(response.rect, 4.0, Color32::from_gray(20));
        let t = Transform {
            dimensions: self.dimensions,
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
        if self.tool == Tool::Region {
            if response.drag_started() {
                // egui starts dragging only after moving beyond its threshold. The
                // press origin, not that later pointer position, anchors the rectangle.
                self.region_start = ui
                    .input(|i| i.pointer.press_origin())
                    .and_then(|p| t.native(p));
            }
            if response.drag_stopped()
                && let (Some(a), Some(p)) =
                    (self.region_start.take(), response.interact_pointer_pos())
            {
                let b = t.clamped(p);
                let rect = [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    (a[0] - b[0]).abs(),
                    (a[1] - b[1]).abs(),
                ];
                if rect[2] > 1 && rect[3] > 1 {
                    let label = if self.region_label.trim().is_empty() {
                        REGION_KINDS
                            .iter()
                            .find(|(k, _)| *k == self.region_kind)
                            .map(|(_, l)| l.to_string())
                            .unwrap_or_else(|| self.region_kind.clone())
                    } else {
                        self.region_label.trim().into()
                    };
                    self.regions.push(Region {
                        id: format!("linked-{}", self.next_region),
                        kind: self.region_kind.clone(),
                        label,
                        rect,
                    });
                    self.next_region += 1;
                }
            }
        } else if response.clicked()
            && let Some(p) = response.interact_pointer_pos().and_then(|p| t.native(p))
        {
            match self.tool {
                Tool::Source => {
                    self.source = Some(p);
                    self.tool = Tool::Target;
                }
                Tool::Target => self.target = Some(p),
                Tool::Region => {}
            }
        }
        let scale = t.image_rect().width() / self.dimensions[0].max(1) as f32;
        for d in &self.drags {
            let start = t.screen(d.source);
            let requested = t.screen(d.target);
            let end = start + (requested - start) * self.strength;
            painter.circle_stroke(
                start,
                d.radius * scale,
                Stroke::new(1.0, Color32::from_rgb(85, 150, 220)),
            );
            painter.arrow(start, end - start, Stroke::new(2.0, Color32::LIGHT_BLUE));
            if self.strength < 1.0 {
                painter.circle_stroke(requested, 3.5, Stroke::new(1.0, Color32::GRAY));
            }
            painter.text(
                start + vec2(5.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                &d.label,
                egui::FontId::proportional(12.0),
                Color32::WHITE,
            );
        }
        if let Some(p) = self.source {
            let point = t.screen(p);
            painter.circle_stroke(
                point,
                self.radius * scale,
                Stroke::new(1.0, Color32::LIGHT_GREEN),
            );
            painter.circle_filled(point, 3.0, Color32::LIGHT_GREEN);
            if let Some(q) = self.target {
                painter.arrow(
                    point,
                    (t.screen(q) - point) * self.strength,
                    Stroke::new(2.0, Color32::LIGHT_RED),
                );
            }
        }
        if let Some(p) = self.target {
            painter.circle_stroke(t.screen(p), 5.0, Stroke::new(2.0, Color32::LIGHT_RED));
        }
        for r in &self.regions {
            let rect = Rect::from_min_max(
                t.screen([r.rect[0], r.rect[1]]),
                t.screen([r.rect[0] + r.rect[2], r.rect[1] + r.rect[3]]),
            );
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.5, Color32::GOLD),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.min,
                egui::Align2::LEFT_TOP,
                &r.label,
                egui::FontId::proportional(12.0),
                Color32::GOLD,
            );
        }
    }
    fn comparison(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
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
            egui::CollapsingHeader::new("叠图").show(ui, |ui| {
                ui.checkbox(&mut self.overlay, "显示叠图");
                if self.overlay {
                    ui.add(egui::Slider::new(&mut self.blend, 0.0..=1.0).text("修后透明度"));
                }
            });
        });
        let key = if self.show_before {
            "geometry-before"
        } else {
            "geometry-after"
        };
        let Some((_, texture)) = self.assets.get(key) else {
            ui.label("候选对照尚未加载，请重新生成候选。");
            return;
        };
        let height = 720.0 / ui.ctx().pixels_per_point();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        self.controls["comparison_rect"] = rect_value(rect);
        self.controls["comparison_clip_rect"] = rect_value(ui.clip_rect());
        self.controls["comparison_fade_strength"] = json!(ui.spacing().scroll.fade.strength);
        let size = texture.size_vec2();
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        let image = Rect::from_center_size(rect.center(), size * scale);
        self.controls["comparison_image_rect"] = rect_value(image);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        ui.painter().rect_filled(rect, 3.0, Color32::from_gray(18));
        if self.overlay {
            if let Some((_, before)) = self.assets.get("geometry-before") {
                ui.painter().image(before.id(), image, uv, Color32::WHITE);
            }
            if let Some((_, after)) = self.assets.get("geometry-after") {
                ui.painter().image(
                    after.id(),
                    image,
                    uv,
                    Color32::WHITE.gamma_multiply(self.blend),
                );
            }
        } else {
            ui.painter().image(texture.id(), image, uv, Color32::WHITE);
        }
    }
}

fn point_label(point: Option<[i32; 2]>) -> String {
    point
        .map(|[x, y]| format!("({x}, {y})"))
        .unwrap_or_else(|| "未选择".into())
}
fn point_fields(
    ui: &mut egui::Ui,
    label: &str,
    point: &mut Option<[i32; 2]>,
    dimensions: [u32; 2],
) {
    ui.label(label);
    if let Some(p) = point {
        ui.add(
            egui::DragValue::new(&mut p[0])
                .range(0..=dimensions[0].saturating_sub(1) as i32)
                .prefix("X "),
        );
        ui.add(
            egui::DragValue::new(&mut p[1])
                .range(0..=dimensions[1].saturating_sub(1) as i32)
                .prefix("Y "),
        );
    } else {
        ui.label("请先在图上选择");
    }
}
fn rect_value(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y])
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "geometry_defaults"
            | "geometry_preview"
            | "quality_state"
            | "render_stack_defaults"
            | "render_stack_preview"
    )
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !matches!(op, "geometry_preview" | "render_stack_preview") {
        return vec![];
    }
    let mut out = vec![];
    if let Some(report) = response.pointer("/result/report") {
        for (role, key) in [
            ("geometry-before", "before_path"),
            ("geometry-after", "after_path"),
        ] {
            if let Some(path) = report.get(key).and_then(Value::as_str) {
                out.push((role.into(), path.into()));
            }
        }
    }
    if let Some(path) = response
        .pointer("/result/displacement_preview_path")
        .and_then(Value::as_str)
    {
        out.push(("geometry-displacement".into(), path.into()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_coordinates_match_source_fit_and_ignore_letterbox() {
        let t = Transform {
            dimensions: [400, 800],
            viewport: Rect::from_min_size(pos2(10.0, 20.0), vec2(600.0, 400.0)),
        };
        assert_eq!(t.image_rect().min, pos2(210.0, 20.0));
        assert_eq!(t.native(pos2(310.0, 220.0)), Some([200, 400]));
        assert_eq!(t.native(pos2(20.0, 220.0)), None);
        assert_eq!(t.screen([200, 400]), pos2(310.0, 220.0));
    }
    #[test]
    fn arrows_are_native_and_candidate_never_adopts_implicitly() {
        let mut p = GeometryPanel::default();
        p.sync("project", "v1", [800, 600], None);
        p.source = Some([400, 300]);
        p.target = Some([407, 300]);
        p.label = "整体下颌".into();
        p.add_drag().unwrap();
        p.regions.push(Region {
            id: "body".into(),
            kind: "body".into(),
            label: "颈肩身体整体".into(),
            rect: [100, 100, 600, 400],
        });
        let q = p.preview_request().unwrap();
        assert_eq!(q["op"], "geometry_preview");
        assert_eq!(q["scope"], "body");
        assert_eq!(q["drags"][0]["source"], json!([400, 300]));
        assert_eq!(q["drags"][0]["target"], json!([407, 300]));
        assert!(q.get("adopt").is_none());
        assert_eq!(p.source, None);
        assert_eq!(p.target, None);
    }
    #[test]
    fn master_changes_clear_arrows_masks_and_staged_evidence() {
        let mut p = GeometryPanel::default();
        p.sync("p", "v1", [800, 600], None);
        p.mask_id = "old".into();
        p.preview_version = "v2".into();
        p.source = Some([400, 300]);
        p.target = Some([407, 300]);
        p.add_drag().unwrap();
        p.sync("p", "v3", [800, 600], None);
        assert!(p.drags.is_empty());
        assert!(p.preview_version.is_empty());
        assert!(p.mask_id.is_empty());
        assert_eq!(p.view, "editor");
    }
    #[test]
    fn only_typed_geometry_results_load_raster_assets() {
        let response = json!({"result":{"path":"delivery.psd","report":{"before_path":"before.png","after_path":"after.png"},"displacement_preview_path":"field.png"}});
        assert!(asset_paths("export_psd", &response).is_empty());
        assert!(asset_paths("retouch_preview", &response).is_empty());
        assert_eq!(asset_paths("geometry_preview", &response).len(), 3);
    }
    #[test]
    fn boundary_and_zero_length_controls_cannot_be_added() {
        let mut p = GeometryPanel::default();
        p.sync("p", "v1", [800, 600], None);
        p.source = Some([2, 2]);
        p.target = Some([3, 2]);
        assert!(p.add_drag().is_err());
        p.source = Some([400, 300]);
        p.target = p.source;
        assert!(p.add_drag().is_err());
        assert!(p.drags.is_empty());
    }
    #[test]
    fn control_ids_remain_unique_after_removal() {
        let mut p = GeometryPanel::default();
        p.sync("p", "v1", [800, 600], None);
        for x in [400, 420] {
            p.source = Some([x, 300]);
            p.target = Some([x + 7, 300]);
            p.add_drag().unwrap();
        }
        let second = p.drags.pop().unwrap().id;
        p.source = Some([440, 300]);
        p.target = Some([447, 300]);
        p.add_drag().unwrap();
        assert_ne!(second, p.drags.last().unwrap().id);
    }
    #[test]
    fn scope_requires_corresponding_named_context() {
        let mut p = GeometryPanel::default();
        p.sync("p", "v1", [800, 600], None);
        p.source = Some([400, 300]);
        p.target = Some([407, 300]);
        p.add_drag().unwrap();
        assert!(p.preview_request().is_err());
        p.regions.push(Region {
            id: "face".into(),
            kind: "face".into(),
            label: "面部整体".into(),
            rect: [100, 100, 400, 400],
        });
        assert!(p.preview_request().is_err());
        p.scope = "face".into();
        assert!(p.preview_request().is_ok());
    }
    #[test]
    fn actual_clicks_add_native_source_target_and_linkage_region() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "geometry-click",
            egui::ColorImage::from_rgba_unmultiplied([80, 60], &vec![255; 80 * 60 * 4]),
            egui::TextureOptions::LINEAR,
        );
        let mut p = GeometryPanel::default();
        p.sync("p", "v1", [800, 600], Some(&tex));
        let frame = |p: &mut GeometryPanel, events| {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| p.canvas(ui, 600.0, 0.0),
            );
            o.textures_delta.clear();
        };
        frame(&mut p, vec![]);
        let r = p.controls["image_rect"].as_array().unwrap();
        let min = pos2(r[0].as_f64().unwrap() as f32, r[1].as_f64().unwrap() as f32);
        let size = vec2(
            r[2].as_f64().unwrap() as f32 - min.x,
            r[3].as_f64().unwrap() as f32 - min.y,
        );
        let at = |x: f32, y: f32| min + vec2(x / 800.0 * size.x, y / 600.0 * size.y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for pos in [at(400.0, 300.0), at(408.0, 300.0)] {
            frame(
                &mut p,
                vec![egui::Event::PointerMoved(pos), button(pos, true)],
            );
            frame(&mut p, vec![button(pos, false)]);
        }
        assert!(
            p.source
                .is_some_and(|v| (v[0] - 400).abs() <= 1 && (v[1] - 300).abs() <= 1)
        );
        assert!(
            p.target
                .is_some_and(|v| (v[0] - 408).abs() <= 1 && (v[1] - 300).abs() <= 1)
        );
        p.add_drag().unwrap();
        p.tool = Tool::Region;
        let a = at(150.0, 150.0);
        let b = at(650.0, 450.0);
        frame(&mut p, vec![egui::Event::PointerMoved(a), button(a, true)]);
        frame(&mut p, vec![egui::Event::PointerMoved(b)]);
        frame(&mut p, vec![button(b, false)]);
        assert_eq!(p.regions.len(), 1);
        assert_eq!(
            p.preview_request().unwrap()["control_regions"][0]["kind"],
            "body"
        );
    }
    #[test]
    fn geometry_editor_fits_native_master_below_controls() {
        for height in [480.0, 640.0] {
            let ctx = egui::Context::default();
            let tex = ctx.load_texture(
                "geometry-fit",
                egui::ColorImage::from_rgba_unmultiplied([20, 40], &vec![255; 20 * 40 * 4]),
                egui::TextureOptions::LINEAR,
            );
            let mut p = GeometryPanel::default();
            p.sync("p", "v1", [1000, 2000], Some(&tex));
            for _ in 0..2 {
                let mut o = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, height))),
                        ..Default::default()
                    },
                    |ui| {
                        let top = ui.cursor().top();
                        let _ = p.ui(ui, height, top);
                    },
                );
                o.textures_delta.clear();
            }
            let canvas = p.controls["canvas_rect"].as_array().unwrap();
            let image = p.controls["image_rect"].as_array().unwrap();
            assert!(canvas[3].as_f64().unwrap() <= f64::from(height) - 20.0);
            assert!(image[1].as_f64().unwrap() >= canvas[1].as_f64().unwrap());
            assert!(image[3].as_f64().unwrap() <= canvas[3].as_f64().unwrap());
            for key in [
                "scope_picker_rect",
                "region_kind_picker_rect",
                "region_tool_rect",
                "preview_button_rect",
            ] {
                assert!(p.controls.get(key).is_some());
            }
        }
    }
    #[test]
    fn continuous_stack_recomputes_saved_operations_without_old_arrow_overlay() {
        let ctx = egui::Context::default();
        let mut p = GeometryPanel::default();
        p.sync("p", "v3", [800, 600], None);
        let op = json!({"id":"g1","scope":"body","strength":0.8,"drags":[{"id":"d1","label":"轮廓","source":[400,300],"target":[408,300],"radius":80}],"control_regions":[{"id":"r1","kind":"body","label":"完整身体关联","rect":[100,100,600,400]}]});
        p.completed("render_stack_defaults",&json!({"result":{"eligible":true,"base_version":"v1","stable_base":{"id":"v1"},"operations":[op],"mask_id":"stable-mask"}}),vec![],&ctx);
        assert!(p.drags.is_empty());
        assert!(p.regions.is_empty());
        assert_eq!(p.stack_operations.len(), 1);
        p.stack_operations[0]["strength"] = json!(0.4);
        let q = p.stack_preview_request().unwrap();
        assert_eq!(q["expected_version"], "v3");
        assert_eq!(q["base_version"], "v1");
        assert_eq!(q["operations"][0]["strength"], 0.4);
        assert_eq!(q["mask_id"], "stable-mask");
        assert!(q.get("feather").is_none());
        assert!(q.get("adopt").is_none());
        p.stack_operations.clear();
        assert_eq!(p.stack_preview_request().unwrap()["operations"], json!([]));
        p.sync("p", "v4", [800, 600], None);
        assert!(p.stack.is_null());
        assert!(p.stack_preview_request().is_err());
    }
    #[test]
    fn stack_edit_clears_old_candidate_before_another_adopt() {
        let mut p = GeometryPanel::default();
        p.sync("p", "v3", [800, 600], None);
        p.stack = json!({"eligible":true,"base_version":"v1"});
        p.stack_operations = vec![json!({"id":"g1","strength":0.7})];
        let old = p.recipe();
        p.preview_version = "v4".into();
        p.stack_operations[0]["strength"] = json!(0.3);
        assert_ne!(old, p.recipe());
        p.invalidate_candidate();
        assert!(p.preview_version.is_empty());
        assert_eq!(p.view, "editor");
        assert!(p.stack_preview_request().is_ok());
    }
}
