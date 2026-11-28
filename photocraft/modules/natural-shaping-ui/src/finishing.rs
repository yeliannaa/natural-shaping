//! Native noise finishing and separately reviewed size deliveries.
use super::{PreviewPixels, s};
use egui::{Color32, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Zone {
    id: String,
    rect: [i32; 4],
    luma: f64,
    chroma: f64,
    preserve_details: f64,
    feather: f64,
}
pub struct FinishingPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    texture: Option<TextureHandle>,
    view: String,
    zones: Vec<Zone>,
    index: usize,
    next: u64,
    luma: f64,
    chroma: f64,
    preserve: f64,
    feather: f64,
    host: bool,
    masks: Vec<Value>,
    mask: String,
    drag_start: Option<[i32; 2]>,
    preview_version: String,
    report: Value,
    diagnostics: Value,
    comparison: bool,
    blend: f32,
    scale: f64,
    target: [u32; 2],
    method: String,
    sharpen: f64,
    details: Vec<[i32; 4]>,
    resize: Value,
    assets: BTreeMap<String, (String, TextureHandle)>,
    crop_index: usize,
    native: bool,
    seen: BTreeSet<String>,
    observed: BTreeSet<String>,
    coverage: BTreeMap<String, BTreeSet<[u8; 2]>>,
    notes: String,
    review_state: String,
    export_directory: String,
    accepted_source: bool,
    message: String,
    error: bool,
    controls: Value,
    scroll_top: bool,
    navigate: Option<String>,
    pending_noise_fence: Option<Value>,
    pending_resize_fence: Option<Value>,
}
impl Default for FinishingPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            texture: None,
            view: "noise".into(),
            zones: vec![],
            index: 0,
            next: 1,
            luma: 0.0,
            chroma: 0.0,
            preserve: 0.8,
            feather: 12.0,
            host: false,
            masks: vec![],
            mask: String::new(),
            drag_start: None,
            preview_version: String::new(),
            report: Value::Null,
            diagnostics: Value::Null,
            comparison: false,
            blend: 1.0,
            scale: 1.0,
            target: [1, 1],
            method: "lanczos".into(),
            sharpen: 0.0,
            details: vec![],
            resize: Value::Null,
            assets: BTreeMap::new(),
            crop_index: 0,
            native: true,
            seen: BTreeSet::new(),
            observed: BTreeSet::new(),
            coverage: BTreeMap::new(),
            notes: String::new(),
            review_state: "passed".into(),
            export_directory: String::new(),
            accepted_source: false,
            message: String::new(),
            error: false,
            controls: json!({}),
            scroll_top: false,
            navigate: None,
            pending_noise_fence: None,
            pending_resize_fence: None,
        }
    }
}
impl FinishingPanel {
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
        if self.project != project || self.base != base || self.dimensions != dimensions {
            self.reset();
            self.project = project.into();
            self.base = base.into();
            self.dimensions = dimensions;
            self.target = dimensions;
        }
        if let Some(t) = texture {
            self.texture = Some(t.clone());
        }
    }
    pub fn take_scroll_to_top(&mut self) -> bool {
        std::mem::take(&mut self.scroll_top)
    }
    pub fn take_tab(&mut self) -> Option<String> {
        self.navigate.take()
    }
    pub fn is_comparison(&self) -> bool {
        self.comparison && self.noise_ready()
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"expected_version":self.base,"dimensions":self.dimensions,"view":self.view,
        "zones":self.zones,"zone_index":self.index,"luma":self.luma,"chroma":self.chroma,"preserve_details":self.preserve,"feather":self.feather,
        "use_host":self.host,"mask_id":self.mask,"preview_version":self.preview_version,"report":self.report,"diagnostics":self.diagnostics,
        "comparison":self.comparison,"resize":self.resize,"scale":self.scale,"target_size":self.target,"method":self.method,"sharpen":self.sharpen,
        "detail_rects":self.details,"crop_index":self.crop_index,"native":self.native,"seen_assets":self.seen,"observed_assets":self.observed,
        "notes":self.notes,"review_state":self.review_state,"output_directory":self.export_directory,"require_accepted":self.accepted_source,
        "assets":self.assets.iter().map(|(k,(p,t))|json!({"role":k,"path":p,"size":t.size()})).collect::<Vec<_>>(),
        "controls":self.controls,"message":self.message,"error":self.error})
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn noise_recipe(&self) -> Value {
        json!({"zones":self.zones,"host":self.host,"mask":self.mask})
    }
    fn resize_recipe(&self) -> Value {
        json!({"target":self.target,"method":self.method,"sharpen":self.sharpen,"details":self.details})
    }
    fn clear_noise(&mut self) {
        self.preview_version.clear();
        self.report = Value::Null;
        self.diagnostics = Value::Null;
        self.comparison = false;
        self.assets.retain(|k, _| !k.starts_with("noise-"));
    }
    fn clear_resize(&mut self) {
        self.resize = Value::Null;
        self.seen.clear();
        self.observed.clear();
        self.coverage.clear();
        self.notes.clear();
        self.crop_index = 0;
        self.assets.retain(|k, _| !k.starts_with("resize-"));
    }
    pub fn aborted(&mut self, message: &str) {
        self.pending_noise_fence = None;
        self.pending_resize_fence = None;
        self.clear_noise();
        self.clear_resize();
        self.error = true;
        self.message = message.into();
    }
    pub fn submitted(&mut self, request: &Value) {
        match s(request, "op") {
            "finishing_preview" => self.pending_noise_fence = Some(self.noise_recipe()),
            "resize_prepare" | "resize_preview" | "resize_review" => {
                self.pending_resize_fence = Some(self.resize_recipe())
            }
            _ => {}
        }
    }
    fn noise_ready(&self) -> bool {
        !self.preview_version.is_empty()
            && self.assets.contains_key("noise-before")
            && self.assets.contains_key("noise-after")
    }
    fn noise_request(&self) -> Result<Value, String> {
        if self.zones.is_empty() {
            return Err("请在原图框出要降噪的材质区域。".into());
        }
        let mut q = self.request("finishing_preview");
        q["zones"] = json!(self.zones);
        if !self.mask.is_empty() {
            q["mask_id"] = json!(self.mask);
        }
        if self.host {
            q["photocraft_cli"] = json!("__configured_host_cli__");
        }
        Ok(q)
    }
    fn resize_request(&self) -> Result<Value, String> {
        if self.target[0] == 0
            || self.target[1] == 0
            || u64::from(self.target[0]) * u64::from(self.target[1]) > 40_000_000
        {
            return Err("尺寸需为正整数，总输出不得超过4000万像素。".into());
        }
        let mut q = self.request("resize_prepare");
        q["target_size"] = json!(self.target);
        q["method"] = json!(self.method);
        q["sharpen"] = json!(self.sharpen);
        if !self.details.is_empty() {
            q["detail_rects"] = json!(self.details);
        }
        Ok(q)
    }
    fn required_assets(&self) -> Vec<(String, String)> {
        let mut out = vec![];
        if let Some(hash) = self
            .resize
            .pointer("/whole_preview/sha256")
            .and_then(Value::as_str)
        {
            out.push(("resize-whole".into(), hash.into()));
        }
        if let Some(crops) = self.resize["crops"].as_array() {
            for (i, crop) in crops.iter().enumerate() {
                for side in ["before", "after"] {
                    if let Some(hash) = crop
                        .pointer(&format!("/{side}/sha256"))
                        .and_then(Value::as_str)
                    {
                        out.push((format!("resize-crop-{i}-{side}"), hash.into()));
                    }
                }
            }
        }
        out
    }
    fn review_request(&self) -> Result<Value, String> {
        let required: BTreeSet<_> = self.required_assets().into_iter().map(|(_, h)| h).collect();
        if s(&self.resize, "id").is_empty()
            || required.is_empty()
            || required != self.observed
            || !required.is_subset(&self.seen)
            || !self.resize_pixels_ready()
            || self.notes.trim().is_empty()
        {
            return Err("请实际查看整图及每一对原尺寸裁片，逐图确认并填写观察说明。".into());
        }
        let mut q = self.request("resize_review");
        q["resize_id"] = json!(s(&self.resize, "id"));
        q["state"] = json!(self.review_state);
        q["notes"] = json!(self.notes.trim());
        q["observed_assets"] = json!(self.observed);
        Ok(q)
    }
    fn resize_pixels_ready(&self) -> bool {
        let required = self.required_assets();
        let size = |v: &Value| -> Option<[usize; 2]> {
            Some([
                v["width"].as_u64()? as usize,
                v["height"].as_u64()? as usize,
            ])
        };
        let mut expected = BTreeMap::new();
        if let Some(size) = size(&self.resize["whole_preview"]) {
            expected.insert("resize-whole".to_string(), size);
        }
        if let Some(crops) = self.resize["crops"].as_array() {
            for (index, crop) in crops.iter().enumerate() {
                for side in ["before", "after"] {
                    if let Some(size) = size(&crop[side]) {
                        expected.insert(format!("resize-crop-{index}-{side}"), size);
                    }
                }
            }
        }
        !required.is_empty()
            && required.iter().all(|(role, _)| {
                self.assets
                    .get(role)
                    .is_some_and(|(_, t)| expected.get(role) == Some(&t.size()))
            })
    }
    fn export_request(&self) -> Result<Value, String> {
        if s(&self.resize, "id").is_empty() || self.export_directory.trim().is_empty() {
            return Err("请先准备尺寸候选并选择一个新的输出目录。".into());
        }
        let mut q = self.request("resize_export");
        q["resize_id"] = json!(s(&self.resize, "id"));
        q["output_directory"] = json!(self.export_directory.trim());
        q["require_accepted"] = json!(self.accepted_source);
        Ok(q)
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        let r = &response["result"];
        if op == "finishing_preview"
            && let Some(fence) = self.pending_noise_fence.take()
            && fence != self.noise_recipe()
        {
            self.clear_noise();
            self.message = "分区参数已改变，未显示旧参数的降噪结果；请按当前草稿重新预览。".into();
            self.error = false;
            return;
        }
        if matches!(op, "resize_prepare" | "resize_preview" | "resize_review")
            && let Some(fence) = self.pending_resize_fence.take()
            && fence != self.resize_recipe()
        {
            self.clear_resize();
            self.message = "尺寸参数已改变，未载入旧参数的派生图；请按当前草稿重新准备。".into();
            self.error = false;
            return;
        }
        if op == "quality_state" {
            self.masks = r["masks"].as_array().cloned().unwrap_or_default();
            if !self.mask.is_empty()
                && !self
                    .masks
                    .iter()
                    .any(|m| s(m, "id") == self.mask && s(m, "base_version") == self.base)
            {
                self.mask.clear();
                self.clear_noise();
            }
        }
        if op == "finishing_preview" {
            self.clear_noise();
            if s(&r["report"], "reference_version") != self.base {
                self.aborted("降噪结果与当前底图不同，请重新读取。");
                return;
            }
            self.preview_version = s(&r["version"], "id").into();
            self.report = r["report"].clone();
            self.diagnostics = r["diagnostics"].clone();
            if let Ok(zones) =
                serde_json::from_value::<Vec<Zone>>(r["version"]["parameters"]["zones"].clone())
            {
                self.zones = zones;
                self.index = 0;
            }
            let parameters = &r["version"]["parameters"];
            self.mask = s(parameters, "mask_id").into();
            self.host = parameters["engines"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|engine| s(engine, "engine") == "photocraft_guided");
            self.crop_index = 0;
            self.scroll_top = true;
        }
        if matches!(op, "resize_prepare" | "resize_preview" | "resize_review") {
            if s(&r["resize"], "source_version") != self.base {
                self.aborted("尺寸派生物对应的底图已改变，请重新准备。");
                return;
            }
            let changed = s(&r["resize"], "id") != s(&self.resize, "id")
                || r["resize"]["image"] != self.resize["image"];
            if changed {
                self.clear_resize();
            }
            self.resize = r["resize"].clone();
            self.assets.retain(|role, _| !role.starts_with("resize-"));
        }
        for (role, p) in assets {
            let valid = p.width > 0
                && p.height > 0
                && p.width.checked_mul(p.height).and_then(|n| n.checked_mul(4))
                    == Some(p.pixels.len());
            if !valid {
                self.assets.remove(&role);
                continue;
            }
            let tex = ctx.load_texture(
                format!("finishing-{role}-{}", p.path),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::LINEAR,
            );
            if role == "noise-before" {
                self.texture = Some(tex.clone());
            }
            self.assets.insert(role, (p.path, tex));
        }
        if op == "finishing_preview" {
            let d = self.dimensions.map(|n| n as usize);
            if !["noise-before", "noise-after"]
                .iter()
                .all(|k| self.assets.get(*k).is_some_and(|(_, t)| t.size() == d))
            {
                self.aborted("本轮降噪对照图未成功解码，旧候选已清除。");
                return;
            }
            self.comparison = true;
        }
        if matches!(op, "resize_prepare" | "resize_preview" | "resize_review") {
            if let Ok(target) =
                serde_json::from_value::<[u32; 2]>(r["resize"]["target_size"].clone())
            {
                self.target = target;
                self.scale = f64::from(target[0]) / f64::from(self.dimensions[0].max(1));
            }
            self.method = s(&r["resize"], "method").into();
            self.sharpen = r["resize"]["sharpen"].as_f64().unwrap_or(0.0);
            if matches!(op, "resize_prepare" | "resize_preview") {
                self.view = "resize".into();
                self.scroll_top = true;
            }
        }
        if matches!(op, "resize_prepare" | "resize_preview" | "resize_review")
            && !self.resize_pixels_ready()
        {
            self.observed.clear();
            self.error = true;
            self.message = "尺寸输出的整图或细节未成功解码，请重新读取后再复核。".into();
            return;
        }
        if handles_response(op) {
            self.error = false;
            self.message = "已更新，请检查全图观感与原尺寸纹理。".into();
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        viewport_height: f32,
        content_top: f32,
    ) -> Option<Value> {
        self.controls = json!({"panel_clip_rect":rect(ui.clip_rect())});
        let mut request = None;
        if self.project.is_empty() || self.base.is_empty() {
            ui.label("请先打开自然美型项目。");
            return None;
        }
        let old_noise = self.noise_recipe();
        let old_resize = self.resize_recipe();
        if self.is_comparison() {
            self.noise_comparison(ui);
            return None;
        }
        ui.strong("画质与尺寸收尾");
        ui.small(format!(
            "当前底图 {} · {}×{}",
            self.base, self.dimensions[0], self.dimensions[1]
        ));
        ui.horizontal_wrapped(|ui| {
            for (key, label) in [("noise", "同尺寸分区降噪"), ("resize", "尺寸输出与复核")]
            {
                let b = ui.selectable_value(&mut self.view, key.into(), label);
                self.controls[format!("{key}_tab_rect")] = rect(b.rect);
                if b.clicked() {
                    self.drag_start = None;
                }
            }
            let b = ui.button("读取边界参数");
            self.controls["defaults_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("finishing_defaults"));
            }
        });
        if self.view == "noise" {
            self.noise_editor(ui, &mut request);
            self.canvas(ui, viewport_height, content_top);
        } else {
            self.resize_editor(ui, &mut request);
            if self.resize.is_null() {
                self.canvas(ui, viewport_height, content_top);
            } else {
                self.resize_view(ui, &mut request);
            }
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
        if self.noise_recipe() != old_noise {
            self.clear_noise();
        }
        if self.resize_recipe() != old_resize {
            self.clear_resize();
        }
        request
    }
    fn noise_editor(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        ui.small(
            "在原图框选皮肤、假发、暗衣或背景；分区从同一底图保边处理，眼唇与布纹需看原尺寸。",
        );
        ui.horizontal_wrapped(|ui| {
            let b = ui.checkbox(&mut self.host, "显式使用已配置的 PhotoCraft CPU 滤镜");
            self.controls["host_rect"] = rect(b.rect);
            let b = ui.button("读取保护蒙版");
            self.controls["masks_refresh_rect"] = rect(b.rect);
            if b.clicked() {
                *request = Some(self.request("quality_state"));
            }
            let b = egui::ComboBox::from_id_salt("finish-mask")
                .selected_text(if self.mask.is_empty() {
                    "分区内处理".into()
                } else {
                    format!("蒙版 {}", self.mask)
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.mask, String::new(), "分区内处理");
                    for m in &self.masks {
                        if s(m, "base_version") == self.base {
                            let id = s(m, "id");
                            ui.selectable_value(&mut self.mask, id.into(), id);
                        }
                    }
                });
            self.controls["mask_picker_rect"] = rect(b.response.rect);
        });
        ui.horizontal_wrapped(|ui| {
            for (i, z) in self.zones.iter().enumerate() {
                let b = ui.selectable_value(&mut self.index, i, &z.id);
                self.controls[format!("zone_{i}_rect")] = rect(b.rect);
            }
            let b = ui.button("移除当前分区");
            self.controls["remove_zone_rect"] = rect(b.rect);
            if b.clicked() && !self.zones.is_empty() {
                self.zones.remove(self.index.min(self.zones.len() - 1));
                self.index = 0;
            }
        });
        self.index = self.index.min(self.zones.len().saturating_sub(1));
        if let Some(z) = self.zones.get_mut(self.index) {
            zone_sliders(
                ui,
                &mut self.controls,
                &mut z.luma,
                &mut z.chroma,
                &mut z.preserve_details,
                &mut z.feather,
            );
        } else {
            zone_sliders(
                ui,
                &mut self.controls,
                &mut self.luma,
                &mut self.chroma,
                &mut self.preserve,
                &mut self.feather,
            );
        }
        ui.horizontal_wrapped(|ui| {
            let b = ui.add_enabled(
                !self.zones.is_empty(),
                egui::Button::new("生成同尺寸画质候选"),
            );
            self.controls["noise_preview_rect"] = rect(b.rect);
            if b.clicked() {
                match self.noise_request() {
                    Ok(q) => *request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
            if self.noise_ready() {
                let b = ui.button("查看降噪叠图");
                self.controls["noise_compare_rect"] = rect(b.rect);
                if b.clicked() {
                    self.comparison = true;
                    self.scroll_top = true;
                }
            }
        });
    }
    fn resize_editor(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        ui.small("等比派生输出；原项目画布继续保留，细节看源图与输出各自的1:1裁片。");
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let b = ui.add(
                egui::DragValue::new(&mut self.scale)
                    .range(0.25..=4.0)
                    .speed(0.05)
                    .prefix("倍率 ")
                    .suffix(" ×"),
            );
            self.controls["scale_rect"] = rect(b.rect);
            if b.changed() {
                changed = true;
                self.target = self
                    .dimensions
                    .map(|n| (f64::from(n) * self.scale).round().max(1.0) as u32);
            }
            let b = ui.add(
                egui::DragValue::new(&mut self.target[0])
                    .range(1..=32768)
                    .prefix("宽 "),
            );
            self.controls["width_rect"] = rect(b.rect);
            if b.changed() {
                changed = true;
                self.scale = f64::from(self.target[0]) / f64::from(self.dimensions[0].max(1));
                self.target[1] = (f64::from(self.dimensions[1]) * self.scale)
                    .round()
                    .max(1.0) as u32;
            }
            let b = ui.add(
                egui::DragValue::new(&mut self.target[1])
                    .range(1..=32768)
                    .prefix("高 "),
            );
            self.controls["height_rect"] = rect(b.rect);
            if b.changed() {
                changed = true;
                self.scale = f64::from(self.target[1]) / f64::from(self.dimensions[1].max(1));
                self.target[0] = (f64::from(self.dimensions[0]) * self.scale)
                    .round()
                    .max(1.0) as u32;
            }
        });
        if changed {
            self.clear_resize();
        }
        ui.horizontal_wrapped(|ui| {
            let b = egui::ComboBox::from_id_salt("finish-resize-method")
                .selected_text(&self.method)
                .show_ui(ui, |ui| {
                    for (method, label) in [("lanczos", "Lanczos"), ("bicubic", "Bicubic")] {
                        let b = ui.selectable_value(&mut self.method, method.into(), label);
                        self.controls[format!("method_{method}_rect")] = rect(b.rect);
                    }
                });
            self.controls["method_picker_rect"] = rect(b.response.rect);
            let b = ui.add(egui::Slider::new(&mut self.sharpen, 0.0..=1.0).text("轻锐化"));
            self.controls["sharpen_rect"] = rect(b.rect);
            let b = ui.button("清除自选细节框");
            self.controls["clear_details_rect"] = rect(b.rect);
            if b.clicked() {
                self.details.clear();
            }
        });
        ui.small(format!(
            "自选{}处原尺寸细节；未框选时检查上、中、下三个区域。",
            self.details.len()
        ));
        let b = ui.button("准备尺寸候选");
        self.controls["resize_prepare_rect"] = rect(b.rect);
        if b.clicked() {
            match self.resize_request() {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
    }
    fn canvas(&mut self, ui: &mut egui::Ui, viewport_height: f32, content_top: f32) {
        let Some(texture) = &self.texture else {
            ui.label("等待当前底图解码完成。");
            return;
        };
        let ppp = ui.ctx().pixels_per_point().max(0.5);
        let height = (viewport_height - (ui.cursor().top() - content_top) - 32.0)
            .clamp(360.0 / ppp, 720.0 / ppp);
        let (canvas, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.0), height),
            Sense::click_and_drag(),
        );
        let size = vec2(
            self.dimensions[0].max(1) as f32,
            self.dimensions[1].max(1) as f32,
        );
        let scale = (canvas.width() / size.x).min(canvas.height() / size.y);
        let image = Rect::from_center_size(canvas.center(), size * scale);
        let clip = ui.clip_rect();
        self.controls["canvas_rect"] = rect(canvas);
        self.controls["image_rect"] = rect(image);
        ui.painter()
            .rect_filled(canvas, 0.0, Color32::from_gray(22));
        ui.painter().image(
            texture.id(),
            image,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        let rectangles: Vec<_> = if self.view == "noise" {
            self.zones.iter().map(|z| z.rect).collect()
        } else {
            self.details.clone()
        };
        for r in rectangles {
            ui.painter().rect_stroke(
                Rect::from_min_size(
                    image.min + vec2(r[0] as f32, r[1] as f32) * scale,
                    vec2(r[2] as f32, r[3] as f32) * scale,
                ),
                0.0,
                Stroke::new(1.5, Color32::LIGHT_BLUE),
                StrokeKind::Inside,
            );
        }
        let native = |p: Pos2| -> Option<[i32; 2]> {
            if !image.contains(p) || !clip.contains(p) {
                return None;
            }
            let at = (p - image.min) / scale;
            Some([
                at.x.floor()
                    .clamp(0.0, self.dimensions[0].saturating_sub(1) as f32) as i32,
                at.y.floor()
                    .clamp(0.0, self.dimensions[1].saturating_sub(1) as f32) as i32,
            ])
        };
        if response.drag_started() {
            self.drag_start = ui.input(|i| i.pointer.press_origin()).and_then(native);
        }
        if response.drag_stopped()
            && let Some((a, b)) = self
                .drag_start
                .take()
                .zip(response.interact_pointer_pos().and_then(native))
        {
            let rect = [
                a[0].min(b[0]),
                a[1].min(b[1]),
                (a[0] - b[0]).abs() + 1,
                (a[1] - b[1]).abs() + 1,
            ];
            if self.view == "noise" && self.zones.len() < 12 {
                self.zones.push(Zone {
                    id: format!("zone-{}", self.next),
                    rect,
                    luma: self.luma,
                    chroma: self.chroma,
                    preserve_details: self.preserve,
                    feather: self.feather,
                });
                self.next += 1;
                self.index = self.zones.len() - 1;
                self.clear_noise();
            } else if self.view == "resize" && self.details.len() < 12 {
                if rect[2] > 1024 || rect[3] > 1024 {
                    self.message = "原尺寸细节框每边最多1024px，请缩小范围。".into();
                    self.error = true;
                } else {
                    self.details.push(rect);
                    self.clear_resize();
                }
            }
        }
    }
    fn noise_comparison(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("同尺寸画质 · 原图与候选");
            let b = ui.button("返回分区调整");
            self.controls["noise_editor_rect"] = rect(b.rect);
            if b.clicked() {
                self.comparison = false;
                self.scroll_top = true;
            }
            let b = ui.button("进入精修验收");
            self.controls["review_rect"] = rect(b.rect);
            if b.clicked() {
                self.navigate = Some("review".into());
            }
            let b = ui.add(egui::Slider::new(&mut self.blend, 0.0..=1.0).text("结果不透明度"));
            self.controls["noise_blend_rect"] = rect(b.rect);
        });
        if let (Some((_, a)), Some((_, b))) = (
            self.assets.get("noise-before"),
            self.assets.get("noise-after"),
        ) {
            let ppp = ui.ctx().pixels_per_point().max(0.5);
            let fit = (720.0 / ppp / b.size_vec2().y)
                .min(ui.available_width() / b.size_vec2().x)
                .min(1.0);
            let (r, _) = ui.allocate_exact_size(b.size_vec2() * fit, Sense::hover());
            self.controls["comparison_rect"] = rect(r);
            let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().image(a.id(), r, uv, Color32::WHITE);
            ui.painter()
                .image(b.id(), r, uv, Color32::WHITE.gamma_multiply(self.blend));
        }
        let crops = self.report["crops"].as_array().cloned().unwrap_or_default();
        self.detail_picker(ui, &crops, "noise");
        self.pair(ui, "noise", self.crop_index, false);
    }
    fn detail_picker(&mut self, ui: &mut egui::Ui, crops: &[Value], prefix: &str) {
        self.crop_index = self.crop_index.min(crops.len().saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            for (i, c) in crops.iter().enumerate() {
                let label = if s(c, "label").is_empty() {
                    format!("细节 {}", i + 1)
                } else {
                    s(c, "label").into()
                };
                let b = ui.selectable_value(&mut self.crop_index, i, label);
                self.controls[format!("{prefix}_crop_{i}_rect")] = rect(b.rect);
            }
        });
        let b = ui.checkbox(&mut self.native, "原尺寸1:1（可横纵滚动）");
        self.controls["native_rect"] = rect(b.rect);
    }
    fn pair(&mut self, ui: &mut egui::Ui, prefix: &str, index: usize, resize: bool) {
        let (Some((_, a)), Some((_, b))) = (
            self.assets.get(&format!("{prefix}-crop-{index}-before")),
            self.assets.get(&format!("{prefix}-crop-{index}-after")),
        ) else {
            ui.colored_label(
                Color32::LIGHT_RED,
                "本处原尺寸裁片未成功解码，无法确认复核。",
            );
            return;
        };
        let ppp = ui.ctx().pixels_per_point().max(0.5);
        let height = 600.0 / ppp;
        let mut rendered = Vec::new();
        let view = egui::ScrollArea::both()
            .id_salt(format!("finishing-{prefix}-pan"))
            .max_height(height)
            .min_scrolled_height(360.0 / ppp)
            .show(ui, |ui| {
                let fit = if self.native {
                    1.0 / ppp
                } else {
                    (ui.available_width() / (a.size_vec2().x + b.size_vec2().x))
                        .min(height / a.size_vec2().y.max(b.size_vec2().y))
                        .min(1.0)
                };
                ui.horizontal_top(|ui| {
                    for (side, label, t) in [
                        ("before", "源图原尺寸", a),
                        (
                            "after",
                            if resize {
                                "输出原尺寸"
                            } else {
                                "候选原尺寸"
                            },
                            b,
                        ),
                    ] {
                        ui.vertical(|ui| {
                            ui.label(format!("{label} {}×{}", t.size()[0], t.size()[1]));
                            let r = ui.add(
                                egui::Image::from_texture(t).fit_to_exact_size(t.size_vec2() * fit),
                            );
                            self.controls[format!("{prefix}_crop_{side}_image_rect")] =
                                rect(r.rect);
                            if r.rect.intersects(ui.clip_rect()) {
                                rendered.push((
                                    format!("{prefix}-crop-{index}-{side}"),
                                    r.rect,
                                    ui.clip_rect(),
                                ));
                            }
                        });
                    }
                });
            });
        self.controls["crop_viewport_rect"] = rect(view.inner_rect.intersect(ui.clip_rect()));
        self.controls["crop_scroll_rect"] = rect(view.inner_rect);
        if resize && self.native {
            for (role, image, clip) in rendered {
                self.track_visible(&role, image, clip);
            }
        }
    }
    fn mark_seen(&mut self, role: &str) {
        if let Some((_, h)) = self.required_assets().iter().find(|(r, _)| r == role) {
            self.seen.insert(h.clone());
        }
    }
    fn track_visible(&mut self, role: &str, image: Rect, clip: Rect) {
        // A one-pixel sliver does not count as viewing a native crop. Each
        // image's 16x16 display cells must have entered the actual viewport;
        // large crops can be inspected by horizontal/vertical scrolling.
        let cells = self.coverage.entry(role.into()).or_default();
        for y in 0..16u8 {
            for x in 0..16u8 {
                let p = image.min
                    + vec2(
                        image.width() * (f32::from(x) + 0.5) / 16.0,
                        image.height() * (f32::from(y) + 0.5) / 16.0,
                    );
                if clip.contains(p) {
                    cells.insert([x, y]);
                }
            }
        }
        if cells.len() == 256 {
            self.mark_seen(role);
        }
    }
    fn observed_checkbox(&mut self, ui: &mut egui::Ui, role: &str, label: &str) {
        let Some((_, hash)) = self.required_assets().into_iter().find(|(r, _)| r == role) else {
            return;
        };
        let mut checked = self.observed.contains(&hash);
        let enabled = self.seen.contains(&hash) && self.assets.contains_key(role);
        let b = ui.add_enabled(enabled, egui::Checkbox::new(&mut checked, label));
        self.controls[format!("observed_{role}_rect")] = rect(b.rect);
        if b.changed() {
            if checked {
                self.observed.insert(hash);
            } else {
                self.observed.remove(&hash);
            }
        }
    }
    fn resize_view(&mut self, ui: &mut egui::Ui, request: &mut Option<Value>) {
        ui.separator();
        ui.strong(format!("尺寸候选 {}", s(&self.resize, "id")));
        ui.small(format!(
            "源{}×{} → 输出{}×{}；{}；复核状态{}",
            self.dimensions[0],
            self.dimensions[1],
            self.resize["target_size"][0],
            self.resize["target_size"][1],
            s(&self.resize, "method"),
            s(&self.resize["visual_review"], "state")
        ));
        if let Some((_, texture)) = self.assets.get("resize-whole") {
            let fit = (720.0 / ui.ctx().pixels_per_point() / texture.size_vec2().y)
                .min(ui.available_width() / texture.size_vec2().x)
                .min(1.0);
            let b = ui.add(
                egui::Image::from_texture(texture).fit_to_exact_size(texture.size_vec2() * fit),
            );
            self.controls["resize_whole_rect"] = rect(b.rect);
            self.track_visible("resize-whole", b.rect, ui.clip_rect());
        }
        self.observed_checkbox(ui, "resize-whole", "已看完整输出的光色、整体锐度与边缘");
        let crops = self.resize["crops"].as_array().cloned().unwrap_or_default();
        self.detail_picker(ui, &crops, "resize");
        self.pair(ui, "resize", self.crop_index, true);
        for side in ["before", "after"] {
            self.observed_checkbox(
                ui,
                &format!("resize-crop-{}-{side}", self.crop_index),
                if side == "before" {
                    "已看此处源图原尺寸纹理"
                } else {
                    "已看此处输出原尺寸纹理、光晕和边缘"
                },
            );
        }
        ui.horizontal_wrapped(|ui| {
            let b = ui.selectable_value(&mut self.review_state, "passed".into(), "通过");
            self.controls["resize_passed_rect"] = rect(b.rect);
            let b = ui.selectable_value(&mut self.review_state, "failed".into(), "需调整");
            self.controls["resize_failed_rect"] = rect(b.rect);
        });
        let b = ui.add(
            egui::TextEdit::multiline(&mut self.notes)
                .hint_text("写下实际看到的发丝、睫毛、蕾丝、锐度与边缘情况")
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        self.controls["resize_notes_rect"] = rect(b.rect);
        let b = ui.add_enabled(
            self.review_request().is_ok(),
            egui::Button::new("保存本尺寸独立复核"),
        );
        self.controls["resize_review_rect"] = rect(b.rect);
        if b.clicked() {
            match self.review_request() {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let b = ui.add(
                egui::TextEdit::singleline(&mut self.export_directory)
                    .desired_width(300.0)
                    .hint_text("新的输出目录"),
            );
            self.controls["export_directory_rect"] = rect(b.rect);
            let b = ui.button("选输出目录");
            self.controls["export_choose_rect"] = rect(b.rect);
            if b.clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.export_directory = p.join("resized-delivery").to_string_lossy().into_owned();
            }
        });
        let b = ui.checkbox(
            &mut self.accepted_source,
            "按已验收源版导出派生图（同时检查源版与尺寸独立复核）",
        );
        self.controls["accepted_source_rect"] = rect(b.rect);
        let b = ui.add_enabled(
            self.export_request().is_ok(),
            egui::Button::new(if self.accepted_source {
                "导出已验收源的尺寸派生图"
            } else {
                "导出尺寸候选"
            }),
        );
        self.controls["resize_export_rect"] = rect(b.rect);
        if b.clicked() {
            match self.export_request() {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
    }
}
fn zone_sliders(
    ui: &mut egui::Ui,
    controls: &mut Value,
    luma: &mut f64,
    chroma: &mut f64,
    preserve: &mut f64,
    feather: &mut f64,
) {
    ui.horizontal_wrapped(|ui| {
        for (key, label, value, range) in [
            ("luma", "亮度降噪", luma, 0.0..=1.0),
            ("chroma", "色度降噪", chroma, 0.0..=1.0),
            ("details", "保留细节", preserve, 0.0..=1.0),
            ("feather", "内侧羽化px", feather, 0.0..=64.0),
        ] {
            let b = ui.add(egui::Slider::new(value, range).text(label));
            if b.is_pointer_button_down_on() {
                b.request_focus();
            }
            controls[format!("{key}_rect")] = rect(b.rect);
        }
    });
}
fn rect(r: Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "finishing_defaults"
            | "finishing_preview"
            | "resize_prepare"
            | "resize_preview"
            | "resize_review"
            | "resize_export"
            | "quality_state"
    )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    match op {
        "finishing_defaults" => Some(&[]),
        "finishing_preview" => Some(&["zones", "mask_id", "photocraft_cli"]),
        "resize_prepare" => Some(&["target_size", "method", "sharpen", "detail_rects"]),
        "resize_preview" => Some(&["resize_id"]),
        "resize_review" => Some(&["resize_id", "state", "notes", "observed_assets"]),
        "resize_export" => Some(&["resize_id", "output_directory", "require_accepted"]),
        _ => None,
    }
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    let r = &response["result"];
    let mut out = vec![];
    if op == "finishing_preview" {
        for side in ["before", "after"] {
            if let Some(p) = r
                .pointer(&format!("/report/{side}_path"))
                .and_then(Value::as_str)
            {
                out.push((format!("noise-{side}"), p.into()));
            }
        }
        if let Some(crops) = r.pointer("/report/crops").and_then(Value::as_array) {
            for (i, c) in crops.iter().enumerate() {
                for side in ["before", "after"] {
                    if let Some(p) = c.get(format!("{side}_path")).and_then(Value::as_str) {
                        out.push((format!("noise-crop-{i}-{side}"), p.into()));
                    }
                }
            }
        }
    }
    if matches!(op, "resize_prepare" | "resize_preview" | "resize_review") {
        if let Some(p) = r
            .pointer("/resize/whole_preview_path")
            .and_then(Value::as_str)
        {
            out.push(("resize-whole".into(), p.into()));
        }
        if let Some(crops) = r.pointer("/resize/crops").and_then(Value::as_array) {
            for (i, c) in crops.iter().enumerate() {
                for side in ["before", "after"] {
                    if let Some(p) = c.get(format!("{side}_path")).and_then(Value::as_str) {
                        out.push((format!("resize-crop-{i}-{side}"), p.into()));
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
    fn pixels(path: &str, size: [usize; 2]) -> PreviewPixels {
        PreviewPixels {
            slot: 0,
            path: path.into(),
            width: size[0],
            height: size[1],
            pixels: vec![255; size[0] * size[1] * 4],
        }
    }
    fn panel(ctx: &egui::Context) -> FinishingPanel {
        let mut p = FinishingPanel::default();
        let texture = ctx.load_texture(
            "finish-source",
            egui::ColorImage::from_rgba_unmultiplied([800, 600], &vec![255; 800 * 600 * 4]),
            egui::TextureOptions::LINEAR,
        );
        p.sync("p", "v1", [800, 600], Some(&texture));
        p
    }
    fn zone() -> Zone {
        Zone {
            id: "actual-region".into(),
            rect: [200, 150, 200, 150],
            luma: 0.2,
            chroma: 0.4,
            preserve_details: 0.8,
            feather: 12.0,
        }
    }
    fn noise_response() -> Value {
        json!({"result":{"version":{"id":"v2","parameters":{"zones":[zone()]}},"report":{"reference_version":"v1","before_path":"before.png","after_path":"after.png","crops":[{"before_path":"crop-a.png","after_path":"crop-b.png"}]},"diagnostics":{"changed_pixels":100}}})
    }
    fn noise(p: &mut FinishingPanel, ctx: &egui::Context) {
        p.completed(
            "finishing_preview",
            &noise_response(),
            vec![
                ("noise-before".into(), pixels("before.png", [800, 600])),
                ("noise-after".into(), pixels("after.png", [800, 600])),
                (
                    "noise-crop-0-before".into(),
                    pixels("crop-a.png", [200, 150]),
                ),
                (
                    "noise-crop-0-after".into(),
                    pixels("crop-b.png", [200, 150]),
                ),
            ],
            ctx,
        );
        assert!(p.noise_ready());
    }
    fn resize_response() -> Value {
        json!({"result":{"resize":{"id":"resize-one","source_version":"v1","target_size":[1600,1200],"method":"lanczos","sharpen":0.0,"image":{"sha256":"image-one"},"whole_preview":{"sha256":"whole-one","width":960,"height":720},"whole_preview_path":"whole.png","visual_review":{"state":"pending"},"crops":[{"id":"actual-detail","before":{"sha256":"source-detail","width":200,"height":150},"after":{"sha256":"output-detail","width":400,"height":300},"before_path":"native-before.png","after_path":"native-after.png"}]}}})
    }
    fn resized(p: &mut FinishingPanel, ctx: &egui::Context) {
        resized_as(p, ctx, "resize_prepare");
    }
    fn resized_as(p: &mut FinishingPanel, ctx: &egui::Context, op: &str) {
        p.completed(
            op,
            &resize_response(),
            vec![
                ("resize-whole".into(), pixels("whole.png", [960, 720])),
                (
                    "resize-crop-0-before".into(),
                    pixels("native-before.png", [200, 150]),
                ),
                (
                    "resize-crop-0-after".into(),
                    pixels("native-after.png", [400, 300]),
                ),
            ],
            ctx,
        );
        assert!(p.resize_pixels_ready());
    }
    fn rect_json(v: &Value) -> Rect {
        let a = v.as_array().unwrap();
        Rect::from_min_max(
            pos2(a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32),
            pos2(a[2].as_f64().unwrap() as f32, a[3].as_f64().unwrap() as f32),
        )
    }
    #[test]
    fn defaults_do_not_guess_noise_or_start_host_filter() {
        let ctx = egui::Context::default();
        let p = panel(&ctx);
        assert!(p.zones.is_empty());
        assert!(!p.host);
        assert_eq!(p.luma, 0.0);
        assert_eq!(p.chroma, 0.0);
        assert!(p.noise_request().is_err());
        assert!(p.resize.is_null());
        assert_eq!(p.target, p.dimensions);
    }
    #[test]
    fn explicit_host_and_mask_only_appear_on_requested_noise_route() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.zones.push(zone());
        let q = p.noise_request().unwrap();
        assert_eq!(q["op"], "finishing_preview");
        assert!(q.get("photocraft_cli").is_none());
        assert!(q.get("adopt").is_none());
        p.host = true;
        p.mask = "saved-mask".into();
        let q = p.noise_request().unwrap();
        assert_eq!(q["photocraft_cli"], "__configured_host_cli__");
        assert_eq!(q["mask_id"], "saved-mask");
    }
    #[test]
    fn new_source_clears_zones_masks_resize_observations_and_candidate() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        noise(&mut p, &ctx);
        resized(&mut p, &ctx);
        p.mask = "old".into();
        p.observed.insert("whole-one".into());
        p.sync("p", "v3", [800, 600], None);
        assert!(
            p.zones.is_empty()
                && p.mask.is_empty()
                && p.resize.is_null()
                && p.observed.is_empty()
                && !p.noise_ready()
        );
    }
    #[test]
    fn pending_host_thumbnail_does_not_destroy_staged_noise() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        noise(&mut p, &ctx);
        p.sync("p", "v1", [800, 600], None);
        assert!(p.noise_ready() && p.texture.is_some());
    }
    #[test]
    fn decode_failure_cannot_reuse_old_noise_or_resize_pixels() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        noise(&mut p, &ctx);
        p.completed("finishing_preview", &noise_response(), vec![], &ctx);
        assert!(!p.noise_ready() && p.error);
        resized(&mut p, &ctx);
        p.observed = p.required_assets().into_iter().map(|(_, h)| h).collect();
        p.seen = p.observed.clone();
        p.notes = "实际观察".into();
        p.completed("resize_preview", &resize_response(), vec![], &ctx);
        assert!(!p.resize_pixels_ready() && p.review_request().is_err() && p.error);
    }
    #[test]
    fn wrong_source_results_fail_closed() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        let mut r = noise_response();
        r["result"]["report"]["reference_version"] = json!("old");
        p.completed("finishing_preview", &r, vec![], &ctx);
        assert!(p.error && !p.noise_ready());
        let mut r = resize_response();
        r["result"]["resize"]["source_version"] = json!("old");
        p.completed("resize_prepare", &r, vec![], &ctx);
        assert!(p.error && p.resize.is_null());
    }
    #[test]
    fn resize_is_separate_request_without_automatic_adoption() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.target = [1600, 1200];
        p.details.push([200, 150, 200, 150]);
        let q = p.resize_request().unwrap();
        assert_eq!(q["op"], "resize_prepare");
        assert_eq!(q["target_size"], json!([1600, 1200]));
        assert_eq!(q["detail_rects"], json!([[200, 150, 200, 150]]));
        assert!(q.get("adopt").is_none());
        assert!(q.get("version_id").is_none());
    }
    #[test]
    fn resize_review_requires_each_rendered_hash_explicit_confirmation_and_notes() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        resized(&mut p, &ctx);
        assert!(p.review_request().is_err());
        p.observed = p.required_assets().into_iter().map(|(_, h)| h).collect();
        assert!(p.review_request().is_err());
        p.seen = p.observed.clone();
        assert!(p.review_request().is_err());
        p.notes = "源图细纹仍在，输出无明显光晕。".into();
        let q = p.review_request().unwrap();
        assert_eq!(q["observed_assets"].as_array().unwrap().len(), 3);
        assert_eq!(q["resize_id"], "resize-one");
        assert!(q.get("user_acceptance").is_none());
        p.observed.insert("unrelated".into());
        assert!(p.review_request().is_err());
    }
    #[test]
    fn a_sliver_is_not_marked_seen_and_scrolling_can_cover_whole_crop() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        resized(&mut p, &ctx);
        let image = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        p.track_visible(
            "resize-crop-0-after",
            image,
            Rect::from_min_size(Pos2::ZERO, vec2(1.0, 300.0)),
        );
        assert!(!p.seen.contains("output-detail"));
        p.track_visible(
            "resize-crop-0-after",
            image,
            Rect::from_min_size(Pos2::ZERO, vec2(200.0, 300.0)),
        );
        assert!(!p.seen.contains("output-detail"));
        p.track_visible(
            "resize-crop-0-after",
            image,
            Rect::from_min_size(pos2(200.0, 0.0), vec2(200.0, 300.0)),
        );
        assert!(p.seen.contains("output-detail"));
        assert!(!p.observed.contains("output-detail"));
    }
    #[test]
    fn new_derived_pixels_clear_old_review_and_asset_bindings() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        resized(&mut p, &ctx);
        p.notes = "旧图观察".into();
        p.observed.insert("whole-one".into());
        p.seen.insert("whole-one".into());
        let mut r = resize_response();
        r["result"]["resize"]["id"] = json!("resize-two");
        r["result"]["resize"]["image"]["sha256"] = json!("image-two");
        p.completed("resize_preview", &r, vec![], &ctx);
        assert!(p.notes.is_empty() && p.observed.is_empty() && p.seen.is_empty());
    }
    #[test]
    fn candidate_and_accepted_source_export_are_explicitly_distinct() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        resized(&mut p, &ctx);
        assert!(p.export_request().is_err());
        p.export_directory = "new-delivery".into();
        assert_eq!(p.export_request().unwrap()["require_accepted"], false);
        p.accepted_source = true;
        assert_eq!(p.export_request().unwrap()["require_accepted"], true);
        assert!(p.export_request().unwrap().get("state").is_none());
    }
    #[test]
    fn resized_native_crops_retain_different_sizes_at_multiple_dpis() {
        for dpi in [1.0, 1.25, 2.0] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(dpi);
            let mut p = panel(&ctx);
            resized(&mut p, &ctx);
            for _ in 0..2 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 1000.0))),
                        ..Default::default()
                    },
                    |ui| p.pair(ui, "resize", 0, true),
                );
                out.textures_delta.clear();
            }
            let a = rect_json(&p.controls["resize_crop_before_image_rect"]);
            let b = rect_json(&p.controls["resize_crop_after_image_rect"]);
            assert!((a.width() * dpi - 200.0).abs() < 0.1);
            assert!((b.width() * dpi - 400.0).abs() < 0.1);
            assert!((a.height() * dpi - 150.0).abs() < 0.1);
            assert!((b.height() * dpi - 300.0).abs() < 0.1);
            assert_ne!(a.size(), b.size());
        }
    }
    #[test]
    fn actual_box_drag_retains_press_origin_for_zone() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        let frame = |p: &mut FinishingPanel, events| {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0))),
                    events,
                    ..Default::default()
                },
                |ui| p.canvas(ui, 700.0, 0.0),
            );
            o.textures_delta.clear();
        };
        frame(&mut p, vec![]);
        let r = rect_json(&p.controls["image_rect"]);
        let at = |x: f32, y: f32| r.min + vec2(x / 800.0 * r.width(), y / 600.0 * r.height());
        let a = at(200.0, 150.0);
        let b = at(400.0, 300.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut p, vec![egui::Event::PointerMoved(a), button(a, true)]);
        frame(&mut p, vec![egui::Event::PointerMoved(b)]);
        frame(&mut p, vec![button(b, false)]);
        assert_eq!(p.zones.len(), 1);
        assert!((p.zones[0].rect[0] - 200).abs() <= 1);
        assert!((p.zones[0].rect[1] - 150).abs() <= 1);
    }
    #[test]
    fn asset_paths_never_load_exports_as_preview_and_dont_fake_equal_size_overlay() {
        assert_eq!(asset_paths("resize_prepare", &resize_response()).len(), 3);
        assert_eq!(asset_paths("finishing_preview", &noise_response()).len(), 4);
        assert!(asset_paths("export_psd", &resize_response()).is_empty());
        assert!(asset_paths("resize_export", &resize_response()).is_empty());
    }
    #[test]
    fn wrong_native_dimensions_keep_resize_review_disabled() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.completed(
            "resize_prepare",
            &resize_response(),
            vec![
                ("resize-whole".into(), pixels("whole.png", [960, 720])),
                (
                    "resize-crop-0-before".into(),
                    pixels("native-before.png", [200, 150]),
                ),
                (
                    "resize-crop-0-after".into(),
                    pixels("native-after.png", [200, 150]),
                ),
            ],
            &ctx,
        );
        assert!(!p.resize_pixels_ready() && p.error);
        assert!(p.review_request().is_err());
    }
    #[test]
    fn external_noise_callback_recovers_actual_engine_mask_and_zones() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        let q = json!({"op":"finishing_preview","project":"p","expected_version":"v1","zones":[zone()],"mask_id":"actual-mask"});
        p.submitted(&q);
        let mut r = noise_response();
        r["result"]["version"]["parameters"]["mask_id"] = json!("actual-mask");
        r["result"]["version"]["parameters"]["engines"] =
            json!([{"zone_id":"actual-region","engine":"photocraft_guided"}]);
        p.completed(
            "finishing_preview",
            &r,
            vec![
                ("noise-before".into(), pixels("before.png", [800, 600])),
                ("noise-after".into(), pixels("after.png", [800, 600])),
            ],
            &ctx,
        );
        assert!(p.noise_ready());
        assert!(p.host);
        assert_eq!(p.mask, "actual-mask");
        assert_eq!(p.zones[0].id, "actual-region");
        // A later direct CPU request must not inherit that checked host switch.
        p.submitted(&json!({"op":"finishing_preview","zones":[zone()]}));
        noise(&mut p, &ctx);
        assert!(!p.host && p.mask.is_empty());
    }
    #[test]
    fn late_noise_result_does_not_replace_new_local_parameters() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.zones.push(zone());
        p.submitted(&p.noise_request().unwrap());
        p.zones[0].luma = 0.6;
        p.clear_noise();
        p.completed(
            "finishing_preview",
            &noise_response(),
            vec![
                ("noise-before".into(), pixels("before.png", [800, 600])),
                ("noise-after".into(), pixels("after.png", [800, 600])),
            ],
            &ctx,
        );
        assert_eq!(p.zones[0].luma, 0.6);
        assert!(!p.noise_ready());
        assert!(p.message.contains("参数已改变"));
    }
    #[test]
    fn late_resize_result_does_not_override_new_size_draft() {
        let ctx = egui::Context::default();
        let mut p = panel(&ctx);
        p.submitted(&p.resize_request().unwrap());
        p.target = [1600, 1200];
        p.scale = 2.0;
        let mut r = resize_response();
        r["result"]["resize"]["target_size"] = json!([800, 600]);
        p.completed("resize_prepare", &r, vec![], &ctx);
        assert_eq!(p.target, [1600, 1200]);
        assert!(p.resize.is_null());
        assert!(p.message.contains("参数已改变"));
    }
    #[test]
    fn external_resize_callback_can_restore_new_parameters_when_draft_was_untouched() {
        let ctx = egui::Context::default();
        for op in ["resize_prepare", "resize_preview", "resize_review"] {
            let mut p = panel(&ctx);
            p.submitted(&json!({"op":op,"target_size":[1600,1200]}));
            resized_as(&mut p, &ctx, op);
            assert_eq!(p.target, [1600, 1200]);
            assert_eq!(p.scale, 2.0);
            assert!(p.resize_pixels_ready());
        }
    }
}
