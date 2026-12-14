//! Optional external visual location and offline image-guided region masks.
//! No PhotoCraft engine types or semantic landmark model are required.
use super::{PreviewPixels, s};
use egui::{Color32, Rect, Sense, Stroke, StrokeKind, TextureHandle, pos2, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ROLES: &[(&str, &str)] = &[
    ("face", "脸"),
    ("eye", "可见眼"),
    ("iris", "虹膜与美瞳"),
    ("eyelid", "眼睑"),
    ("cheek", "面颊"),
    ("lip_seam", "唇缝与嘴角"),
    ("jaw", "下颌"),
    ("fringe", "刘海与碎发"),
    ("makeup", "妆面标记"),
    ("hand", "手指与握点"),
    ("torso", "躯干"),
    ("waist_hip", "腰髋"),
    ("thigh", "大腿"),
    ("knee", "膝"),
    ("calf", "小腿"),
    ("ankle", "踝"),
    ("foot", "脚与鞋"),
    ("cloth", "衣料"),
    ("metal", "金属与反光"),
    ("lace", "蕾丝与薄纱"),
    ("prop", "道具"),
    ("background", "背景"),
    ("contact_shadow", "接触阴影"),
    ("neck", "颈部"),
    ("shoulder", "肩部"),
    ("forearm", "前臂"),
    ("wrist", "腕袖"),
    ("hair", "头发"),
    ("subject", "主体"),
    ("other", "其他"),
];

pub struct AssistPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    source_sha: String,
    task: Value,
    suggestion: Value,
    preview: Value,
    state: Value,
    regions_json: String,
    provider: String,
    index: usize,
    role: String,
    label: String,
    target: [i32; 4],
    context: [i32; 4],
    foreground: Vec<[f64; 2]>,
    background: Vec<[f64; 2]>,
    protection: Vec<[i32; 4]>,
    tool: String,
    drag_start: Option<[f64; 2]>,
    feather: f64,
    max_side: i32,
    edge_weight: f64,
    detail_enabled: bool,
    detail_radius: i32,
    detail_strength: f64,
    job: String,
    mask: String,
    saved_mask: String,
    reviewed: bool,
    overlay: bool,
    assets: BTreeMap<String, (String, TextureHandle)>,
    message: String,
    error: bool,
    controls: Value,
}

impl Default for AssistPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            source_sha: String::new(),
            task: Value::Null,
            suggestion: Value::Null,
            preview: Value::Null,
            state: Value::Null,
            regions_json: "[]".into(),
            provider: "manual".into(),
            index: 0,
            role: "wrist".into(),
            label: "可见腕袖与完整连接".into(),
            target: [0, 0, 1, 1],
            context: [0, 0, 1, 1],
            foreground: vec![],
            background: vec![],
            protection: vec![],
            tool: "target".into(),
            drag_start: None,
            feather: 2.0,
            max_side: 384,
            edge_weight: 4.0,
            detail_enabled: false,
            detail_radius: 8,
            detail_strength: 1.0,
            job: String::new(),
            mask: String::new(),
            saved_mask: String::new(),
            reviewed: false,
            overlay: false,
            assets: BTreeMap::new(),
            message: String::new(),
            error: false,
            controls: json!({}),
        }
    }
}

