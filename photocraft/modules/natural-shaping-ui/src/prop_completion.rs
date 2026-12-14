//! Prop context and independent native donor controls; image writes stay in the core.
use super::{PreviewPixels, s};
use egui::{Color32, Pos2, Rect, Sense, Stroke, TextureHandle, pos2, vec2};
use serde::Serialize;
use serde_json::{Value, json};
#[cfg(test)]
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Repair,
    Anchor,
    Context,
    Donor,
}
#[derive(Clone, Serialize)]
struct DonorDrag {
    id: String,
    label: String,
    source: [f32; 2],
    target: [f32; 2],
    radius: f32,
}
#[derive(Clone, Serialize)]
struct LocalPart {
    id: String,
    mask_id: String,
    drags: Vec<DonorDrag>,
    strength: f32,
}
fn effective_target(drag: &DonorDrag, strength: f32) -> [f32; 2] {
    [
        drag.source[0] + (drag.target[0] - drag.source[0]) * strength,
        drag.source[1] + (drag.target[1] - drag.source[1]) * strength,
    ]
}
struct Pending {
    op: String,
    project: String,
    source: String,
    revision: u64,
    request: Value,
    baseline: bool,
    authority: Value,
    prop_snapshot: Value,
    job_snapshot: Value,
    mask_snapshot: Value,
}

