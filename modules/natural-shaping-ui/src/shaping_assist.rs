//! Source-based observation cards and explicit plan confirmation before linked editing.
use super::{PreviewPixels, s};
use egui::{Color32, TextureHandle, vec2};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub struct ShapingAssistPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    style: String,
    task: Value,
    suggestion: Value,
    recipe: Value,
    draft: String,
    imported_draft: String,
    index: usize,
    reviewed: bool,
    annotation_seen: bool,
    source_view: bool,
    assets: BTreeMap<String, (String, TextureHandle)>,
    pending: Option<Value>,
    pending_variant: bool,
    output: Option<Value>,
    message: String,
    error: bool,
    controls: Value,
    variant_count: usize,
    variant_batch: String,
    variant_plan: Value,
    variant_result: Value,
    scope: Value,
    scope_snapshot: Value,
    recovery_batch: String,
    discovered_batches: Vec<String>,
    recovery_mode: bool,
    open_after_check: bool,
    comparison_request: Option<Value>,
    comparison_pending: Option<Value>,
}
impl Default for ShapingAssistPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            style: "natural".into(),
            task: Value::Null,
            suggestion: Value::Null,
            recipe: Value::Null,
            draft: String::new(),
            imported_draft: String::new(),
            index: 0,
            reviewed: false,
            annotation_seen: false,
            source_view: false,
            assets: BTreeMap::new(),
            pending: None,
            pending_variant: false,
            output: None,
            message: String::new(),
            error: false,
            controls: json!({}),
            variant_count: 3,
            variant_batch: String::new(),
            variant_plan: Value::Null,
            variant_result: Value::Null,
            scope: Value::Null,
            scope_snapshot: Value::Null,
            recovery_batch: String::new(),
            discovered_batches: Vec::new(),
            recovery_mode: false,
            open_after_check: false,
            comparison_request: None,
            comparison_pending: None,
        }
    }
}
impl ShapingAssistPanel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(&mut self, project: &str, base: &str, dimensions: [u32; 2]) {
        if self.project != project || self.base != base || self.dimensions != dimensions {
            self.reset();
            self.project = project.into();
            self.base = base.into();
            self.dimensions = dimensions;
        }
    }
    // The full project status is loaded after every operation. Track only records
    // that define authority: staged image versions and comparisons do not change it.
    pub fn sync_scope(&mut self, status: &Value) {
        let snapshot = json!({"plans":status["plans"],"treatments":status["treatments"],
            "treatment_confirmations":status["treatment_confirmations"],
            "shaping_confirmations":status["shaping_confirmations"]});
        if !self.scope_snapshot.is_null() && self.scope_snapshot != snapshot {
            self.invalidate();
            self.message = "方案或确认范围已改变，请重新读取并确认当前方案。".into();
        }
        self.scope_snapshot = snapshot;
        self.scope = status.clone();
        if !self.recipe.is_null() && !self.scope_allows(&self.recipe) {
            self.invalidate();
        }
    }
    fn scope_allows(&self, recipe: &Value) -> bool {
        let Some(versions) = self.scope["versions"].as_array() else {
            return false;
        };
        let mut lineage = Vec::new();
        let mut id = self.base.as_str();
        while !id.is_empty() && !lineage.contains(&id) {
            lineage.push(id);
            let Some(version) = versions.iter().find(|v| s(v, "id") == id) else {
                return false;
            };
            id = s(version, "parent_id");
        }
        let Some(plans) = self.scope["plans"].as_array() else {
            return false;
        };
        let Some(treatments) = self.scope["treatments"].as_array() else {
            return false;
        };
        let Some(confirmations) = self.scope["shaping_confirmations"].as_array() else {
            return false;
        };
        let Some(treatment_confirmations) = self.scope["treatment_confirmations"].as_array() else {
            return false;
        };
        let Some(plan) = plans
            .iter()
            .rev()
            .find(|v| s(v, "state") == "confirmed" && lineage.contains(&s(v, "base_version")))
        else {
            return false;
        };
        let Some(treatment) = treatments
            .iter()
            .rev()
            .find(|v| lineage.contains(&s(v, "source_version")))
        else {
            return false;
        };
        let Some(confirmation) = confirmations
            .iter()
            .find(|v| s(v, "id") == s(recipe, "confirmation_id"))
        else {
            return false;
        };
        s(recipe, "source_version") == self.base
            && s(recipe, "base_version") == self.base
            && !s(recipe, "treatment_id").is_empty()
            && !s(recipe, "suggestion_id").is_empty()
            && !s(recipe, "mask_id").is_empty()
            && !s(treatment, "content_sha256").is_empty()
            && s(treatment, "id") == s(recipe, "treatment_id")
            && s(treatment, "source_version") == self.base
            && s(treatment, "plan_id") == s(plan, "id")
            && s(confirmation, "treatment_id") == s(recipe, "treatment_id")
            && s(confirmation, "source_version") == self.base
            && s(confirmation, "suggestion_id") == s(recipe, "suggestion_id")
            && s(confirmation, "mask_id") == s(recipe, "mask_id")
            && treatment_confirmations.iter().any(|c| {
                !s(confirmation, "treatment_confirmation_id").is_empty()
                    && s(c, "id") == s(confirmation, "treatment_confirmation_id")
                    && s(c, "treatment_id") == s(treatment, "id")
                    && s(c, "plan_id") == s(plan, "id")
                    && s(c, "treatment_sha256") == s(treatment, "content_sha256")
                    && s(c, "source_version") == self.base
                    && s(c, "source_sha256") == s(recipe, "source_sha256")
            })
            && !s(recipe, "source_sha256").is_empty()
            && s(confirmation, "source_sha256") == s(recipe, "source_sha256")
            && s(treatment, "source_sha256") == s(recipe, "source_sha256")
            && versions
                .iter()
                .find(|v| s(v, "id") == self.base)
                .is_some_and(|v| s(&v["image"], "sha256") == s(recipe, "source_sha256"))
    }
    pub fn take_comparison_request(&mut self) -> Option<Value> {
        let q = self.comparison_request.take()?;
        self.comparison_pending = Some(self.fence());
        Some(q)
    }
    pub fn comparison_pending(&self) -> bool {
        self.comparison_pending.is_some()
    }
    pub fn comparison_response(&mut self, response: &Value) -> Option<bool> {
        let fence = self.comparison_pending.take()?;
        let r = &response["result"];
        let valid = fence == self.fence()
            && self.variants_ready()
            && s(&r["selected_comparison"], "id") == s(&self.variant_result["comparison"], "id")
            && s(&r["selected_comparison"], "treatment_id") == s(&self.recipe, "treatment_id")
            && r["selected_comparison"]["version_ids"]
                == self.variant_result["comparison"]["version_ids"]
            && s(&r["selected_treatment"], "id") == s(&self.recipe, "treatment_id")
            && s(&r["selected_treatment"], "source_version") == self.base
            && s(&r["selected_treatment"], "plan_id") == s(&self.variant_plan, "plan_id")
            && s(&r["selected_treatment"], "content_sha256")
                == s(&self.variant_plan, "treatment_sha256")
            && r["selected_treatment"]["confirmed"] == true;
        if !valid {
            self.invalidate();
            self.message = "对照返回时当前方案已变化，旧对照未打开。".into();
            self.error = true;
        }
        Some(valid)
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"expected_version":self.base,"dimensions":self.dimensions,"style":self.style,
            "task":self.task,"suggestion":self.suggestion,"linked_recipe":self.recipe,"reviewed":self.reviewed,
            "annotation_seen":self.annotation_seen,"proposal_index":self.index,"controls":self.controls,"draft_dirty":self.draft_dirty(),
            "message":self.message,"error":self.error,"variant_count":self.variant_count,"variant_batch":self.variant_batch,"variant_plan":self.variant_plan,"variant_result":self.variant_result})
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn invalidate(&mut self) {
        self.recipe = Value::Null;
        self.clear_variants();
        self.output = None;
        self.reviewed = false;
        self.annotation_seen = false;
    }
    fn clear_variants(&mut self) {
        self.variant_batch.clear();
        self.variant_plan = Value::Null;
        self.variant_result = Value::Null;
        self.recovery_mode = false;
        self.open_after_check = false;
        self.comparison_request = None;
    }
    fn factors(&self) -> Vec<f64> {
        match self.variant_count {
            2 => vec![0.5, 1.0],
            3 => vec![0.5, 0.75, 1.0],
            4 => vec![0.25, 0.5, 0.75, 1.0],
            _ => vec![],
        }
    }
    fn variants_ready(&self) -> bool {
        !self.project.is_empty()
            && !self.base.is_empty()
            && !self.draft_dirty()
            && self.recipe["confirmed"] == true
            && s(&self.recipe, "source_version") == self.base
            && s(&self.recipe, "base_version") == self.base
            && !s(&self.recipe, "confirmation_id").is_empty()
            && (2..=4).contains(&self.factors().len())
            && self.scope_allows(&self.recipe)
    }
    fn variant_request(&self, op: &str) -> Option<Value> {
        if !self.variants_ready() || self.variant_batch.is_empty() {
            return None;
        }
        let mut q = self.request(op);
        q["batch_id"] = json!(self.variant_batch);
        q["factors"] = json!(self.factors());
        Some(q)
    }
    fn discover_batches(project: &str) -> Result<Vec<String>, String> {
        let folder = std::path::Path::new(project).join("shaping_variant_batches");
        let metadata = match std::fs::symlink_metadata(&folder) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(format!("读取批次目录失败：{e}")),
        };
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err("批次目录不是普通目录，无法读取。".into());
        }
        let entries = std::fs::read_dir(folder).map_err(|e| format!("读取批次目录失败：{e}"))?;
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("读取批次目录项失败：{e}"))?;
            if !entry
                .file_type()
                .map_err(|e| format!("读取批次类型失败：{e}"))?
                .is_file()
            {
                continue;
            }
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            if !id.is_empty()
                && id.len() <= 48
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                found.push(id.to_owned());
            }
        }
        found.sort();
        Ok(found)
    }
    fn recover_batch_request(&mut self, id: &str) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty()
            || id.len() > 48
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("批次编号需为 1–48 个英文字母、数字、下划线或连字符。".into());
        }
        self.clear_variants();
        self.variant_batch = id.into();
        self.recovery_mode = true;
        self.variant_request("shaping_variants_prepare")
            .ok_or_else(|| "请先读取并确认当前源图方案。".into())
    }
    fn fence(&self) -> Value {
        json!({"base":self.base,"style":self.style,"draft":self.draft,
            "suggestion":s(&self.suggestion,"id"),"recipe":self.recipe,
            "variant_count":self.variant_count,"batch":self.variant_batch,
            "variant_plan":self.variant_plan,"comparison_id":s(&self.variant_result["comparison"],"id")})
    }
    fn draft_dirty(&self) -> bool {
        !s(&self.suggestion, "id").is_empty() && self.draft != self.imported_draft
    }
    pub fn aborted(&mut self, message: &str) {
        self.pending = None;
        let comparison_pending = self.comparison_pending.take().is_some();
        if self.pending_variant || comparison_pending {
            self.message = format!(
                "{message}；请检查暂存版本，使用原批次重试。批次：{}",
                self.variant_batch
            );
        } else {
            self.invalidate();
            self.message = message.into();
        }
        self.pending_variant = false;
        self.error = true;
    }
    pub fn submitted(&mut self, request: &Value) {
        if handles_response(s(request, "op")) {
            self.pending_variant = matches!(
                s(request, "op"),
                "shaping_variants_prepare" | "shaping_variants_preview"
            );
            self.pending = Some(self.fence());
        }
    }
    pub fn take_recipe(&mut self) -> Option<Value> {
        self.output.take()
    }
    fn import_request(&self) -> Result<Value, String> {
        if s(&self.task, "id").is_empty() || s(&self.task, "source_version") != self.base {
            return Err("先准备本张照片的看图任务，再导入实际观察。".into());
        }
        let draft: Value =
            serde_json::from_str(&self.draft).map_err(|e| format!("建议文件格式无效：{e}"))?;
        let object = draft.as_object().ok_or("建议应为一个JSON对象。")?;
        let fields = ["composition", "proposals", "preserve_notes"];
        if object.len() != fields.len() || fields.iter().any(|key| !object.contains_key(*key)) {
            return Err(
                "建议文件只需 composition、proposals、preserve_notes；源图绑定由当前任务提供。"
                    .into(),
            );
        }
        let mut q = self.request("shaping_assist_import");
        q["request_id"] = self.task["id"].clone();
        q["source_sha256"] = self.task["source_sha256"].clone();
        q["coordinate_size"] = json!(self.dimensions);
        for field in fields {
            q[field] = draft[field].clone();
        }
        Ok(q)
    }
    fn confirm_request(&self) -> Result<Value, String> {
        if self.draft_dirty()
            || !self.reviewed
            || !self.annotation_seen
            || !self.annotation_ready()
            || s(&self.suggestion, "id").is_empty()
        {
            return Err("请实际查看本轮原图注释、逐项建议和保护说明，再明确确认。".into());
        }
        let mut q = self.request("shaping_assist_confirm");
        q["suggestion_id"] = self.suggestion["id"].clone();
        q["reviewed"] = json!(true);
        Ok(q)
    }
    fn annotation_ready(&self) -> bool {
        self.assets
            .get("annotation")
            .is_some_and(|(path, texture)| {
                path == s(&self.suggestion, "annotation_path")
                    && texture.size() == self.dimensions.map(|v| v as usize)
            })
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        previews: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        self.pending_variant = false;
        if let Some(fence) = self.pending.take()
            && fence != self.fence()
        {
            self.invalidate();
            self.message = "草稿或源图已变化，请重新准备并查看当前建议。".into();
            return;
        }
        let r = &response["result"];
        if matches!(op, "shaping_variants_prepare" | "shaping_variants_preview") {
            let plan = &r["plan"];
            if !self.variants_ready()
                || s(plan, "batch_id") != self.variant_batch
                || s(plan, "source_version") != self.base
                || s(plan, "confirmation_id") != s(&self.recipe, "confirmation_id")
                || plan["factors"] != json!(self.factors())
                || s(plan, "treatment_id") != s(&self.recipe, "treatment_id")
                || self.scope["treatments"]
                    .as_array()
                    .and_then(|v| v.iter().find(|t| s(t, "id") == s(plan, "treatment_id")))
                    .is_none_or(|t| {
                        s(t, "plan_id") != s(plan, "plan_id")
                            || s(t, "content_sha256") != s(plan, "treatment_sha256")
                    })
                || plan["automatic_adoption"] != false
            {
                self.clear_variants();
                self.message = "多力度结果与当前确认方案不一致，请重新检查。".into();
                self.error = true;
                return;
            }
            if op == "shaping_variants_prepare" && self.open_after_check {
                self.open_after_check = false;
                if *plan != self.variant_plan
                    || s(&self.variant_result, "status") != "ready_for_visual_review"
                {
                    self.clear_variants();
                    self.message = "对照所属的方案或批次已改变，请重新生成。".into();
                    self.error = true;
                    return;
                }
                let mut q = self.request("treatment_state");
                q["treatment_id"] = plan["treatment_id"].clone();
                q["comparison_id"] = self.variant_result["comparison"]["id"].clone();
                self.comparison_request = Some(q);
                self.message = "当前方案与批次已复核，正在读取对照。".into();
                self.error = false;
                return;
            }
            self.variant_plan = plan.clone();
            self.error = false;
            if op == "shaping_variants_prepare" {
                self.variant_result = Value::Null;
                self.message = if self.recovery_mode {
                    "当前方案检查通过；旧批次的落盘身份将在恢复时由核心核验。".into()
                } else {
                    "检查通过：仅按已确认方案缩小力度，尚未生成候选。".into()
                };
            } else {
                self.variant_result = r.clone();
                self.error = s(r, "status") != "ready_for_visual_review";
                self.message = if self.error {
                    "部分生成或对照失败；已生成版本仍为暂存，可查看下方错误与恢复状态。".into()
                } else {
                    "候选与对照已暂存，等待逐项人工查看和验收，未自动采用。".into()
                };
            }
            return;
        }
        if let Some(task) = r
            .get("task")
            .filter(|t| s(t, "source_version") == self.base)
        {
            if op == "shaping_assist_prepare" {
                self.invalidate();
                self.suggestion = Value::Null;
                self.assets.clear();
            }
            self.task = task.clone();
            self.style = s(task, "style").into();
        }
        if let Some(suggestion) = r
            .get("suggestion")
            .filter(|t| s(t, "source_version") == self.base)
        {
            let changed = s(&self.suggestion, "id") != s(suggestion, "id");
            if changed {
                self.invalidate();
                self.assets.clear();
                self.index = 0;
            }
            self.suggestion = suggestion.clone();
            self.draft =
                serde_json::to_string_pretty(&json!({"composition":suggestion["composition"],
                "proposals":suggestion["proposals"],"preserve_notes":suggestion["preserve_notes"]}))
                .unwrap_or_default();
            self.imported_draft = self.draft.clone();
        }
        if op == "shaping_assist_state" && r.get("linked_recipe").is_none_or(Value::is_null) {
            self.invalidate();
        }
        if let Some(recipe) = r.get("linked_recipe").filter(|v| {
            s(v, "source_version") == self.base && v["confirmed"] == true && self.scope_allows(v)
        }) {
            if self.recipe != *recipe {
                self.clear_variants();
            }
            self.recipe = recipe.clone();
            self.reviewed = false;
        }
        if r.get("linked_recipe").is_some_and(|v| !v.is_null())
            && (self.recipe != r["linked_recipe"] || !self.scope_allows(&self.recipe))
        {
            self.invalidate();
            self.message = "确认方案与当前来源或活动范围不一致，请重新读取。".into();
            self.error = true;
            return;
        }
        for (role, p) in previews {
            let valid = p.width.checked_mul(p.height).and_then(|n| n.checked_mul(4))
                == Some(p.pixels.len())
                && p.width > 0
                && p.height > 0;
            if !valid {
                self.assets.remove(&role);
                self.annotation_seen = false;
                continue;
            }
            let texture = ctx.load_texture(
                format!("shape-assist-{role}-{}", p.path),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::LINEAR,
            );
            self.assets.insert(role, (p.path, texture));
        }
        self.error = false;
        self.message = if op == "shaping_assist_confirm" {
            "本轮方案已确认，可载入联动编辑器调整并预览。"
        } else {
            "建议已更新；请查看本张原图注释、目标与保护关系。"
        }
        .into();
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, _status: &Value) -> Option<Value> {
        self.controls = json!({});
        let mut request = None;
        ui.heading("整体美型辅助");
        ui.label("先看本张构图与姿态，形成可编辑建议；确认原图注释后，再到联动编辑器试调。");
        if self.project.is_empty() || self.base.is_empty() {
            ui.label("请先打开照片项目。");
            return None;
        }
        ui.horizontal(|ui| {
            let old = self.style.clone();
            ui.selectable_value(&mut self.style, "natural".into(), "自然美型");
            ui.selectable_value(&mut self.style, "highp".into(), "高P设计");
            if old != self.style {
                self.task = Value::Null;
                self.suggestion = Value::Null;
                self.assets.clear();
                self.invalidate();
            }
            let button = ui.button("准备本张看图任务");
            self.controls["prepare_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
            if button.clicked() {
                let mut q = self.request("shaping_assist_prepare");
                q["style"] = json!(self.style);
                request = Some(q);
            }
            if ui.button("读取已有建议").clicked() {
                request = Some(self.request("shaping_assist_state"));
            }
        });
        if !s(&self.task, "id").is_empty() {
            ui.small(format!("看图任务：{}", s(&self.task, "id")));
            ui.label(
                "由实际看图执行者给出观察和坐标。先区分机位、姿态与光线，再决定是否需要几何调整。",
            );
            ui.horizontal(|ui| {
                if ui.button("复制看图任务").clicked() {
                    ui.ctx()
                        .copy_text(serde_json::to_string_pretty(&self.task).unwrap_or_default());
                }
                if ui.button("载入建议文件").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("建议 JSON", &["json"])
                        .pick_file()
                {
                    match std::fs::read_to_string(path) {
                        Ok(text) if text.len() <= 512 * 1024 => {
                            self.draft = text;
                            self.invalidate();
                        }
                        Ok(_) => self.aborted("建议文件超过512KiB。"),
                        Err(e) => self.aborted(&format!("未能读取建议文件：{e}")),
                    }
                }
                if ui.button("导入／更新本轮建议").clicked() {
                    match self.import_request() {
                        Ok(q) => request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
            });
        }
        if !s(&self.suggestion, "id").is_empty() {
            for (key, title) in [
                ("subject_space", "主体与空间"),
                ("action_path", "动作与观看路径"),
                ("frame_elements", "画边与关键元素"),
            ] {
                ui.strong(title);
                ui.label(s(&self.suggestion["composition"], key));
            }
            ui.separator();
            let proposals = self.suggestion["proposals"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if !proposals.is_empty() {
                self.index = self.index.min(proposals.len() - 1);
                egui::ComboBox::from_id_salt("shaping-proposal")
                    .selected_text(s(&proposals[self.index], "label"))
                    .show_ui(ui, |ui| {
                        for (index, item) in proposals.iter().enumerate() {
                            ui.selectable_value(&mut self.index, index, s(item, "label"));
                        }
                    });
                let p = &proposals[self.index];
                for (key, title) in [
                    ("observation", "原图观察"),
                    ("goal", "拟改方向"),
                    ("acceptance", "可见收益与验收"),
                ] {
                    ui.strong(title);
                    ui.label(s(p, key));
                }
                if let Some(protect) = p["protect"].as_array() {
                    for item in protect {
                        ui.label(format!("保护：{}", s(item, "label")));
                    }
                }
                ui.small(format!(
                    "{}个移动点，{}个稳定锚点；完整关联范围已画在原图。",
                    p["group"]["drags"].as_array().map_or(0, Vec::len),
                    p["group"]["stable_anchors"].as_array().map_or(0, Vec::len)
                ));
            }
            ui.strong("保持与不调整项");
            if let Some(notes) = self.suggestion["preserve_notes"].as_array() {
                for note in notes {
                    if let Some(note) = note.as_str() {
                        ui.label(format!("• {note}"));
                    }
                }
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.source_view, false, "查看原图注释");
                ui.selectable_value(&mut self.source_view, true, "查看原图");
            });
            let role = if self.source_view {
                "source"
            } else {
                "annotation"
            };
            if let Some((_, texture)) = self.assets.get(role) {
                let native = texture.size_vec2();
                let scale = (720.0 / ui.ctx().pixels_per_point() / native.y)
                    .min(ui.available_width() / native.x)
                    .min(1.0);
                let image = ui.add(
                    egui::Image::new((texture.id(), native * scale)).maintain_aspect_ratio(true),
                );
                self.controls["annotation_rect"] = json!([
                    image.rect.min.x,
                    image.rect.min.y,
                    image.rect.max.x,
                    image.rect.max.y
                ]);
                if !self.source_view
                    && self.annotation_ready()
                    && ui.clip_rect().intersects(image.rect)
                {
                    self.annotation_seen = true;
                }
            } else {
                ui.colored_label(Color32::YELLOW, "本轮图像尚未加载，请重新读取建议。");
                self.annotation_seen = false;
            }
            ui.small("未精修。蓝色箭头是拟改方向，绿色是完整关联范围，橙色是保护和固定点。");
            let dirty = self.draft_dirty();
            if dirty {
                ui.colored_label(
                    Color32::YELLOW,
                    "建议内容已修改，先重新导入生成新注释；当前显示的是上次已导入方案。",
                );
            }
            let ready = !dirty && self.annotation_seen && self.annotation_ready();
            ui.add_enabled(
                ready,
                egui::Checkbox::new(
                    &mut self.reviewed,
                    "已查看本张注释与全部建议，确认这轮美型范围",
                ),
            );
            let b = ui.add_enabled(ready && self.reviewed, egui::Button::new("确认本轮方案"));
            self.controls["confirm_rect"] =
                json!([b.rect.min.x, b.rect.min.y, b.rect.max.x, b.rect.max.y]);
            if b.clicked() {
                match self.confirm_request() {
                    Ok(q) => request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
            if !dirty && self.recipe["confirmed"] == true {
                let b = ui.button("载入全部建议到联动编辑器");
                self.controls["load_recipe_rect"] =
                    json!([b.rect.min.x, b.rect.min.y, b.rect.max.x, b.rect.max.y]);
                if b.clicked() {
                    self.output = Some(self.recipe.clone());
                }
            }
        } else if let Some((_, texture)) = self.assets.get("source") {
            let size = texture.size_vec2();
            let scale = (640.0 / size.y).min(ui.available_width() / size.x).min(1.0);
            ui.add(egui::Image::new((texture.id(), size * scale)));
        }
        ui.separator();
        ui.strong("已确认方案的多力度对照（真人 / Cos）");
        ui.small("手办不使用美型；100% 是已确认方案的最大力度，不会比确认方案更强。所有候选仅暂存，需人工对照和验收。 ");
        let enabled = self.variants_ready();
        if !enabled {
            ui.label("先确认当前源图的完整美型方案，再检查和生成候选。");
        }
        ui.add_enabled_ui(enabled, |ui| {
            let before = self.variant_count;
            ui.horizontal(|ui| {
                ui.label("候选数量：");
                for count in 2..=4 {
                    ui.selectable_value(&mut self.variant_count, count, count.to_string());
                }
            });
            if before != self.variant_count {
                self.clear_variants();
            }
            let labels = self
                .factors()
                .iter()
                .map(|x| format!("{:.0}%", x * 100.0))
                .collect::<Vec<_>>()
                .join(" / ");
            ui.label(format!("力度：{labels}"));
            let b = ui.button("检查多力度方案");
            self.controls["variants_prepare_rect"] =
                json!([b.rect.min.x, b.rect.min.y, b.rect.max.x, b.rect.max.y]);
            if b.clicked() {
                if self.variant_batch.is_empty() {
                    let stamp = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos();
                    self.variant_batch = format!("shape-{stamp}");
                }
                request = self.variant_request("shaping_variants_prepare");
            }
            if !self.variant_batch.is_empty() {
                ui.small(format!("批次：{}", self.variant_batch));
                if ui.button("复制批次编号").clicked() { ui.ctx().copy_text(self.variant_batch.clone()); }
            }
            ui.collapsing("恢复已有批次", |ui| {
                ui.small("扫描项目内已落盘批次，或粘贴编号，并选择原来的候选数量。历史批次的方案、力度和内容待核心核验，不会自动采用。");
                if ui.button("查找项目内已有批次").clicked() {
                    match Self::discover_batches(&self.project) {
                        Ok(ids) => {
                            self.message = format!("找到 {} 个批次编号；仅列出文件名，内容仍需核心核验。", ids.len());
                            self.discovered_batches = ids;
                            self.error = false;
                        }
                        Err(e) => { self.message = e; self.error = true; }
                    }
                }
                if !self.discovered_batches.is_empty() {
                    egui::ComboBox::from_id_salt("shaping-existing-batches")
                        .selected_text(if self.recovery_batch.is_empty() { "选择已有批次" } else { &self.recovery_batch })
                        .show_ui(ui, |ui| {
                            for id in &self.discovered_batches { ui.selectable_value(&mut self.recovery_batch, id.clone(), id); }
                        });
                }
                ui.text_edit_singleline(&mut self.recovery_batch);
                if ui.button("检查并恢复此批次").clicked() {
                    let id = self.recovery_batch.clone();
                    match self.recover_batch_request(&id) {
                        Ok(q) => {
                            self.message = "已输入已有批次；落盘内容待核心核验。".into();
                            self.error = false;
                            request = Some(q);
                        }
                        Err(e) => { self.message = e; self.error = true; }
                    }
                }
            });
            let prepared = !self.variant_plan.is_null()
                && s(&self.variant_plan, "batch_id") == self.variant_batch;
            let b = ui.add_enabled(
                prepared,
                egui::Button::new(if s(&self.variant_result, "status") == "partial" {
                    "继续同批生成 / 重试"
                } else {
                    "暂存多力度候选"
                }),
            );
            self.controls["variants_preview_rect"] =
                json!([b.rect.min.x, b.rect.min.y, b.rect.max.x, b.rect.max.y]);
            if b.clicked() {
                request = self.variant_request("shaping_variants_preview");
            }
            if let Some(candidates) = self.variant_result["candidates"].as_array() {
                for c in candidates {
                    ui.label(format!(
                        "{:.0}%：{}（暂存，待验收）",
                        c["factor"].as_f64().unwrap_or(0.0) * 100.0,
                        s(c, "version_id")
                    ));
                }
            }
            if s(&self.variant_result, "status") == "partial" {
                ui.colored_label(
                    Color32::LIGHT_RED,
                    format!(
                        "失败：{} — {}",
                        s(&self.variant_result["error"], "code"),
                        s(&self.variant_result["error"], "message")
                    ),
                );
                ui.label(if self.variant_result["recovery_scan_complete"] == true {
                    "恢复扫描完成：上列为已找到的暂存版本，可用相同批次重试。"
                } else {
                    "恢复扫描未完成：部分版本状态未确认；请先检查以下恢复错误。"
                });
                if let Some(errors) = self.variant_result["recovery_errors"].as_array() {
                    for e in errors {
                        ui.colored_label(
                            Color32::LIGHT_RED,
                            format!(
                                "{:.0}% 恢复：{} — {}",
                                e["factor"].as_f64().unwrap_or(0.0) * 100.0,
                                s(e, "code"),
                                s(e, "message")
                            ),
                        );
                    }
                }
            }
            if s(&self.variant_result, "status") == "ready_for_visual_review"
                && !s(&self.variant_result["comparison"], "id").is_empty()
                && ui.button("打开原图与多力度对照评审").clicked()
            {
                self.open_after_check = true;
                request = self.variant_request("shaping_variants_prepare");
            }
        });
        ui.collapsing("编辑建议内容", |ui| {
            ui.small(
                "修改后先重新导入，生成新的原图注释再确认。控制点可在载入后的联动编辑器直接调整。",
            );
            if ui
                .add(
                    egui::TextEdit::multiline(&mut self.draft)
                        .desired_width(f32::INFINITY)
                        .desired_rows(12),
                )
                .changed()
            {
                self.invalidate();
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
        ui.allocate_space(vec2(0.0, 8.0));
        request
    }
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "shaping_assist_prepare"
            | "shaping_assist_import"
            | "shaping_assist_confirm"
            | "shaping_assist_state"
            | "shaping_variants_prepare"
            | "shaping_variants_preview"
    )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "shaping_assist_prepare" => &["style"],
        "shaping_assist_import" => &[
            "request_id",
            "source_sha256",
            "coordinate_size",
            "composition",
            "proposals",
            "preserve_notes",
            "provider",
        ],
        "shaping_assist_confirm" => &["suggestion_id", "reviewed"],
        "shaping_assist_state" => &[],
        "shaping_variants_prepare" | "shaping_variants_preview" => &["batch_id", "factors"],
        _ => return None,
    })
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !handles_response(op) {
        return vec![];
    }
    let r = &response["result"];
    let chosen = r.get("suggestion").or_else(|| r.get("task")).unwrap_or(r);
    [("source_path", "source"), ("annotation_path", "annotation")]
        .iter()
        .filter_map(|(key, role)| {
            chosen[*key]
                .as_str()
                .map(|p| (role.to_string(), p.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edited_draft_cannot_confirm_previous_import_even_after_viewing_old_annotation() {
        let ctx = egui::Context::default();
        let mut p = ShapingAssistPanel::default();
        p.sync("p", "v1", [2, 2]);
        p.suggestion = json!({"id":"suggestion-a","source_version":"v1","annotation_path":"a.png"});
        p.draft = "draft-a".into();
        p.imported_draft = p.draft.clone();
        let texture = ctx.load_texture(
            "a",
            egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]),
            egui::TextureOptions::LINEAR,
        );
        p.assets
            .insert("annotation".into(), ("a.png".into(), texture));
        p.annotation_seen = true;
        p.reviewed = true;
        assert!(p.confirm_request().is_ok());
        p.draft = "draft-b-with-new-protection".into();
        p.invalidate();
        // The next frame can still draw the previous annotation A. Seeing
        // and checking that old image must not authorize unimported draft B.
        p.annotation_seen = true;
        p.reviewed = true;
        assert!(p.annotation_ready());
        assert!(p.draft_dirty());
        assert!(p.confirm_request().is_err());
        assert!(p.take_recipe().is_none());
        p.completed("shaping_assist_state", &json!({"result":{"suggestion":{"id":"suggestion-a","source_version":"v1","annotation_path":"a.png","composition":{},"proposals":[],"preserve_notes":[]}}}), vec![], &ctx);
        assert!(!p.draft_dirty());
    }
    #[test]
    fn source_switch_clears_confirmation_and_recipe() {
        let mut p = ShapingAssistPanel::default();
        p.sync("p", "v1", [100, 100]);
        p.recipe = json!({"confirmed":true});
        p.output = Some(p.recipe.clone());
        p.reviewed = true;
        p.sync("p", "v2", [100, 100]);
        assert!(p.take_recipe().is_none());
        assert!(!p.reviewed);
        assert!(p.recipe.is_null());
    }
    #[test]
    fn import_uses_current_task_not_untrusted_source_fields() {
        let mut p = ShapingAssistPanel::default();
        p.sync("p", "v1", [100, 100]);
        p.task = json!({"id":"task","source_version":"v1","source_sha256":"actual"});
        p.draft = json!({"composition":{},"proposals":[],"preserve_notes":[]}).to_string();
        let q = p.import_request().unwrap();
        assert_eq!(q["source_sha256"], "actual");
        assert_eq!(q["coordinate_size"], json!([100, 100]));
        p.draft =
            json!({"composition":{},"proposals":[],"preserve_notes":[],"source_sha256":"fake"})
                .to_string();
        assert!(p.import_request().is_err());
    }
    #[test]
    fn confirmation_requires_actual_annotation_texture() {
        let mut p = ShapingAssistPanel::default();
        p.sync("p", "v1", [100, 100]);
        p.suggestion = json!({"id":"s","annotation_path":"new.png"});
        p.reviewed = true;
        p.annotation_seen = true;
        assert!(p.confirm_request().is_err());
    }
    #[test]
    fn changed_draft_discards_late_confirmation() {
        let mut p = ShapingAssistPanel::default();
        p.sync("p", "v1", [100, 100]);
        p.submitted(&json!({"op":"shaping_assist_confirm"}));
        p.draft = "changed".into();
        p.completed(
            "shaping_assist_confirm",
            &json!({"result":{"linked_recipe":{"source_version":"v1","confirmed":true}}}),
            vec![],
            &egui::Context::default(),
        );
        assert!(p.recipe.is_null());
    }
    fn scope_fixture() -> Value {
        json!({"current_version":"v1","versions":[{"id":"v1","parent_id":null,"image":{"sha256":"hash"}}],
            "plans":[{"id":"plan1","state":"confirmed","base_version":"v1"}],
            "treatments":[{"id":"t1","source_version":"v1","source_sha256":"hash","plan_id":"plan1","content_sha256":"thash"}],
            "treatment_confirmations":[{"id":"tc1","treatment_id":"t1","plan_id":"plan1","treatment_sha256":"thash","source_version":"v1","source_sha256":"hash"}],
            "shaping_confirmations":[{"id":"c1","source_version":"v1","source_sha256":"hash","suggestion_id":"s1","treatment_id":"t1","treatment_confirmation_id":"tc1","mask_id":"m1"}]})
    }
    fn ready_panel() -> ShapingAssistPanel {
        let mut p = ShapingAssistPanel::default();
        p.sync("p", "v1", [100, 100]);
        p.recipe = json!({"confirmed":true,"source_version":"v1","base_version":"v1","source_sha256":"hash","confirmation_id":"c1","suggestion_id":"s1","treatment_id":"t1","mask_id":"m1"});
        p.sync_scope(&scope_fixture());
        p.variant_batch = "shape-test".into();
        p
    }
    #[test]
    fn variant_requests_are_bounded_and_require_current_confirmation() {
        let mut p = ready_panel();
        for (n, expected) in [
            (2, json!([0.5, 1.0])),
            (3, json!([0.5, 0.75, 1.0])),
            (4, json!([0.25, 0.5, 0.75, 1.0])),
        ] {
            p.variant_count = n;
            assert_eq!(
                p.variant_request("shaping_variants_prepare").unwrap()["factors"],
                expected
            );
        }
        p.variant_count = 5;
        assert!(p.variant_request("shaping_variants_prepare").is_none());
        p.variant_count = 3;
        p.recipe["base_version"] = json!("old");
        assert!(p.variant_request("shaping_variants_prepare").is_none());
        p.sync("p", "v2", [100, 100]);
        assert!(p.variant_request("shaping_variants_prepare").is_none());
        assert!(p.variant_batch.is_empty());
    }
    #[test]
    fn variant_fence_discards_changed_strength_and_partial_keeps_retry_identity() {
        let mut p = ready_panel();
        let ctx = egui::Context::default();
        let q = p.variant_request("shaping_variants_prepare").unwrap();
        p.submitted(&q);
        p.variant_count = 2;
        let plan = json!({"batch_id":"shape-test","source_version":"v1","confirmation_id":"c1","treatment_id":"t1","plan_id":"plan1","treatment_sha256":"thash","factors":[0.5,0.75,1.0],"automatic_adoption":false});
        p.completed(
            "shaping_variants_prepare",
            &json!({"result":{"plan":plan}}),
            vec![],
            &ctx,
        );
        assert!(p.variant_plan.is_null());
        p = ready_panel();
        p.submitted(&p.variant_request("shaping_variants_prepare").unwrap());
        p.completed(
            "shaping_variants_prepare",
            &json!({"result":{"plan":plan}}),
            vec![],
            &ctx,
        );
        assert!(!p.variant_plan.is_null());
        let preview = p.variant_request("shaping_variants_preview").unwrap();
        p.submitted(&preview);
        p.completed("shaping_variants_preview", &json!({"result":{"status":"partial","plan":plan,"error":{"code":"failure","message":"detail"},"candidates":[{"factor":0.5,"version_id":"v2"}],"recovery_scan_complete":false,"recovery_errors":[{"factor":0.75,"message":"scan"}]}}), vec![], &ctx);
        assert!(p.error);
        assert_eq!(p.variant_result["candidates"][0]["version_id"], "v2");
        assert_eq!(
            p.variant_request("shaping_variants_preview").unwrap(),
            preview
        );
        p.submitted(&preview);
        p.aborted("network error");
        assert_eq!(
            p.variant_request("shaping_variants_preview").unwrap(),
            preview
        );
        assert!(!p.variant_plan.is_null());
    }
    #[test]
    fn same_source_new_scope_and_empty_state_invalidate_old_authority() {
        let mut p = ready_panel();
        p.variant_plan = json!({"id":"old"});
        p.variant_result = json!({"comparison":{"id":"old"}});
        let mut changed = scope_fixture();
        changed["plans"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"plan2","base_version":"v1","state":"confirmed"}));
        p.sync_scope(&changed);
        assert!(p.recipe.is_null());
        assert!(p.variant_plan.is_null());
        assert!(!p.variants_ready());
        let mut p = ready_panel();
        p.completed(
            "shaping_assist_state",
            &json!({"result":{}}),
            vec![],
            &egui::Context::default(),
        );
        assert!(p.recipe.is_null());
        assert!(p.variant_batch.is_empty());
    }
    #[test]
    fn comparison_response_rejects_new_same_source_scope_and_wrong_batch() {
        let mut p = ready_panel();
        p.variant_plan =
            json!({"batch_id":"shape-test","plan_id":"plan1","treatment_sha256":"thash"});
        p.variant_result = json!({"status":"ready_for_visual_review","comparison":{"id":"cmp1"}});
        p.comparison_pending = Some(p.fence());
        let response = json!({"result":{"selected_comparison":{"id":"cmp1","treatment_id":"t1"},"selected_treatment":{"id":"t1","source_version":"v1","plan_id":"plan1","content_sha256":"thash","confirmed":true}}});
        assert_eq!(p.comparison_response(&response), Some(true));
        p.comparison_pending = Some(p.fence());
        p.variant_batch = "different".into();
        assert_eq!(p.comparison_response(&response), Some(false));
        let mut p = ready_panel();
        p.variant_plan =
            json!({"batch_id":"shape-test","plan_id":"plan1","treatment_sha256":"thash"});
        p.variant_result = json!({"status":"ready_for_visual_review","comparison":{"id":"cmp1"}});
        p.comparison_pending = Some(p.fence());
        let mut changed = scope_fixture();
        changed["treatments"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"t2","source_version":"v1","plan_id":"plan1"}));
        p.sync_scope(&changed);
        assert_eq!(p.comparison_response(&response), Some(false));
    }
    #[test]
    fn restart_recovery_keeps_original_batch_and_requires_core_check() {
        let mut p = ready_panel();
        p.variant_count = 4;
        p.clear_variants();
        assert!(p.variant_batch.is_empty());
        p = ready_panel(); // application restart followed by current recipe reload
        p.variant_count = 3;
        let q = p.recover_batch_request("shape-test").unwrap();
        assert_eq!(q["batch_id"], "shape-test");
        assert_eq!(q["factors"], json!([0.5, 0.75, 1.0]));
        assert!(p.recovery_mode);
        assert!(p.variant_plan.is_null());
        assert!(p.recover_batch_request("../bad").is_err());
        p.sync("other", "v1", [100, 100]);
        assert!(p.variant_request("shaping_variants_preview").is_none());
    }
    #[test]
    fn comparison_open_rechecks_scope_before_loading_review() {
        let mut p = ready_panel();
        let plan = json!({"batch_id":"shape-test","source_version":"v1","confirmation_id":"c1","treatment_id":"t1","plan_id":"plan1","treatment_sha256":"thash","factors":[0.5,0.75,1.0],"automatic_adoption":false});
        p.variant_plan = plan.clone();
        p.variant_result = json!({"status":"ready_for_visual_review","comparison":{"id":"cmp1","version_ids":["v2","v3"]}});
        p.open_after_check = true;
        let q = p.variant_request("shaping_variants_prepare").unwrap();
        p.submitted(&q);
        p.completed(
            "shaping_variants_prepare",
            &json!({"result":{"plan":plan}}),
            vec![],
            &egui::Context::default(),
        );
        let q = p.take_comparison_request().unwrap();
        assert_eq!(q["comparison_id"], "cmp1");
        let response = json!({"result":{"selected_comparison":{"id":"cmp1","treatment_id":"t1","version_ids":["v2","v3"]},"selected_treatment":{"id":"t1","source_version":"v1","plan_id":"plan1","content_sha256":"thash","confirmed":true}}});
        assert_eq!(p.comparison_response(&response), Some(true));
        assert_eq!(p.variant_batch, "shape-test");
    }
    #[test]
    fn workbench_rejects_comparison_result_after_external_source_change() {
        use super::super::{Completed, Workbench};
        use std::sync::mpsc;
        let ctx = egui::Context::default();
        let mut w = Workbench::default();
        w.project = "p".into();
        w.loaded_project = "p".into();
        w.status = scope_fixture();
        w.shaping_assist = ready_panel();
        w.shaping_assist.variant_plan =
            json!({"batch_id":"shape-test","plan_id":"plan1","treatment_sha256":"thash"});
        w.shaping_assist.variant_result = json!({"status":"ready_for_visual_review","comparison":{"id":"cmp1","version_ids":["v2","v3"]}});
        w.shaping_assist.comparison_request = Some(
            json!({"op":"treatment_state","project":"p","expected_version":"v1","comparison_id":"cmp1"}),
        );
        let request = w.shaping_assist.take_comparison_request().unwrap();
        assert_eq!(request["expected_version"], "v1");
        assert!(w.shaping_assist.comparison_pending());
        w.busy_label = "treatment_state".into();
        let (tx, rx) = mpsc::channel();
        w.pending = Some(rx);
        tx.send(Ok(Completed {
            response: json!({"result":{"selected_comparison":{"id":"cmp1","treatment_id":"t1","version_ids":["v2","v3"]},"selected_treatment":{"id":"t1","source_version":"v1","plan_id":"plan1","content_sha256":"thash","confirmed":true}}}),
            status: Some(json!({"current_version":"v2","versions":[]})),
            previews: vec![], project: "p".into(), preview_version: String::new(), preview_errors: vec![],
            quality_previews: vec![], retouch_previews: vec![], geometry_previews: vec![], linked_geometry_previews: vec![],
            shaping_previews: vec![], finishing_previews: vec![], prop_previews: vec![], fast_previews: vec![],
            treatment_previews: vec![], harmony_previews: vec![], assist_previews: vec![], execution_previews: vec![], visual_ref_previews: vec![],
            expected_version: "v1".into(),
            guarded_refine_core: None,
        })).unwrap();
        w.tick(&ctx);
        assert_eq!(w.current(), "v2");
        assert!(w.last_response.is_null());
        assert!(w.error);
        assert!(w.treatment.inspect()["comparison"].is_null());
        assert_ne!(w.tab, "treatment");
    }

    #[test]
    fn discovery_finds_only_regular_valid_batch_names_after_restart() {
        let root = std::env::temp_dir().join(format!("shape-batches-test-{}", std::process::id()));
        let folder = root.join("shaping_variant_batches");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("shape-known.json"), b"untrusted content").unwrap();
        std::fs::write(folder.join("bad space.json"), b"{}").unwrap();
        std::fs::write(folder.join("shape-other.tmp"), b"{}").unwrap();
        std::fs::create_dir_all(folder.join("not-a-file.json")).unwrap();
        assert_eq!(
            ShapingAssistPanel::discover_batches(root.to_str().unwrap()).unwrap(),
            vec!["shape-known"]
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
