//! Disposable, revision-bound tuning previews. Full-size work stays in the normal pipeline.
use super::{PreviewPixels, s};
use egui::{Color32, TextureHandle};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

const DEBOUNCE: Duration = Duration::from_millis(200);
static SESSION_SEQUENCE: AtomicU64 = AtomicU64::new(1);
const TONES: &[(&str, &str, f64, f64)] = &[
    ("exposure", "曝光 EV", -1.5, 1.5),
    ("shadows", "暗部", -1.0, 1.0),
    ("highlights", "高光", -1.0, 1.0),
    ("contrast", "对比", -1.0, 1.0),
    ("warmth", "冷暖", -1.0, 1.0),
    ("tint", "绿／洋红", -1.0, 1.0),
    ("saturation", "饱和", -1.0, 1.0),
];
fn session_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "ui-{:x}-{nanos:x}-{:x}",
        std::process::id(),
        SESSION_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}
fn tones() -> Value {
    json!({"exposure":0.0,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0})
}
pub struct FastPreviewPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    source_identity: Option<(String, String)>,
    session: String,
    revision: u64,
    sent_revision: u64,
    kind: String,
    adjustments: Value,
    roi: [i32; 4],
    luma: f64,
    chroma: f64,
    preserve: f64,
    feather: f64,
    mask: String,
    masks: Vec<Value>,
    max_edge: u32,
    live: bool,
    changed_at: Instant,
    response: Value,
    texture: Option<TextureHandle>,
    source_texture: Option<TextureHandle>,
    show_source: bool,
    path: String,
    message: String,
    error: bool,
    controls: Value,
    preset_subject: String,
    preset_name: String,
    preset_selected: String,
    // The complete item the user explicitly applied.  Its snapshot is used as
    // an optimistic concurrency token before updating or deleting the item.
    preset_applied: Option<Value>,
    presets: Vec<Value>,
}
impl Default for FastPreviewPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            source_identity: None,
            session: session_id(),
            revision: 1,
            sent_revision: 0,
            kind: "tone".into(),
            adjustments: tones(),
            roi: [0, 0, 1, 1],
            luma: 0.0,
            chroma: 0.0,
            preserve: 0.8,
            feather: 12.0,
            mask: String::new(),
            masks: vec![],
            max_edge: 720,
            live: false,
            changed_at: Instant::now(),
            response: Value::Null,
            texture: None,
            source_texture: None,
            show_source: false,
            path: String::new(),
            message: String::new(),
            error: false,
            controls: json!({}),
            preset_subject: "portrait".into(),
            preset_name: String::new(),
            preset_selected: String::new(),
            preset_applied: None,
            presets: vec![],
        }
    }
}
impl FastPreviewPanel {
    #[cfg(test)]
    pub(crate) fn test_current_photo_scope(&mut self, roi: [i32; 4], mask: &str) {
        self.roi=roi;self.mask=mask.into();
    }
    #[cfg(test)]
    pub(crate) fn test_existing_preview(&mut self,ctx:&egui::Context) {
        self.texture=Some(ctx.load_texture("fast-copy-existing-preview",egui::ColorImage::filled([2,2],Color32::WHITE),egui::TextureOptions::LINEAR));
        self.path="synthetic-fast-preview.png".into();self.response=json!({"synthetic":"existing"});
    }
    /// Internal identity for a user-selected workflow; excludes private preset names,
    /// the current image's ROI/mask, cache paths and other unrelated UI state.
    pub(crate) fn workflow_identity(&self) -> Value {
        json!({"project":self.project,"expected_version":self.base,"kind":self.kind,"subject_kind":self.preset_subject,"adjustments":self.adjustments})
    }
    pub(crate) fn workflow_dimensions(&self) -> [u32;2] {self.dimensions}
    pub(crate) fn workflow_source_identity(&self) -> Option<&(String,String)> {self.source_identity.as_ref()}
    /// Bind only when the project/base/size initializes; never silently
    /// relabel an existing draft after a same-ID project or source replacement.
    pub(crate) fn sync_with_source(&mut self, project:&str, base:&str, dimensions:[u32;2], source:Option<(String,String)>) {
        let changed=self.project!=project || self.base!=base || self.dimensions!=dimensions;
        self.sync(project,base,dimensions);
        if changed {self.source_identity=source;}
    }
    /// An explicit preset load supplies a fresh user-chosen draft for this
    /// verified source. Missing provenance remains unavailable for copying.
    pub(crate) fn bind_explicit_workflow_source(&mut self, source:Option<(String,String)>) {self.source_identity=source;}
    pub(crate) fn stop_live_for_full_stage(&mut self) { self.live=false; }
    pub(crate) fn apply_workflow_tone(&mut self, parameters: &Value, subject: &str) {
        self.preset_subject = subject.into();
        self.presets.clear();
        self.preset_selected.clear();
        self.preset_applied = None;
        self.kind = "tone".into();
        self.adjustments = parameters.clone();
        self.invalidate();
        self.message = "已载入光色起点；当前照片的蒙版和查看区域保持不变。".into();
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(&mut self, project: &str, base: &str, dimensions: [u32; 2]) {
        if self.project != project {
            self.reset();
            self.project = project.into();
        }
        if self.base != base || self.dimensions != dimensions {
            self.source_identity=None;
            self.preset_applied = None;
            self.base = base.into();
            self.dimensions = dimensions;
            self.roi = [0, 0, dimensions[0] as i32, dimensions[1] as i32];
            self.mask.clear();
            self.masks.clear();
            self.adjustments = tones();
            self.luma = 0.0;
            self.chroma = 0.0;
            self.live = false;
            self.invalidate();
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"expected_version":self.base,"dimensions":self.dimensions,"session_id":self.session,
        "revision":self.revision,"sent_revision":self.sent_revision,"kind":self.kind,"adjustments":self.adjustments,
        "crop_rect":self.roi,"luma":self.luma,"chroma":self.chroma,"preserve_details":self.preserve,"feather":self.feather,
        "mask_id":self.mask,"max_edge":self.max_edge,"live":self.live,"response":self.response,"preview_path":self.path,
        "displayable":self.texture.is_some(),"source_displayable":self.source_texture.is_some(),"show_source":self.show_source,"controls":self.controls,"message":self.message,"error":self.error})
    }
    pub fn aborted(&mut self, message: &str) {
        self.clear_pixels();
        self.message = message.into();
        self.error = true;
    }
    pub(crate) fn preset_management_failed(&mut self, message: &str) {
        // Editing the preset library must not discard an unrelated photo preview.
        self.message = format!("预设操作未完成：{message}");
        self.error = true;
    }
    fn clear_pixels(&mut self) {
        self.texture = None;
        self.source_texture = None;
        self.show_source = false;
        self.path.clear();
        self.response = Value::Null;
    }
    fn invalidate(&mut self) {
        self.revision = self.revision.saturating_add(1);
        self.changed_at = Instant::now();
        self.clear_pixels();
        self.message = self.changed_message().into();
        self.error = false;
    }
    fn changed_message(&self) -> &'static str {
        if self.live { "参数已改变，等待最新调参预览。" }
        else { "参数已改变，请点击“更新调参预览”查看效果。" }
    }
    fn tone_scope_message(&self) -> &'static str {
        if self.mask.is_empty() {
            "暂存全尺寸候选时：光色作用于全图不透明像素。任务中的局部描述和保护文字不会自动限制光色；需要局部调整时请选择本图蒙版。查看范围仅影响调参预览。"
        } else {
            "暂存全尺寸候选时：光色作用于所选蒙版的修改区，并排除该蒙版的保护区。请确认蒙版适合本图。查看范围仅影响调参预览。"
        }
    }
    fn recipe(&self) -> Value {
        json!({"kind":self.kind,"adjustments":self.adjustments,"roi":self.roi,"luma":self.luma,"chroma":self.chroma,"preserve":self.preserve,"feather":self.feather,"mask":self.mask,"max_edge":self.max_edge})
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn parameters(&self) -> Value {
        let mut p = json!({"crop_rect":self.roi});
        if self.kind == "tone" {
            p["adjustments"] = self.adjustments.clone();
        } else {
            p["zones"] = json!([{"id":"tuning-region","rect":self.roi,"luma":self.luma,"chroma":self.chroma,"preserve_details":self.preserve,"feather":self.feather}]);
        }
        if !self.mask.is_empty() {
            p["mask_id"] = json!(self.mask);
        }
        p
    }
    fn preview_request(&self) -> Value {
        let mut q = self.request("fast_preview");
        q["kind"] = json!(self.kind);
        q["parameters"] = self.parameters();
        q["revision"] = json!(self.revision);
        q["session_id"] = json!(self.session);
        q["max_edge"] = json!(self.max_edge);
        q
    }
    fn full_request(&self) -> Value {
        let mut q = self.request(if self.kind == "tone" {
            "retouch_preview"
        } else {
            "finishing_preview"
        });
        if self.kind == "tone" {
            q["parameters"] = self.adjustments.clone();
        } else {
            q["zones"] = self.parameters()["zones"].clone();
        }
        if !self.mask.is_empty() {
            q["mask_id"] = json!(self.mask);
        }
        q
    }
    fn due(&self, busy: bool) -> bool {
        self.live
            && !busy
            && self.sent_revision != self.revision
            && self.changed_at.elapsed() >= DEBOUNCE
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        let r = &response["result"];
        if op == "series_match" {
            if s(r, "session_id") != self.session || r["revision"].as_u64() != Some(self.revision)
                || s(r, "project") != self.project || s(r, "expected_version") != self.base
                || self.kind != "tone" {
                self.message = "同组参考返回时，照片或参数已变更。已保留当前草稿。".into();
                return;
            }
            if !TONES.iter().all(|(key, _, min, max)| {
                r["parameters"][*key].as_f64().is_some_and(|v| *min <= v && v <= *max)
            }) {
                self.message = "参考光色参数无效。".into();
                self.error = true;
                return;
            }
            if r["after_error"].as_f64().unwrap_or(f64::INFINITY)
                >= r["before_error"].as_f64().unwrap_or(0.) {
                self.message = "这组参考未得到更接近成片的参数，已保留当前草稿。".into();
                return;
            }
            self.adjustments = r["parameters"].clone();
            self.preset_selected.clear();
            self.preset_applied = None;
            self.invalidate();
            self.error = false;
            let warning = r["warnings"].as_array().into_iter().flatten()
                .filter_map(Value::as_str).collect::<Vec<_>>().join(" ");
            self.message = format!("已载入七项光色起点，参考片抽样误差 {} → {}。{} 本图蒙版保持不变。", r["before_error"], r["after_error"], warning);
            return;
        }
        if op == "tone_preset_list" {
            if s(r, "subject_kind") == self.preset_subject {
                self.presets = r["presets"].as_array().cloned().unwrap_or_default();
                self.preset_selected.clear();
                self.preset_applied = None;
                self.message = format!("已读取 {} 个光色预设。", self.presets.len());
                self.error = false;
            }
            return;
        }
        if op == "tone_preset_save" {
            let item = &r["preset"];
            if s(item, "subject_kind") == self.preset_subject && !s(item, "id").is_empty() {
                self.presets.push(item.clone());
                self.preset_selected = s(item, "id").into();
                self.preset_applied = None;
                self.message = "已保存光色参数，可在其他项目读取。".into();
                self.error = false;
            }
            return;
        }
        if op == "tone_preset_update" {
            let item = &r["preset"];
            if s(item, "subject_kind") == self.preset_subject && !s(item, "id").is_empty() {
                if let Some(old) = self.presets.iter_mut().find(|p| s(p, "id") == s(item, "id")) {
                    *old = item.clone();
                }
                if self.preset_selected == s(item, "id") && self.preset_applied.as_ref().is_some_and(|p| s(p, "id") == s(item, "id")) {
                    self.preset_applied = Some(item.clone());
                }
                self.message = "已更新光色预设。".into();
                self.error = false;
            }
            return;
        }
        if op == "tone_preset_delete" {
            let id = s(r, "deleted_id");
            if s(r, "subject_kind") == self.preset_subject && !id.is_empty() {
                self.presets.retain(|p| s(p, "id") != id);
                if self.preset_selected == id { self.preset_selected.clear(); }
                if self.preset_applied.as_ref().is_some_and(|p| s(p, "id") == id) { self.preset_applied = None; }
                self.message = "已删除光色预设；当前滑杆保持不变。".into();
                self.error = false;
            }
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
                self.invalidate();
            }
            return;
        }
        if op == "fast_preview_clear" {
            self.clear_pixels();
            self.live = false;
            self.sent_revision = 0;
            self.message = "已清除本窗口的调参缓存。".into();
            self.error = false;
            return;
        }
        if !matches!(op, "fast_preview" | "fast_preview_status") {
            return;
        }
        // Every result is checked against live UI state, rather than the
        // parameters that happened to be sent when a worker began.
        if s(r, "session_id") != self.session || r["revision"].as_u64() != Some(self.revision) {
            return;
        }
        if r["displayable"].as_bool() != Some(true) || s(r, "status") != "ready" {
            self.clear_pixels();
            self.response = r.clone();
            self.message = format!("调参状态：{}", s(r, "status"));
            self.error = false;
            return;
        }
        if r["current_revision"].as_u64() != Some(self.revision)
            || s(r, "source_version") != self.base
        {
            return;
        }
        self.clear_pixels();
        self.response = r.clone();
        let size = r["size"]
            .as_array()
            .and_then(|a| Some([a.first()?.as_u64()? as usize, a.get(1)?.as_u64()? as usize]));
        for (role, p) in assets {
            let valid = size == Some([p.width, p.height])
                && p.width > 0
                && p.height > 0
                && p.path == s(r, if role == "fast-source" { "source_preview_path" } else { "preview_path" })
                && p.width.checked_mul(p.height).and_then(|n| n.checked_mul(4))
                    == Some(p.pixels.len());
            if valid && (role == "fast-preview" || role == "fast-source") {
                let texture = ctx.load_texture(
                    format!("tuning-{}-{}-{role}", self.session, self.revision),
                    egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                    egui::TextureOptions::LINEAR,
                );
                if role == "fast-source" { self.source_texture = Some(texture); }
                else { self.texture = Some(texture); self.path = p.path; }
            }
        }
        if self.texture.is_none() {
            self.clear_pixels();
            self.message = "本轮调参图未成功解码，旧图已清除。".into();
            self.error = true;
            return;
        }
        self.error = false;
        self.message = if r["cache_hit"].as_bool() == Some(true) {
            "已复用同源同参数缓存。"
        } else {
            "最新调参图已更新。"
        }
        .into();
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        _viewport_height: f32,
        _content_top: f32,
        busy: bool,
    ) -> Option<Value> {
        self.controls = json!({"panel_clip_rect":rect(ui.clip_rect())});
        if self.project.is_empty() || self.base.is_empty() {
            ui.label("请先打开自然美型项目。");
            return None;
        }
        let old = self.recipe();
        let mut request = None;
        let mut refresh = false;
        ui.strong("快速调参预览");
        ui.small("用于比较光色与降噪方向；全尺寸另行暂存，再检查真实细节。");
        ui.small("调前为本次处理输入；两态采用同一预览解码，色彩管理尚未完整验证。");
        let was_live = self.live;
        ui.add_enabled_ui(!busy, |ui| ui.horizontal_wrapped(|ui| {
            for (kind, label) in [("tone", "全图光色"), ("finishing", "分区降噪")] {
                let b = ui.selectable_value(&mut self.kind, kind.into(), label);
                self.controls[format!("kind_{kind}_rect")] = rect(b.rect);
            }
            let b = ui.checkbox(&mut self.live, "自动更新（停手200ms）");
            self.controls["live_rect"] = rect(b.rect);
            let b = ui.add(
                egui::DragValue::new(&mut self.max_edge)
                    .range(32..=1024)
                    .prefix("预览长边 ")
                    .suffix(" px"),
            );
            self.controls["max_edge_rect"] = rect(b.rect);
        }));
        // A mode switch changes what will happen to a dirty draft. Preserve
        // actual errors and completed images instead of replacing their status.
        if self.live != was_live && !self.error && self.texture.is_none()
            && self.sent_revision != self.revision {
            self.message = self.changed_message().into();
        }
        if self.kind == "tone" {
            ui.separator();
            ui.strong("个人光色预设");
            let fit = ui.add_enabled(!busy, egui::Button::new("从同组前后对照提取七项光色"));
            self.controls["series_match_rect"] = rect(fit.rect);
            if fit.on_hover_text("依次选择同一构图的原图、已认可成片。仅替换当前滑杆草稿，保留本图蒙版。").clicked()
                && let Some(before) = rfd::FileDialog::new().set_title("选择参考原图").add_filter("图片", &["png","jpg","jpeg"]).pick_file()
                && let Some(after) = rfd::FileDialog::new().set_title("选择同裁幅参考成片").add_filter("图片", &["png","jpg","jpeg"]).pick_file()
            {
                let mut q = self.request("series_match");
                q["reference_before"] = json!(before);
                q["reference_after"] = json!(after);
                q["revision"] = json!(self.revision);
                q["session_id"] = json!(self.session);
                request = Some(q);
            }
            ui.small("保存当前七项滑杆值；切换真人／手办分类不会改变滑杆。不会保存或自动选择照片、蒙版和区域，应用后仍可调整。");
            ui.add_enabled_ui(!busy, |ui| {
            let old_subject = self.preset_subject.clone();
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.preset_subject, "portrait".into(), "真人");
                ui.selectable_value(&mut self.preset_subject, "figurine".into(), "手办");
            });
            if old_subject != self.preset_subject {
                self.presets.clear();
                self.preset_selected.clear();
                self.preset_applied = None;
            }
            ui.horizontal_wrapped(|ui| {
                let load = ui.add_enabled(!busy, egui::Button::new("读取个人预设"));
                self.controls["tone_presets_load_rect"] = rect(load.rect);
                if load.clicked() {
                    if let Some(root) = super::settings_path().parent() {
                        let mut q = self.request("tone_preset_list");
                        q["library_root"] = json!(root.join("personal-presets").to_string_lossy());
                        q["subject_kind"] = json!(self.preset_subject);
                        request = Some(q);
                    }
                }
                egui::ComboBox::from_id_salt("fast-tone-personal")
                    .selected_text(self.presets.iter().find(|p| s(p, "id") == self.preset_selected).map_or("选择预设", |p| s(p, "label")))
                    .show_ui(ui, |ui| {
                        for preset in &self.presets {
                            ui.selectable_value(&mut self.preset_selected, s(preset, "id").into(), s(preset, "label"));
                        }
                    });
                let apply = ui.add_enabled(!busy && self.presets.iter().any(|p| s(p, "id") == self.preset_selected), egui::Button::new("应用参数"));
                self.controls["tone_presets_apply_rect"] = rect(apply.rect);
                if apply.clicked() {
                    if let Some(preset) = self.presets.iter().find(|p| s(p, "id") == self.preset_selected && s(p, "subject_kind") == self.preset_subject) {
                        self.adjustments = preset["parameters"].clone();
                        self.preset_name = s(preset, "label").into();
                        self.preset_applied = Some(preset.clone());
                        self.message = "已载入参数，可继续调整并更新预览。".into();
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                let applied = self.preset_applied.as_ref().filter(|p| s(p, "id") == self.preset_selected && s(p, "subject_kind") == self.preset_subject).cloned();
                let update = ui.add_enabled(!busy && applied.is_some() && !self.preset_name.trim().is_empty(), egui::Button::new("更新已应用预设"));
                self.controls["tone_presets_update_rect"] = rect(update.rect);
                if update.clicked() {
                    if let (Some(root), Some(expected)) = (super::settings_path().parent(), applied.clone()) {
                        let mut q = self.request("tone_preset_update");
                        q["library_root"] = json!(root.join("personal-presets").to_string_lossy());
                        q["id"] = json!(self.preset_selected);
                        q["label"] = json!(self.preset_name.trim());
                        q["subject_kind"] = json!(self.preset_subject);
                        q["parameters"] = self.adjustments.clone();
                        q["expected"] = expected;
                        request = Some(q);
                    }
                }
                let selected = self.presets.iter().find(|p| s(p, "id") == self.preset_selected && s(p, "subject_kind") == self.preset_subject).cloned();
                let delete = ui.add_enabled(!busy && selected.is_some(), egui::Button::new("删除所选预设"));
                self.controls["tone_presets_delete_rect"] = rect(delete.rect);
                if delete.clicked() {
                    if let (Some(root), Some(expected)) = (super::settings_path().parent(), selected) {
                        let mut q = self.request("tone_preset_delete");
                        q["library_root"] = json!(root.join("personal-presets").to_string_lossy());
                        q["id"] = json!(self.preset_selected);
                        q["subject_kind"] = json!(self.preset_subject);
                        q["expected"] = expected;
                        request = Some(q);
                    }
                }
            });
            ui.small("更新前先应用目标预设；可直接删除所选预设，当前滑杆和已保存的组合快照不变。");
            ui.horizontal_wrapped(|ui| {
                ui.label("预设名称");
                let name = ui.text_edit_singleline(&mut self.preset_name);
                self.controls["tone_presets_name_rect"] = rect(name.rect);
                let save = ui.add_enabled(!busy && !self.preset_name.trim().is_empty(), egui::Button::new("保存当前光色"));
                self.controls["tone_presets_save_rect"] = rect(save.rect);
                if save.clicked() {
                    if let Some(root) = super::settings_path().parent() {
                        let mut q = self.request("tone_preset_save");
                        q["library_root"] = json!(root.join("personal-presets").to_string_lossy());
                        q["id"] = json!(session_id());
                        q["label"] = json!(self.preset_name.trim());
                        q["subject_kind"] = json!(self.preset_subject);
                        q["parameters"] = self.adjustments.clone();
                        request = Some(q);
                    }
                }
            });
            });
            ui.separator();
            // The surrounding vertical scroll area can allocate wider than its
            // visible clip. Bound the slider layout to the visible width;
            // two columns save vertical space when the viewport permits it.
            let visible_width = (ui.clip_rect().right() - ui.cursor().left()).max(0.0);
            ui.allocate_ui_with_layout(egui::vec2(visible_width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                let mut draw_slider = |ui: &mut egui::Ui, index: usize| {
                    let (key, label, lo, hi) = TONES[index];
                    let width = (ui.clip_rect().right() - ui.cursor().left()).min(ui.available_width()).max(0.0);
                    ui.spacing_mut().slider_width = (width - 150.0).clamp(20.0, 100.0);
                    let mut value = self.adjustments[key].as_f64().unwrap_or(0.0);
                    let b = ui.add(egui::Slider::new(&mut value, lo..=hi).text(label));
                    if b.is_pointer_button_down_on() {
                        b.request_focus();
                    }
                    self.controls[format!("tone_{key}_rect")] = rect(b.rect);
                    if b.changed() {
                        self.adjustments[key] = json!(value);
                    }
                };
                if visible_width >= 480.0 {
                    ui.columns(2, |columns| {
                        for index in 0..TONES.len() {
                            draw_slider(&mut columns[index % 2], index);
                        }
                    });
                } else {
                    for index in 0..TONES.len() {
                        draw_slider(ui, index);
                    }
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                for (key, label, value, range) in [
                    ("luma", "亮度降噪", &mut self.luma, 0.0..=1.0),
                    ("chroma", "色度降噪", &mut self.chroma, 0.0..=1.0),
                    ("preserve", "保留细节", &mut self.preserve, 0.0..=1.0),
                    ("feather", "内侧羽化px", &mut self.feather, 0.0..=64.0),
                ] {
                    let b = ui.add(egui::Slider::new(value, range).text(label));
                    if b.is_pointer_button_down_on() {
                        b.request_focus();
                    }
                    self.controls[format!("{key}_rect")] = rect(b.rect);
                }
            });
        }
        ui.add_enabled_ui(!busy, |ui| {
        let precise = egui::CollapsingHeader::new("精确数值")
            .id_salt("fast-precise-values")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if self.kind == "tone" {
                        for (key, label, lo, hi) in TONES {
                            let mut value = self.adjustments[*key].as_f64().unwrap_or(0.0);
                            let b = ui.add(
                                egui::DragValue::new(&mut value)
                                    .range(*lo..=*hi)
                                    .speed(0.01)
                                    .prefix(format!("{label} ")),
                            );
                            self.controls[format!("tone_{key}_value_rect")] = rect(b.rect);
                            if b.changed() {
                                self.adjustments[*key] = json!(value);
                            }
                        }
                    } else {
                        for (key, label, value, hi) in [
                            ("luma", "亮度降噪", &mut self.luma, 1.0),
                            ("chroma", "色度降噪", &mut self.chroma, 1.0),
                            ("preserve", "保留细节", &mut self.preserve, 1.0),
                            ("feather", "内侧羽化px", &mut self.feather, 64.0),
                        ] {
                            let b = ui.add(
                                egui::DragValue::new(value)
                                    .range(0.0..=hi)
                                    .speed(0.01)
                                    .prefix(format!("{label} ")),
                            );
                            self.controls[format!("{key}_value_rect")] = rect(b.rect);
                        }
                    }
                });
            });
        self.controls["precise_section_rect"] = rect(precise.header_response.rect);
        ui.small(if self.kind == "tone" {
            "下方矩形仅决定预览的查看范围，不限制全尺寸光色。需要局部调色时，请选择包含修改区的蒙版。"
        } else {
            "下方矩形是实际降噪责任区，同时作为调参查看范围。"
        });
        ui.horizontal_wrapped(|ui| {
            let dims = [
                self.dimensions[0] as i32,
                self.dimensions[1] as i32,
                self.dimensions[0] as i32,
                self.dimensions[1] as i32,
            ];
            for (i, axis) in ["X ", "Y ", "宽 ", "高 "].iter().enumerate() {
                let min = if i < 2 { 0 } else { 1 };
                let max = if i < 2 {
                    dims[i].saturating_sub(1)
                } else {
                    dims[i]
                };
                let b = ui.add(
                    egui::DragValue::new(&mut self.roi[i])
                        .range(min..=max)
                        .prefix(*axis),
                );
                self.controls[format!("roi_{i}_rect")] = rect(b.rect);
            }
            let b = ui.button("查看全图");
            self.controls["full_roi_rect"] = rect(b.rect);
            if b.clicked() {
                self.roi = [0, 0, self.dimensions[0] as i32, self.dimensions[1] as i32];
            }
        });
        self.roi[2] = self.roi[2].min((self.dimensions[0] as i32 - self.roi[0]).max(1));
        self.roi[3] = self.roi[3].min((self.dimensions[1] as i32 - self.roi[1]).max(1));
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("读取修改／保护蒙版");
            self.controls["masks_refresh_rect"] = rect(b.rect);
            if b.clicked() && !busy {
                request = Some(self.request("quality_state"));
            }
            let b = egui::ComboBox::from_id_salt("fast-mask")
                .selected_text(if self.mask.is_empty() {
                    "未选择修改／保护蒙版".into()
                } else {
                    format!("蒙版 {}", self.mask)
                })
                .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.mask, String::new(), "未选择修改／保护蒙版");
                    for m in &self.masks {
                        if s(m, "base_version") == self.base {
                            let id = s(m, "id");
                            ui.selectable_value(&mut self.mask, id.into(), id);
                        }
                    }
                });
            self.controls["mask_picker_rect"] = rect(b.response.rect);
        });
        ui.small(if self.kind == "tone" {
            "选择蒙版时，只调整其修改区并排除保护区；未选择时，全图的不透明像素均可受调整。光色不会自动套用方案中的硬保护，需要时请选择含保护区的蒙版。"
        } else {
            "选择蒙版时，只处理矩形与蒙版修改区的交集并排除保护区；未选择时，处理矩形内允许处理的像素。降噪还会遵守适用的已确认方案硬保护。"
        });
        });
        if self.recipe() != old {
            self.invalidate();
        }
        if self.kind == "tone" {
            let label = ui.colored_label(if self.mask.is_empty() { Color32::YELLOW } else { Color32::LIGHT_GREEN }, self.tone_scope_message());
            self.controls["tone_scope_rect"] = rect(label.rect);
        }
        ui.horizontal_wrapped(|ui|{
            let b=ui.add_enabled(!busy,egui::Button::new("更新调参预览"));self.controls["refresh_rect"]=rect(b.rect);if b.clicked(){
                // Same-version protection can change after a new confirmation.
                // Re-snapshot it without conflicting with an already sent revision.
                if self.sent_revision==self.revision {self.invalidate();}
                refresh=true;
            }
            let b=ui.add_enabled(!busy,egui::Button::new("读取当前缓存状态"));self.controls["status_rect"]=rect(b.rect);if b.clicked(){let mut q=self.request("fast_preview_status");q["session_id"]=json!(self.session);q["revision"]=json!(self.revision);request=Some(q);}
            let b=ui.add_enabled(!busy,egui::Button::new("清除本窗口缓存"));self.controls["clear_rect"]=rect(b.rect);if b.clicked(){request=Some(json!({"op":"fast_preview_clear","project":self.project,"session_id":self.session}));self.live=false;self.clear_pixels();}
            let b=ui.add_enabled(!busy,egui::Button::new("按当前参数暂存全尺寸候选"));self.controls["full_stage_rect"]=rect(b.rect);if b.clicked(){request=Some(self.full_request());self.live=false;}
        });
        // A single snapshot leaves this panel per host idle slot. While the
        // worker runs, sliders stay editable and only the newest revision waits.
        if request.is_none() && (refresh || self.due(busy)) && !busy {
            request = Some(self.preview_request());
            self.sent_revision = self.revision;
            if !self.error {self.message = "已请求更新调参预览。".into();}
        }
        if self.live && self.sent_revision != self.revision {
            ui.ctx().request_repaint_after(
                DEBOUNCE
                    .saturating_sub(self.changed_at.elapsed())
                    .max(Duration::from_millis(16)),
            );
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
        if let Some(texture) = &self.texture {
            if self.source_texture.is_some() {
                let compare = ui.add_enabled(!busy,egui::Button::new("对照看图"));
                self.controls["compare_rect"] = rect(compare.rect);
                if compare.clicked() { self.show_source = !self.show_source; }
                ui.label(if self.show_source { "调前（当前处理输入）" } else { "调后（快速预览）" });
            } else {
                ui.small("当前调前缩略图不可用；可点击“更新调参预览”重试，或检查核心版本。");
            }
            let texture = if self.show_source { self.source_texture.as_ref().unwrap_or(texture) } else { texture };
            let fit = (720.0 / ui.ctx().pixels_per_point() / texture.size_vec2().y)
                .min(ui.available_width() / texture.size_vec2().x)
                .min(1.0);
            let r = ui.add(
                egui::Image::from_texture(texture).fit_to_exact_size(texture.size_vec2() * fit),
            );
            self.controls["preview_image_rect"] = rect(r.rect);
            ui.small(format!(
                "调参预览 · {}×{} · 修订{} · {}",
                texture.size()[0],
                texture.size()[1],
                self.revision,
                if self.response["cache_hit"].as_bool() == Some(true) {
                    "缓存命中"
                } else {
                    "新计算"
                }
            ));
        }
        request
    }
}
fn rect(r: egui::Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "fast_preview" | "fast_preview_status" | "fast_preview_clear" | "quality_state" | "tone_preset_list" | "tone_preset_save" | "tone_preset_update" | "tone_preset_delete" | "series_match"
    )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    match op {
        "fast_preview" => Some(&["kind", "parameters", "revision", "session_id", "max_edge"]),
        "fast_preview_status" => Some(&["session_id", "revision"]),
        "fast_preview_clear" => Some(&["session_id"]),
        _ => None,
    }
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !matches!(op, "fast_preview" | "fast_preview_status")
        || response["result"]["displayable"].as_bool() != Some(true)
    {
        return vec![];
    }
    let mut paths = response
        .pointer("/result/preview_path")
        .and_then(Value::as_str)
        .map(|p| vec![("fast-preview".into(), p.into())])
        .unwrap_or_default();
    if let Some(path) = response.pointer("/result/source_preview_path").and_then(Value::as_str) {
        paths.push(("fast-source".into(), path.into()));
    }
    paths
}