pub struct PropPanel {
    project: String,
    base: String,
    dimensions: [u32; 2],
    authority: Value,
    status_props: Value,
    status_jobs: Value,
    status_masks: Value,
    restore_selection: String,
    draft_dirty: bool,
    texture: Option<TextureHandle>,
    rect: [i32; 4],
    context: [i32; 4],
    limited_context: bool,
    expansion: [u32; 4],
    target_edge: u32,
    tool: Tool,
    anchors: Vec<Value>,
    drag_start: Option<[f32; 2]>,
    drag_end: Option<[f32; 2]>,
    prepared: Value,
    response: Value,
    candidate: String,
    mask: String,
    alignment: String,
    parts: Vec<LocalPart>,
    selected_part: usize,
    donor: Option<TextureHandle>,
    donor_binding: Value,
    overlay: f32,
    radius: f32,
    revision: u64,
    pending: Option<Pending>,
    ready_candidate: String,
    preview_id: String,
    anchor_verified: bool,
    anchor_notice: String,
    anchor_blend: f32,
    assets: BTreeMap<String, TextureHandle>,
    message: String,
    error: bool,
    model_job: Option<(String, String)>,
    quality_handoff: Option<(String, String)>,
    controls: Value,
}
impl Default for PropPanel {
    fn default() -> Self {
        Self {
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            authority: Value::Null,
            status_props: Value::Null,
            status_jobs: Value::Null,
            status_masks: Value::Null,
            restore_selection: String::new(),
            draft_dirty: false,
            texture: None,
            rect: [0, 0, 1, 1],
            context: [0, 0, 1, 1],
            limited_context: false,
            expansion: [128, 128, 256, 128],
            target_edge: 1536,
            tool: Tool::Repair,
            anchors: vec![],
            drag_start: None,
            drag_end: None,
            prepared: Value::Null,
            response: Value::Null,
            candidate: String::new(),
            mask: String::new(),
            alignment: String::new(),
            parts: vec![],
            selected_part: 0,
            donor: None,
            donor_binding: Value::Null,
            overlay: 0.,
            radius: 128.,
            revision: 0,
            pending: None,
            ready_candidate: String::new(),
            preview_id: String::new(),
            anchor_verified: false,
            anchor_notice: String::new(),
            anchor_blend: 0.5,
            assets: BTreeMap::new(),
            message: String::new(),
            error: false,
            model_job: None,
            quality_handoff: None,
            controls: json!({}),
        }
    }
}
fn rect_json(r: Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
fn bounded_rect(a: [f32; 2], b: [f32; 2], size: [u32; 2]) -> [i32; 4] {
    let x = a[0]
        .min(b[0])
        .floor()
        .clamp(0., size[0].saturating_sub(1) as f32) as i32;
    let y = a[1]
        .min(b[1])
        .floor()
        .clamp(0., size[1].saturating_sub(1) as f32) as i32;
    let right = a[0].max(b[0]).ceil().clamp((x + 1) as f32, size[0] as f32) as i32;
    let bottom = a[1].max(b[1]).ceil().clamp((y + 1) as f32, size[1] as f32) as i32;
    [x, y, right - x, bottom - y]
}
fn native_point(image: Rect, size: [u32; 2], point: Pos2) -> [f32; 2] {
    [
        ((point.x - image.min.x) * size[0] as f32 / image.width())
            .clamp(0., size[0].saturating_sub(1) as f32),
        ((point.y - image.min.y) * size[1] as f32 / image.height())
            .clamp(0., size[1].saturating_sub(1) as f32),
    ]
}
// The core normalizes numbers to f64; JSON integer/float spellings are immaterial.
fn same_recipe(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| a == b)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_recipe(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, a)| b.get(k).is_some_and(|b| same_recipe(a, b)))
        }
        _ => a == b,
    }
}
fn parts(value: &Value) -> Value {
    value
        .get("local_parts")
        .cloned()
        .unwrap_or_else(|| json!([]))
}
fn selected_prop(props: &Value, id: &str) -> Value {
    if id.is_empty() {
        return Value::Null;
    }
    let mut matching = props
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| s(v, "id") == id);
    match (matching.next(), matching.next()) {
        (Some(item), None) => item.clone(),
        _ => Value::Null,
    }
}
fn without_public_extensions(value: &Value, extensions: &[&str]) -> Option<Value> {
    let mut object = value.as_object()?.clone();
    for key in extensions {
        object.remove(*key);
    }
    Some(Value::Object(object))
}
fn read_rect(value: &Value) -> Option<[i32; 4]> {
    let a = value.as_array()?;
    if a.len() != 4 {
        return None;
    }
    Some([
        i32::try_from(a[0].as_i64()?).ok()?,
        i32::try_from(a[1].as_i64()?).ok()?,
        i32::try_from(a[2].as_i64()?).ok()?,
        i32::try_from(a[3].as_i64()?).ok()?,
    ])
}
// Mirror the core point-anchor contract: Python rounds half to even and
// fixes the complete native protection circle in the recorded sample rect.
fn valid_restored_ellipse(anchor: &Value, size: [u32; 2]) -> bool {
    let Some(points) = anchor["point"].as_array() else {
        return false;
    };
    let Some(center) = anchor["sample_center"].as_array() else {
        return false;
    };
    let Some(radius) = anchor["radius"].as_u64() else {
        return false;
    };
    if points.len() != 2 || center.len() != 2 || !(2..=128).contains(&radius) || size.contains(&0) {
        return false;
    }
    let (Some(x), Some(y)) = (points[0].as_f64(), points[1].as_f64()) else {
        return false;
    };
    if !x.is_finite()
        || !y.is_finite()
        || x < 0.0
        || y < 0.0
        || x > f64::from(size[0] - 1)
        || y > f64::from(size[1] - 1)
    {
        return false;
    }
    let cx = x.round_ties_even() as i64;
    let cy = y.round_ties_even() as i64;
    let r = radius as i64;
    let Some(rect) = read_rect(&anchor["rect"]) else {
        return false;
    };
    center[0].as_i64() == Some(cx)
        && center[1].as_i64() == Some(cy)
        && i64::from(rect[0]) == cx - r
        && i64::from(rect[1]) == cy - r
        && i64::from(rect[2]) == 2 * r + 1
        && i64::from(rect[3]) == 2 * r + 1
}
struct RestoredGeometry {
    rect: [i32; 4],
    context: [i32; 4],
    expansion: [u32; 4],
    target_edge: u32,
    anchors: Vec<Value>,
}
fn restore_geometry(prop: &Value, job: &Value, size: [u32; 2]) -> Option<RestoredGeometry> {
    let within = |r: [i32; 4]| {
        r[0] >= 0
            && r[1] >= 0
            && r[2] > 0
            && r[3] > 0
            && i64::from(r[0]) + i64::from(r[2]) <= i64::from(size[0])
            && i64::from(r[1]) + i64::from(r[3]) <= i64::from(size[1])
    };
    let rect = read_rect(&prop["rect"])?;
    let context = if prop.get("context_rect").is_none() {
        [
            0,
            0,
            i32::try_from(size[0]).ok()?,
            i32::try_from(size[1]).ok()?,
        ]
    } else {
        read_rect(&prop["context_rect"])?
    };
    if !within(rect)
        || !within(context)
        || rect[0] < context[0]
        || rect[1] < context[1]
        || i64::from(rect[0]) + i64::from(rect[2]) > i64::from(context[0]) + i64::from(context[2])
        || i64::from(rect[1]) + i64::from(rect[3]) > i64::from(context[1]) + i64::from(context[3])
    {
        return None;
    }
    let expansion_values = prop["expansion"].as_array()?;
    if expansion_values.len() != 4 {
        return None;
    }
    let expansion = [
        u32::try_from(expansion_values[0].as_u64()?).ok()?,
        u32::try_from(expansion_values[1].as_u64()?).ok()?,
        u32::try_from(expansion_values[2].as_u64()?).ok()?,
        u32::try_from(expansion_values[3].as_u64()?).ok()?,
    ];
    if expansion.iter().any(|v| *v > 2048) {
        return None;
    }
    let target = job["target_size"].as_array()?;
    if target.len() != 2 {
        return None;
    }
    let width = u32::try_from(target[0].as_u64()?).ok()?;
    let height = u32::try_from(target[1].as_u64()?).ok()?;
    if width == 0 || height == 0 || width > 32768 || height > 32768 {
        return None;
    }
    let anchors = prop["anchors"].as_array()?;
    if anchors.is_empty()
        || anchors.len() > 16
        || !anchors.iter().all(|v| {
            !s(v, "id").is_empty()
                && !s(v, "label").is_empty()
                && read_rect(&v["rect"]).is_some_and(within)
                && match s(v, "shape") {
                    "rect" => {
                        v.get("point").is_none()
                            && v.get("radius").is_none()
                            && v.get("sample_center").is_none()
                    }
                    "ellipse" => valid_restored_ellipse(v, size),
                    _ => false,
                }
        })
    {
        return None;
    }
    Some(RestoredGeometry {
        rect,
        context,
        expansion,
        target_edge: width.max(height).clamp(256, 4096),
        anchors: anchors.clone(),
    })
}
// Evidence is shown only as the complete, decoded set bound to this exact
// preview receipt. The ordinary preview remains usable if evidence is missing.
fn check_anchor_evidence(
    response: &Value,
    pixels: &[(String, PreviewPixels)],
) -> Result<(), String> {
    let preview = &response["preview"];
    let fingerprint = s(preview, "parameter_fingerprint");
    let status = &preview["anchor_evidence_status"];
    if status.is_null() {
        return Err("此预览没有逐锚点证据；请重新预览或人工检查普通画面。".into());
    }
    if fingerprint.is_empty()
        || s(status, "parameter_fingerprint") != fingerprint
        || response["anchor_evidence_status"] != *status
        || s(&response["prop"], "id") != s(preview, "prop_id")
        || s(&response["prop"], "source_sha256") != s(preview, "source_sha256")
        || response["prop"]["stable_frame"] != preview["stable_frame"]
    {
        return Err("逐锚点证据与当前预览来源或指纹不一致，请重新预览。".into());
    }
    if s(status, "state") == "not_generated_budget_exceeded" {
        let reasons = status["reason_codes"]
            .as_array()
            .map(|r| {
                r.iter()
                    .filter_map(Value::as_str)
                    .map(|r| match r {
                        "view_pixels_exceeded" => "单张面积超限",
                        "total_pixels_exceeded" => "总面积超限",
                        "image_count_exceeded" => "图像数量超限",
                        _ => "其他预算限制",
                    })
                    .collect::<Vec<_>>()
                    .join("、")
            })
            .unwrap_or_default();
        return Err(format!(
            "逐锚点证据未生成：{reasons}。普通预览仍可查看，请人工检查连接；需要证据时重新准备合适锚点。"
        ));
    }
    if s(status, "state") != "complete" || preview["anchor_evidence"] != response["anchor_evidence"]
    {
        return Err("逐锚点证据不完整，请重新预览。".into());
    }
    let items = preview["anchor_evidence"]
        .as_array()
        .ok_or("逐锚点证据缺失，请重新预览。")?;
    let anchors = response["prop"]["anchors"]
        .as_array()
        .ok_or("锚点来源缺失，请重新预览。")?;
    if items.is_empty()
        || items.len() != anchors.len()
        || status["requested"]["anchor_count"].as_u64() != Some(items.len() as u64)
    {
        return Err("逐锚点证据数量不完整，请重新预览。".into());
    }
    for (index, (item, anchor)) in items.iter().zip(anchors).enumerate() {
        let rect = item["view_rect"].as_array().ok_or("逐锚点坐标缺失。")?;
        if rect.len() != 4
            || item["anchor_rect"] != anchor["rect"]
            || item["id"] != anchor["id"]
            || s(item, "parameter_fingerprint") != fingerprint
        {
            return Err("逐锚点范围或指纹不一致，请重新预览。".into());
        }
        let (width, height) = (
            rect[2].as_u64().ok_or("逐锚点宽度无效。")?,
            rect[3].as_u64().ok_or("逐锚点高度无效。")?,
        );
        if width == 0 || height == 0 {
            return Err("逐锚点尺寸无效。".into());
        }
        for name in [
            "source",
            "mapped_donor",
            "coverage",
            "protection",
            "contribution_alpha",
            "masked_preview",
        ] {
            let role = format!("anchor_{index}_{name}");
            if s(&item["assets"], name) != role {
                return Err("逐锚点视图角色不一致。".into());
            }
            let a = &response["assets"][&role];
            let saved = &preview["assets"][&role];
            let path = s(a, "image_path");
            if path.is_empty()
                || s(a, "sha256").is_empty()
                || s(a, "sha256") != s(saved, "sha256")
                || a["width"].as_u64() != Some(width)
                || a["height"].as_u64() != Some(height)
                || saved["width"] != a["width"]
                || saved["height"] != a["height"]
            {
                return Err("逐锚点视图记录不完整或尺寸不一致。".into());
            }
            let mut matching = pixels.iter().filter(|(key, _)| key == &role);
            let Some((_, pixel)) = matching.next() else {
                return Err("逐锚点视图加载失败，请重新预览。".into());
            };
            if matching.next().is_some()
                || pixel.path != path
                || pixel.width as u64 != width
                || pixel.height as u64 != height
            {
                return Err("逐锚点视图像素不完整或来源不一致。".into());
            }
        }
    }
    Ok(())
}
impl PropPanel {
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
        let dimensions = [dimensions[0].max(1), dimensions[1].max(1)];
        if self.project != project || self.base != base || self.dimensions != dimensions {
            // Preserve an in-flight receipt long enough to reject its old scope.
            let pending = self.pending.take();
            let revision = self.revision.wrapping_add(1);
            self.reset();
            self.pending = pending;
            self.revision = revision;
            self.project = project.into();
            self.base = base.into();
            self.dimensions = dimensions;
            self.rect = [0, 0, dimensions[0] as i32, dimensions[1] as i32];
            self.context = self.rect;
        }
        if let Some(texture) = texture {
            self.texture = Some(texture.clone());
        }
    }
    pub fn bind_status(&mut self, status: &Value) {
        let version = status["versions"]
            .as_array()
            .and_then(|versions| versions.iter().find(|v| s(v, "id") == self.base));
        let source = version.map(|v| v["image"].clone()).unwrap_or(Value::Null);
        let next = json!({"project_id":status["project_id"],"current_version":status["current_version"],"source":source,
            "plans":status["plans"],"treatments":status["treatments"],"treatment_confirmations":status["treatment_confirmations"],
            "plan_authority_complete":status["plan_authority_complete"]});
        if !self.authority.is_null() && self.authority != next {
            self.invalidate(false, true);
            self.prepared = Value::Null;
            self.model_job = None;
            self.restore_selection.clear();
        }
        let next_props = status["prop_completions"].clone();
        if !self.status_props.is_null()
            && !self.restore_selection.is_empty()
            && selected_prop(&self.status_props, &self.restore_selection)
                != selected_prop(&next_props, &self.restore_selection)
            && (self.pending.as_ref().is_some_and(|p| p.op == "prop_state")
                || s(&self.prepared["prop"], "id") == self.restore_selection)
        {
            self.invalidate(false, true);
            self.prepared = Value::Null;
        }
        // Check the installed task independently of the dropdown: selecting
        // another task never changes which installed job needs validation.
        let prepared_id = s(&self.prepared["prop"], "id").to_owned();
        if !prepared_id.is_empty() {
            let prop = &self.prepared["prop"];
            let job = &self.prepared["job"];
            let mask = &self.prepared["mask"];
            let prop_same =
                without_public_extensions(prop, &["job", "mask", "input_annotation_path"])
                    == Some(selected_prop(&next_props, &prepared_id));
            let job_same = *job == selected_prop(&status["jobs"], s(prop, "job_id"));
            let mask_same =
                without_public_extensions(mask, &["mask_path", "protect_path", "overlay_path"])
                    == Some(selected_prop(&status["quality_masks"], s(prop, "mask_id")));
            if !prop_same || !job_same || !mask_same {
                self.invalidate(false, true);
                self.prepared = Value::Null;
            }
        }
        self.status_props = next_props;
        self.status_jobs = status["jobs"].clone();
        self.status_masks = status["quality_masks"].clone();
        self.authority = next;
    }
    fn has_draft(&self) -> bool {
        self.draft_dirty
            || !self.parts.is_empty()
            || !self.candidate.is_empty()
            || !self.alignment.trim().is_empty()
            || (!self.mask.is_empty() && self.mask != s(&self.prepared["mask"], "id"))
            || self.drag_start.is_some()
            || self.drag_end.is_some()
    }
    fn restore_controls(&mut self, ui: &mut egui::Ui, status: &Value, request: &mut Option<Value>) {
        ui.separator();
        ui.label("恢复先前准备的道具任务：选择同源任务后重新验证；不会自动选择候选或暂存。");
        let source_hash = s(&self.authority["source"], "sha256").to_owned();
        let choices = status["prop_completions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| {
                s(item, "source_version") == self.base
                    && !source_hash.is_empty()
                    && s(item, "source_sha256") == source_hash
                    && !s(item, "id").is_empty()
            })
            .collect::<Vec<_>>();
        let mut changed = false;
        let selector = egui::ComboBox::from_id_salt("prop-restore-selection")
            .selected_text(if self.restore_selection.is_empty() {
                "选择同源任务"
            } else {
                &self.restore_selection
            })
            .show_ui(ui, |ui| {
                for item in choices {
                    let id = s(item, "id");
                    let choice =
                        ui.selectable_value(&mut self.restore_selection, id.to_owned(), id);
                    self.controls[format!("restore_choice_{id}")] = rect_json(choice.rect);
                    changed |= choice.changed();
                }
            });
        self.controls["restore_selector"] = rect_json(selector.response.rect);
        if changed {
            self.invalidate(false, true);
        }
        if self.has_draft() {
            ui.colored_label(
                Color32::YELLOW,
                "当前有未保存框选、候选、蒙版、对齐或部件控制，恢复已阻止；草稿保持原样。若确定放弃，请清空草稿。",
            );
            let clear = ui.button("清空道具草稿");
            self.controls["clear_draft"] = rect_json(clear.rect);
            if clear.clicked() {
                self.anchors.clear();
                self.parts.clear();
                self.candidate.clear();
                self.mask.clear();
                self.alignment.clear();
                self.selected_part = 0;
                self.rect = [0, 0, self.dimensions[0] as i32, self.dimensions[1] as i32];
                self.context = self.rect;
                self.limited_context = false;
                self.expansion = [128, 128, 256, 128];
                self.target_edge = 1536;
                self.invalidate(true, true);
                self.draft_dirty = false;
            }
        }
        let enabled = !self.has_draft()
            && !selected_prop(&self.status_props, &self.restore_selection).is_null()
            && !self.restore_selection.is_empty()
            && s(&self.authority, "current_version") == self.base
            && !source_hash.is_empty()
            && self.authority["plan_authority_complete"] == true;
        let button = ui.add_enabled(enabled, egui::Button::new("验证并恢复已准备任务"));
        self.controls["restore_button"] = rect_json(button.rect);
        if button.clicked() {
            *request = Some(self.issue(json!({"op":"prop_state","project":self.project,"expected_version":self.base,"prop_id":self.restore_selection}), false));
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"source_version":self.base,"rect":self.rect,"context_rect":self.context_rect(),"limited_context":self.limited_context,
            "expansion":self.expansion,"anchors":self.anchors,"prepared":self.prepared,"restore_selection":self.restore_selection,"draft_dirty":self.draft_dirty,"candidate_id":self.candidate,"mask_id":self.mask,
            "alignment_id":self.alignment,"local_parts":self.parts,"selected_part":self.selected_part,"revision":self.revision,
            "preview_id":self.preview_id,"anchor_verified":self.anchor_verified,"anchor_notice":self.anchor_notice,"anchor_blend":self.anchor_blend,"ready_candidate":self.ready_candidate,"donor_ready":self.donor_ready(),"donor_binding":self.donor_binding,
            "tool":match self.tool{Tool::Repair=>"repair",Tool::Anchor=>"anchor",Tool::Context=>"context",Tool::Donor=>"donor"},
            "asset_roles":self.assets.keys().collect::<Vec<_>>(),"response":self.response,"message":self.message,"error":self.error,"controls":self.controls})
    }
    pub fn take_model_job(&mut self) -> Option<(String, String)> {
        self.model_job.take()
    }
    pub fn take_quality_handoff(&mut self) -> Option<(String, String)> {
        self.quality_handoff.take()
    }
    fn context_rect(&self) -> [i32; 4] {
        if self.limited_context {
            self.context
        } else {
            [0, 0, self.dimensions[0] as i32, self.dimensions[1] as i32]
        }
    }
    fn binding(&self) -> Value {
        json!({"project":self.project,"source":self.base,"job":s(&self.prepared["job"],"id"),"candidate":self.candidate,"mask":self.mask,"alignment":self.alignment.trim()})
    }
    fn donor_ready(&self) -> bool {
        self.donor.is_some() && self.donor_binding == self.binding()
    }
    fn invalidate(&mut self, preparation: bool, donor: bool) {
        self.revision = self.revision.wrapping_add(1);
        self.assets.clear();
        self.response = Value::Null;
        self.anchor_verified = false;
        self.anchor_notice.clear();
        self.ready_candidate.clear();
        self.preview_id.clear();
        self.drag_start = None;
        self.drag_end = None;
        if preparation {
            self.draft_dirty = true;
            self.prepared = Value::Null;
            self.model_job = None;
        }
        if donor || preparation {
            self.donor = None;
            self.donor_binding = Value::Null;
        }
    }
    pub fn aborted(&mut self, error: &str) {
        self.revision = self.revision.wrapping_add(1);
        self.response = Value::Null;
        self.anchor_verified = false;
        self.anchor_notice.clear();
        self.assets.clear();
        self.ready_candidate.clear();
        self.preview_id.clear();
        self.pending = None;
        self.message = error.into();
        self.error = true;
    }
    fn issue(&mut self, request: Value, baseline: bool) -> Value {
        let prop_snapshot = selected_prop(&self.status_props, &self.restore_selection);
        let job_snapshot = selected_prop(&self.status_jobs, s(&prop_snapshot, "job_id"));
        let mask_snapshot = selected_prop(&self.status_masks, s(&prop_snapshot, "mask_id"));
        self.pending = Some(Pending {
            op: s(&request, "op").into(),
            project: self.project.clone(),
            source: self.base.clone(),
            revision: self.revision,
            request: request.clone(),
            baseline,
            authority: self.authority.clone(),
            prop_snapshot,
            job_snapshot,
            mask_snapshot,
        });
        request
    }
    fn callback_matches(&self, op: &str, response: &Value) -> bool {
        if self.pending.as_ref().is_some_and(|p| p.op != op) {
            return false;
        }
        let pending = self.pending.as_ref().filter(|p| p.op == op);
        if pending.is_some_and(|p| {
            p.project != self.project
                || p.source != self.base
                || p.revision != self.revision
                || p.authority != self.authority
        }) {
            return false;
        }
        let fallback;
        let request = if let Some(p) = pending {
            &p.request
        } else {
            fallback = match op {
                "prop_prepare" => self.prepare_request(),
                "prop_stage" => self.stage_request(),
                _ => self.preview_request(false),
            };
            &fallback
        };
        if op == "prop_state" {
            let Some(pending) = pending else {
                return false;
            };
            let prop = &response["prop"];
            let job = &response["job"];
            let mask = &response["mask"];
            let source = &self.authority["source"];
            let plan_ok = self.authority["plans"].as_array().is_some_and(|plans| {
                plans
                    .iter()
                    .any(|p| s(p, "id") == s(prop, "plan_id") && s(p, "state") == "confirmed")
            });
            let treatment = &prop["treatment_binding"];
            let treatment_ok = treatment.is_null()
                || self.authority["treatments"]
                    .as_array()
                    .is_some_and(|items| {
                        items.iter().any(|v| {
                            s(v, "id") == s(treatment, "id")
                                && s(v, "content_sha256") == s(treatment, "sha256")
                        })
                    });
            return !self.has_draft()
                && !pending.prop_snapshot.is_null()
                && !pending.job_snapshot.is_null()
                && !pending.mask_snapshot.is_null()
                && pending.job_snapshot
                    == selected_prop(&self.status_jobs, s(&pending.prop_snapshot, "job_id"))
                && pending.mask_snapshot
                    == selected_prop(&self.status_masks, s(&pending.prop_snapshot, "mask_id"))
                && without_public_extensions(prop, &["job", "mask", "input_annotation_path"])
                    == Some(pending.prop_snapshot.clone())
                && *job == pending.job_snapshot
                && without_public_extensions(mask, &["mask_path", "protect_path", "overlay_path"])
                    == Some(pending.mask_snapshot.clone())
                && prop["job"] == *job
                && prop["mask"] == *mask
                && pending.prop_snapshot
                    == selected_prop(&self.status_props, &self.restore_selection)
                && s(&pending.prop_snapshot, "id") == s(prop, "id")
                && s(&pending.prop_snapshot, "job_id") == s(prop, "job_id")
                && s(&pending.prop_snapshot, "mask_id") == s(prop, "mask_id")
                && s(&pending.prop_snapshot, "source_sha256") == s(prop, "source_sha256")
                && !self.restore_selection.is_empty()
                && s(&pending.request, "prop_id") == self.restore_selection
                && s(prop, "id") == self.restore_selection
                && !s(source, "sha256").is_empty()
                && !s(&self.authority, "project_id").is_empty()
                && self.authority["plan_authority_complete"] == true
                && s(&self.authority, "current_version") == self.base
                && source["width"] == self.dimensions[0]
                && source["height"] == self.dimensions[1]
                && s(prop, "project_id") == s(&self.authority, "project_id")
                && s(prop, "source_version") == self.base
                && s(prop, "source_sha256") == s(source, "sha256")
                && prop["stable_frame"]["origin"] == json!([0, 0])
                && prop["stable_frame"]["size"] == json!(self.dimensions)
                && s(&prop["stable_frame"], "version") == self.base
                && s(&prop["stable_frame"], "sha256") == s(source, "sha256")
                && !s(job, "id").is_empty()
                && s(job, "id") == s(prop, "job_id")
                && s(job, "base_version") == self.base
                && s(job, "base_sha256") == s(source, "sha256")
                && !s(mask, "id").is_empty()
                && s(mask, "id") == s(prop, "mask_id")
                && s(mask, "job_id") == s(job, "id")
                && s(mask, "base_version") == self.base
                && s(mask, "base_sha256") == s(source, "sha256")
                && restore_geometry(prop, job, self.dimensions).is_some()
                && plan_ok
                && treatment_ok;
        }
        if op == "prop_prepare" {
            let prop = &response["prop"];
            let whole = json!([0, 0, self.dimensions[0], self.dimensions[1]]);
            return s(prop, "source_version") == self.base
                && prop["rect"] == request["rect"]
                && prop["expansion"] == request["expansion"]
                && prop.get("context_rect").unwrap_or(&whole)
                    == request.get("context_rect").unwrap_or(&whole)
                && response["job"]["target_size"] == request["target_size"]
                && prop["anchors"].as_array().is_some_and(|a| {
                    a.len() == self.anchors.len()
                        && a.iter()
                            .zip(&self.anchors)
                            .all(|(a, b)| a["id"] == b["id"] && a["rect"] == b["rect"])
                });
        }
        let (metadata, source, candidate, job) = if op == "prop_stage" {
            (
                &response["version"]["parameters"],
                s(&response["version"]["parameters"], "source_version"),
                s(&response["version"], "candidate_id"),
                s(&response["version"], "job_id"),
            )
        } else {
            (
                &response["preview"],
                s(&response["prop"], "source_version"),
                s(&response["preview"], "candidate_id"),
                s(&response["preview"], "job_id"),
            )
        };
        source == self.base
            && candidate == self.candidate
            && candidate == s(request, "candidate_id")
            && job == s(&self.prepared["job"], "id")
            && (op != "prop_candidate_preview" || job == s(request, "job_id"))
            && s(metadata, "mask_id") == self.mask
            && s(metadata, "mask_id") == s(request, "mask_id")
            && s(metadata, "alignment_id") == self.alignment.trim()
            && s(metadata, "alignment_id") == s(request, "alignment_id")
            && same_recipe(&parts(metadata), &parts(request))
            && (op != "prop_stage"
                || (s(metadata, "preview_id") == self.preview_id
                    && s(metadata, "preview_id") == s(request, "preview_id")))
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        pixels: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        if !handles_response(op) {
            return;
        }
        let response = &response["result"];
        if !self.callback_matches(op, response) {
            self.message = "来源、任务或参数已变化，已忽略旧结果；请重新预览。".into();
            self.error = true;
            return;
        }
        let restored_geometry = if op == "prop_state" {
            match restore_geometry(&response["prop"], &response["job"], self.dimensions) {
                Some(value) => Some(value),
                None => {
                    self.pending = None;
                    self.message = "恢复范围或设置无效，原有草稿保持不变。".into();
                    self.error = true;
                    return;
                }
            }
        } else {
            None
        };
        // Only a live, matching UI request may install anchor evidence. An
        // unsolicited or late receipt may still serve the legacy preview, but
        // cannot resurrect evidence after clearing or changing scope.
        let evidence_request = self.pending.as_ref().is_some_and(|p| {
            p.op == op
                && p.project == self.project
                && p.source == self.base
                && p.revision == self.revision
        });
        let anchor_result = if op == "prop_candidate_preview" && evidence_request {
            check_anchor_evidence(response, &pixels)
        } else {
            Err("逐锚点证据未绑定当前界面请求，请重新预览。".to_owned())
        };
        let baseline = self
            .pending
            .as_ref()
            .is_some_and(|p| p.op == op && p.baseline);
        self.pending = None;
        for (role, pixel) in &pixels {
            if pixel.width == 0
                || pixel.height == 0
                || pixel
                    .width
                    .checked_mul(pixel.height)
                    .and_then(|n| n.checked_mul(4))
                    != Some(pixel.pixels.len())
            {
                self.aborted("道具预览像素不完整");
                return;
            }
            if ["stable_frame_crop", "masked_preview", "local_parts_overlay"]
                .contains(&role.as_str())
                && [pixel.width as u32, pixel.height as u32] != self.dimensions
            {
                self.aborted("裁回预览与稳定画幅不一致");
                return;
            }
        }
        self.assets.clear();
        self.ready_candidate.clear();
        self.preview_id.clear();
        self.response = response.clone();
        self.anchor_verified = anchor_result.is_ok();
        self.anchor_notice = anchor_result.err().unwrap_or_default();
        self.error = false;
        self.message = "已生成预览，请检查道具轮廓、握持与接缝。".into();
        if op == "prop_prepare" || op == "prop_state" {
            self.prepared = response.clone();
            self.draft_dirty = false;
            self.mask = s(&response["mask"], "id").into();
            self.candidate.clear();
            self.alignment.clear();
            self.parts.clear();
            self.selected_part = 0;
            self.donor = None;
            self.donor_binding = Value::Null;
            if let Some(geometry) = restored_geometry {
                self.rect = geometry.rect;
                self.context = geometry.context;
                self.limited_context =
                    self.context != [0, 0, self.dimensions[0] as i32, self.dimensions[1] as i32];
                self.expansion = geometry.expansion;
                // This setting affects only a future preparation, not the restored job.
                self.target_edge = geometry.target_edge;
                self.anchors = geometry.anchors;
                self.message = "已验证并恢复任务；请重新选择候选并预览后再暂存。".into();
            }
        }
        for (role, pixel) in pixels {
            if role.starts_with("anchor_") && !self.anchor_verified {
                continue;
            }
            let texture_options = if role.starts_with("anchor_") {
                egui::TextureOptions::NEAREST
            } else {
                egui::TextureOptions::LINEAR
            };
            self.assets.insert(
                role.clone(),
                ctx.load_texture(
                    format!("prop-{role}-{}", self.revision),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [pixel.width, pixel.height],
                        &pixel.pixels,
                    ),
                    texture_options,
                ),
            );
        }
        if op == "prop_candidate_preview"
            && parts(&response["preview"]) == json!([])
            && let Some(texture) = self.assets.get("stable_frame_crop")
        {
            self.donor = Some(texture.clone());
            self.donor_binding = self.binding();
        }
        if op == "prop_candidate_preview"
            && self.assets.contains_key("stable_frame_crop")
            && self.assets.contains_key("masked_preview")
            && (!baseline || self.parts.is_empty())
            && same_recipe(&parts(&response["preview"]), &json!(self.parts))
        {
            self.ready_candidate = self.candidate.clone();
            self.preview_id = s(&response["preview"], "id").into();
        }
    }
    fn prepare_request(&self) -> Value {
        let context = self.context_rect();
        let w = context[2] as u32 + self.expansion[0] + self.expansion[2];
        let h = context[3] as u32 + self.expansion[1] + self.expansion[3];
        let scale = self.target_edge as f64 / w.max(h).max(1) as f64;
        let mut q = json!({"op":"prop_prepare","project":self.project,"expected_version":self.base,"rect":self.rect,"expansion":self.expansion,"anchors":self.anchors,
            "target_size":[(w as f64*scale).round().max(1.) as u32,(h as f64*scale).round().max(1.) as u32]});
        q["anchors"] = Value::Array(self.anchors.iter().map(|a| {
            if a.get("point").is_some() { json!({"id":a["id"],"label":a["label"],"point":a["point"],"radius":a["radius"]}) }
            else { json!({"id":a["id"],"label":a["label"],"rect":a["rect"]}) }
        }).collect());
        if self.limited_context {
            q["context_rect"] = json!(context);
        }
        q
    }
    fn append_recipe(&self, q: &mut Value, baseline: bool) {
        if !self.alignment.trim().is_empty() {
            q["alignment_id"] = json!(self.alignment.trim());
        }
        if !baseline && !self.parts.is_empty() {
            q["local_parts"] = json!(self.parts);
        }
    }
    fn preview_request(&self, baseline: bool) -> Value {
        let mut q = json!({"op":"prop_candidate_preview","project":self.project,"expected_version":self.base,"job_id":s(&self.prepared["job"],"id"),"candidate_id":self.candidate,"mask_id":self.mask});
        self.append_recipe(&mut q, baseline);
        q
    }
    fn stage_request(&self) -> Value {
        let mut q = json!({"op":"prop_stage","project":self.project,"expected_version":self.base,"candidate_id":self.candidate,"mask_id":self.mask,"preview_id":self.preview_id});
        self.append_recipe(&mut q, false);
        q
    }
    fn can_stage(&self) -> bool {
        !self.candidate.is_empty()
            && !self.mask.is_empty()
            && self.ready_candidate == self.candidate
            && !self.preview_id.is_empty()
            && self.assets.contains_key("stable_frame_crop")
            && self.assets.contains_key("masked_preview")
    }
    fn add_drag(&mut self, source: [f32; 2], target: [f32; 2]) {
        if !self.donor_ready() {
            return;
        }
        let Some(part) = self.parts.get_mut(self.selected_part) else {
            return;
        };
        if part.drags.len() >= 24 {
            return;
        }
        let mut index = part.drags.len() + 1;
        while part
            .drags
            .iter()
            .any(|d| d.id == format!("control-{index}"))
        {
            index += 1;
        }
        let id = format!("control-{index}");
        part.drags.push(DonorDrag {
            id: id.clone(),
            label: id,
            source,
            target,
            radius: self.radius,
        });
        self.invalidate(false, false);
    }
    fn canvas(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (tool, label, key) in [
                (Tool::Repair, "框选待修区域", "tool_repair"),
                (Tool::Anchor, "框选固定保护区", "tool_anchor"),
                (Tool::Context, "框选有限上下文", "tool_context"),
                (Tool::Donor, "拖动候选供体控制点", "tool_donor"),
            ] {
                let r = ui.selectable_value(&mut self.tool, tool, label);
                self.controls[key] = rect_json(r.rect);
            }
        });
        if self.tool == Tool::Donor {
            ui.label(
                "使用当前候选的原始裁回供体；从可见结构拖到目标位置。所有部件独立采样同一供体。",
            );
            ui.horizontal_wrapped(|ui| {
                let overlay =
                    ui.add(egui::Slider::new(&mut self.overlay, 0.0..=1.0).text("原片叠加"));
                self.controls["source_overlay"] = rect_json(overlay.rect);
                ui.label("新控制半径（原图像素）");
                ui.add(egui::DragValue::new(&mut self.radius).range(8.0..=2048.0));
            });
            if !self.donor_ready() {
                ui.colored_label(
                    Color32::YELLOW,
                    "先选择候选并载入原始供体，再添加部件和控制点。",
                );
            }
        }
        let (viewport, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width().max(100.),
                360. / ui.ctx().pixels_per_point(),
            ),
            Sense::drag(),
        );
        let painter = ui.painter_at(viewport);
        painter.rect_filled(viewport, 0., Color32::from_gray(22));
        let scale = (viewport.width() / self.dimensions[0] as f32)
            .min(viewport.height() / self.dimensions[1] as f32);
        let image = Rect::from_center_size(
            viewport.center(),
            vec2(self.dimensions[0] as f32, self.dimensions[1] as f32) * scale,
        );
        self.controls["image_rect"] = rect_json(image);
        let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        let donor_mode = self.tool == Tool::Donor && self.donor_ready();
        if let Some(t) = if donor_mode {
            self.donor.as_ref()
        } else {
            self.texture.as_ref()
        } {
            painter.image(t.id(), image, uv, Color32::WHITE);
        }
        if donor_mode
            && self.overlay > 0.
            && let Some(t) = &self.texture
        {
            painter.image(
                t.id(),
                image,
                uv,
                Color32::from_white_alpha((255. * self.overlay) as u8),
            );
        }
        if response.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
            && image.contains(p)
        {
            self.drag_start = Some(native_point(image, self.dimensions, p));
        }
        if response.dragged()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.drag_end = Some(native_point(image, self.dimensions, p));
        }
        if response.drag_stopped()
            && let (Some(a), Some(p)) = (self.drag_start.take(), response.interact_pointer_pos())
        {
            let b = native_point(image, self.dimensions, p);
            self.drag_end = None;
            if self.tool == Tool::Donor {
                self.add_drag(a, b);
            } else {
                let rect = bounded_rect(a, b, self.dimensions);
                match self.tool {
                    Tool::Anchor if self.anchors.len() < 16 => {
                        let mut n = self.anchors.len() + 1;
                        while self
                            .anchors
                            .iter()
                            .any(|a| s(a, "id") == format!("fixed-{n}"))
                        {
                            n += 1;
                        }
                        self.anchors.push(
                            json!({"id":format!("fixed-{n}"),"label":"原结构固定区","rect":rect}),
                        );
                    }
                    Tool::Anchor => {
                        self.message = "固定保护区最多 16 个。".into();
                        return;
                    }
                    Tool::Context => {
                        self.context = rect;
                        self.limited_context = true;
                    }
                    Tool::Repair => self.rect = rect,
                    Tool::Donor => {}
                }
                self.invalidate(true, true);
            }
        }
        let mut rects = vec![(self.rect, Color32::LIGHT_BLUE)];
        if self.limited_context {
            rects.push((self.context, Color32::LIGHT_GREEN));
        }
        rects.extend(self.anchors.iter().filter_map(|a| {
            let r = a["rect"].as_array()?;
            Some((
                [
                    r[0].as_i64()? as i32,
                    r[1].as_i64()? as i32,
                    r[2].as_i64()? as i32,
                    r[3].as_i64()? as i32,
                ],
                Color32::GOLD,
            ))
        }));
        for (r, color) in rects {
            let r = Rect::from_min_size(
                image.min + vec2(r[0] as f32, r[1] as f32) * scale,
                vec2(r[2] as f32, r[3] as f32) * scale,
            );
            painter.rect_stroke(r, 0., Stroke::new(1.5, color), egui::StrokeKind::Inside);
        }
        if self.tool == Tool::Donor {
            let screen = |p: [f32; 2]| image.min + vec2(p[0], p[1]) * scale;
            for (index, part) in self.parts.iter().enumerate() {
                for d in &part.drags {
                    let color = if index == self.selected_part {
                        Color32::from_rgb(255, 140, 70)
                    } else {
                        Color32::GRAY
                    };
                    let a = screen(d.source);
                    let b = screen(effective_target(d, part.strength));
                    let target = screen(d.target);
                    painter.circle_stroke(
                        a,
                        d.radius * scale,
                        Stroke::new(1., color.gamma_multiply(0.55)),
                    );
                    painter.circle_filled(a, 3., Color32::LIGHT_BLUE);
                    painter.arrow(a, b - a, Stroke::new(2., color));
                    painter.circle_stroke(target, 4., Stroke::new(1.5, color.gamma_multiply(0.65)));
                    painter.circle_filled(b, 2.5, color);
                    painter.text(
                        b + vec2(5., -5.),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{} / {}", part.id, d.id),
                        egui::FontId::proportional(11.),
                        color,
                    );
                }
            }
            if let (Some(a), Some(b)) = (self.drag_start, self.drag_end) {
                painter.arrow(
                    screen(a),
                    screen(b) - screen(a),
                    Stroke::new(2., Color32::WHITE),
                );
            }
        }
    }
    fn part_controls(&mut self, ui: &mut egui::Ui, status: &Value, job: &str) {
        ui.separator();
        ui.strong("部件局部修正 · 原图像素控制");
        ui.label("在质量与返修页，为此道具任务保存部件责任蒙版；每个部件分别选蒙版，控制范围仍由核心校验。");
        let masks = status["quality_masks"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let masks: Vec<_> = masks
            .iter()
            .filter(|m| s(m, "base_version") == self.base && s(m, "job_id") == job)
            .collect();
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let add = ui.add_enabled(
                self.parts.len() < 8 && self.donor_ready(),
                egui::Button::new("添加独立部件"),
            );
            self.controls["add_part"] = rect_json(add.rect);
            if add.clicked() {
                let mut n = self.parts.len() + 1;
                while self.parts.iter().any(|p| p.id == format!("part-{n}")) {
                    n += 1;
                }
                self.parts.push(LocalPart {
                    id: format!("part-{n}"),
                    mask_id: String::new(),
                    drags: vec![],
                    strength: 1.,
                });
                self.selected_part = self.parts.len() - 1;
                self.tool = Tool::Donor;
                changed = true;
            }
            let bridge = ui.button("到质量页制作部件蒙版／接缝桥接");
            self.controls["quality_bridge"] = rect_json(bridge.rect);
            if bridge.clicked() {
                self.quality_handoff = Some((self.base.clone(), self.candidate.clone()));
            }
        });
        if self.parts.is_empty() {
            ui.label("未添加部件时，沿用完整扩图后按责任蒙版裁回的流程。");
        }
        for index in 0..self.parts.len() {
            let mut remove = false;
            ui.push_id(index,|ui|{
                let part=&mut self.parts[index];
                ui.horizontal_wrapped(|ui|{
                    ui.selectable_value(&mut self.selected_part,index,format!("编辑 {}",part.id));
                    ui.label("部件名");changed|=ui.text_edit_singleline(&mut part.id).changed();remove=ui.button("删除部件").clicked();
                });
                let selector=egui::ComboBox::from_id_salt("part-mask").selected_text(if part.mask_id.is_empty(){"选择本任务已保存的部件蒙版"}else{&part.mask_id}).show_ui(ui,|ui|{
                    for m in &masks{let choice=ui.selectable_value(&mut part.mask_id,s(m,"id").into(),s(m,"id"));self.controls[format!("part_{index}_mask_{}",s(m,"id"))]=rect_json(choice.rect);changed|=choice.changed();}
                });self.controls[format!("part_{index}_mask")]=rect_json(selector.response.rect);
                let strength=ui.add(egui::Slider::new(&mut part.strength,0.0..=1.0).text("修正强度"));self.controls[format!("part_{index}_strength")]=rect_json(strength.rect);changed|=strength.changed();
                if index==self.selected_part{
                    ui.label("在上方供体画面拖动添加控制；蓝点是供体起点，橙点是目标。也可输入原图坐标。");
                    let mut remove_drag=None;
                    for (n,drag) in part.drags.iter_mut().enumerate(){ui.push_id(n,|ui|{
                        ui.horizontal_wrapped(|ui|{
                            ui.label(&drag.id);
                            for (label,p) in [("供体起点",&mut drag.source),("目标",&mut drag.target)]{ui.label(label);for value in p{changed|=ui.add(egui::DragValue::new(value).speed(0.5)).changed();}}
                            ui.label("半径");changed|=ui.add(egui::DragValue::new(&mut drag.radius).range(8.0..=2048.0)).changed();
                            let remove=ui.button("删点");self.controls[format!("part_{index}_remove_drag_{n}")]=rect_json(remove.rect);if remove.clicked(){remove_drag=Some(n);}
                        });
                    });}
                    if let Some(n)=remove_drag{part.drags.remove(n);changed=true;}
                }
            });
            if remove {
                self.parts.remove(index);
                self.selected_part = self.selected_part.min(self.parts.len().saturating_sub(1));
                changed = true;
                break;
            }
        }
        if changed {
            self.invalidate(false, false);
        }
    }
    fn anchor_views(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.heading("锚点与连接处 · 原尺寸人工复核");
        ui.label("逐项检查轴线、握持和接缝；供体未被保护遮挡。白色覆盖表示有供体，白色保护表示保留，补丁 alpha 表示实际贡献。透明区域需结合覆盖图判断。数值与画面不会自动判定结构或采用。");
        ui.label("彩色锚点视图按嵌入 ICC 转为 sRGB 显示；无色彩标记时假定 sRGB。显示仍受屏幕影响；覆盖、保护和贡献蒙版灰度不做色彩转换。");
        if !self.anchor_verified {
            ui.colored_label(Color32::YELLOW, &self.anchor_notice);
            return;
        }
        let slider = ui.add(
            egui::Slider::new(&mut self.anchor_blend, 0.0..=1.0).text("原图 → 供体 / 合成叠加"),
        );
        self.controls["anchor_blend_slider"] = rect_json(slider.rect);
        if let Some(items) = self.response["anchor_evidence"].as_array() {
            for (index, item) in items.iter().enumerate() {
                ui.strong(format!(
                    "{} · 锚点 {} · 同一视图 {}",
                    s(item, "label"),
                    item["anchor_rect"],
                    item["view_rect"]
                ));
                egui::ScrollArea::horizontal()
                    .id_salt(("prop-anchor", index))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (name, label) in [
                                ("source", "原图"),
                                ("mapped_donor", "映射供体（未遮挡）"),
                                ("coverage", "供体覆盖"),
                                ("protection", "硬保护"),
                                ("contribution_alpha", "实际补丁 alpha"),
                                ("masked_preview", "实际合成"),
                            ] {
                                let role = s(&item["assets"], name);
                                if let Some(texture) = self.assets.get(role) {
                                    ui.vertical(|ui| {
                                        ui.label(label);
                                        let shown =
                                            ui.add(egui::Image::new(texture).fit_to_exact_size(
                                                texture.size_vec2() / ui.ctx().pixels_per_point(),
                                            ));
                                        self.controls[format!("anchor_{index}_{name}_rect")] =
                                            rect_json(shown.rect);
                                        self.controls[format!("anchor_{index}_{name}_clip")] =
                                            rect_json(ui.clip_rect());
                                    });
                                }
                            }
                            let source = self.assets.get(s(&item["assets"], "source"));
                            if let Some(source) = source {
                                for (name, label) in [
                                    ("mapped_donor", "原图 / 供体叠图"),
                                    ("masked_preview", "原图 / 合成叠图"),
                                ] {
                                    if let Some(other) = self.assets.get(s(&item["assets"], name)) {
                                        ui.vertical(|ui| {
                                            ui.label(label);
                                            let r = ui
                                                .add(egui::Image::new(source).fit_to_exact_size(
                                                    source.size_vec2()
                                                        / ui.ctx().pixels_per_point(),
                                                ))
                                                .rect;
                                            self.controls
                                                [format!("anchor_{index}_{name}_overlay_rect")] =
                                                rect_json(r);
                                            self.controls
                                                [format!("anchor_{index}_{name}_overlay_clip")] =
                                                rect_json(ui.clip_rect());
                                            ui.painter().image(
                                                other.id(),
                                                r,
                                                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                                Color32::from_white_alpha(
                                                    (self.anchor_blend * 255.) as u8,
                                                ),
                                            );
                                        });
                                    }
                                }
                            }
                        });
                    });
            }
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, status: &Value) -> Option<Value> {
        self.controls = json!({});
        let mut request = None;
        self.bind_status(status);
        ui.heading("道具补全 · 扩图、部件修正与稳定裁回");
        self.restore_controls(ui, status, &mut request);
        ui.label(format!(
            "稳定画幅 {} × {}；蓝框待修区，金框固定保护区，绿框有限上下文。",
            self.dimensions[0], self.dimensions[1]
        ));
        self.canvas(ui);
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let limited = ui.checkbox(&mut self.limited_context, "使用有限上下文");
            self.controls["limited_context"] = rect_json(limited.rect);
            changed |= limited.changed();
            if ui.button("恢复全画幅上下文").clicked() {
                self.limited_context = false;
                changed = true;
            }
            if ui.button("清空固定区").clicked() {
                self.anchors.clear();
                changed = true;
            }
            ui.label(format!("固定区 {}/16", self.anchors.len()));
        });
        if self.limited_context {
            ui.horizontal_wrapped(|ui| {
                ui.label("上下文 X / Y / 宽 / 高");
                for axis in 0..4 {
                    let max = if axis % 2 == 0 {
                        self.dimensions[0]
                    } else {
                        self.dimensions[1]
                    } as i32;
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut self.context[axis]).range(if axis < 2 {
                                0..=max - 1
                            } else {
                                1..=max
                            }),
                        )
                        .changed();
                }
            });
            self.context[2] = self.context[2]
                .min(self.dimensions[0] as i32 - self.context[0])
                .max(1);
            self.context[3] = self.context[3]
                .min(self.dimensions[1] as i32 - self.context[1])
                .max(1);
            ui.label("有限上下文需包含完整待修区；外扩后仍需覆盖每个固定保护区。");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("临时外扩 左／上／右／下");
            for value in &mut self.expansion {
                changed |= ui
                    .add(egui::DragValue::new(value).range(0..=2048))
                    .changed();
            }
            ui.label("生成长边");
            changed |= ui
                .add(egui::DragValue::new(&mut self.target_edge).range(256..=4096))
                .changed();
        });
        if changed {
            self.invalidate(true, true);
        }
        let prepare = ui.add_enabled(
            !self.anchors.is_empty(),
            egui::Button::new("准备完整道具生成空间"),
        );
        self.controls["prepare_rect"] = rect_json(prepare.rect);
        if prepare.clicked() {
            request = Some(self.issue(self.prepare_request(), false));
        }
        let job = s(&self.prepared["job"], "id").to_owned();
        if !job.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if ui.button("到模型页生成此任务").clicked() {
                    self.model_job = Some((job.clone(), s(&self.prepared, "prompt").into()));
                }
                ui.label("参考图沿用执行页；完整扩图保留为工作空间。");
            });
            let mut changed = false;
            if let Some(candidates) = status["candidates"].as_array() {
                let selector = egui::ComboBox::from_id_salt("prop-candidate")
                    .selected_text(if self.candidate.is_empty() {
                        "选择本任务候选"
                    } else {
                        &self.candidate
                    })
                    .show_ui(ui, |ui| {
                        for c in candidates.iter().filter(|c| s(c, "job_id") == job) {
                            let choice = ui.selectable_value(
                                &mut self.candidate,
                                s(c, "id").into(),
                                s(c, "id"),
                            );
                            self.controls[format!("candidate_{}", s(c, "id"))] =
                                rect_json(choice.rect);
                            changed |= choice.changed();
                        }
                    });
                self.controls["candidate_rect"] = rect_json(selector.response.rect);
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("责任蒙版");
                changed |= ui.text_edit_singleline(&mut self.mask).changed();
                ui.label("对齐编号（可选）");
                changed |= ui.text_edit_singleline(&mut self.alignment).changed();
            });
            if changed {
                self.draft_dirty = true;
                self.invalidate(false, true);
            }
            let baseline = ui.add_enabled(
                !self.candidate.is_empty(),
                egui::Button::new("载入当前候选原始供体"),
            );
            self.controls["load_donor"] = rect_json(baseline.rect);
            if baseline.clicked() {
                request = Some(self.issue(self.preview_request(true), true));
            }
            self.part_controls(ui, status, &job);
            ui.horizontal_wrapped(|ui| {
                let preview = ui.add_enabled(
                    !self.candidate.is_empty(),
                    egui::Button::new("查看完整扩图与裁回预览"),
                );
                self.controls["preview_rect"] = rect_json(preview.rect);
                if preview.clicked() {
                    request = Some(self.issue(self.preview_request(false), false));
                }
                let stage =
                    ui.add_enabled(self.can_stage(), egui::Button::new("按责任范围暂存补全"));
                self.controls["stage_rect"] = rect_json(stage.rect);
                if stage.clicked() {
                    request = Some(self.issue(self.stage_request(), false));
                }
            });
        }
        if self.error {
            ui.colored_label(Color32::LIGHT_RED, &self.message);
        } else {
            ui.label(&self.message);
        }
        if !self.preview_id.is_empty() {
            self.anchor_views(ui);
        }
        for (role, texture) in &self.assets {
            if role.starts_with("anchor_") {
                continue;
            }
            ui.label(role);
            let size = texture.size_vec2();
            let scale = (ui.available_width() / size.x)
                .min((720. / ui.ctx().pixels_per_point()) / size.y)
                .min(1.);
            ui.image((texture.id(), size * scale));
        }
        request
    }
}
pub fn handles_response(op: &str) -> bool {
    matches!(
        op,
        "prop_prepare" | "prop_state" | "prop_candidate_preview" | "prop_stage"
    )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "prop_prepare" => &[
            "rect",
            "expansion",
            "target_size",
            "anchors",
            "context_rect",
        ],
        "prop_state" => &["prop_id"],
        "prop_candidate_preview" => &[
            "job_id",
            "candidate_id",
            "mask_id",
            "alignment_id",
            "local_parts",
        ],
        "prop_stage" => &[
            "candidate_id",
            "mask_id",
            "alignment_id",
            "preview_id",
            "local_parts",
        ],
        _ => return None,
    })
}
// Decode exactly the verified PNG bytes, without resizing or accepting an
// arbitrary path. Oversized dimensions cannot be presented as native textures.
pub fn load_anchor_preview(
    path: &str,
    asset: &Value,
    project: &str,
    role: &str,
) -> Result<PreviewPixels, String> {
    let color = role.ends_with("_source") || role.ends_with("_mapped_donor") || role.ends_with("_masked_preview");
    crate::verified_preview::load(path, asset, project, color)
}