impl AssistPanel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(&mut self, project: &str, base: &str, dimensions: [u32; 2]) {
        if self.project != project || self.base != base {
            self.reset();
            self.project = project.into();
            self.base = base.into();
            self.target = [0, 0, dimensions[0] as i32, dimensions[1] as i32];
            self.context = self.target;
        }
        self.dimensions = dimensions;
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"source_version":self.base,"source_sha256":self.source_sha,
            "task":self.task,"suggestion":self.suggestion,"preview":self.preview,"state":self.state,
            "regions_json":self.regions_json,"provider":self.provider,"region_index":self.index,
            "role":self.role,"label":self.label,"target_rect":self.target,"context_rect":self.context,
            "foreground":self.foreground,"background":self.background,"protection":self.protection,
            "tool":self.tool,"feather":self.feather,"max_side":self.max_side,"edge_weight":self.edge_weight,
            "detail_enabled":self.detail_enabled,"detail_radius":self.detail_radius,"detail_strength":self.detail_strength,
            "job_id":self.job,"mask_id":self.mask,"saved_mask_id":self.saved_mask,"reviewed":self.reviewed,
            "assets":self.assets.iter().map(|(k,(p,t))|json!({"role":k,"path":p,"size":t.size()})).collect::<Vec<_>>(),
            "message":self.message,"error":self.error,"controls":self.controls})
    }
    pub fn aborted(&mut self, message: &str) {
        self.invalidate();
        self.error = true;
        self.message = message.into();
    }
    fn invalidate(&mut self) {
        self.preview = Value::Null;
        self.reviewed = false;
        self.saved_mask.clear();
        self.overlay = false;
        self.assets.retain(|role, _| role == "source");
    }
    fn invalidate_suggestion(&mut self) {
        self.suggestion = Value::Null;
        self.invalidate();
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn regions(&self) -> Result<Vec<Value>, String> {
        let values: Vec<Value> =
            serde_json::from_str(&self.regions_json).map_err(|e| e.to_string())?;
        if values.is_empty() || values.len() > 32 {
            return Err("请添加1至32个有明确上下文的区域。".into());
        }
        Ok(values)
    }
    fn import_request(&self) -> Result<Value, String> {
        if self.source_sha.is_empty() {
            return Err("请先准备本版实际照片的定位任务。".into());
        }
        let mut q = self.request("region_assist_import");
        q["regions"] = json!(self.regions()?);
        q["source_sha256"] = json!(self.source_sha);
        q["coordinate_size"] = json!(self.dimensions);
        q["provider"] = json!(self.provider);
        if self.provider == "external_visual_review" {
            if s(&self.task, "id").is_empty() {
                return Err("外部看图建议必须绑定实际准备任务。".into());
            }
            q["request_id"] = json!(s(&self.task, "id"));
        }
        Ok(q)
    }
    fn refine_request(&self) -> Result<Value, String> {
        let region = self
            .suggestion
            .get("regions")
            .and_then(Value::as_array)
            .and_then(|r| r.get(self.index))
            .ok_or("请先导入当前修改后的区域建议。")?;
        if self.foreground.is_empty() || self.background.is_empty() {
            return Err("请在实际照片上分别点选前景和背景。".into());
        }
        let mut q = self.request("region_assist_refine");
        q["suggestion_id"] = json!(s(&self.suggestion, "id"));
        q["region_id"] = json!(s(region, "id"));
        q["foreground"] = json!(self.foreground);
        q["background"] = json!(self.background);
        q["protect_regions"] = json!(
            self.protection
                .iter()
                .map(|r| json!({"mode":"protect","shape":"rect","rect":r}))
                .collect::<Vec<_>>()
        );
        q["feather"] = json!(self.feather);
        q["max_side"] = json!(self.max_side);
        q["edge_weight"] = json!(self.edge_weight);
        q["detail_radius"] = json!(if self.detail_enabled {
            self.detail_radius
        } else {
            0
        });
        q["detail_strength"] = json!(self.detail_strength);
        if !self.mask.is_empty() {
            q["mask_id"] = json!(self.mask);
        }
        if !self.job.is_empty() {
            q["job_id"] = json!(self.job);
        }
        Ok(q)
    }
    fn preview_matches_draft(&self, preview: &Value) -> bool {
        let Ok(request) = self.refine_request() else {
            return false;
        };
        for field in ["suggestion_id", "region_id", "protect_regions"] {
            if request[field] != preview[field] {
                return false;
            }
        }
        for field in [
            "feather",
            "max_side",
            "edge_weight",
            "detail_radius",
            "detail_strength",
        ] {
            if request[field].as_f64() != preview[field].as_f64() {
                return false;
            }
        }
        for field in ["job_id", "mask_id"] {
            if s(&request, field) != s(preview, field) {
                return false;
            }
        }
        for field in ["foreground", "background"] {
            let Ok(mut wanted) = serde_json::from_value::<Vec<[f64; 2]>>(request[field].clone())
            else {
                return false;
            };
            for point in &mut wanted {
                point[0] = (point[0] + 0.5).floor();
                point[1] = (point[1] + 0.5).floor();
            }
            let Ok(observed) = serde_json::from_value::<Vec<[f64; 2]>>(preview[field].clone())
            else {
                return false;
            };
            if wanted != observed {
                return false;
            }
        }
        s(preview, "source_version") == self.base
    }
    fn confirm_request(&self) -> Result<Value, String> {
        if !self.reviewed || s(&self.preview, "id").is_empty() || self.job.is_empty() {
            return Err("请检查实际蒙版预览、选择本版已有任务，并勾选已复核后再保存。".into());
        }
        let mut q = self.request("region_assist_confirm");
        q["preview_id"] = json!(s(&self.preview, "id"));
        q["job_id"] = json!(self.job);
        q["reviewed"] = json!(true);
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
        if op == "region_assist_refine" && !self.preview_matches_draft(&r["preview"]) {
            self.aborted("参数或源图已变化，已丢弃旧蒙版回调；请重新生成预览。");
            return;
        }
        if op == "region_assist_capabilities" {
            self.source_sha = s(r, "source_sha256").into();
        }
        if let Some(task) = r
            .get("task")
            .filter(|t| s(t, "source_version") == self.base)
        {
            self.task = task.clone();
            self.source_sha = s(task, "source_sha256").into();
        }
        if let Some(suggestion) = r
            .get("suggestion")
            .filter(|t| s(t, "source_version") == self.base)
        {
            self.invalidate_suggestion();
            self.suggestion = suggestion.clone();
            self.source_sha = s(suggestion, "source_sha256").into();
            if let Some(regions) = suggestion.get("regions") {
                self.regions_json = regions.to_string();
            }
            self.index = 0;
            self.select_region();
        }
        if let Some(preview) = r
            .get("preview")
            .filter(|t| s(t, "source_version") == self.base)
        {
            self.preview = preview.clone();
            if let Ok(points) = serde_json::from_value(preview["foreground"].clone()) {
                self.foreground = points;
            }
            if let Ok(points) = serde_json::from_value(preview["background"].clone()) {
                self.background = points;
            }
            self.job = s(preview, "job_id").into();
            self.reviewed = false;
            self.overlay = true;
            self.saved_mask.clear();
        }
        if op == "region_assist_state" {
            self.state = r.clone();
        }
        if op == "region_assist_confirm" {
            self.saved_mask = s(&r["mask"], "id").into();
            self.reviewed = false;
        }
        for (role, p) in assets {
            let tex = ctx.load_texture(
                format!("natural-shaping-assist-{role}"),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::LINEAR,
            );
            self.assets.insert(role, (p.path, tex));
        }
        if handles_response(op) {
            self.error = false;
            self.message = "区域辅助已更新；蓝色为拟修改区域，橙色为硬保护。".into();
        }
    }
    fn select_region(&mut self) {
        if let Some(region) = self
            .suggestion
            .get("regions")
            .and_then(Value::as_array)
            .and_then(|r| r.get(self.index))
            .cloned()
        {
            self.role = s(&region, "role").into();
            self.label = s(&region, "label").into();
            if let Ok(r) = serde_json::from_value::<[i32; 4]>(region["rect"].clone()) {
                self.target = r;
            }
            if let Ok(r) = serde_json::from_value::<[i32; 4]>(region["context_rect"].clone()) {
                self.context = r;
            }
            self.foreground.clear();
            self.background.clear();
            self.protection.clear();
            self.invalidate();
        }
    }
    fn add_region(&mut self) {
        let mut regions: Vec<Value> = serde_json::from_str(&self.regions_json).unwrap_or_default();
        let id = format!("region-{}", regions.len() + 1);
        let mut item = regions.get(self.index).cloned().unwrap_or(json!({"id":id}));
        item["label"] = json!(self.label);
        item["role"] = json!(self.role);
        item["rect"] = json!(self.target);
        item["context_rect"] = json!(self.context);
        if self.index < regions.len() {
            regions[self.index] = item;
        } else {
            regions.push(item);
            self.index = regions.len() - 1;
        }
        self.regions_json = json!(regions).to_string();
        self.invalidate_suggestion();
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        _selected_version: &str,
    ) -> Option<Value> {
        self.controls = json!({"panel_clip_rect":rect(ui.clip_rect())});
        if self.project.is_empty() || self.base.is_empty() {
            ui.label("请先创建或打开自然美型项目。");
            return None;
        }
        let mut request = None;
        ui.heading("区域辅助与贴边蒙版");
        ui.label("先由执行者看本版照片提供定位建议，再用真实像素与前／背景点生成可修正蒙版。");
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("准备看图定位");
            self.controls["prepare_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("region_assist_prepare"));
            }
            let b = ui.button("读取能力与原图");
            self.controls["capabilities_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("region_assist_capabilities"));
            }
            let b = ui.button("读取记录");
            self.controls["state_rect"] = rect(b.rect);
            if b.clicked() {
                request = Some(self.request("region_assist_state"));
            }
        });
        if !self.task.is_null() {
            ui.label(format!(
                "看图任务：{} · 原图{}×{}",
                s(&self.task, "id"),
                self.dimensions[0],
                self.dimensions[1]
            ));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("建议来源");
            egui::ComboBox::from_id_salt("assist-provider")
                .selected_text(&self.provider)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.provider, "manual".into(), "人工校正");
                    ui.selectable_value(
                        &mut self.provider,
                        "external_visual_review".into(),
                        "执行者实际看图",
                    );
                    ui.selectable_value(&mut self.provider, "external".into(), "其他定位工具");
                });
            if let Some(regions) = self.suggestion.get("regions").and_then(Value::as_array) {
                let previous = self.index;
                egui::ComboBox::from_id_salt("assist-region")
                    .selected_text(format!("区域{}", self.index + 1))
                    .show_ui(ui, |ui| {
                        for (index, region) in regions.iter().enumerate() {
                            ui.selectable_value(&mut self.index, index, s(region, "label"));
                        }
                    });
                if previous != self.index {
                    self.select_region();
                }
            }
        });
        let region_section = ui.collapsing("导入／编辑原图坐标建议", |ui| {
            let b = ui.add(
                egui::TextEdit::multiline(&mut self.regions_json)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
            self.controls["regions_json_rect"] = rect(b.rect);
            if b.changed() {
                self.invalidate_suggestion();
            }
        });
        self.controls["regions_section_rect"] = rect(region_section.header_response.rect);
        let mut metadata_changed = false;
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("assist-role")
                .selected_text(&self.role)
                .show_ui(ui, |ui| {
                    for (role, label) in ROLES {
                        metadata_changed |= ui
                            .selectable_value(&mut self.role, (*role).into(), *label)
                            .changed();
                    }
                });
            metadata_changed |= ui.text_edit_singleline(&mut self.label).changed();
        });
        if metadata_changed {
            self.invalidate_suggestion();
        }
        let mut dirty = false;
        dirty |= rect_editor(
            ui,
            "目标区",
            &mut self.target,
            self.dimensions,
            &mut self.controls,
            "target",
        );
        dirty |= rect_editor(
            ui,
            "完整上下文",
            &mut self.context,
            self.dimensions,
            &mut self.controls,
            "context",
        );
        if dirty {
            self.invalidate_suggestion();
        }
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("新增区域");
            self.controls["new_region_rect"] = rect(b.rect);
            if b.clicked() {
                self.index =
                    serde_json::from_str::<Vec<Value>>(&self.regions_json).map_or(0, |v| v.len());
                self.invalidate_suggestion();
            }
            let b = ui.button("将当前框写入区域建议");
            self.controls["write_region_rect"] = rect(b.rect);
            if b.clicked() {
                self.add_region();
            }
            let b = ui.button("导入建议／保存校正");
            self.controls["import_rect"] = rect(b.rect);
            if b.clicked() {
                match self.import_request() {
                    Ok(q) => request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
        });
        self.job_ui(ui, status);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (tool, label) in [
                ("target", "拖目标框"),
                ("context", "拖完整上下文"),
                ("foreground", "点前景"),
                ("background", "点背景"),
                ("protect", "拖保护框"),
            ] {
                let b = ui.selectable_value(&mut self.tool, tool.into(), label);
                self.controls[format!("tool_{tool}_rect")] = rect(b.rect);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "前景{}点 · 背景{}点 · 保护{}区",
                self.foreground.len(),
                self.background.len(),
                self.protection.len()
            ));
            let b = ui.button("清空点与保护");
            self.controls["clear_seeds_rect"] = rect(b.rect);
            if b.clicked() {
                self.foreground.clear();
                self.background.clear();
                self.protection.clear();
                self.invalidate();
            }
            let b = ui.checkbox(&mut self.overlay, "查看蒙版叠图");
            self.controls["overlay_rect"] = rect(b.rect);
        });
        self.canvas(ui);
        if let Some((_, texture)) = self
            .assets
            .get(if self.overlay {
                "context"
            } else {
                "context-source"
            })
            .cloned()
        {
            let native_section = ui.collapsing("原尺寸连接细节", |ui| {
                let pixels = ui.ctx().pixels_per_point();
                let size = texture.size();
                let shown = egui::ScrollArea::both()
                    .id_salt("assist-native-context")
                    .min_scrolled_height(300.0 / pixels)
                    .max_height(480.0 / pixels)
                    .show(ui, |ui| {
                        let image = ui.add(
                            egui::Image::new(&texture)
                                .fit_to_exact_size(vec2(size[0] as f32, size[1] as f32) / pixels),
                        );
                        self.controls["native_context_image_rect"] = rect(image.rect);
                    });
                self.controls["native_context_viewport_rect"] = rect(shown.inner_rect);
                self.controls["native_context_texture_size"] = json!(size);
            });
            self.controls["native_section_rect"] = rect(native_section.header_response.rect);
        }
        ui.horizontal_wrapped(|ui| {
            let a = ui.add(egui::Slider::new(&mut self.feather, 0.0..=32.0).text("向内羽化"));
            let b = ui.add(egui::Slider::new(&mut self.max_side, 64..=768).text("工作长边"));
            let c = ui.add(egui::Slider::new(&mut self.edge_weight, 0.1..=16.0).text("边缘权重"));
            if a.changed() || b.changed() || c.changed() {
                self.invalidate();
            }
        });
        ui.horizontal_wrapped(|ui| {
            let enabled = ui.checkbox(&mut self.detail_enabled, "原尺寸边缘细化");
            self.controls["detail_enabled_rect"] = rect(enabled.rect);
            let radius = ui.add_enabled(
                self.detail_enabled,
                egui::Slider::new(&mut self.detail_radius, 1..=32).text("细化半径(px)"),
            );
            self.controls["detail_radius_rect"] = rect(radius.rect);
            let strength = ui.add_enabled(
                self.detail_enabled,
                egui::Slider::new(&mut self.detail_strength, 0.0..=1.0).text("细化强度"),
            );
            self.controls["detail_strength_rect"] = rect(strength.rect);
            if enabled.changed() || radius.changed() || strength.changed() {
                self.invalidate();
            }
        });
        if self.detail_enabled {
            ui.small("依据实际前／背景样本细化可见边缘；颜色相近时需补点或到质量页手绘修整。请在原尺寸连接细节中看叠图。");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("可选已有蒙版ID");
            let b = ui.text_edit_singleline(&mut self.mask);
            self.controls["mask_id_rect"] = rect(b.rect);
            if b.changed() {
                self.invalidate();
            }
            let b = ui.button("生成贴边蒙版预览");
            self.controls["refine_rect"] = rect(b.rect);
            if b.clicked() {
                match self.refine_request() {
                    Ok(q) => request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
        });
        if !self.preview.is_null() {
            ui.label(format!(
                "预览：{} · 工作尺寸{}",
                s(&self.preview, "id"),
                self.preview["diagnostics"]["working_size"]
            ));
            if let Some(warnings) = self
                .preview
                .pointer("/diagnostics/native_detail/warnings")
                .and_then(Value::as_array)
                && !warnings.is_empty()
            {
                let status = s(&self.preview["diagnostics"]["native_detail"], "status");
                ui.colored_label(Color32::YELLOW, if status == "insufficient_colour_separation" {
                        "前／背景样本颜色过近，细化保持原蒙版；请补代表性点或到质量页手绘修整。"
                    } else if status == "no_boundary" {
                        "当前粗蒙版缺少边界，请补前／背景点或缩小上下文后重新预览。"
                    } else {
                        "部分边缘颜色无法由当前样本区分，已保留粗蒙版；请在原尺寸检查细发丝与相近色物件。"
                    });
            }
        }
        let b = ui.checkbox(
            &mut self.reviewed,
            "已查看本版原图与蒙版，确认区域及完整连接",
        );
        self.controls["reviewed_rect"] = rect(b.rect);
        let b = ui.add_enabled(
            !self.preview.is_null() && self.reviewed && !self.job.is_empty(),
            egui::Button::new("确认并保存责任蒙版"),
        );
        self.controls["confirm_rect"] = rect(b.rect);
        if b.clicked() {
            match self.confirm_request() {
                Ok(q) => request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        if !self.saved_mask.is_empty() {
            ui.label(format!("已保存蒙版：{}", self.saved_mask));
        }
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
        request
    }
    fn job_ui(&mut self, ui: &mut egui::Ui, status: &Value) {
        let previous = self.job.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("预览并保存到已有任务（可选）");
            egui::ComboBox::from_id_salt("assist-job")
                .selected_text(if self.job.is_empty() {
                    "请选择"
                } else {
                    &self.job
                })
                .show_ui(ui, |ui| {
                    if let Some(jobs) = status.get("jobs").and_then(Value::as_array) {
                        for job in jobs {
                            if s(job, "base_version") == self.base {
                                ui.selectable_value(
                                    &mut self.job,
                                    s(job, "id").into(),
                                    s(job, "id"),
                                );
                            }
                        }
                    }
                });
            let b = ui.text_edit_singleline(&mut self.job);
            self.controls["job_id_rect"] = rect(b.rect);
        });
        if previous != self.job {
            self.invalidate();
        }
    }
    fn canvas(&mut self, ui: &mut egui::Ui) {
        let texture = self
            .assets
            .get(if self.overlay && self.assets.contains_key("overlay") {
                "overlay"
            } else {
                "source"
            })
            .map(|(_, t)| t.clone());
        let Some(texture) = texture else {
            ui.label("准备看图定位后显示当前原图。");
            return;
        };
        let physical = ui.ctx().pixels_per_point();
        let available = vec2(ui.available_width().max(80.0), 720.0 / physical);
        let (canvas, response) = ui.allocate_exact_size(available, Sense::click_and_drag());
        let scale = (canvas.width() / self.dimensions[0] as f32)
            .min(canvas.height() / self.dimensions[1] as f32);
        let image = Rect::from_center_size(
            canvas.center(),
            vec2(self.dimensions[0] as f32, self.dimensions[1] as f32) * scale,
        );
        self.controls["canvas_rect"] = rect(canvas);
        self.controls["image_rect"] = rect(image);
        self.controls["canvas_height_physical"] = json!(available.y * physical);
        self.controls["native_size"] = json!(self.dimensions);
        ui.painter()
            .rect_filled(canvas, 0.0, Color32::from_gray(24));
        ui.painter().image(
            texture.id(),
            image,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        let screen = |point: [f64; 2]| image.min + vec2(point[0] as f32, point[1] as f32) * scale;
        for (r, color) in [
            (self.context, Color32::LIGHT_GREEN),
            (self.target, Color32::LIGHT_BLUE),
        ] {
            ui.painter().rect_stroke(
                Rect::from_min_size(
                    screen([r[0] as f64, r[1] as f64]),
                    vec2(r[2] as f32, r[3] as f32) * scale,
                ),
                0.0,
                Stroke::new(1.5, color),
                StrokeKind::Inside,
            );
        }
        for (points, color) in [
            (&self.foreground, Color32::LIGHT_GREEN),
            (&self.background, Color32::LIGHT_RED),
        ] {
            for point in points {
                ui.painter().circle_filled(screen(*point), 4.0, color);
            }
        }
        for r in &self.protection {
            ui.painter().rect_stroke(
                Rect::from_min_size(
                    screen([r[0] as f64, r[1] as f64]),
                    vec2(r[2] as f32, r[3] as f32) * scale,
                ),
                0.0,
                Stroke::new(2.0, Color32::from_rgb(255, 170, 70)),
                StrokeKind::Inside,
            );
        }
        let clip = ui.clip_rect();
        let dimensions = self.dimensions;
        let native = |position: egui::Pos2| -> Option<[f64; 2]> {
            if !image.contains(position) || !clip.contains(position) {
                return None;
            }
            let p = (position - image.min) / scale;
            Some([
                p.x.floor()
                    .clamp(0.0, dimensions[0].saturating_sub(1) as f32) as f64,
                p.y.floor()
                    .clamp(0.0, dimensions[1].saturating_sub(1) as f32) as f64,
            ])
        };
        if response.clicked()
            && let Some(point) = response.interact_pointer_pos().and_then(native)
        {
            if self.tool == "foreground" && self.foreground.len() < 64 {
                self.foreground.push(point);
                self.invalidate();
            } else if self.tool == "background" && self.background.len() < 64 {
                self.background.push(point);
                self.invalidate();
            }
        }
        if response.drag_started() {
            // egui only reports drag_started after its movement threshold;
            // keep the actual press point as the native rectangle origin.
            self.drag_start = ui.input(|i| i.pointer.press_origin()).and_then(native);
        }
        if response.drag_stopped()
            && let Some((a, b)) = self
                .drag_start
                .take()
                .zip(response.interact_pointer_pos().and_then(native))
        {
            let r = bounded_rect(a, b, self.dimensions);
            match self.tool.as_str() {
                "target" => {
                    self.target = r;
                    self.invalidate_suggestion();
                }
                "context" => {
                    self.context = r;
                    self.invalidate_suggestion();
                }
                "protect" => {
                    self.protection.push(r);
                    self.invalidate();
                }
                _ => {}
            }
        }
    }
}

