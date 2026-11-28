//! Local colour finishing of a previously staged connection. Core owns all pixels.
use super::{PreviewPixels, s};
use egui::{Color32, TextureHandle, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub struct ConnectionFinishPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    input: String,
    kind: String,
    rect: [i32; 4],
    padding: i32,
    strength: f64,
    radius: f64,
    max_shift: f64,
    feather: f64,
    inspection: Value,
    preview_version: String,
    diagnostics: Value,
    assets: BTreeMap<String, (String, TextureHandle)>,
    pending: Option<Value>,
    authority: Option<Value>,
    epoch: u64,
    native: bool,
    blend: f32,
    message: String,
    error: bool,
    controls: Value,
    navigate: Option<String>,
}
impl Default for ConnectionFinishPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            input: String::new(),
            kind: "wrist".into(),
            rect: [0, 0, 1, 1],
            padding: 64,
            strength: 0.5,
            radius: 8.0,
            max_shift: 12.0,
            feather: 8.0,
            inspection: Value::Null,
            preview_version: String::new(),
            diagnostics: Value::Null,
            assets: BTreeMap::new(),
            pending: None,
            authority: None,
            epoch: 0,
            native: true,
            blend: 1.0,
            message: String::new(),
            error: false,
            controls: json!({}),
            navigate: None,
        }
    }
}
impl ConnectionFinishPanel {
    #[cfg(test)]
    pub(crate) fn pending_preview_fixture(&mut self) {
        self.input = "staged".into();
        self.inspection = json!({"id":"old-inspection","source_version":self.base,"version_id":self.input});
        self.pending = Some(json!({"op":"connection_finish_preview","fence":self.fence()}));
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(&mut self, project: &str, base: &str, dimensions: [u32; 2]) {
        if self.project != project || self.base != base || self.dimensions != dimensions {
            self.reset();
            self.project = project.into();
            self.base = base.into();
            self.dimensions = dimensions;
            self.rect = [
                0,
                0,
                dimensions[0].min(256) as i32,
                dimensions[1].min(256) as i32,
            ];
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"source_version":self.base,"input_version":self.input,
            "rect":self.rect,"context_rect":self.context(),"kind":self.kind,"strength":self.strength,
            "radius":self.radius,"max_shift":self.max_shift,"feather":self.feather,
            "inspection":self.inspection,"preview_version":self.preview_version,"diagnostics":self.diagnostics,
            "native":self.native,"authority_ready":self.authority.is_some(),"controls":self.controls,"message":self.message,"error":self.error})
    }
    pub(crate) fn sync_authority(&mut self, status: &Value) {
        let source_hash = status["versions"].as_array()
            .and_then(|versions| versions.iter().find(|v| s(v, "id") == self.base))
            .map(|v| s(&v["image"], "sha256")).unwrap_or("");
        let next = super::quality::plan_authority(status, &self.project, &self.base, source_hash)
            .filter(|value| !s(value, "plan_id").is_empty());
        if self.authority != next {
            self.authority = next;
            self.invalidate();
            self.message = "来源或确认方案已改变，请重新读取连接证据。".into();
        }
    }
    pub fn aborted(&mut self, message: &str) {
        self.pending = None;
        self.message = message.into();
        self.error = true;
    }
    pub fn take_tab(&mut self) -> Option<String> {
        self.navigate.take()
    }
    fn request_repair(&mut self) {
        self.navigate = Some("quality".into());
        self.message = format!(
            "当前工作母版仍为 {}。转到质量与返修后先核对该版本；需要从暂存候选返修时，先明确采用所选版本再准备任务。",
            self.base
        );
    }
    fn context(&self) -> [i32; 4] {
        let [x, y, w, h] = self.rect;
        let p = self.padding;
        let left = (x - p).max(0);
        let top = (y - p).max(0);
        [
            left,
            top,
            (x + w + p).min(self.dimensions[0] as i32) - left,
            (y + h + p).min(self.dimensions[1] as i32) - top,
        ]
    }
    fn fence(&self) -> Value {
        json!({"project":self.project,"base":self.base,"authority":self.authority,"epoch":self.epoch,
            "input":self.input,"inspection":s(&self.inspection, "id"),"rect":self.rect,"context":self.context(),"kind":self.kind,
            "strength":self.strength,"radius":self.radius,"max_shift":self.max_shift,"feather":self.feather})
    }
    fn clear_preview(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.preview_version.clear();
        self.diagnostics = Value::Null;
        self.assets
            .retain(|k, _| k != "context-output" && k != "full-output" && k != "context-change");
    }
    fn invalidate(&mut self) {
        self.clear_preview();
        self.inspection = Value::Null;
        self.assets.clear();
    }
    fn inspect_request(&self) -> Result<Value, String> {
        if self.authority.is_none() {
            return Err("当前来源或确认方案不可核验，请刷新项目。".into());
        }
        if self.input.is_empty() {
            return Err("请选择当前稳定源上已暂存的局部候选。".into());
        }
        let [x, y, w, h] = self.rect;
        if x < 0
            || y < 0
            || w <= 0
            || h <= 0
            || x + w > self.dimensions[0] as i32
            || y + h > self.dimensions[1] as i32
        {
            return Err("接缝范围须在原画幅内。".into());
        }
        Ok(
            json!({"op":"connection_finish_inspect","project":self.project,"expected_version":self.base,
            "version_id":self.input,"rect":self.rect,"context_rect":self.context(),"kind":self.kind}),
        )
    }
    fn preview_request(&self) -> Result<Value, String> {
        if self.authority.is_none() || s(&self.inspection, "id").is_empty()
            || s(&self.inspection, "source_version") != self.base
            || s(&self.inspection, "version_id") != self.input
        {
            return Err("先读取本次连接处原尺寸证据。".into());
        }
        Ok(
            json!({"op":"connection_finish_preview","project":self.project,"expected_version":self.base,
            "inspection_id":s(&self.inspection,"id"),"strength":self.strength,"radius":self.radius,
            "max_shift":self.max_shift,"feather":self.feather}),
        )
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        if !handles_response(op) {
            return;
        }
        if self.pending.take() != Some(json!({"op":op,"fence":self.fence()})) {
            self.invalidate();
            self.message = "参数或输入已改变，请重新读取并预览。".into();
            return;
        }
        let r = &response["result"];
        if op == "connection_finish_inspect" {
            self.invalidate();
        }
        for role in ["context-allowed", "context-protection", "context-change", "context-input", "context-stable", "context-overlay", "context-output"] {
            self.assets.remove(role);
        }
        if let Some(v) = r.get("inspection") {
            if s(v, "source_version") != self.base || s(v, "version_id") != self.input {
                self.invalidate();
                self.aborted("连接证据已过期。");
                return;
            }
            self.inspection = v.clone();
        }
        if op == "connection_finish_preview" {
            self.clear_preview();
            self.preview_version = s(&r["version"], "id").into();
            self.diagnostics = r["diagnostics"].clone();
        }
        for (role, p) in assets {
            if p.width == 0
                || p.height == 0
                || p.width.checked_mul(p.height).and_then(|n| n.checked_mul(4))
                    != Some(p.pixels.len())
            {
                continue;
            }
            let texture = ctx.load_texture(
                format!("connection-{role}-{}", p.path),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                if role == "context-allowed" || role == "context-protection" || role == "context-change" {
                    egui::TextureOptions::NEAREST
                } else {
                    egui::TextureOptions::LINEAR
                },
            );
            self.assets.insert(role, (p.path, texture));
        }
        self.message = if op == "connection_finish_preview" {
            "已暂存低频色调收尾候选。请联看完整连接和原尺寸，结构问题继续局部返修。"
        } else {
            "已读取真实源图和暂存版。蓝色为本次允许收尾范围；先看两端连接。"
        }
        .into();
        self.error = false;
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        selected_version: &str,
    ) -> Option<Value> {
        self.controls = json!({});
        ui.heading("腕袖／道具连接处收尾");
        ui.label("适用于已对齐连接处的亮度与颜色接缝；保留暂存版纹理和结构。急折、错位或缺失结构请继续局部返修。");
        ui.label(format!(
            "当前工作母版：{}。此页生成的候选不会自动成为返修输入。",
            self.base
        ));
        let repair = ui.button("结构仍有问题：转到质量与返修");
        self.controls["repair_rect"] = json!([
            repair.rect.min.x,
            repair.rect.min.y,
            repair.rect.max.x,
            repair.rect.max.y
        ]);
        if repair.clicked() {
            self.request_repair();
        }
        let before = self.fence();
        let versions: Vec<_> = status["versions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| {
                s(v, "parent_id") == self.base
                    && s(v, "kind") == "composite"
                    && v.get("job_id").is_some()
                    && v.get("candidate_id").is_some()
            })
            .collect();
        if self.input.is_empty() && versions.iter().any(|v| s(v, "id") == selected_version) {
            self.input = selected_version.into();
        }
        egui::ComboBox::from_id_salt("connection-input")
            .selected_text(if self.input.is_empty() {
                "选择已暂存版本"
            } else {
                &self.input
            })
            .show_ui(ui, |ui| {
                for v in &versions {
                    ui.selectable_value(
                        &mut self.input,
                        s(v, "id").into(),
                        format!("{} · {}", s(v, "id"), s(v, "note")),
                    );
                }
            });
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.kind, "wrist".into(), "腕袖");
            ui.selectable_value(&mut self.kind, "prop".into(), "道具");
            ui.label("接缝范围 x / y / 宽 / 高");
            for v in &mut self.rect {
                ui.add(egui::DragValue::new(v).speed(1));
            }
        });
        ui.horizontal(|ui| {
            ui.label("完整连接上下文扩边");
            ui.add(egui::DragValue::new(&mut self.padding).range(8..=512));
        });
        let selection_changed = before["input"] != self.fence()["input"]
            || before["rect"] != self.fence()["rect"]
            || before["context"] != self.fence()["context"]
            || before["kind"] != self.fence()["kind"];
        if selection_changed {
            self.invalidate();
        }
        let mut request = None;
        let inspect = ui.add_enabled(self.authority.is_some(), egui::Button::new("读取原尺寸连接与接缝范围"));
        self.controls["inspect_rect"] = json!([
            inspect.rect.min.x,
            inspect.rect.min.y,
            inspect.rect.max.x,
            inspect.rect.max.y
        ]);
        if inspect.clicked() {
            match self.inspect_request() {
                Ok(q) => {
                    self.pending = Some(json!({"op":"connection_finish_inspect","fence":self.fence()}));
                    request = Some(q);
                }
                Err(e) => self.aborted(&e),
            }
        }
        ui.add(egui::Slider::new(&mut self.strength, 0.0..=1.0).text("色调匹配强度"));
        ui.add(egui::Slider::new(&mut self.radius, 2.0..=32.0).text("低频估计半径 / 原像素"));
        ui.add(egui::Slider::new(&mut self.max_shift, 0.0..=24.0).text("最大色差校正 / RGB级"));
        ui.add(egui::Slider::new(&mut self.feather, 0.0..=32.0).text("向内羽化 / 原像素"));
        if !selection_changed && before != self.fence() {
            self.clear_preview();
        }
        let preview = ui.add_enabled(
            !s(&self.inspection, "id").is_empty(),
            egui::Button::new("生成连接处色调收尾候选"),
        );
        self.controls["preview_rect"] = json!([
            preview.rect.min.x,
            preview.rect.min.y,
            preview.rect.max.x,
            preview.rect.max.y
        ]);
        if preview.clicked() {
            match self.preview_request() {
                Ok(q) => {
                    self.pending = Some(json!({"op":"connection_finish_preview","fence":self.fence()}));
                    request = Some(q);
                }
                Err(e) => self.aborted(&e),
            }
        }
        if !self.preview_version.is_empty() {
            ui.strong(format!("暂存候选 {}", self.preview_version));
        }
        if !s(&self.inspection, "id").is_empty() {
            if s(&self.inspection, "mask_evidence_status") == "available" {
                if self.assets.contains_key("context-input") && self.assets.contains_key("context-stable") && self.assets.contains_key("context-overlay") {
                    ui.label("原尺寸彩色图已按嵌入的 ICC 转为 sRGB 显示；未标记 ICC 时假设 sRGB。蓝橙叠层仅为提示色，精确保护范围请看灰度图。");
                } else {
                    ui.colored_label(Color32::LIGHT_RED, "原尺寸彩色证据未完整加载，不能用于色彩判断；整图普通预览仍可查看。");
                }
            } else {
                ui.label("旧记录或超预算的彩色上下文未做 ICC 显示校正，不用于严格色彩判断；请缩小范围重新读取。");
            }
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.native, "原尺寸完整连接");
            ui.add(egui::Slider::new(&mut self.blend, 0.0..=1.0).text("处理前 → 处理后"));
        });
        let left_role = if self.native {
            "context-input"
        } else {
            "full-input"
        };
        let right_role = if self.native {
            "context-output"
        } else {
            "full-output"
        };
        if let Some((_, input)) = self.assets.get(left_role) {
            let input = input.clone();
            let output = self.assets.get(right_role).map(|(_, t)| t.clone());
            let mut size = input.size_vec2();
            if !self.native {
                size *= (720.0 / ui.ctx().pixels_per_point()) / size.y.max(1.0);
            } else {
                size /= ui.ctx().pixels_per_point();
            }
            egui::ScrollArea::both()
                .id_salt("connection-evidence")
                .max_height(740.0)
                .show(ui, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let uv = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1.0, 1.0));
                    ui.painter().image(input.id(), rect, uv, Color32::WHITE);
                    if let Some(output) = output {
                        ui.painter().image(
                            output.id(),
                            rect,
                            uv,
                            Color32::from_white_alpha((self.blend * 255.0) as u8),
                        );
                    }
                });
        }
        if let Some((_, stable)) = self.assets.get("context-stable") {
            ui.collapsing(
                "查看稳定源完整连接（区分原有结构与生成接缝）",
                |ui| {
                    egui::ScrollArea::both()
                        .id_salt("connection-stable")
                        .max_height(400.0)
                        .show(ui, |ui| {
                            ui.add(egui::Image::new(stable).fit_to_exact_size(
                                stable.size_vec2() / ui.ctx().pixels_per_point(),
                            ));
                        });
                },
            );
        }
        if let Some((_, overlay)) = self.assets.get("context-overlay") {
            ui.collapsing("核对责任蒙版与硬保护（蓝色／橙色）", |ui| {
                egui::ScrollArea::both()
                    .id_salt("connection-scope")
                    .max_height(400.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Image::new(overlay).fit_to_exact_size(
                                overlay.size_vec2() / ui.ctx().pixels_per_point(),
                            ),
                        );
                    });
            });
        }
        if !s(&self.inspection, "id").is_empty() {
            ui.collapsing("核对原尺寸灰度证据", |ui| {
                ui.label("白色数值大、黑色为零；保护与可编辑范围各自独立。实际变化图显示处理前后各通道的最大差值，不代表结构已修复。");
                for (role, label) in [
                    ("context-allowed", "可编辑范围"),
                    ("context-protection", "保护范围"),
                    ("context-change", "实际像素变化幅度"),
                ] {
                    if let Some((_, texture)) = self.assets.get(role) {
                        ui.label(label);
                        egui::ScrollArea::both().id_salt(role).max_height(300.0).show(ui, |ui| {
                            ui.add(egui::Image::new(texture).fit_to_exact_size(texture.size_vec2() / ui.ctx().pixels_per_point()));
                        });
                    } else {
                        ui.label(format!("{label}：未提供或未能加载（旧记录、范围过大或尚未预览）。"));
                    }
                }
            });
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
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "connection_finish_inspect" | "connection_finish_preview" | "connection_finish_state"
    )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "connection_finish_inspect" => &["version_id", "rect", "context_rect", "kind", "mask_id"],
        "connection_finish_preview" => &[
            "inspection_id",
            "strength",
            "radius",
            "max_shift",
            "feather",
        ],
        "connection_finish_state" => &[],
        _ => return None,
    })
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !handles_response(op) {
        return vec![];
    }
    let r = &response["result"];
    let mut assets = vec![];
    for (field, role) in [
        ("input_path", "full-input"),
        ("context_input_path", "context-input"),
        ("context_stable_path", "context-stable"),
        ("context_overlay_path", "context-overlay"),
        ("context_allowed_path", "context-allowed"),
        ("context_protection_path", "context-protection"),
    ] {
        if let Some(p) = r["inspection"][field].as_str() {
            assets.push((role.into(), p.into()));
        }
    }
    if let Some(p) = r["finish"]["context_output_path"].as_str() {
        assets.push(("context-output".into(), p.into()));
    }
    if let Some(p) = r["finish"]["context_change_path"].as_str() {
        assets.push(("context-change".into(), p.into()));
    }
    if let Some(p) = r["version"]["image_path"].as_str() {
        assets.push(("full-output".into(), p.into()));
    }
    assets
}