/// Known display-color failures are summarized for the user; the exact
/// underlying error is still emitted to the host's diagnostic log.
pub fn is_anchor_color_error(role: &str, error: &str) -> bool {
    role.starts_with("anchor_") && [
        "ICC ", "读取 ICC", "不支持此 ICC", "PNG 声明的 ICC",
        "PNG 色彩元数据", "锚点图包含暂不支持", "锚点图色彩标记不足",
    ].iter().any(|prefix| error.starts_with(prefix))
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if !handles_response(op) || op == "prop_state" {
        return vec![];
    }
    let response = &response["result"];
    let mut paths = vec![];
    if let Some(path) = response
        .pointer("/prop/input_annotation_path")
        .and_then(Value::as_str)
    {
        paths.push(("临时生成画布与稳定裁框".into(), path.into()));
    }
    if let Some(assets) = response["assets"].as_object() {
        // Reject the entire anchor set before decoding if its declared resource
        // demand exceeds the core's bound; normal previews remain available.
        let anchor_assets: Vec<_> = assets
            .iter()
            .filter(|(role, _)| role.starts_with("anchor_"))
            .collect();
        let mut total = 0u64;
        let mut safe = anchor_assets.len() <= 96;
        for (_, asset) in &anchor_assets {
            let w = asset["width"].as_u64().unwrap_or(0);
            let h = asset["height"].as_u64().unwrap_or(0);
            let area = w.saturating_mul(h);
            safe &= w > 0 && h > 0 && w <= 8192 && h <= 8192 && area <= 512 * 512;
            total = total.saturating_add(area);
        }
        safe &= total <= 4 * 1024 * 1024;
        for (role, asset) in assets {
            let path = s(asset, "image_path");
            if !path.is_empty() && (!role.starts_with("anchor_") || safe) {
                paths.push((role.clone(), path.into()));
            }
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> PropPanel {
        let mut p = PropPanel::default();
        p.sync("project", "source", [640, 480], None);
        p.candidate = "candidate".into();
        p.mask = "mask".into();
        p.prepared = json!({"job":{"id":"job"}});
        p
    }
    fn response(p: &PropPanel) -> Value {
        json!({"result":{"prop":{"source_version":"source"},"preview":{"id":"preview","candidate_id":"candidate","job_id":"job","mask_id":"mask","alignment_id":null,"local_parts":p.parts}}})
    }
    fn pixel(role: &str) -> (String, PreviewPixels) {
        (
            role.into(),
            PreviewPixels {
                slot: 0,
                path: "x".into(),
                width: 640,
                height: 480,
                pixels: vec![255; 640 * 480 * 4],
            },
        )
    }
    fn part() -> LocalPart {
        LocalPart {
            id: "head".into(),
            mask_id: "head-mask".into(),
            strength: 0.5,
            drags: vec![DonorDrag {
                id: "control-1".into(),
                label: "control-1".into(),
                source: [120., 80.],
                target: [124., 82.],
                radius: 128.,
            }],
        }
    }
    fn load(p: &mut PropPanel, ctx: &egui::Context) {
        p.completed(
            "prop_candidate_preview",
            &response(p),
            vec![pixel("stable_frame_crop"), pixel("masked_preview")],
            ctx,
        );
    }
    fn anchor_fixture(p: &PropPanel) -> (Value, Vec<(String, PreviewPixels)>) {
        let mut value = response(p);
        let prop = json!({"id":"prop", "source_version":"source", "source_sha256":"source-hash", "stable_frame":{"sha256":"source-hash"},
            "anchors":[{"id":"grip","label":"握点","rect":[10,10,4,4]}]});
        let status = json!({"state":"complete","parameter_fingerprint":"fingerprint","requested":{"anchor_count":1}});
        let mut entry = json!({"id":"grip","label":"握点","anchor_rect":[10,10,4,4],"view_rect":[0,0,16,8],"parameter_fingerprint":"fingerprint","assets":{}});
        let mut assets = json!({});
        let mut saved = json!({});
        let mut pixels = vec![pixel("stable_frame_crop"), pixel("masked_preview")];
        for name in [
            "source",
            "mapped_donor",
            "coverage",
            "protection",
            "contribution_alpha",
            "masked_preview",
        ] {
            let role = format!("anchor_0_{name}");
            let path = format!("{role}.png");
            entry["assets"][name] = json!(role);
            assets[&role] = json!({"image_path":path,"sha256":"sha","width":16,"height":8});
            saved[&role] = json!({"sha256":"sha","width":16,"height":8});
            pixels.push((
                role,
                PreviewPixels {
                    slot: 0,
                    path,
                    width: 16,
                    height: 8,
                    pixels: vec![255; 16 * 8 * 4],
                },
            ));
        }
        value["result"]["prop"] = prop.clone();
        let preview = &mut value["result"]["preview"];
        preview["prop_id"] = json!("prop");
        preview["source_sha256"] = json!("source-hash");
        preview["stable_frame"] = prop["stable_frame"].clone();
        preview["parameter_fingerprint"] = json!("fingerprint");
        preview["anchor_evidence_status"] = status.clone();
        preview["anchor_evidence"] = json!([entry.clone()]);
        preview["assets"] = saved;
        value["result"]["anchor_evidence_status"] = status;
        value["result"]["anchor_evidence"] = json!([entry]);
        value["result"]["assets"] = assets;
        (value, pixels)
    }
    #[test]
    fn anchor_views_show_complete_native_evidence_and_invalidate_scope() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.issue(p.preview_request(false), false);
        let (response, pixels) = anchor_fixture(&p);
        p.completed("prop_candidate_preview", &response, pixels, &ctx);
        assert!(p.anchor_verified && p.can_stage());
        assert_eq!(
            p.assets.keys().filter(|k| k.starts_with("anchor_")).count(),
            6
        );
        for name in [
            "source",
            "mapped_donor",
            "coverage",
            "protection",
            "contribution_alpha",
            "masked_preview",
        ] {
            assert_eq!(p.assets[&format!("anchor_0_{name}")].size(), [16, 8]);
        }
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| p.anchor_views(ui));
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
        p.mask = "other".into();
        p.invalidate(false, true);
        assert!(!p.anchor_verified && p.assets.is_empty() && p.response.is_null());
        let (_, old_pixels) = anchor_fixture(&p);
        p.completed("prop_candidate_preview", &response, old_pixels, &ctx);
        assert!(!p.anchor_verified && p.assets.is_empty());
    }
    fn anchor_frame(
        p: &mut PropPanel,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        time: f64,
    ) -> egui::FullOutput {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1400.0, 700.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("anchor-test-outer")
                    .show(ui, |ui| p.anchor_views(ui));
            },
        )
    }
    fn test_rect(value: &Value) -> Rect {
        let a = value.as_array().unwrap();
        Rect::from_min_max(
            pos2(a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32),
            pos2(a[2].as_f64().unwrap() as f32, a[3].as_f64().unwrap() as f32),
        )
    }
    fn mouse(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }
    #[test]
    fn tall_multiple_anchor_rows_fit_and_outer_scroll_reveals_each_native_image() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.anchor_verified = true;
        let mut entries = Vec::new();
        for index in 0..2 {
            let mut entry = json!({"id":format!("grip-{index}"),"label":"Grip","anchor_rect":[10,10,10,10],
                "view_rect":[0,0,48,512],"assets":{}});
            for name in [
                "source",
                "mapped_donor",
                "coverage",
                "protection",
                "contribution_alpha",
                "masked_preview",
            ] {
                let role = format!("anchor_{index}_{name}");
                entry["assets"][name] = json!(role);
                p.assets.insert(
                    role.clone(),
                    ctx.load_texture(
                        role,
                        egui::ColorImage::filled([48, 512], Color32::GRAY),
                        egui::TextureOptions::NEAREST,
                    ),
                );
            }
            entries.push(entry);
        }
        p.response = json!({"anchor_evidence":entries});
        let mut out = anchor_frame(&mut p, &ctx, vec![], 1.0);
        out.textures_delta.clear();
        let first = test_rect(&p.controls["anchor_0_source_rect"]);
        let second = test_rect(&p.controls["anchor_1_source_rect"]);
        assert_eq!(first.size(), vec2(48., 512.));
        assert_eq!(second.size(), vec2(48., 512.));
        assert!(
            second.top() >= first.bottom(),
            "rows must not truncate or overlap"
        );
        let mut revealed = [false; 2];
        for step in 0..24 {
            let events = if step == 0 {
                vec![]
            } else {
                vec![
                    egui::Event::PointerMoved(pos2(700., 350.)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0., -100.),
                        phase: egui::TouchPhase::Move,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            let mut frame = anchor_frame(&mut p, &ctx, events, 2.0 + step as f64 / 60.0);
            frame.textures_delta.clear();
            for (index, visible) in revealed.iter_mut().enumerate() {
                let views = [
                    "source",
                    "mapped_donor",
                    "coverage",
                    "protection",
                    "contribution_alpha",
                    "masked_preview",
                    "mapped_donor_overlay",
                    "masked_preview_overlay",
                ];
                let all_revealed = views.iter().all(|name| {
                    let image = test_rect(&p.controls[format!("anchor_{index}_{name}_rect")]);
                    let clip = test_rect(&p.controls[format!("anchor_{index}_{name}_clip")]);
                    assert_eq!(image.size(), vec2(48., 512.), "{name} retains native size");
                    clip.top() <= image.top() + 0.5
                        && clip.bottom() >= image.bottom() - 0.5
                        && clip.left() <= image.left() + 0.5
                        && clip.right() >= image.right() - 0.5
                });
                if all_revealed {
                    *visible = true;
                }
            }
        }
        assert_eq!(
            revealed,
            [true, true],
            "outer scrolling must show each full 512px image"
        );
    }
    fn overlay_alpha(output: &egui::FullOutput, panel: &PropPanel, name: &str) -> Option<u8> {
        let rect = test_rect(&panel.controls[format!("anchor_0_{name}_overlay_rect")]);
        let texture = panel.assets[&format!("anchor_0_{name}")].id();
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture => mesh
                    .vertices
                    .iter()
                    .find(|v| {
                        (v.pos.x - rect.left()).abs() < 0.1 && (v.pos.y - rect.top()).abs() < 0.1
                    })
                    .map(|v| v.color.a()),
                _ => None,
            })
    }
    #[test]
    fn actual_slider_drag_changes_inspected_value_and_overlay_tint() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.issue(p.preview_request(false), false);
        let (response, pixels) = anchor_fixture(&p);
        p.completed("prop_candidate_preview", &response, pixels, &ctx);
        let mut first = anchor_frame(&mut p, &ctx, vec![], 1.0);
        first.textures_delta.clear();
        let slider = test_rect(&p.controls["anchor_blend_slider"]);
        let width = ctx.style_of(egui::Theme::Dark).spacing.slider_width;
        let y = slider.center().y;
        let center = pos2(slider.left() + width * 0.5, y);
        let left = pos2(slider.left() + 1.0, y);
        let right = pos2(slider.left() + width - 1.0, y);
        let mut frame = anchor_frame(
            &mut p,
            &ctx,
            vec![egui::Event::PointerMoved(center), mouse(center, true)],
            1.1,
        );
        frame.textures_delta.clear();
        let mut frame = anchor_frame(&mut p, &ctx, vec![egui::Event::PointerMoved(left)], 1.2);
        frame.textures_delta.clear();
        let mut low = anchor_frame(&mut p, &ctx, vec![mouse(left, false)], 1.3);
        assert!(p.inspect()["anchor_blend"].as_f64().unwrap() <= 0.01);
        for name in ["mapped_donor", "masked_preview"] {
            assert_eq!(
                overlay_alpha(&low, &p, name).unwrap_or(0),
                0,
                "zero blend {name}"
            );
        }
        low.textures_delta.clear();
        let mut frame = anchor_frame(
            &mut p,
            &ctx,
            vec![egui::Event::PointerMoved(left), mouse(left, true)],
            1.4,
        );
        frame.textures_delta.clear();
        let mut frame = anchor_frame(&mut p, &ctx, vec![egui::Event::PointerMoved(center)], 1.5);
        frame.textures_delta.clear();
        let mut middle = anchor_frame(&mut p, &ctx, vec![mouse(center, false)], 1.6);
        let fraction = p.inspect()["anchor_blend"].as_f64().unwrap();
        assert!((fraction - 0.5).abs() < 0.03);
        for name in ["mapped_donor", "masked_preview"] {
            let alpha = overlay_alpha(&middle, &p, name).expect("middle overlay shape");
            assert!(
                (i32::from(alpha) - (fraction * 255.0) as i32).abs() <= 1,
                "middle blend {name}"
            );
        }
        middle.textures_delta.clear();
        let mut frame = anchor_frame(
            &mut p,
            &ctx,
            vec![egui::Event::PointerMoved(center), mouse(center, true)],
            1.7,
        );
        frame.textures_delta.clear();
        let mut frame = anchor_frame(&mut p, &ctx, vec![egui::Event::PointerMoved(right)], 1.8);
        frame.textures_delta.clear();
        let mut high = anchor_frame(&mut p, &ctx, vec![mouse(right, false)], 1.9);
        assert!(p.inspect()["anchor_blend"].as_f64().unwrap() >= 0.99);
        for name in ["mapped_donor", "masked_preview"] {
            assert_eq!(
                overlay_alpha(&high, &p, name),
                Some(255),
                "full blend {name}"
            );
        }
        high.textures_delta.clear();
    }
    #[test]
    fn missing_or_mismatched_anchor_views_never_hide_normal_preview() {
        let ctx = egui::Context::default();
        for cause in ["fingerprint", "asset", "pixels", "source"] {
            let mut p = panel();
            p.issue(p.preview_request(false), false);
            let (mut response, mut pixels) = anchor_fixture(&p);
            match cause {
                "fingerprint" => {
                    response["result"]["preview"]["parameter_fingerprint"] = json!("other")
                }
                "asset" => {
                    response["result"]["assets"]["anchor_0_source"]["sha256"] = json!("other")
                }
                "pixels" => {
                    pixels.retain(|(role, _)| role != "anchor_0_coverage");
                }
                _ => response["result"]["prop"]["source_sha256"] = json!("other"),
            }
            p.completed("prop_candidate_preview", &response, pixels, &ctx);
            assert!(
                !p.anchor_verified && !p.anchor_notice.is_empty() && p.can_stage(),
                "{cause}"
            );
            assert!(!p.assets.keys().any(|role| role.starts_with("anchor_")));
        }
    }
    #[test]
    fn invalid_anchor_color_clears_old_evidence_and_keeps_normal_preview() {
        use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
        let ctx = egui::Context::default();
        let mut p = panel();
        p.issue(p.preview_request(false), false);
        let (old_response, old_pixels) = anchor_fixture(&p);
        p.completed("prop_candidate_preview", &old_response, old_pixels, &ctx);
        assert!(p.anchor_verified && p.assets.contains_key("anchor_0_source"));

        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("bad-anchor-color-{}-{nonce}", std::process::id()));
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let mut bytes = Vec::new();
        let mut encoder = PngEncoder::new(&mut bytes);
        encoder.set_icc_profile(vec![1, 2, 3]).unwrap();
        encoder.write_image(&vec![255; 16 * 8 * 4], 16, 8, ExtendedColorType::Rgba8).unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let path = assets.join(format!("{hash}.png"));
        std::fs::write(&path, bytes).unwrap();
        let role = "anchor_0_source";
        let asset = json!({"sha256":hash,"width":16,"height":8});
        let error = load_anchor_preview(&path.to_string_lossy(), &asset, &root.to_string_lossy(), role).err().unwrap();
        assert!(error.contains("ICC"), "{error}");

        p.issue(p.preview_request(false), false);
        let (response, mut pixels) = anchor_fixture(&p);
        // The task loader drops failed role pixels and reports its error, as in run_task.
        pixels.retain(|(key, _)| key != role);
        p.completed("prop_candidate_preview", &response, pixels, &ctx);
        assert!(!p.anchor_verified);
        assert!(p.anchor_notice.contains("加载失败"));
        assert!(!p.assets.keys().any(|key| key.starts_with("anchor_")));
        assert!(p.assets.contains_key("stable_frame_crop") && p.assets.contains_key("masked_preview"));
        assert!(p.can_stage());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&assets).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
    #[test]
    fn budget_exceeded_explains_missing_evidence_and_keeps_normal_preview() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.issue(p.preview_request(false), false);
        let (mut response, mut pixels) = anchor_fixture(&p);
        let status = json!({"state":"not_generated_budget_exceeded","parameter_fingerprint":"fingerprint",
            "reason_codes":["view_pixels_exceeded","total_pixels_exceeded"]});
        response["result"]["anchor_evidence_status"] = status.clone();
        response["result"]["preview"]["anchor_evidence_status"] = status;
        pixels.retain(|(role, _)| !role.starts_with("anchor_"));
        p.completed("prop_candidate_preview", &response, pixels, &ctx);
        assert!(!p.anchor_verified && p.can_stage());
        assert!(p.anchor_notice.contains("单张面积超限") && p.anchor_notice.contains("总面积超限"));
    }
    #[test]
    fn cleared_or_unsolicited_receipt_cannot_resurrect_evidence() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.issue(p.preview_request(false), false);
        let (old, pixels) = anchor_fixture(&p);
        p.aborted("cleared");
        p.completed("prop_candidate_preview", &old, pixels, &ctx);
        assert!(!p.anchor_verified && !p.assets.keys().any(|k| k.starts_with("anchor_")));
    }
    #[test]
    fn verified_anchor_loader_rejects_tampering_and_wrong_project() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("prop-anchor-test-{}-{nonce}", std::process::id()));
        let assets = root.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let temporary = assets.join("test.png");
        image::RgbaImage::from_pixel(4, 3, image::Rgba([1, 2, 3, 255]))
            .save(&temporary)
            .unwrap();
        let bytes = std::fs::read(&temporary).unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let path = assets.join(format!("{hash}.png"));
        std::fs::write(&path, &bytes).unwrap();
        let path_text = path.to_string_lossy();
        let root_text = root.to_string_lossy();
        let asset = json!({"sha256":hash,"width":4,"height":3});
        let decoded = load_anchor_preview(&path_text, &asset, &root_text, "anchor_0_source").unwrap();
        assert_eq!((decoded.width, decoded.height), (4, 3));
        assert!(
            load_anchor_preview(
                &path_text,
                &json!({"sha256":hash,"width":3,"height":3}),
                &root_text,
                "anchor_0_source"
            )
            .is_err()
        );
        assert!(load_anchor_preview(&path_text, &asset, &assets.to_string_lossy(), "anchor_0_source").is_err());
        std::fs::write(&path, b"tampered").unwrap();
        assert!(load_anchor_preview(&path_text, &asset, &root_text, "anchor_0_source").is_err());
        std::fs::remove_file(&temporary).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&assets).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
    #[test]
    fn excessive_anchor_resource_declarations_are_not_decoded() {
        let mut assets = json!({"masked_preview":{"image_path":"normal"}});
        for index in 0..97 {
            assets[format!("anchor_{index}_source")] =
                json!({"image_path":"anchor", "width":1,"height":1});
        }
        let paths = asset_paths(
            "prop_candidate_preview",
            &json!({"result":{"assets":assets}}),
        );
        assert_eq!(paths, vec![("masked_preview".into(), "normal".into())]);
    }
    fn restore_fixture() -> (PropPanel, Value, Value) {
        let mut p = panel();
        p.candidate.clear();
        p.mask.clear();
        p.prepared = Value::Null;
        let mut status = json!({"project_id":"project-id","current_version":"source","plan_authority_complete":true,
            "versions":[{"id":"source","image":{"sha256":"source-hash","width":640,"height":480}}],
            "plans":[{"id":"plan","state":"confirmed"}],"treatments":[],"treatment_confirmations":[]});
        let mut response = json!({"result":{"prop":{"id":"prop","project_id":"project-id","source_version":"source",
            "source_sha256":"source-hash","stable_frame":{"origin":[0,0],"size":[640,480],"version":"source","sha256":"source-hash"},
            "plan_id":"plan","treatment_binding":null,"job_id":"job","mask_id":"mask",
            "intrinsic_protection":{"sha256":"protection-hash"},
            "rect":[90,40,100,80],"context_rect":[80,30,150,100],"expansion":[2,3,4,5],
            "anchors":[{"id":"grip","label":"Grip","shape":"rect","rect":[100,50,10,12]}]},
            "job":{"id":"job","base_version":"source","base_sha256":"source-hash","target_size":[1500,1000]},
            "mask":{"id":"mask","job_id":"job","base_version":"source","base_sha256":"source-hash"}}});
        sync_restore_fixture(&mut p, &mut status, &mut response);
        p.restore_selection = "prop".into();
        (p, status, response)
    }
    fn sync_restore_fixture(p: &mut PropPanel, status: &mut Value, response: &mut Value) {
        response["result"]["prop"]["job"] = response["result"]["job"].clone();
        response["result"]["prop"]["mask"] = response["result"]["mask"].clone();
        let prop = without_public_extensions(
            &response["result"]["prop"],
            &["job", "mask", "input_annotation_path"],
        )
        .unwrap();
        let mask = without_public_extensions(
            &response["result"]["mask"],
            &["mask_path", "protect_path", "overlay_path"],
        )
        .unwrap();
        status["prop_completions"] = json!([prop]);
        status["jobs"] = json!([response["result"]["job"]]);
        status["quality_masks"] = json!([mask]);
        p.bind_status(status);
    }
    fn issue_restore(p: &mut PropPanel) {
        p.issue(json!({"op":"prop_state","project":p.project,"expected_version":p.base,"prop_id":p.restore_selection}),false);
    }
    #[test]
    fn restored_task_clears_candidate_and_requires_new_preview() {
        let ctx = egui::Context::default();
        let (mut p, _, state) = restore_fixture();
        p.preview_id = "old".into();
        p.anchor_verified = true;
        issue_restore(&mut p);
        p.completed("prop_state", &state, vec![], &ctx);
        assert!(
            !p.error
                && p.candidate.is_empty()
                && p.preview_id.is_empty()
                && !p.anchor_verified
                && !p.can_stage()
        );
        assert_eq!(p.prepared["prop"]["id"], "prop");
        assert_eq!(p.mask, "mask");
        assert_eq!(p.rect, [90, 40, 100, 80]);
        assert_eq!(p.context, [80, 30, 150, 100]);
        assert_eq!(p.expansion, [2, 3, 4, 5]);
        assert!(!p.draft_dirty);
        assert_eq!(
            p.prepare_request()["anchors"][0],
            json!({"id":"grip","label":"Grip","rect":[100,50,10,12]})
        );
        p.candidate = "candidate".into();
        assert!(!p.can_stage());
        p.issue(p.preview_request(false), false);
        load(&mut p, &ctx);
        assert!(p.can_stage());
    }
    #[test]
    fn restore_rejects_missing_or_tampered_binding_without_touching_draft() {
        let ctx = egui::Context::default();
        for field in ["source", "job", "mask", "plan", "geometry"] {
            let (mut p, _, mut state) = restore_fixture();
            issue_restore(&mut p);
            match field {
                "source" => state["result"]["prop"]["source_sha256"] = json!("other"),
                "job" => state["result"]["job"]["id"] = json!("other"),
                "mask" => state["result"]["mask"]["base_sha256"] = Value::Null,
                "plan" => state["result"]["prop"]["plan_id"] = json!("other"),
                _ => state["result"]["prop"]["rect"] = json!([0, 0, 900, 4]),
            }
            p.completed("prop_state", &state, vec![], &ctx);
            assert!(p.error && p.prepared["prop"].is_null(), "{field}");
        }
        let (mut p, _, state) = restore_fixture();
        p.rect = [1, 2, 30, 40];
        p.draft_dirty = true;
        issue_restore(&mut p);
        p.completed("prop_state", &state, vec![], &ctx);
        assert_eq!(p.rect, [1, 2, 30, 40]);
        assert!(p.draft_dirty && p.error && p.prepared["prop"].is_null());
        p.draft_dirty = false;
        p.parts.push(part());
        assert!(p.has_draft());
    }
    #[test]
    fn matching_malformed_ellipse_records_fail_geometry_and_preserve_editor() {
        let ctx = egui::Context::default();
        for kind in [
            "outside",
            "negative",
            "wrong_center",
            "missing_center",
            "wrong_radius",
            "wrong_rect",
            "rect_with_point",
            "rect_with_radius",
        ] {
            let (mut p, mut status, mut state) = restore_fixture();
            let mut anchor = json!({"id":"point","label":"Point","shape":"ellipse","point":[110.0,60.0],
                "sample_center":[110,60],"radius":3,"rect":[107,57,7,7]});
            match kind {
                "outside" => anchor["point"] = json!([1000000.0, 60.0]),
                "negative" => anchor["point"] = json!([-0.5, 60.0]),
                "wrong_center" => anchor["sample_center"] = json!([111, 60]),
                "missing_center" => {
                    anchor.as_object_mut().unwrap().remove("sample_center");
                }
                "wrong_radius" => anchor["radius"] = json!(4),
                "wrong_rect" => anchor["rect"] = json!([106, 57, 7, 7]),
                "rect_with_point" => {
                    anchor["shape"] = json!("rect");
                }
                _ => {
                    anchor = json!({"id":"rect","label":"Rect","shape":"rect","rect":[107,57,7,7],"radius":3});
                }
            }
            state["result"]["prop"]["anchors"] = json!([anchor]);
            sync_restore_fixture(&mut p, &mut status, &mut state);
            let raw = without_public_extensions(
                &state["result"]["prop"],
                &["job", "mask", "input_annotation_path"],
            );
            assert_eq!(
                raw,
                Some(status["prop_completions"][0].clone()),
                "{kind} must reach geometry validation"
            );
            assert!(
                restore_geometry(
                    &state["result"]["prop"],
                    &state["result"]["job"],
                    p.dimensions
                )
                .is_none(),
                "{kind}"
            );
            p.rect = [12, 13, 25, 26];
            p.anchors = vec![json!({"id":"keep","label":"Keep","rect":[20,20,5,5]})];
            let before_anchors = p.anchors.clone();
            issue_restore(&mut p);
            p.completed("prop_state", &state, vec![], &ctx);
            assert!(p.error && p.prepared.is_null(), "{kind}");
            assert_eq!(p.rect, [12, 13, 25, 26]);
            assert_eq!(p.anchors, before_anchors);
            assert_eq!(p.restore_selection, "prop");
        }
    }
    #[test]
    fn restored_ellipse_matches_core_half_to_even_and_bounds() {
        let cases = [
            ([110.5, 60.5], [110, 60], [107, 57, 7, 7]),
            ([111.5, 61.5], [112, 62], [109, 59, 7, 7]),
            ([3.0, 3.0], [3, 3], [0, 0, 7, 7]),
            ([636.0, 476.0], [636, 476], [633, 473, 7, 7]),
        ];
        for (point, center, rect) in cases {
            let (mut p, mut status, mut state) = restore_fixture();
            state["result"]["prop"]["anchors"] = json!([{"id":"point","label":"Point","shape":"ellipse",
                "point":point,"sample_center":center,"radius":3,"rect":rect}]);
            sync_restore_fixture(&mut p, &mut status, &mut state);
            assert!(
                restore_geometry(
                    &state["result"]["prop"],
                    &state["result"]["job"],
                    p.dimensions
                )
                .is_some()
            );
            issue_restore(&mut p);
            p.completed("prop_state", &state, vec![], &egui::Context::default());
            assert!(!p.error && !p.prepared.is_null());
            assert_eq!(p.prepare_request()["anchors"][0]["point"], json!(point));
        }
    }
    #[test]
    fn restore_rejects_valid_looking_changed_record_and_job_mask_content() {
        let ctx = egui::Context::default();
        for kind in [
            "rect",
            "anchors",
            "plan",
            "treatment",
            "protection",
            "job",
            "mask",
            "unknown",
        ] {
            let (mut p, mut status, mut state) = restore_fixture();
            status["plans"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"also-confirmed","state":"confirmed"}));
            status["treatments"] = json!([{"id":"valid-treatment","content_sha256":"valid-hash"}]);
            p.bind_status(&status);
            issue_restore(&mut p);
            match kind {
                "rect" => state["result"]["prop"]["rect"] = json!([91, 40, 99, 80]),
                "anchors" => {
                    state["result"]["prop"]["anchors"][0]["rect"] = json!([101, 50, 10, 12])
                }
                "plan" => state["result"]["prop"]["plan_id"] = json!("also-confirmed"),
                "treatment" => {
                    state["result"]["prop"]["treatment_binding"] =
                        json!({"id":"valid-treatment","sha256":"valid-hash"})
                }
                "protection" => {
                    state["result"]["prop"]["intrinsic_protection"]["sha256"] = json!("different")
                }
                "job" => {
                    state["result"]["job"]["target_size"] = json!([1000, 700]);
                    state["result"]["prop"]["job"] = state["result"]["job"].clone();
                }
                "mask" => {
                    state["result"]["mask"]["base_sha256"] = json!("different");
                    state["result"]["prop"]["mask"] = state["result"]["mask"].clone();
                }
                _ => state["result"]["prop"]["unexpected_field"] = json!("forged"),
            }
            p.completed("prop_state", &state, vec![], &ctx);
            assert!(p.error && p.prepared.is_null(), "{kind}");
        }
    }
    #[test]
    fn existing_candidate_mask_or_alignment_blocks_restore_without_loss() {
        let ctx = egui::Context::default();
        for selection in ["candidate", "mask", "alignment"] {
            let (mut p, _, state) = restore_fixture();
            match selection {
                "candidate" => p.candidate = "chosen-candidate".into(),
                "mask" => p.mask = "chosen-mask".into(),
                _ => p.alignment = "chosen-alignment".into(),
            }
            assert!(p.has_draft(), "{selection}");
            issue_restore(&mut p);
            p.completed("prop_state", &state, vec![], &ctx);
            assert!(p.error && p.prepared.is_null(), "{selection}");
            assert_eq!(
                match selection {
                    "candidate" => &p.candidate,
                    "mask" => &p.mask,
                    _ => &p.alignment,
                },
                match selection {
                    "candidate" => "chosen-candidate",
                    "mask" => "chosen-mask",
                    _ => "chosen-alignment",
                }
            );
        }
    }
    #[test]
    fn restored_task_expires_if_later_status_changes_its_job_or_mask() {
        let ctx = egui::Context::default();
        for changed in ["job", "mask"] {
            let (mut p, mut status, state) = restore_fixture();
            issue_restore(&mut p);
            p.completed("prop_state", &state, vec![], &ctx);
            assert!(!p.error && !p.prepared.is_null());
            if changed == "job" {
                status["jobs"][0]["target_size"] = json!([99, 99]);
            } else {
                status["quality_masks"][0]["base_sha256"] = json!("changed");
            }
            p.bind_status(&status);
            assert!(p.prepared.is_null() && !p.can_stage(), "{changed}");
        }
    }
    #[test]
    fn installed_task_still_expires_after_selecting_another_restore_task() {
        let ctx = egui::Context::default();
        for kind in [
            "change_job",
            "delete_job",
            "change_mask",
            "delete_mask",
            "delete_prop",
        ] {
            let (mut p, mut status, state) = restore_fixture();
            let mut other = status["prop_completions"][0].clone();
            other["id"] = json!("prop-b");
            other["job_id"] = json!("job-b");
            other["mask_id"] = json!("mask-b");
            status["prop_completions"]
                .as_array_mut()
                .unwrap()
                .push(other);
            p.bind_status(&status);
            issue_restore(&mut p);
            p.completed("prop_state", &state, vec![], &ctx);
            assert_eq!(s(&p.prepared["prop"], "id"), "prop");
            p.restore_selection = "prop-b".into();
            p.invalidate(false, true);
            assert_eq!(s(&p.prepared["prop"], "id"), "prop");
            match kind {
                "change_job" => status["jobs"][0]["target_size"] = json!([99, 99]),
                "delete_job" => status["jobs"] = json!([]),
                "change_mask" => status["quality_masks"][0]["base_sha256"] = json!("other"),
                "delete_mask" => status["quality_masks"] = json!([]),
                _ => {
                    status["prop_completions"].as_array_mut().unwrap().remove(0);
                }
            }
            p.bind_status(&status);
            assert!(p.prepared.is_null() && !p.can_stage(), "{kind}");
            assert_eq!(p.restore_selection, "prop-b");
        }
    }
    #[test]
    fn restore_never_loads_untrusted_public_annotation_path() {
        let response = json!({"result":{"prop":{"input_annotation_path":"outside.png"},"assets":{"x":{"image_path":"y"}}}});
        assert!(asset_paths("prop_state", &response).is_empty());
    }
    #[test]
    fn restore_rejects_selection_source_plan_treatment_and_late_callbacks() {
        let ctx = egui::Context::default();
        for change in [
            "selection",
            "source",
            "plan",
            "treatment",
            "revision",
            "project",
            "missing_prop",
            "changed_prop",
            "missing_job",
            "changed_mask",
        ] {
            let (mut p, mut status, state) = restore_fixture();
            issue_restore(&mut p);
            match change {
                "selection" => p.restore_selection = "different".into(),
                "source" => {
                    status["versions"][0]["image"]["sha256"] = json!("new-hash");
                    p.bind_status(&status);
                }
                "plan" => {
                    status["plans"][0]["id"] = json!("new-plan");
                    p.bind_status(&status);
                }
                "treatment" => {
                    status["treatments"] = json!([{"id":"new"}]);
                    p.bind_status(&status);
                }
                "revision" => p.invalidate(false, true),
                "missing_prop" => {
                    status["prop_completions"] = json!([]);
                    p.bind_status(&status);
                }
                "changed_prop" => {
                    status["prop_completions"][0]["job_id"] = json!("other-job");
                    p.bind_status(&status);
                }
                "missing_job" => {
                    status["jobs"] = json!([]);
                    p.bind_status(&status);
                }
                "changed_mask" => {
                    status["quality_masks"][0]["base_sha256"] = json!("other");
                    p.bind_status(&status);
                }
                _ => p.sync("other-project", "source", [640, 480], None),
            }
            p.completed("prop_state", &state, vec![], &ctx);
            assert!(p.error && p.prepared["prop"].is_null(), "{change}");
        }
    }
    #[test]
    #[ignore = "requires an explicitly generated synthetic core state fixture"]
    fn restore_accepts_actual_synthetic_core_state() {
        let path = std::env::var("PROP_UI_CORE_FIXTURE").expect("set synthetic fixture path");
        let payload: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let status = &payload["status"];
        let response = &payload["response"];
        let base = s(status, "current_version");
        let mut p = PropPanel::default();
        p.sync("synthetic-project", base, [64, 48], None);
        p.bind_status(status);
        p.restore_selection = s(&response["result"]["prop"], "id").into();
        issue_restore(&mut p);
        let ctx = egui::Context::default();
        p.completed("prop_state", response, vec![], &ctx);
        assert!(!p.error && p.prepared["job"]["id"] == response["result"]["job"]["id"]);
        assert!(!p.can_stage() && p.candidate.is_empty());
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            p.ui(ui, status);
        });
        out.textures_delta.clear();
        assert_eq!(p.prepared["job"]["id"], response["result"]["job"]["id"]);
    }
    #[test]
    fn restore_small_job_remains_prepared_after_ui_draw() {
        let ctx = egui::Context::default();
        let (mut p, mut status, mut state) = restore_fixture();
        state["result"]["job"]["target_size"] = json!([64, 48]);
        sync_restore_fixture(&mut p, &mut status, &mut state);
        issue_restore(&mut p);
        p.completed("prop_state", &state, vec![], &ctx);
        assert!(!p.error && p.target_edge == 256);
        assert_eq!(p.prepared["job"]["target_size"], json!([64, 48]));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            p.ui(ui, &status);
        });
        out.textures_delta.clear();
        assert_eq!(p.prepared["job"]["target_size"], json!([64, 48]));
        assert!(!p.draft_dirty);
    }
    #[test]
    fn restore_ellipse_anchor_roundtrips_without_turning_it_into_rectangle() {
        let ctx = egui::Context::default();
        let (mut p, mut status, mut state) = restore_fixture();
        state["result"]["prop"]["anchors"] = json!([{"id":"point","label":"Point","shape":"ellipse",
            "point":[110,60],"radius":3,"sample_center":[110,60],"rect":[107,57,7,7]}]);
        sync_restore_fixture(&mut p, &mut status, &mut state);
        issue_restore(&mut p);
        p.completed("prop_state", &state, vec![], &ctx);
        assert!(!p.error);
        assert_eq!(
            p.prepare_request()["anchors"][0],
            json!({"id":"point","label":"Point","point":[110,60],"radius":3})
        );
    }
    #[test]
    fn reset_source_invalidates_all_candidate_pixels() {
        let mut p = panel();
        p.parts.push(part());
        p.sync("project", "new-source", [640, 480], None);
        assert!(p.prepared.is_null() && p.parts.is_empty() && p.preview_id.is_empty());
    }
    #[test]
    fn same_source_keeps_prepared_snapshot() {
        let mut p = panel();
        p.sync("project", "source", [640, 480], None);
        assert_eq!(p.prepared["job"]["id"], "job");
    }
    #[test]
    fn legacy_requests_omit_optional_fields() {
        let mut p = panel();
        p.sync("project", "source", [1440, 960], None);
        p.expansion = [0, 80, 320, 80];
        let q = p.prepare_request();
        assert_eq!(q["rect"], json!([0, 0, 1440, 960]));
        assert_eq!(q["target_size"], json!([1536, 977]));
        assert!(q.get("context_rect").is_none());
        assert!(
            p.preview_request(false).get("local_parts").is_none()
                && p.stage_request().get("local_parts").is_none()
        );
    }
    #[test]
    fn finite_context_drives_actual_generation_ratio() {
        let mut p = panel();
        p.limited_context = true;
        p.context = [100, 60, 300, 200];
        p.expansion = [20, 10, 80, 30];
        let q = p.prepare_request();
        assert_eq!(q["context_rect"], json!([100, 60, 300, 200]));
        assert_eq!(q["target_size"], json!([1536, 922]));
    }
    #[test]
    fn native_controls_share_visible_donor_transform() {
        let image = Rect::from_min_size(pos2(100., 40.), vec2(320., 240.));
        assert_eq!(
            native_point(image, [640, 480], pos2(160., 80.)),
            [120., 80.]
        );
        assert_eq!(native_point(image, [640, 480], pos2(-2., 999.)), [0., 479.]);
        assert_eq!(
            bounded_rect([80., 90.], [10., 20.], [640, 480]),
            [10, 20, 70, 70]
        );
    }
    #[test]
    fn preview_and_stage_submit_identical_parts() {
        let mut p = panel();
        p.parts.push(part());
        p.alignment = "registered".into();
        let a = p.preview_request(false);
        let b = p.stage_request();
        assert_eq!(a["local_parts"], b["local_parts"]);
        assert_eq!(a["alignment_id"], b["alignment_id"]);
        assert!(p.preview_request(true).get("local_parts").is_none());
    }
    #[test]
    fn displayed_endpoint_applies_part_strength() {
        let p = part();
        assert_eq!(effective_target(&p.drags[0], p.strength), [122., 81.]);
    }
    #[test]
    fn parameter_edit_invalidates_stage_but_retains_bound_donor() {
        let ctx = egui::Context::default();
        let mut p = panel();
        load(&mut p, &ctx);
        assert!(p.can_stage() && p.donor_ready());
        let revision = p.revision;
        p.parts.push(part());
        p.invalidate(false, false);
        assert!(
            p.revision > revision
                && p.preview_id.is_empty()
                && p.assets.is_empty()
                && !p.can_stage()
                && p.donor_ready()
        );
        p.mask = "other-mask".into();
        p.invalidate(false, true);
        assert!(!p.donor_ready());
    }
    #[test]
    fn edit_then_restore_rejects_old_inflight_preview() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.issue(p.preview_request(false), false);
        let old = response(&p);
        p.mask = "new".into();
        p.invalidate(false, true);
        p.mask = "mask".into();
        p.invalidate(false, true);
        p.completed(
            "prop_candidate_preview",
            &old,
            vec![pixel("stable_frame_crop"), pixel("masked_preview")],
            &ctx,
        );
        assert!(p.error && p.preview_id.is_empty() && p.assets.is_empty());
    }
    #[test]
    fn stale_parts_or_job_cannot_enable_stage() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.parts.push(part());
        let mut old = response(&p);
        old["result"]["preview"]["local_parts"][0]["drags"][0]["target"] = json!([200, 80]);
        p.completed(
            "prop_candidate_preview",
            &old,
            vec![pixel("stable_frame_crop"), pixel("masked_preview")],
            &ctx,
        );
        assert!(!p.can_stage());
        let mut old = response(&p);
        old["result"]["preview"]["job_id"] = json!("other");
        assert!(!p.callback_matches("prop_candidate_preview", &old["result"]));
    }
    #[test]
    fn callback_checks_source_candidate_mask_and_alignment() {
        let p = panel();
        for field in ["candidate_id", "mask_id", "alignment_id"] {
            let mut old = response(&p);
            old["result"]["preview"][field] = json!("other");
            assert!(!p.callback_matches("prop_candidate_preview", &old["result"]));
        }
        let mut old = response(&p);
        old["result"]["prop"]["source_version"] = json!("other");
        assert!(!p.callback_matches("prop_candidate_preview", &old["result"]));
    }
    #[test]
    fn changing_project_retains_fence_for_inflight_prepare() {
        let mut p = panel();
        let q = p.prepare_request();
        p.issue(q.clone(), false);
        let old = json!({"prop":{"source_version":"source","rect":q["rect"],"expansion":q["expansion"],"anchors":[]},"job":{"target_size":q["target_size"]}});
        assert!(p.callback_matches("prop_prepare", &old));
        p.sync("other-project", "source", [640, 480], None);
        assert!(!p.callback_matches("prop_prepare", &old));
    }
    #[test]
    fn stage_callback_requires_exact_receipt_and_recipe() {
        let mut p = panel();
        p.parts.push(part());
        p.preview_id = "receipt".into();
        p.issue(p.stage_request(), false);
        let mut stage = json!({"version":{"candidate_id":"candidate","job_id":"job","parameters":{"source_version":"source","mask_id":"mask","alignment_id":null,"preview_id":"receipt","local_parts":p.parts}}});
        assert!(p.callback_matches("prop_stage", &stage));
        stage["version"]["parameters"]["preview_id"] = json!("other");
        assert!(!p.callback_matches("prop_stage", &stage));
        stage["version"]["parameters"]["preview_id"] = json!("receipt");
        stage["version"]["parameters"]["local_parts"] = json!([]);
        assert!(!p.callback_matches("prop_stage", &stage));
    }
    #[test]
    fn baseline_reload_never_stages_unpreviewed_parts() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let baseline = response(&p);
        p.parts.push(part());
        p.issue(p.preview_request(true), true);
        p.completed(
            "prop_candidate_preview",
            &baseline,
            vec![pixel("stable_frame_crop"), pixel("masked_preview")],
            &ctx,
        );
        assert!(p.donor_ready() && !p.can_stage() && p.preview_id.is_empty());
    }
    #[test]
    fn local_preview_retains_immutable_unwarped_donor() {
        let ctx = egui::Context::default();
        let mut p = panel();
        load(&mut p, &ctx);
        let donor = p.donor.as_ref().unwrap().id();
        p.parts.push(part());
        p.invalidate(false, false);
        load(&mut p, &ctx);
        assert_eq!(p.donor.as_ref().unwrap().id(), donor);
        assert!(p.can_stage());
    }
    #[test]
    fn missing_decode_clears_previous_stage_gate() {
        let ctx = egui::Context::default();
        let mut p = panel();
        load(&mut p, &ctx);
        assert!(p.can_stage());
        p.completed("prop_candidate_preview", &response(&p), vec![], &ctx);
        assert!(!p.can_stage() && p.assets.is_empty());
    }
    #[test]
    fn malformed_pixels_fail_closed() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let (role, mut bad) = pixel("masked_preview");
        bad.pixels.pop();
        p.completed(
            "prop_candidate_preview",
            &response(&p),
            vec![(role, bad)],
            &ctx,
        );
        assert!(p.error && p.assets.is_empty());
    }
    #[test]
    fn strict_fields_only_add_scoped_inputs() {
        assert_eq!(
            allowed_fields("prop_prepare").unwrap(),
            &[
                "rect",
                "expansion",
                "target_size",
                "anchors",
                "context_rect"
            ]
        );
        assert!(
            allowed_fields("prop_stage")
                .unwrap()
                .contains(&"local_parts")
        );
        assert!(!allowed_fields("prop_stage").unwrap().contains(&"image"));
        assert_eq!(allowed_fields("prop_state"), Some(&["prop_id"][..]));
        assert!(allowed_fields("composite").is_none());
    }
    #[test]
    fn preview_paths_only_use_response_assets() {
        assert_eq!(
            asset_paths(
                "prop_stage",
                &json!({"result":{"assets":{"cropped":{"image_path":"x"}},"prompt":"secret"}})
            ),
            vec![("cropped".into(), "x".into())]
        );
    }
}