fn bounded_rect(a: [f64; 2], b: [f64; 2], size: [u32; 2]) -> [i32; 4] {
    let x = a[0]
        .min(b[0])
        .floor()
        .clamp(0.0, size[0].saturating_sub(1) as f64) as i32;
    let y = a[1]
        .min(b[1])
        .floor()
        .clamp(0.0, size[1].saturating_sub(1) as f64) as i32;
    let right = (a[0].max(b[0]).ceil() + 1.0).clamp((x + 1) as f64, size[0] as f64) as i32;
    let bottom = (a[1].max(b[1]).ceil() + 1.0).clamp((y + 1) as f64, size[1] as f64) as i32;
    [x, y, right - x, bottom - y]
}
fn rect(r: Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
fn rect_editor(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut [i32; 4],
    size: [u32; 2],
    controls: &mut Value,
    key: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        for (index, axis) in ["x", "y", "w", "h"].iter().enumerate() {
            let max = size[index % 2] as i32;
            let b = ui.add(
                egui::DragValue::new(&mut value[index])
                    .prefix(format!("{axis}: "))
                    .range(if index < 2 { 0 } else { 1 }..=max),
            );
            controls[format!("{key}_{axis}_rect")] = rect(b.rect);
            changed |= b.changed();
        }
    });
    changed
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "region_assist_capabilities"
            | "region_assist_prepare"
            | "region_assist_import"
            | "region_assist_refine"
            | "region_assist_confirm"
            | "region_assist_state"
    )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "region_assist_capabilities" | "region_assist_state" => &[],
        "region_assist_prepare" => &["requested_roles"],
        "region_assist_import" => &[
            "regions",
            "source_sha256",
            "coordinate_size",
            "provider",
            "request_id",
        ],
        "region_assist_refine" => &[
            "suggestion_id",
            "region_id",
            "foreground",
            "background",
            "protect_regions",
            "protect_strokes",
            "feather",
            "max_side",
            "edge_weight",
            "mask_id",
            "job_id",
            "detail_radius",
            "detail_strength",
        ],
        "region_assist_confirm" => &["preview_id", "job_id", "reviewed"],
        _ => return None,
    })
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !handles_response(op) {
        return vec![];
    }
    let r = &response["result"];
    let selected = r
        .get("preview")
        .or_else(|| r.get("suggestion"))
        .or_else(|| r.get("task"))
        .unwrap_or(r);
    let mut out = vec![];
    for (field, role) in [
        ("source_path", "source"),
        ("overlay_path", "overlay"),
        ("context_overlay_path", "context"),
        ("context_source_path", "context-source"),
        ("annotation_path", "annotation"),
    ] {
        if let Some(path) = selected.get(field).and_then(Value::as_str) {
            out.push((role.into(), path.into()));
        }
    }
    if op == "region_assist_confirm"
        && let Some(path) = r.pointer("/mask/overlay_path").and_then(Value::as_str)
    {
        out.push(("overlay".into(), path.into()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> AssistPanel {
        let mut p = AssistPanel::default();
        p.sync("p", "v1", [1200, 900]);
        p
    }
    #[test]
    fn source_switch_discards_all_stale_guidance_and_review() {
        let mut p = panel();
        p.source_sha = "hash".into();
        p.preview = json!({"id":"preview"});
        p.reviewed = true;
        p.foreground.push([10.0, 20.0]);
        p.sync("p", "v2", [1200, 900]);
        assert!(p.source_sha.is_empty());
        assert!(p.preview.is_null());
        assert!(!p.reviewed);
        assert!(p.foreground.is_empty());
    }
    #[test]
    fn import_requires_real_prepared_hash_and_visual_task() {
        let mut p = panel();
        p.regions_json = r#"[{"id":"x"}]"#.into();
        assert!(p.import_request().is_err());
        p.source_sha = "hash".into();
        p.provider = "external_visual_review".into();
        assert!(p.import_request().is_err());
        p.task = json!({"id":"actual-task"});
        let q = p.import_request().unwrap();
        assert_eq!(q["request_id"], "actual-task");
        assert_eq!(q["coordinate_size"], json!([1200, 900]));
    }
    #[test]
    fn refine_requires_both_classes_and_bound_suggestion() {
        let mut p = panel();
        assert!(p.refine_request().is_err());
        p.suggestion = json!({"id":"s","regions":[{"id":"wrist"}]});
        p.foreground.push([1.0, 2.0]);
        assert!(p.refine_request().is_err());
        p.background.push([8.0, 9.0]);
        let q = p.refine_request().unwrap();
        assert_eq!(q["region_id"], "wrist");
        assert_eq!(q["foreground"], json!([[1.0, 2.0]]));
    }
    #[test]
    fn confirm_requires_reviewed_preview_and_real_job() {
        let mut p = panel();
        p.reviewed = true;
        assert!(p.confirm_request().is_err());
        p.preview = json!({"id":"preview"});
        assert!(p.confirm_request().is_err());
        p.job = "job".into();
        assert_eq!(p.confirm_request().unwrap()["reviewed"], true);
        p.invalidate();
        assert!(p.confirm_request().is_err());
    }
    #[test]
    fn native_detail_settings_are_explicit_and_disabled_preserves_legacy_radius() {
        let mut p = panel();
        p.suggestion = json!({"id":"s","regions":[{"id":"hair"}]});
        p.foreground.push([10.0, 20.0]);
        p.background.push([80.0, 90.0]);
        assert_eq!(p.refine_request().unwrap()["detail_radius"], 0);
        p.detail_enabled = true;
        p.detail_radius = 12;
        p.detail_strength = 0.6;
        let request = p.refine_request().unwrap();
        assert_eq!(request["detail_radius"], 12);
        assert_eq!(request["detail_strength"], 0.6);
        assert!(
            allowed_fields("region_assist_refine")
                .unwrap()
                .contains(&"detail_radius")
        );
    }
    #[test]
    fn changed_detail_draft_rejects_late_real_preview_response() {
        let mut p = panel();
        p.suggestion = json!({"id":"s","regions":[{"id":"hair"}]});
        p.foreground.push([10.0, 20.0]);
        p.background.push([80.0, 90.0]);
        p.detail_enabled = true;
        let mut preview = p.refine_request().unwrap();
        preview["id"] = json!("actual-preview");
        preview["source_version"] = json!("v1");
        assert!(p.preview_matches_draft(&preview));
        p.detail_radius = 16;
        p.completed(
            "region_assist_refine",
            &json!({"result":{"preview":preview}}),
            vec![],
            &egui::Context::default(),
        );
        assert!(p.preview.is_null());
        assert!(p.error);
        assert!(!p.reviewed);
    }
    #[test]
    fn rect_drawing_uses_native_inclusive_end_and_bounds() {
        assert_eq!(
            bounded_rect([1199.0, 899.0], [1180.0, 880.0], [1200, 900]),
            [1180, 880, 20, 20]
        );
    }
    #[test]
    fn allowed_fields_do_not_expose_filesystem_or_detection_options() {
        assert!(
            !allowed_fields("region_assist_prepare")
                .unwrap()
                .contains(&"path")
        );
        assert!(allowed_fields("automatic_body_detection").is_none());
    }
    #[test]
    fn failed_loading_replaces_preview_error_not_acceptance() {
        let mut p = panel();
        p.preview = json!({"id":"old-preview"});
        p.reviewed = true;
        p.aborted("load failed");
        assert!(p.error);
        assert!(!p.reviewed);
        assert!(p.preview.is_null());
        assert!(p.saved_mask.is_empty());
    }
    fn frame(p: &mut AssistPanel, ctx: &egui::Context, events: Vec<egui::Event>) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 1000.0))),
                events,
                ..Default::default()
            },
            |ui| p.canvas(ui),
        );
        output.textures_delta.clear();
    }
    fn canvas_fixture() -> (AssistPanel, egui::Context) {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "assist-pointer-fixture",
            egui::ColorImage::from_rgba_unmultiplied([100, 100], &vec![255; 40000]),
            egui::TextureOptions::LINEAR,
        );
        let mut p = AssistPanel::default();
        p.sync("p", "v", [100, 100]);
        p.assets
            .insert("source".into(), ("fixture".into(), texture));
        frame(&mut p, &ctx, vec![]);
        frame(&mut p, &ctx, vec![]);
        (p, ctx)
    }
    fn screen_point(p: &AssistPanel, x: f32, y: f32) -> egui::Pos2 {
        let r = &p.controls["image_rect"];
        let left = r[0].as_f64().unwrap() as f32;
        let top = r[1].as_f64().unwrap() as f32;
        let scale = (r[2].as_f64().unwrap() as f32 - left) / 100.0;
        pos2(left + x * scale, top + y * scale)
    }
    fn pointer(position: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    #[test]
    fn actual_egui_click_commits_one_native_foreground_seed() {
        let (mut p, ctx) = canvas_fixture();
        p.tool = "foreground".into();
        let point = screen_point(&p, 25.2, 30.2);
        frame(
            &mut p,
            &ctx,
            vec![egui::Event::PointerMoved(point), pointer(point, true)],
        );
        frame(&mut p, &ctx, vec![pointer(point, false)]);
        assert_eq!(p.foreground, vec![[25.0, 30.0]]);
        assert!(p.preview.is_null());
    }
    #[test]
    fn actual_egui_drag_keeps_original_press_origin() {
        let (mut p, ctx) = canvas_fixture();
        p.tool = "target".into();
        let a = screen_point(&p, 25.2, 30.2);
        let b = screen_point(&p, 60.2, 70.2);
        frame(
            &mut p,
            &ctx,
            vec![egui::Event::PointerMoved(a), pointer(a, true)],
        );
        frame(&mut p, &ctx, vec![egui::Event::PointerMoved(b)]);
        frame(&mut p, &ctx, vec![pointer(b, false)]);
        assert_eq!(p.target, [25, 30, 36, 41]);
    }
}