pub fn gray_asset<'a>(role: &str, response: &'a Value) -> Option<&'a Value> {
    let r = &response["result"];
    let inspection = &r["inspection"];
    let asset = match role {
        "context-allowed" => &inspection["context_allowed"],
        "context-protection" => &inspection["context_protection"],
        "context-change" => &r["finish"]["context_change"],
        _ => return None,
    };
    let context = &inspection["context_rect"];
    let mut valid = !s(inspection, "id").is_empty()
        && context[2].as_u64() == asset["width"].as_u64()
        && context[3].as_u64() == asset["height"].as_u64();
    if role == "context-change" {
        let finish = &r["finish"];
        valid &= finish["inspection_id"] == inspection["id"]
            && finish["source_version"] == inspection["source_version"]
            && finish["input_version"] == inspection["version_id"]
            && finish["input_sha256"] == inspection["version_sha256"]
            && finish["version_id"] == r["version"]["id"]
            && finish["version_sha256"] == r["version"]["image"]["sha256"]
            && finish["parameters"]["connection_finish"] == inspection["id"];
    }
    Some(if valid { asset } else { &Value::Null })
}

pub fn is_color_context(role: &str) -> bool {
    matches!(role, "context-input" | "context-stable" | "context-overlay" | "context-output")
}

pub fn color_batch_complete(op: &str, response: &Value, roles: &[String]) -> bool {
    if response["result"]["inspection"]["mask_evidence_status"] != "available" {
        return true;
    }
    let mut required = vec!["context-input", "context-stable", "context-overlay"];
    if op == "connection_finish_preview" {
        required.push("context-output");
    }
    required.iter().all(|required| roles.iter().any(|role| role == required))
}