/// Disposable previews must belong to the current project cache and match
/// their response hashes. Decode only the exact verified bytes.
pub fn load_cache_preview(path: &str, response: &Value, project: &str, role: &str) -> Result<PreviewPixels, String> {
    let r = &response["result"];
    let (sha_field, key_field) = match role { "fast-source" => ("source_preview_sha256", "source_preview_key"), "fast-preview" => ("preview_sha256", "cache_key"), _ => return Err("调参图角色无效".into()) };
    let sha = s(r, sha_field);
    let key = s(r, key_field);
    if sha.len() != 64 || !sha.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
        return Err("调参预览哈希无效".into());
    }
    if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) { return Err("调参预览缓存键无效".into()); }
    let source = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let root = std::fs::canonicalize(Path::new(project)).map_err(|e| e.to_string())?;
    let folder = std::fs::canonicalize(root.join(".interactive-preview")).map_err(|e| e.to_string())?;
    if folder != root.join(".interactive-preview") { return Err("调参预览缓存目录无效".into()); }
    let name = source.file_name().and_then(|n| n.to_str()).ok_or("调参预览文件名无效")?;
    if source.parent() != Some(folder.as_path()) || name != format!("{key}.png") {
        return Err("调参预览不属于项目缓存".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&source).map_err(|e| e.to_string())?.take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > 8 * 1024 * 1024 || format!("{:x}", Sha256::digest(&bytes)) != sha { return Err("调参预览内容校验失败".into()); }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default(); limits.max_alloc = Some(16 * 1024 * 1024); reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?.into_rgba8();
    let w = img.width() as usize; let h = img.height() as usize;
    let size = r["size"].as_array().and_then(|a| Some([a.first()?.as_u64()? as usize, a.get(1)?.as_u64()? as usize]));
    if w == 0 || h == 0 || w > 1024 || h > 1024 || size != Some([w,h]) { return Err("调参预览尺寸不匹配".into()); }
    Ok(PreviewPixels { slot: 0, path: path.into(), width: w, height: h, pixels: img.into_raw() })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(
        ctx: &egui::Context,
        p: &mut FastPreviewPanel,
        events: Vec<egui::Event>,
        busy: bool,
    ) -> Option<Value> {
        let mut request = None;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 900.0),
                )),
                events,
                ..Default::default()
            },
            |ui| request = p.ui(ui, 900.0, 0.0, busy),
        );
        out.textures_delta.clear();
        request
    }
    fn control_center(p: &FastPreviewPanel, key: &str) -> egui::Pos2 {
        let a = p.controls[key].as_array().unwrap();
        egui::pos2(
            (a[0].as_f64().unwrap() + a[2].as_f64().unwrap()) as f32 / 2.0,
            (a[1].as_f64().unwrap() + a[3].as_f64().unwrap()) as f32 / 2.0,
        )
    }
    fn mouse(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    fn panel() -> FastPreviewPanel {
        let mut p = FastPreviewPanel::default();
        p.sync("p", "v1", [800, 600]);
        p
    }
    #[test]
    fn tone_sliders_fit_visible_scroll_area_and_remain_editable() {
        for width in [200.0_f32, 320.0, 479.0, 480.0, 481.0, 800.0, 1440.0] {
            let ctx = egui::Context::default();
            let mut p = panel();
            let render = |p: &mut FastPreviewPanel, events: Vec<egui::Event>| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 2200.0))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        // Model an ancestor whose allocated content is wider
                        // than the actual viewport, as observed in the app.
                        ui.set_min_width(width * 1.5);
                        p.ui(ui, 2200.0, 0.0, false);
                    });
                });
                out.textures_delta.clear();
            };
            render(&mut p, vec![]);
            let clip = p.controls["panel_clip_rect"].as_array().unwrap();
            let right = clip[2].as_f64().unwrap();
            for (key, _, _, _) in TONES {
                let r = p.controls[format!("tone_{key}_rect")].as_array().unwrap();
                assert!(r[2].as_f64().unwrap() <= right + 0.5, "{width}: {key} extends beyond viewport: {r:?}, clip {clip:?}");
            }
            let slider = p.controls["tone_saturation_rect"].as_array().unwrap();
            let pos = egui::pos2(slider[0].as_f64().unwrap() as f32 + 20.0,
                ((slider[1].as_f64().unwrap() + slider[3].as_f64().unwrap()) / 2.0) as f32);
            render(&mut p, vec![egui::Event::PointerMoved(pos), mouse(pos, true)]);
            render(&mut p, vec![mouse(pos, false)]);
            assert_ne!(p.adjustments["saturation"].as_f64(), Some(0.0), "{width}: saturation slider did not respond");
        }
    }
    #[test]
    fn two_column_sliders_fit_the_observed_desktop_vertical_clip() {
        for width in [800.0_f32, 1440.0] {
            let ctx = egui::Context::default();
            let mut p = panel();
            let render = |p: &mut FastPreviewPanel, offset: f32, events: Vec<egui::Event>| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 900.0))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    ui.set_clip_rect(egui::Rect::from_min_max(egui::pos2(0.0, 218.0), egui::pos2(width, 729.0)));
                    ui.add_space(offset);
                    p.ui(ui, 510.0, 218.0, false);
                });
                out.textures_delta.clear();
            };
            render(&mut p, 0.0, vec![]);
            let first = p.controls["tone_exposure_rect"][1].as_f64().unwrap() as f32;
            let offset = 539.0 - first;
            assert!(offset >= 0.0);
            render(&mut p, offset, vec![]);
            for (key, _, _, _) in TONES {
                let r = p.controls[format!("tone_{key}_rect")].as_array().unwrap();
                assert!(r[0].as_f64().unwrap() >= 0.0 && r[2].as_f64().unwrap() <= width as f64 + 0.5
                    && r[1].as_f64().unwrap() >= 218.0 && r[3].as_f64().unwrap() <= 729.0,
                    "{width}: {key} is outside the observed viewport: {r:?}");
            }
            let r = p.controls["tone_saturation_rect"].as_array().unwrap();
            let pos = egui::pos2(r[0].as_f64().unwrap() as f32 + 20.0,
                ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.0) as f32);
            render(&mut p, offset, vec![egui::Event::PointerMoved(pos), mouse(pos, true)]);
            render(&mut p, offset, vec![mouse(pos, false)]);
            assert_ne!(p.adjustments["saturation"].as_f64(), Some(0.0));
        }
    }
    fn pixels() -> PreviewPixels {
        PreviewPixels {
            slot: 0,
            path: "tuning.png".into(),
            width: 720,
            height: 540,
            pixels: vec![255; 720 * 540 * 4],
        }
    }
    fn response(p: &FastPreviewPanel) -> Value {
        json!({"result":{"status":"ready","session_id":p.session,"revision":p.revision,"current_revision":p.revision,"source_version":p.base,"displayable":true,"preview_path":"tuning.png","size":[720,540],"cache_hit":false}})
    }
    fn ready(p: &mut FastPreviewPanel, ctx: &egui::Context) {
        p.completed(
            "fast_preview",
            &response(p),
            vec![("fast-preview".into(), pixels())],
            ctx,
        );
        assert!(p.texture.is_some());
    }
    #[test]
    fn fast_compare_toggles_same_size_and_invalidates_on_any_change() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let mut r = response(&p);
        r["result"]["source_preview_path"] = json!("before.png");
        let mut before = pixels(); before.path = "before.png".into(); before.pixels[0] = 12;
        p.completed("fast_preview", &r, vec![("fast-preview".into(), pixels()), ("fast-source".into(), before)], &ctx);
        assert!(p.texture.is_some() && p.source_texture.is_some() && !p.show_source);
        frame(&ctx, &mut p, vec![], false);
        let point = control_center(&p, "compare_rect");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(point), mouse(point, true)], false);
        frame(&ctx, &mut p, vec![mouse(point, false)], false);
        assert!(p.show_source);
        let source_rect = p.controls["preview_image_rect"].clone();
        frame(&ctx, &mut p, vec![mouse(point, true)], false);
        frame(&ctx, &mut p, vec![mouse(point, false)], false);
        assert!(!p.show_source);
        assert_eq!(source_rect, p.controls["preview_image_rect"]);
        p.invalidate();
        assert!(p.texture.is_none() && p.source_texture.is_none() && !p.show_source);
    }
    #[test]
    fn series_response_respects_draft_and_does_not_copy_masks() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.mask = "this-photo".into();
        let mut params = tones();
        params["warmth"] = json!(-0.18);
        let mut r = json!({"result":{"project":p.project,"expected_version":p.base,
            "revision":p.revision,"session_id":p.session,"parameters":params,"before_error":7.0,"after_error":1.0}});
        p.completed("series_match", &r, vec![], &ctx);
        assert_eq!(p.adjustments["warmth"], -0.18);
        r["result"]["parameters"]["warmth"] = json!(0.72);
        p.completed("series_match", &r, vec![], &ctx);
        assert_eq!(p.adjustments["warmth"], -0.18);
        assert_eq!(p.mask, "this-photo");
        assert!(handles_response("series_match"));
    }
    #[test]
    fn personal_tone_preset_apply_changes_only_parameters_and_invalidates_old_preview() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let mut r = response(&p);
        r["result"]["source_preview_path"] = json!("before.png");
        let mut before = pixels(); before.path = "before.png".into();
        p.completed("fast_preview", &r, vec![("fast-preview".into(), pixels()), ("fast-source".into(), before)], &ctx);
        p.roi = [3, 4, 40, 60];
        p.mask = "current-photo-mask".into();
        p.presets.push(json!({"id":"cool","label":"Cool","subject_kind":"portrait",
            "parameters":{"exposure":0.2,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":-0.1,"tint":0.0,"saturation":0.0}}));
        p.preset_selected = "cool".into();
        frame(&ctx, &mut p, vec![], false);
        let pos = control_center(&p, "tone_presets_apply_rect");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos), mouse(pos, true)], false);
        frame(&ctx, &mut p, vec![mouse(pos, false)], false);
        assert_eq!(p.adjustments["exposure"], 0.2);
        assert_eq!(p.adjustments["warmth"], -0.1);
        assert_eq!(p.roi, [3, 4, 40, 60]);
        assert_eq!(p.mask, "current-photo-mask");
        assert!(p.texture.is_none() && p.source_texture.is_none());
    }
    #[test]
    fn late_personal_preset_list_for_other_subject_is_ignored() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.preset_subject = "figurine".into();
        p.completed("tone_preset_list", &json!({"result":{"subject_kind":"portrait", "presets":[{"id":"x"}]}}), vec![], &ctx);
        assert!(p.presets.is_empty());
    }
    #[test]
    fn tone_preset_edit_requires_applied_item_and_does_not_change_photo_settings() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.roi = [3, 4, 40, 60];
        p.mask = "this-photo".into();
        let original = json!({"id":"a","label":"A","subject_kind":"portrait","parameters":tones(),"created_at":"2026"});
        p.presets = vec![original.clone(), json!({"id":"b","label":"B","subject_kind":"portrait","parameters":tones(),"created_at":"2026"})];
        p.preset_selected = "a".into();
        frame(&ctx, &mut p, vec![], false);
        let update = control_center(&p, "tone_presets_update_rect");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(update), mouse(update, true)], false);
        assert!(frame(&ctx, &mut p, vec![mouse(update, false)], false).is_none());
        let apply = control_center(&p, "tone_presets_apply_rect");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(apply), mouse(apply, true)], false);
        frame(&ctx, &mut p, vec![mouse(apply, false)], false);
        assert_eq!(p.preset_applied, Some(original.clone()));
        p.preset_selected = "b".into();
        frame(&ctx, &mut p, vec![], false);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(update), mouse(update, true)], false);
        assert!(frame(&ctx, &mut p, vec![mouse(update, false)], false).is_none());
        // Deleting B must not require applying B over the current photo's values.
        p.adjustments["exposure"] = json!(0.17);
        frame(&ctx, &mut p, vec![], false);
        let delete = control_center(&p, "tone_presets_delete_rect");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(delete), mouse(delete, true)], false);
        let remove = frame(&ctx, &mut p, vec![mouse(delete, false)], false).unwrap();
        assert_eq!(remove["op"], "tone_preset_delete");
        assert_eq!(remove["id"], "b");
        assert_eq!(remove["expected"]["id"], "b");
        assert_eq!(p.adjustments["exposure"], 0.17);
        assert_eq!(p.mask, "this-photo");
        assert_eq!(p.roi, [3, 4, 40, 60]);
        p.preset_selected = "a".into();
        p.adjustments["exposure"] = json!(0.25);
        frame(&ctx, &mut p, vec![], false);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(update), mouse(update, true)], false);
        let request = frame(&ctx, &mut p, vec![mouse(update, false)], false).unwrap();
        assert_eq!(request["op"], "tone_preset_update");
        assert_eq!(request["expected"], original);
        assert_eq!(request["parameters"]["exposure"], 0.25);
        assert!(request.get("mask_id").is_none() && request.get("roi").is_none());
        let old_tone = p.adjustments.clone();
        p.completed("tone_preset_delete", &json!({"result":{"deleted_id":"a","subject_kind":"portrait"}}), vec![], &ctx);
        assert_eq!(p.adjustments, old_tone);
        assert_eq!(p.roi, [3,4,40,60]);
        assert_eq!(p.mask, "this-photo");
        assert!(p.preset_applied.is_none());
    }
    #[test]
    fn inspect_does_not_expose_personal_preset_names_or_entries() {
        let mut p = panel();
        p.preset_name = "private-caption".into();
        p.preset_selected = "private-id".into();
        p.presets.push(json!({"id":"private-id","label":"private-caption","subject_kind":"portrait","parameters":tones()}));
        let s = p.inspect().to_string();
        assert!(!s.contains("private-caption") && !s.contains("private-id"));
    }
    #[test]
    fn personal_tone_save_request_contains_only_tone_parameters() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.preset_subject = "figurine".into();
        p.preset_name = "冷调".into();
        p.adjustments["warmth"] = json!(-0.25);
        p.roi = [2, 3, 40, 60];
        p.mask = "photo-specific".into();
        frame(&ctx, &mut p, vec![], false);
        let point = control_center(&p, "tone_presets_save_rect");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(point), mouse(point, true)], false);
        let q = frame(&ctx, &mut p, vec![mouse(point, false)], false).unwrap();
        assert_eq!(q["op"], "tone_preset_save");
        assert_eq!(q["subject_kind"], "figurine");
        assert_eq!(q["parameters"]["warmth"], -0.25);
        assert!(q.get("mask_id").is_none() && q.get("roi").is_none());
        assert!(!q["parameters"].to_string().contains("photo-specific"));
    }
    #[test]
    fn fast_compare_source_requires_project_cache_key_sha_and_size() {
        let root = std::env::temp_dir().join(format!("fast-compare-{}-{}", std::process::id(), SESSION_SEQUENCE.fetch_add(1, Ordering::Relaxed)));
        let cache = root.join(".interactive-preview");
        std::fs::create_dir_all(&cache).unwrap();
        let key = "a".repeat(64);
        let path = cache.join(format!("{key}.png"));
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1,2,3,255])).save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let sha = format!("{:x}", Sha256::digest(&bytes));
        let mut r = json!({"result":{"source_preview_sha256":sha,"source_preview_key":key,"size":[2,2]}});
        assert!(load_cache_preview(path.to_str().unwrap(), &r, root.to_str().unwrap(), "fast-source").is_ok());
        r["result"]["preview_sha256"] = r["result"]["source_preview_sha256"].clone();
        r["result"]["cache_key"] = r["result"]["source_preview_key"].clone();
        assert!(load_cache_preview(path.to_str().unwrap(), &r, root.to_str().unwrap(), "fast-preview").is_ok());
        r["result"]["preview_sha256"] = json!("f".repeat(64));
        assert!(load_cache_preview(path.to_str().unwrap(), &r, root.to_str().unwrap(), "fast-preview").is_err());
        r["result"]["size"] = json!([1,2]);
        assert!(load_cache_preview(path.to_str().unwrap(), &r, root.to_str().unwrap(), "fast-source").is_err());
        r["result"]["size"] = json!([2,2]); r["result"]["source_preview_sha256"] = json!("0".repeat(64));
        assert!(load_cache_preview(path.to_str().unwrap(), &r, root.to_str().unwrap(), "fast-source").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[test]
    fn sessions_are_unique_across_windows_and_compact() {
        let a = panel();
        let b = panel();
        assert_ne!(a.session, b.session);
        assert!(a.session.len() <= 80);
        assert!(
            a.session
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        );
    }
    #[test]
    fn parameters_invalidate_immediately_and_debounce_coalesces_to_latest() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        p.live = true;
        let old = p.revision;
        p.adjustments["exposure"] = json!(0.2);
        p.invalidate();
        assert!(p.texture.is_none() && p.path.is_empty() && p.revision == old + 1);
        assert!(!p.due(false));
        p.adjustments["exposure"] = json!(0.3);
        p.invalidate();
        p.changed_at = Instant::now() - Duration::from_millis(220);
        assert!(p.due(false));
        assert_eq!(
            p.preview_request()["parameters"]["adjustments"]["exposure"],
            0.3
        );
        assert!(!p.due(true));
        p.sent_revision = p.revision;
        assert!(!p.due(false));
    }
    #[test]
    fn earlier_revision_and_wrong_source_or_session_never_replace_latest_pixels() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        let path = p.path.clone();
        for key in [
            "revision",
            "current_revision",
            "session_id",
            "source_version",
        ] {
            let mut r = response(&p);
            r["result"][key] = if key.ends_with("revision") {
                json!(p.revision - 1)
            } else {
                json!("old")
            };
            p.completed(
                "fast_preview",
                &r,
                vec![("fast-preview".into(), pixels())],
                &ctx,
            );
            assert_eq!(p.path, path);
            assert!(p.texture.is_some());
        }
    }
    #[test]
    fn changed_source_clears_pixels_roi_mask_and_increments_revision_without_new_session() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        let old = p.revision;
        let session = p.session.clone();
        p.mask = "old-mask".into();
        p.roi = [10, 10, 100, 100];
        p.sync("p", "v2", [1600, 1200]);
        assert_eq!(p.session, session);
        assert!(p.revision > old && p.texture.is_none() && p.mask.is_empty());
        assert_eq!(p.roi, [0, 0, 1600, 1200]);
        assert!(!p.live);
    }
    #[test]
    fn project_change_starts_new_session_and_does_not_inherit_pixels() {
        let mut p = panel();
        let session = p.session.clone();
        p.sync("p2", "v1", [800, 600]);
        assert_ne!(p.session, session);
    }
    #[test]
    fn malformed_or_missing_raster_fails_closed_for_current_revision() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        p.completed("fast_preview", &response(&p), vec![], &ctx);
        assert!(p.texture.is_none() && p.error);
        let mut bad = pixels();
        bad.pixels.pop();
        p.completed(
            "fast_preview",
            &response(&p),
            vec![("fast-preview".into(), bad)],
            &ctx,
        );
        assert!(p.texture.is_none() && p.error);
    }
    #[test]
    fn superseded_status_has_no_displayable_old_raster() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        let mut r = response(&p);
        r["result"]["status"] = json!("source_stale");
        r["result"]["displayable"] = json!(false);
        p.completed("fast_preview_status", &r, vec![], &ctx);
        assert!(p.texture.is_none());
    }
    #[test]
    fn tone_roi_is_preview_viewport_and_full_stage_has_same_global_parameters() {
        let mut p = panel();
        p.roi = [10, 20, 300, 200];
        p.adjustments["exposure"] = json!(0.4);
        p.mask = "saved".into();
        let q = p.preview_request();
        assert_eq!(q["parameters"]["crop_rect"], json!([10, 20, 300, 200]));
        let q = p.full_request();
        assert_eq!(q["op"], "retouch_preview");
        assert_eq!(q["parameters"]["exposure"], 0.4);
        assert!(q.get("crop_rect").is_none());
        assert_eq!(q["mask_id"], "saved");
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn tone_scope_notice_tracks_actual_mask_used_by_clicked_full_stage() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.roi = [10, 20, 300, 200];
        for mask in ["", "current-photo-mask"] {
            p.mask = mask.into();
            frame(&ctx, &mut p, vec![], false);
            assert!(p.controls["tone_scope_rect"].is_array());
            assert!(p.controls["tone_scope_rect"][3].as_f64().unwrap()
                <= p.controls["full_stage_rect"][1].as_f64().unwrap());
            assert!(p.tone_scope_message().contains("暂存全尺寸候选时"));
            assert!(p.tone_scope_message().contains("查看范围仅影响调参预览"));
            if mask.is_empty() {
                assert!(p.tone_scope_message().contains("全图不透明像素"));
                assert!(p.tone_scope_message().contains("不会自动限制"));
            } else {
                assert!(p.tone_scope_message().contains("所选蒙版的修改区"));
            }
            let pos = control_center(&p, "full_stage_rect");
            frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos), mouse(pos, true)], false);
            let request = frame(&ctx, &mut p, vec![mouse(pos, false)], false).expect("stage button must issue a request");
            assert_eq!(request["op"], "retouch_preview");
            assert!(request.get("crop_rect").is_none(), "view rectangle must not pretend to limit full-size tone");
            if mask.is_empty() { assert!(request.get("mask_id").is_none()); }
            else { assert_eq!(request["mask_id"], mask); }
        }
    }
    #[test]
    fn finishing_full_stage_reuses_exact_zone_and_mask_parameters() {
        let mut p = panel();
        p.kind = "finishing".into();
        p.roi = [50, 80, 200, 160];
        p.luma = 0.3;
        p.chroma = 0.4;
        p.mask = "saved".into();
        let small = p.preview_request();
        let full = p.full_request();
        assert_eq!(full["op"], "finishing_preview");
        assert_eq!(full["zones"], small["parameters"]["zones"]);
        assert_eq!(full["mask_id"], small["parameters"]["mask_id"]);
    }
    #[test]
    fn only_disposable_ready_results_load_preview_assets() {
        let p = panel();
        let r = response(&p);
        assert_eq!(
            asset_paths("fast_preview", &r),
            vec![("fast-preview".into(), "tuning.png".into())]
        );
        assert!(asset_paths("retouch_preview", &r).is_empty());
        assert!(asset_paths("fast_preview_clear", &r).is_empty());
    }
    #[test]
    fn current_window_clear_resets_display_and_never_changes_version() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        p.live = true;
        p.completed(
            "fast_preview_clear",
            &json!({"result":{"versions_changed":false}}),
            vec![],
            &ctx,
        );
        assert!(!p.live && p.texture.is_none());
        assert_eq!(p.base, "v1");
    }
    #[test]
    fn actual_slider_stays_editable_while_busy_and_only_latest_revision_is_submitted() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.live = true;
        ready(&mut p, &ctx);
        frame(&ctx, &mut p, vec![], true);
        frame(&ctx, &mut p, vec![], true);
        let a = p.controls["tone_exposure_rect"].as_array().unwrap();
        let at = egui::pos2(
            a[0].as_f64().unwrap() as f32 + 20.0,
            (a[1].as_f64().unwrap() + a[3].as_f64().unwrap()) as f32 / 2.0,
        );
        let before = p.revision;
        assert!(
            frame(
                &ctx,
                &mut p,
                vec![egui::Event::PointerMoved(at), mouse(at, true)],
                true
            )
            .is_none()
        );
        frame(&ctx, &mut p, vec![mouse(at, false)], true);
        assert!(p.revision > before && p.texture.is_none());
        let first = p.adjustments["exposure"].as_f64().unwrap();
        let key = egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: Some(egui::Key::ArrowRight),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(frame(&ctx, &mut p, vec![key], true).is_none());
        assert!(p.adjustments["exposure"].as_f64().unwrap() > first);
        p.changed_at = Instant::now() - Duration::from_millis(220);
        let latest = p.revision;
        let q = frame(&ctx, &mut p, vec![], false).unwrap();
        assert_eq!(q["revision"], latest);
        assert_eq!(q["parameters"]["adjustments"], p.adjustments);
        assert!(frame(&ctx, &mut p, vec![], false).is_none());
    }
    #[test]
    fn real_clear_button_uses_only_own_session_and_no_unsupported_expected_version() {
        let ctx = egui::Context::default();
        let mut p = panel();
        frame(&ctx, &mut p, vec![], false);
        frame(&ctx, &mut p, vec![], false);
        let at = control_center(&p, "clear_rect");
        frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(at), mouse(at, true)],
            false,
        );
        let q = frame(&ctx, &mut p, vec![mouse(at, false)], false).unwrap();
        assert_eq!(q["op"], "fast_preview_clear");
        assert_eq!(q["session_id"], p.session);
        assert!(q.get("expected_version").is_none());
        assert!(!p.live);
    }
    #[test]
    fn expired_current_status_without_source_metadata_clears_cached_picture() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        p.completed("fast_preview_status",&json!({"result":{"status":"expired","displayable":false,"session_id":p.session,"revision":p.revision,"current_revision":null,"source_version":null}}),vec![],&ctx);
        assert!(p.texture.is_none());
        assert!(p.message.contains("expired"));
    }
    #[test]
    fn manual_refresh_resnapshots_same_source_context_with_new_revision() {
        let ctx = egui::Context::default();
        let mut p = panel();
        ready(&mut p, &ctx);
        p.sent_revision = p.revision;
        let before = p.revision;
        let parameters = p.parameters();
        frame(&ctx, &mut p, vec![], false);
        frame(&ctx, &mut p, vec![], false);
        let at = control_center(&p, "refresh_rect");
        frame(
            &ctx,
            &mut p,
            vec![egui::Event::PointerMoved(at), mouse(at, true)],
            false,
        );
        let q = frame(&ctx, &mut p, vec![mouse(at, false)], false).unwrap();
        assert!(q["revision"].as_u64().unwrap() > before);
        assert_eq!(q["parameters"], parameters);
        assert_eq!(q["expected_version"], "v1");
        assert!(p.texture.is_none());
    }
    #[test]
    fn manual_refresh_keeps_auto_update_off_until_user_enables_it() {
        let ctx=egui::Context::default();let mut p=panel();
        assert!(!p.live);
        frame(&ctx,&mut p,vec![],false);
        let refresh=control_center(&p,"refresh_rect");
        assert!(frame(&ctx,&mut p,vec![egui::Event::PointerMoved(refresh),mouse(refresh,true)],false).is_none());
        let first=frame(&ctx,&mut p,vec![mouse(refresh,false)],false).expect("manual preview request");
        assert_eq!(first["op"],"fast_preview");assert!(!p.live);
        assert!(frame(&ctx,&mut p,vec![],false).is_none());

        let a=p.controls["tone_exposure_rect"].as_array().unwrap();
        let at=egui::pos2(a[0].as_f64().unwrap() as f32+20.0,((a[1].as_f64().unwrap()+a[3].as_f64().unwrap())/2.0) as f32);
        let before=p.adjustments["exposure"].clone();
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(at),mouse(at,true)],false);
        frame(&ctx,&mut p,vec![mouse(at,false)],false);
        assert_ne!(p.adjustments["exposure"],before);
        p.changed_at=Instant::now()-DEBOUNCE-Duration::from_millis(1);
        assert!(frame(&ctx,&mut p,vec![],false).is_none(),"manual mode must not launch another preview");

        let automatic=control_center(&p,"live_rect");
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(automatic),mouse(automatic,true)],false);
        let next=frame(&ctx,&mut p,vec![mouse(automatic,false)],false).expect("enabling automatic updates sends latest revision");
        assert!(p.live);assert_eq!(next["revision"],json!(p.revision));
        assert_eq!(next["parameters"]["adjustments"]["exposure"],p.adjustments["exposure"]);
        assert!(frame(&ctx,&mut p,vec![],false).is_none(),"same revision must not be sent twice");

        let refresh=control_center(&p,"refresh_rect");
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(refresh),mouse(refresh,true)],false);
        assert!(frame(&ctx,&mut p,vec![mouse(refresh,false)],false).is_some());
        assert!(p.live,"manual refresh must also preserve an enabled automatic mode");
    }
    #[test]
    fn dirty_preview_message_follows_mode_without_hiding_error_or_completed_image() {
        let ctx=egui::Context::default();let mut p=panel();
        frame(&ctx,&mut p,vec![],false);
        let a=p.controls["tone_exposure_rect"].as_array().unwrap();
        let at=egui::pos2(a[0].as_f64().unwrap() as f32+20.0,((a[1].as_f64().unwrap()+a[3].as_f64().unwrap())/2.0) as f32);
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(at),mouse(at,true)],false);
        frame(&ctx,&mut p,vec![mouse(at,false)],false);
        assert!(p.message.contains("请点击“更新调参预览”"));
        p.changed_at=Instant::now()-DEBOUNCE-Duration::from_millis(1);
        assert!(frame(&ctx,&mut p,vec![],false).is_none(),"manual mode does not launch a preview");
        p.changed_at=Instant::now();
        let automatic=control_center(&p,"live_rect");
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(automatic),mouse(automatic,true)],false);
        assert!(frame(&ctx,&mut p,vec![mouse(automatic,false)],false).is_none());
        assert!(p.live && p.message.contains("等待最新调参预览"));
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(automatic),mouse(automatic,true)],false);
        frame(&ctx,&mut p,vec![mouse(automatic,false)],false);
        assert!(!p.live && p.message.contains("请点击“更新调参预览”"));
        let refresh=control_center(&p,"refresh_rect");
        frame(&ctx,&mut p,vec![egui::Event::PointerMoved(refresh),mouse(refresh,true)],false);
        assert!(frame(&ctx,&mut p,vec![mouse(refresh,false)],false).is_some());
        assert_eq!(p.message,"已请求更新调参预览。");

        for with_error in [true,false] {
            let ctx=egui::Context::default();let mut p=panel();
            if with_error {p.aborted("真实错误");} else {ready(&mut p,&ctx);}
            let original_message=p.message.clone();let original_image=p.texture.is_some();p.changed_at=Instant::now();
            frame(&ctx,&mut p,vec![],false);let automatic=control_center(&p,"live_rect");
            frame(&ctx,&mut p,vec![egui::Event::PointerMoved(automatic),mouse(automatic,true)],false);
            frame(&ctx,&mut p,vec![mouse(automatic,false)],false);
            assert!(p.live);assert_eq!(p.message,original_message);assert_eq!(p.texture.is_some(),original_image);
            assert_eq!(p.error,with_error);
        }
    }
}