pub fn color_asset<'a>(role: &str, response: &'a Value) -> Option<&'a Value> {
    if !is_color_context(role) || response["result"]["inspection"]["mask_evidence_status"] != "available" {
        return None;
    }
    let r = &response["result"];
    let inspection = &r["inspection"];
    let asset = match role {
        "context-input" => &inspection["context_input"],
        "context-stable" => &inspection["context_stable"],
        "context-overlay" => &inspection["context_overlay"],
        _ => &r["finish"]["context_output"],
    };
    let context = &inspection["context_rect"];
    let mut valid = !s(inspection, "id").is_empty()
        && context[2].as_u64().is_some()
        && context[3].as_u64().is_some()
        && context[2].as_u64() == asset["width"].as_u64()
        && context[3].as_u64() == asset["height"].as_u64();
    if role == "context-output" {
        let finish = &r["finish"];
        valid &= !s(&r["version"], "id").is_empty()
            && finish["inspection_id"] == inspection["id"]
            && finish["source_version"] == inspection["source_version"]
            && finish["input_version"] == inspection["version_id"]
            && finish["input_sha256"] == inspection["version_sha256"]
            && finish["version_id"] == r["version"]["id"]
            && finish["version_sha256"] == r["version"]["image"]["sha256"]
            && finish["parameters"]["connection_finish"] == inspection["id"];
    }
    Some(if valid { asset } else { &Value::Null })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn authority_status(plan: &str) -> Value {
        json!({"schema_version":1,"plan_authority_complete":true,"project_id":"p1","project_path":"p",
            "current_version":"v1","versions":[{"id":"v1","parent_id":null,"image":{"sha256":"a".repeat(64),"width":1000,"height":800}}],
            "plans":[{"id":plan,"base_version":"v1","state":"confirmed"}],"treatments":[],"treatment_confirmations":[]})
    }
    #[test]
    fn structure_handoff_only_navigates_and_keeps_the_working_master_explicit() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "stable", [100, 100]);
        p.input = "candidate".into();
        p.preview_version = "finish".into();
        p.request_repair();
        assert_eq!(p.take_tab().as_deref(), Some("quality"));
        assert_eq!(p.base, "stable");
        assert_eq!(p.preview_version, "finish");
        assert!(p.message.contains("stable"));
    }
    #[test]
    fn changed_source_discards_old_input_and_preview() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [1000, 800]);
        p.input = "staged".into();
        p.inspection = json!({"id":"i","source_version":"v1","version_id":"staged"});
        p.preview_version = "v2".into();
        p.sync("p", "new", [1000, 800]);
        assert!(p.input.is_empty());
        assert!(p.preview_version.is_empty());
        assert!(p.inspection.is_null());
    }
    #[test]
    fn request_never_carries_model_or_adoption_and_bounds_context() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [1000, 800]);
        p.sync_authority(&authority_status("plan1"));
        p.input = "staged".into();
        p.rect = [980, 780, 20, 20];
        let q = p.inspect_request().unwrap();
        assert_eq!(q["context_rect"], json!([916, 716, 84, 84]));
        assert!(q.get("adopt").is_none());
        assert!(p.preview_request().is_err());
        p.inspection = json!({"id":"i","source_version":"v1","version_id":"staged"});
        assert_eq!(p.preview_request().unwrap()["inspection_id"], "i");
    }
    #[test]
    fn pending_result_from_old_recipe_is_discarded() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [100, 100]);
        p.sync_authority(&authority_status("plan1"));
        p.input = "staged".into();
        p.pending = Some(json!({"op":"connection_finish_preview","fence":p.fence()}));
        p.strength = 0.8;
        p.completed("connection_finish_preview",&json!({"result":{"inspection":{"source_version":"v1","version_id":"staged"},"version":{"id":"old"}}}),vec![],&egui::Context::default());
        assert!(p.preview_version.is_empty());
        assert!(p.inspection.is_null());
    }
    #[test]
    fn same_source_plan_change_rejects_old_result_and_preserves_user_fields() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [1000, 800]);
        let first = authority_status("plan1");
        p.sync_authority(&first);
        p.input = "staged".into();
        p.rect = [20, 30, 80, 70];
        p.strength = 0.7;
        p.inspection = json!({"id":"inspection","source_version":"v1","version_id":"staged"});
        p.preview_version = "old-preview".into();
        p.pending = Some(json!({"op":"connection_finish_preview","fence":p.fence()}));
        p.sync_authority(&authority_status("plan2"));
        assert!(p.inspection.is_null() && p.preview_version.is_empty());
        assert_eq!(p.input, "staged");
        assert_eq!(p.rect, [20, 30, 80, 70]);
        assert_eq!(p.strength, 0.7);
        // Even an A → B → A transition must not revive the pending A result.
        p.sync_authority(&first);
        p.completed("connection_finish_preview", &json!({"result":{"inspection":{"source_version":"v1","version_id":"staged"},"version":{"id":"old"}}}), vec![], &egui::Context::default());
        assert!(p.inspection.is_null() && p.preview_version.is_empty());
    }
    #[test]
    fn incomplete_authority_and_unrequested_callback_fail_closed() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [1000, 800]);
        p.input = "staged".into();
        assert!(p.inspect_request().is_err());
        p.sync_authority(&authority_status("plan1"));
        assert!(p.inspect_request().is_ok());
        p.completed("connection_finish_inspect", &json!({"result":{"inspection":{"id":"unrequested","source_version":"v1","version_id":"staged"}}}), vec![], &egui::Context::default());
        assert!(p.inspection.is_null());
        let mut incomplete = authority_status("plan1");
        incomplete["plan_authority_complete"] = json!(false);
        p.sync_authority(&incomplete);
        assert!(p.inspect_request().is_err());
    }
    #[test]
    fn valid_callback_remains_usable_until_source_hash_changes() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [1000, 800]);
        let status = authority_status("plan1");
        p.sync_authority(&status);
        p.input = "staged".into();
        p.pending = Some(json!({"op":"connection_finish_inspect","fence":p.fence()}));
        p.completed("connection_finish_inspect", &json!({"result":{"inspection":{"id":"i","source_version":"v1","version_id":"staged"}}}), vec![], &egui::Context::default());
        assert_eq!(s(&p.inspection, "id"), "i");
        let mut unrelated = status.clone();
        unrelated["events"] = json!([{"kind":"unrelated"}]);
        p.sync_authority(&unrelated);
        assert_eq!(s(&p.inspection, "id"), "i");
        let mut changed = status;
        changed["versions"][0]["image"]["sha256"] = json!("b".repeat(64));
        p.sync_authority(&changed);
        assert!(p.inspection.is_null());
        assert_eq!(p.input, "staged");
    }
    #[test]
    fn reread_and_parameter_change_clear_old_gray_evidence() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [1000, 800]);
        p.sync_authority(&authority_status("plan1"));
        p.input = "staged".into();
        p.inspection = json!({"id":"old","source_version":"v1","version_id":"staged"});
        let ctx = egui::Context::default();
        let texture = ctx.load_texture("old", egui::ColorImage::filled([1,1], Color32::WHITE), egui::TextureOptions::NEAREST);
        p.assets.insert("context-change".into(), ("old".into(), texture.clone()));
        p.assets.insert("context-allowed".into(), ("old".into(), texture));
        p.clear_preview();
        assert!(!p.assets.contains_key("context-change"));
        p.pending = Some(json!({"op":"connection_finish_inspect","fence":p.fence()}));
        p.completed("connection_finish_inspect", &json!({"result":{"inspection":{"id":"new","source_version":"v1","version_id":"staged"}}}), vec![], &ctx);
        assert!(!p.assets.contains_key("context-allowed"));
        assert_eq!(s(&p.inspection, "id"), "new");
    }
    #[test]
    fn gray_change_requires_exact_preview_lineage() {
        let mut response = json!({"result":{
            "inspection":{"id":"i","source_version":"s","version_id":"v","version_sha256":"vh","context_rect":[0,0,2,3]},
            "finish":{"inspection_id":"i","source_version":"s","input_version":"v","input_sha256":"vh","version_id":"out","version_sha256":"oh","parameters":{"connection_finish":"i"},"context_change":{"width":2,"height":3}},
            "version":{"id":"out","image":{"sha256":"oh"}}
        }});
        assert_eq!(gray_asset("context-change", &response).unwrap()["width"], 2);
        response["result"]["finish"]["version_sha256"] = json!("forged");
        assert!(gray_asset("context-change", &response).unwrap().is_null());
    }
    #[test]
    fn color_context_requires_current_bounded_lineage() {
        let mut response = json!({"result":{
            "inspection":{"id":"i","source_version":"s","version_id":"v","version_sha256":"vh","context_rect":[0,0,2,3],"mask_evidence_status":"available","context_input":{"width":2,"height":3}},
            "finish":{"inspection_id":"i","source_version":"s","input_version":"v","input_sha256":"vh","version_id":"out","version_sha256":"oh","parameters":{"connection_finish":"i"},"context_output":{"width":2,"height":3}},
            "version":{"id":"out","image":{"sha256":"oh"}}
        }});
        assert_eq!(color_asset("context-input", &response).unwrap()["width"], 2);
        assert_eq!(color_asset("context-output", &response).unwrap()["width"], 2);
        let roles = ["context-input", "context-stable", "context-overlay"].map(str::to_string);
        assert!(color_batch_complete("connection_finish_inspect", &response, &roles));
        assert!(!color_batch_complete("connection_finish_preview", &response, &roles));
        response["result"]["finish"]["version_sha256"] = json!("forged");
        assert!(color_asset("context-output", &response).unwrap().is_null());
        response["result"]["inspection"]["mask_evidence_status"] = json!("context_too_large");
        assert!(color_asset("context-input", &response).is_none());
    }
    #[test]
    fn failed_color_batch_clears_old_context_and_keeps_full_preview() {
        let mut p = ConnectionFinishPanel::default();
        p.sync("p", "v1", [1000, 800]);
        p.sync_authority(&authority_status("plan1"));
        p.input = "staged".into();
        p.inspection = json!({"id":"i","source_version":"v1","version_id":"staged"});
        let ctx = egui::Context::default();
        let texture = ctx.load_texture("old", egui::ColorImage::filled([1,1], Color32::WHITE), egui::TextureOptions::NEAREST);
        for role in ["context-input", "context-stable", "context-overlay", "context-output", "full-input"] {
            p.assets.insert(role.into(), ("old".into(), texture.clone()));
        }
        p.pending = Some(json!({"op":"connection_finish_preview","fence":p.fence()}));
        p.completed("connection_finish_preview", &json!({"result":{"inspection":{"id":"i","source_version":"v1","version_id":"staged"},"version":{"id":"new"}}}), vec![], &ctx);
        assert!(!p.assets.contains_key("context-input"));
        assert!(!p.assets.contains_key("context-output"));
        assert!(p.assets.contains_key("full-input"));
    }
}
