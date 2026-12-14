//! Linked lighting, bounded alignment and evidence-driven repair. All pixels stay in the core.
use super::{PreviewPixels, s};
use egui::{Color32, TextureHandle};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
#[path = "harmony_review_handoff_tests.rs"]
mod review_handoff_tests;
#[path = "lighting_templates.rs"]
mod lighting_templates;

const TONES: [(&str, &str, f64, f64); 7] = [
    ("exposure", "曝光 EV", -1.5, 1.5),
    ("shadows", "暗部", -1.0, 1.0),
    ("highlights", "高光", -1.0, 1.0),
    ("contrast", "对比", -1.0, 1.0),
    ("warmth", "冷暖", -1.0, 1.0),
    ("tint", "绿／洋红", -1.0, 1.0),
    ("saturation", "饱和", -1.0, 1.0),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Zone {
    id: String,
    role: String,
    rect: [i32; 4],
    #[serde(default)]
    parameters: BTreeMap<String, f64>,
    #[serde(default)]
    feather: Option<f64>,
    #[serde(default)]
    shape: Option<String>,
    #[serde(default)]
    color_preservation: Option<f64>,
    #[serde(default)]
    mask_id: Option<String>,
    #[serde(default)]
    mask_feather: Option<f64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialZone {
    id: String,
    role: String,
    rect: [i32; 4],
    #[serde(default)]
    feather: Option<f64>,
    #[serde(default)]
    shape: Option<String>,
    #[serde(default)]
    color_preservation: Option<f64>,
    #[serde(default)]
    texture_preservation: Option<f64>,
    #[serde(default)]
    texture_radius: Option<f64>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor {
    id: String,
    source: [f64; 2],
    candidate: [f64; 2],
    role: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DetailRegion {
    id: String,
    label: String,
    rect: [i32; 4],
    role: String,
}

/// A navigation intent, not an acceptance or a request to change the master.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReviewHandoff {
    pub(crate) project: String,
    pub(crate) base: String,
    pub(crate) candidate: String,
}

pub struct HarmonyPanel {
    connection: super::connection_finish::ConnectionFinishPanel,
    lighting_templates: lighting_templates::Panel,
    project: String,
    base: String,
    dimensions: [u32; 2],
    view: String,
    treatment: Value,
    defaults: Value,
    global: Value,
    zones: String,
    selective_mask: String,
    use_hsl: bool,
    hsl: [f64; 3],
    selective_strength: f64,
    selective_feather: f64,
    materials: String,
    material_diagnostics: Value,
    candidate: String,
    repair_alignment_job: String,
    repair_alignment_mask: String,
    anchors: String,
    regions: String,
    mask: String,
    registration: Value,
    state: Value,
    preflight: Value,
    preview_version: String,
    feather: f64,
    opacity: f64,
    comparison: String,
    failed_version: String,
    objective: String,
    issue: String,
    reason: String,
    options: Value,
    strategy: Value,
    choice: String,
    strategy_candidate: String,
    strategy_parameters: Value,
    result_comparison: String,
    cancel_reason: String,
    strategy_finished: bool,
    staged_version: String,
    assets: BTreeMap<String, (String, TextureHandle)>,
    crop_index: usize,
    crop_overlay: bool,
    crop_native: bool,
    crop_blend: f32,
    full_before: Option<TextureHandle>,
    full_after: Option<TextureHandle>,
    guided_source: Option<TextureHandle>,
    guided_response_authority: Option<Value>,
    guided_busy: bool,
    fast_copy: Option<Value>,
    full_view: bool,
    full_blend: f32,
    scroll_top: bool,
    navigate: Option<String>,
    review_handoff: Option<ReviewHandoff>,
    message: String,
    error: bool,
    controls: Value,
}
impl Default for HarmonyPanel {
    fn default() -> Self {
        Self {
            connection: super::connection_finish::ConnectionFinishPanel::default(),
            lighting_templates: lighting_templates::Panel::default(),
            project: String::new(),
            base: String::new(),
            dimensions: [1, 1],
            view: "lighting".into(),
            treatment: Value::Null,
            defaults: Value::Null,
            global: zero_tones(),
            zones: "[]".into(),
            selective_mask: String::new(),
            use_hsl: false,
            hsl: [0.; 3],
            selective_strength: 0.7,
            selective_feather: 0.0,
            materials: "[]".into(),
            material_diagnostics: Value::Null,
            candidate: String::new(),
            repair_alignment_job: String::new(),
            repair_alignment_mask: String::new(),
            anchors: "[]".into(),
            regions: "[]".into(),
            mask: String::new(),
            registration: Value::Null,
            state: Value::Null,
            preflight: Value::Null,
            preview_version: String::new(),
            feather: 0.0,
            opacity: 1.0,
            comparison: String::new(),
            failed_version: String::new(),
            objective: String::new(),
            issue: String::new(),
            reason: "insufficient_benefit".into(),
            options: Value::Null,
            strategy: Value::Null,
            choice: String::new(),
            strategy_candidate: String::new(),
            strategy_parameters: zero_tones(),
            result_comparison: String::new(),
            cancel_reason: "本轮未获得可用候选，取消并保留问题待后续处理".into(),
            strategy_finished: false,
            staged_version: String::new(),
            assets: BTreeMap::new(),
            crop_index: 0,
            crop_overlay: false,
            crop_native: false,
            crop_blend: 0.5,
            full_before: None,
            full_after: None,
            guided_source: None,
            guided_response_authority: None,
            guided_busy: false,
            fast_copy: None,
            full_view: false,
            full_blend: 0.5,
            scroll_top: false,
            navigate: None,
            review_handoff: None,
            message: String::new(),
            error: false,
            controls: json!({}),
        }
    }
}
impl HarmonyPanel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn sync(&mut self, project: &str, base: &str, dimensions: [u32; 2]) {
        if self.project != project || self.base != base {
            self.reset();
            self.project = project.into();
            self.base = base.into();
        }
        self.dimensions = dimensions;
        self.connection.sync(project, base, dimensions);
    }
    pub(crate) fn sync_connection_authority(&mut self, status: &Value) {
        self.connection.sync_authority(status);
    }
    #[cfg(test)]
    pub(crate) fn pending_connection_preview_fixture(&mut self) {
        self.connection.pending_preview_fixture();
    }
    pub fn sync_comparison(
        &mut self,
        preview: &str,
        reference: &str,
        before: Option<&TextureHandle>,
        after: Option<&TextureHandle>,
    ) {
        if !self.preview_version.is_empty()
            && self.preview_version == preview
            && reference == self.base
        {
            self.full_before = before.cloned();
            self.full_after = after.cloned();
            if self.full_before.is_none() || self.full_after.is_none() {
                self.full_view = false;
                self.clear_review_handoff();
            }
        } else {
            self.full_before = None;
            self.full_after = None;
            self.full_view = false;
            self.clear_review_handoff();
        }
    }
    pub fn take_scroll_to_top(&mut self) -> bool {
        std::mem::take(&mut self.scroll_top)
    }
    pub fn is_comparison(&self) -> bool {
        self.full_view && self.can_compare()
    }
    fn can_compare(&self) -> bool {
        !self.preview_version.is_empty() && self.full_before.is_some() && self.full_after.is_some()
    }
    pub(crate) fn open_loaded_comparison(&mut self) -> bool {
        if !self.can_compare() {return false;}
        self.full_view=true;self.full_blend=1.0;self.scroll_top=true;true
    }
    pub(crate) fn restore_draft_identity(&self) -> Value {
        let mut value=self.inspect();
        if let Some(fields)=value.as_object_mut() {
            for key in ["controls", "message", "error", "assets", "full_comparison", "connection_finish"] { fields.remove(key); }
            fields.insert("feather".into(),json!(self.feather));
            fields.insert("opacity".into(),json!(self.opacity));
            fields.insert("strategy_parameters".into(),self.strategy_parameters.clone());
            fields.insert("cancel_reason".into(),json!(self.cancel_reason));
            fields.insert("crop_overlay".into(),json!(self.crop_overlay));
            fields.insert("crop_blend".into(),json!(self.crop_blend));
        }
        value
    }
    pub(crate) fn restore_comparison(&mut self, project:&str, base:&str, candidate:&str, before:&TextureHandle, after:&TextureHandle) -> bool {
        if self.project!=project || self.base!=base || candidate.is_empty() || candidate==base {return false;}
        self.preview_version=candidate.into();
        self.sync_comparison(candidate,base,Some(before),Some(after));
        self.open_loaded_comparison()
    }
    #[cfg(test)]
    pub(crate) fn test_can_compare(&self) -> bool { self.can_compare() }
    #[cfg(test)]
    pub(crate) fn test_full_blend(&self) -> f32 { self.full_blend }
    pub fn inspect(&self) -> Value {
        json!({"project":self.project,"source_version":self.base,"view":self.view,"connection_finish":self.connection.inspect(),
            "treatment":self.treatment,"defaults":self.defaults,"global_parameters":self.global,
            "zones_json":self.zones,"selective_mask_id":self.selective_mask,"selective_strength":self.selective_strength,
            "selective_feather":self.selective_feather,
            "candidate_id":self.candidate,"anchors_json":self.anchors,
            "material_zones_json":self.materials,"material_diagnostics":self.material_diagnostics,
            "detail_regions_json":self.regions,"mask_id":self.mask,"registration":self.registration,
            "repair_alignment_job":self.repair_alignment_job,"repair_alignment_mask":self.repair_alignment_mask,
            "state":self.state,"preflight":self.preflight,"preview_version":self.preview_version,
            "comparison_id":self.comparison,"failed_version_id":self.failed_version,
            "objective_id":self.objective,"issue_id":self.issue,"reason":self.reason,
            "options":self.options,"strategy":self.strategy,"strategy_id":self.choice,
            "strategy_candidate_id":self.strategy_candidate,"staged_version":self.staged_version,"strategy_finished":self.strategy_finished,
            "assets":self.assets.iter().map(|(k,(p,t))|json!({"role":k,"path":p,"width":t.size()[0],"height":t.size()[1]})).collect::<Vec<_>>(),
            "crop_index":self.crop_index,"crop_native":self.crop_native,"full_comparison":self.is_comparison(),"message":self.message,
            "error":self.error,"controls":self.controls})
    }
    pub fn take_tab(&mut self) -> Option<String> {
        self.connection.take_tab().or_else(|| self.navigate.take())
    }
    /// Consumed by the workbench, which must validate the project status and
    /// preview provenance again before changing any review selection.
    pub(crate) fn take_review_handoff(&mut self) -> Option<ReviewHandoff> {
        self.review_handoff.take()
    }
    fn clear_review_handoff(&mut self) {
        if self.review_handoff.take().is_some() && self.navigate.as_deref() == Some("review") {
            self.navigate = None;
        }
    }
    pub(crate) fn lighting_template_aborted(&mut self) { self.guided_response_authority=None; self.lighting_templates.aborted(); }
    pub(crate) fn discard_selected_lighting_template(&mut self) {self.lighting_templates.discard_model_snapshot();}
    pub(crate) fn sync_lighting_model_source(&mut self,source:Option<(String,String)>) {self.lighting_templates.sync_model_source(source);}
    pub(crate) fn selected_lighting_template(&mut self, project:&str, base:&str)->Value {
        if project.is_empty() || base.is_empty() || self.project!=project || self.base!=base {self.lighting_templates.discard_model_snapshot();return Value::Null;}
        self.lighting_templates.selected_for_model(project,base,self.dimensions,&self.zones,&self.global)
    }
    pub(crate) fn sync_guided_source(&mut self, texture: Option<&TextureHandle>, busy: bool) {
        self.guided_source = texture.cloned();
        self.guided_busy = busy;
    }
    pub(crate) fn sync_fast_copy(&mut self, fast: &Value, scope_ready: bool) {
        self.fast_copy=scope_ready.then(||fast.clone());
    }
    fn fast_copy_parameters(&self) -> Result<Value, &'static str> {
        if self.lighting_templates.guide_active() {return Err("请先完成或取消当前分区画区引导，再复制全局数值。");}
        let fast=self.fast_copy.as_ref().ok_or("请选中当前母版并等待当前操作完成；来源未验证或已变化时，请刷新项目并重新载入常用起点。")?;
        if self.project.is_empty() || self.base.is_empty() || s(fast,"project")!=self.project || s(fast,"expected_version")!=self.base || s(fast,"kind")!="tone" {
            return Err("请先在当前母版的快速调参中选择光色。");
        }
        if !matches!(s(fast,"subject_kind"),"portrait"|"figurine") || s(fast,"subject_kind")!=self.lighting_templates.subject() {
            return Err("请在分区光色参数模板中，将真人／手办类别切换为与快速调参一致。");
        }
        let parameters=&fast["adjustments"];
        if !parameters.as_object().is_some_and(|o|o.len()==TONES.len() && TONES.iter().all(|(key,_,_,_)|o.contains_key(*key))) || check_tones(parameters).is_err() || check_tones(&self.global).is_err() {
            return Err("快速调参或本面板光色数值无效，请检查后重试。");
        }
        Ok(parameters.clone())
    }
    fn copy_fast_tones(&mut self) -> Result<bool, &'static str> {
        let parameters=self.fast_copy_parameters()?;
        let changed=TONES.iter().any(|(key,_,_,_)|self.global.get(*key).and_then(Value::as_f64).unwrap_or(0.0)!=parameters[*key].as_f64().unwrap_or(0.0));
        if changed {self.global=parameters;self.invalidate_pixels();}
        self.message=if changed {"已复制快速调参七项数值到本面板全局；尚未修改照片。"} else {"本面板全局数值与快速调参相同；预览保留。"}.into();
        self.error=false;
        Ok(changed)
    }
    #[cfg(test)]
    pub(crate) fn test_guided_source_available(&self) -> bool { self.guided_source.is_some() }
    #[cfg(test)]
    pub(crate) fn test_copy_seed(&mut self, zones: &str, global: Value, preview: &str, subject: &str) {
        self.zones=zones.into();self.global=global;self.preview_version=preview.into();self.lighting_templates.test_subject(subject);
    }
    fn guided_authority(&self, status: &Value) -> Option<Value> {
        let version=status["versions"].as_array()?.iter().find(|v|s(v,"id")==self.base)?;
        let authority=super::quality::plan_authority(status,&self.project,&self.base,s(&version["image"],"sha256"))?;
        if self.treatment["confirmed"]!=true || s(&self.treatment,"source_version")!=self.base
            || s(&authority,"plan_id").is_empty() || s(&authority,"treatment_id").is_empty()
            || s(&self.treatment,"id")!=s(&authority,"treatment_id")
            || s(&self.treatment,"plan_id")!=s(&authority,"plan_id")
            || s(&self.treatment,"content_sha256")!=s(&authority,"treatment_hash")
            || s(&self.treatment,"source_sha256")!=s(&authority,"source_sha256") { return None; }
        Some(authority)
    }
    pub(crate) fn bind_guided_response_authority(&mut self, status: Option<&Value>) {
        self.guided_response_authority=status.and_then(|status|self.guided_authority(status));
    }
    #[cfg(test)]
    pub(crate) fn test_lighting_template_pending(&mut self, project: &str, base: &str, id: &str) {
        self.sync(project,base,[128,96]);
        self.lighting_templates.test_pending(project,base,id,&self.zones,&self.global);
    }
    pub fn aborted(&mut self, message: &str) {
        self.connection.aborted(message);
        self.lighting_templates.aborted();
        self.message = message.into();
        self.error = true;
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project,"expected_version":self.base})
    }
    fn invalidate_pixels(&mut self) {
        self.preview_version.clear();
        self.staged_version.clear();
        self.preflight = Value::Null;
        self.assets.clear();
        self.material_diagnostics = Value::Null;
        self.crop_index = 0;
        self.full_before = None;
        self.full_after = None;
        self.full_view = false;
        self.clear_review_handoff();
    }
    fn invalidate_alignment(&mut self) {
        self.registration = Value::Null;
        self.invalidate_pixels();
    }
    fn invalidate_strategy(&mut self) {
        self.repair_alignment_job.clear();
        self.repair_alignment_mask.clear();
        self.candidate.clear();
        self.registration = Value::Null;
        self.options = Value::Null;
        self.strategy = Value::Null;
        self.choice.clear();
        self.strategy_candidate.clear();
        self.strategy_finished = false;
        self.result_comparison.clear();
        self.invalidate_pixels();
    }
    fn lighting_request(&self) -> Result<Value, String> {
        if self.treatment["confirmed"] != true || s(&self.treatment, "source_version") != self.base
        {
            return Err("请先读取并确认当前底图的全图方案。".into());
        }
        check_tones(&self.global)?;
        let zones = validate_zones(&self.zones, self.dimensions)?;
        let mut q = self.request("lighting_preview");
        q["treatment_id"] = json!(s(&self.treatment, "id"));
        q["global_parameters"] = self.global.clone();
        q["zones"] = zones;
        q["material_zones"] = validate_material_zones(&self.materials, self.dimensions)?;
        if !self.mask.is_empty() {
            q["mask_id"] = json!(self.mask);
        }
        Ok(q)
    }

    fn selective_color_request(&self, status: &Value) -> Result<Value, String> {
        if !self.selective_strength.is_finite() || !(0.0..=1.0).contains(&self.selective_strength) {
            return Err("调色强度应在 0 到 1 之间。".into());
        }
        if !self.selective_feather.is_finite() || !(0.0..=256.0).contains(&self.selective_feather) {
            return Err("蒙版内侧羽化应在 0 到 256 像素之间。".into());
        }
        if self.selective_mask.is_empty()
            || !current_scope_masks(status, &self.base)
                .iter()
                .any(|(id, _)| id == &self.selective_mask)
        {
            return Err("请选择当前母版上已保存的责任蒙版。".into());
        }
        let mut q = self.request("selective_color_preview");
        q["mask_id"] = json!(self.selective_mask);
        q["feather"] = json!(self.selective_feather);
        if self.use_hsl {
            q["mode"] = json!("hsl");
            for (i, name) in ["hue", "saturation", "lightness"].iter().enumerate() {
                let limit = if i == 0 { 180.0 } else { 100.0 };
                if !(-limit..=limit).contains(&self.hsl[i]) {
                    return Err("请核对色相、饱和度与明度的范围。".into());
                }
                q[*name] = json!(self.hsl[i]);
            }
        } else {
            q["strength"] = json!(self.selective_strength);
            q["mode"] = json!("neutralize_warm");
        }
        Ok(q)
    }
    fn suggest_request(&self) -> Result<Value, String> {
        if self.candidate.is_empty() {
            return Err("请选择当前底图任务中的候选。".into());
        }
        let anchors = validate_anchors(&self.anchors)?;
        let mut q = self.request("registration_suggest");
        q["candidate_id"] = json!(self.candidate);
        q["anchors"] = anchors;
        q["detail_regions"] = validate_regions(&self.regions, self.dimensions)?;
        if !self.repair_alignment_job.is_empty() {
            if self.repair_alignment_mask.is_empty() {
                return Err("返修对齐缺少本轮保护蒙版，请重新准备。".into());
            }
            q["mask_id"] = json!(self.repair_alignment_mask);
        } else if !self.mask.is_empty() {
            q["mask_id"] = json!(self.mask);
        }
        Ok(q)
    }
    fn registration_request(&self) -> Result<Value, String> {
        if self.registration["applicable"] != true
            || s(&self.registration, "source_version") != self.base
        {
            return Err("请先取得当前候选可用的对齐建议。".into());
        }
        if !self.repair_alignment_job.is_empty()
            && (s(&self.registration, "job_id") != self.repair_alignment_job
                || s(&self.registration, "mask_id") != self.repair_alignment_mask)
        {
            return Err("该对齐建议不属于当前返修任务和保护范围。".into());
        }
        let mut q = self.request("registration_preview");
        q["registration_id"] = self.registration["id"].clone();
        q["feather"] = json!(self.feather);
        q["opacity"] = json!(self.opacity);
        Ok(q)
    }
    fn preflight_request(&self, version: &Value) -> Result<Value, String> {
        let id = s(version, "id");
        if id.is_empty() {
            return Err("请选择需要检查的暂存版本。".into());
        }
        let mut q = self.request("registration_preflight");
        q["version_id"] = json!(id);
        q["detail_regions"] = validate_regions(&self.regions, self.dimensions)?;
        let association = version
            .pointer("/parameters/registration_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !association.is_empty() && association == s(&self.registration, "id") {
            q["registration_id"] = json!(association);
        }
        Ok(q)
    }
    fn start_strategy_alignment(&mut self) -> Result<(), String> {
        if s(&self.strategy, "method") != "registration"
            || s(&self.strategy, "job_id").is_empty()
            || s(&self.strategy, "mask_id").is_empty()
        {
            return Err("请先准备带明确任务和保护范围的锚点返修。".into());
        }
        self.repair_alignment_job = s(&self.strategy, "job_id").into();
        self.repair_alignment_mask = s(&self.strategy, "mask_id").into();
        self.candidate.clear();
        self.anchors = "[]".into();
        self.invalidate_alignment();
        self.view = "alignment".into();
        self.scroll_top = true;
        Ok(())
    }
    fn strategy_request(&self, op: &str) -> Result<Value, String> {
        if [
            &self.comparison,
            &self.failed_version,
            &self.objective,
            &self.issue,
        ]
        .iter()
        .any(|v| v.trim().is_empty())
        {
            return Err("请选择实际失败评审、版本、目标与具体问题。".into());
        }
        let mut q = self.request(op);
        for (key, value) in [
            ("comparison_id", &self.comparison),
            ("version_id", &self.failed_version),
            ("objective_id", &self.objective),
            ("issue_id", &self.issue),
            ("reason", &self.reason),
        ] {
            q[key] = json!(value);
        }
        if op == "repair_strategy_prepare" {
            if self.choice.is_empty()
                || self
                    .options
                    .pointer("/stop/blocked")
                    .and_then(Value::as_bool)
                    == Some(true)
            {
                return Err(
                    "请选择允许的返修方法；被停止的同路试修需先更换方法或回查稳定源。".into(),
                );
            }
            q["strategy_id"] = json!(self.choice);
        }
        Ok(q)
    }
    fn strategy_bound_request(&self, op: &str) -> Result<Value, String> {
        if s(&self.strategy, "id").is_empty() {
            return Err("请先准备本轮原因返修任务。".into());
        }
        let mut q = self.request(op);
        q["strategy_id"] = self.strategy["id"].clone();
        match op {
            "repair_strategy_cancel" => {
                if self.strategy_finished || self.cancel_reason.trim().chars().count() < 8 {
                    return Err("仅能取消未登记结果的轮次，并填写具体原因。".into());
                }
                q["reason"] = json!(self.cancel_reason.trim());
            }
            "repair_strategy_preview" => {
                check_tones(&self.strategy_parameters)?;
                q["parameters"] = self.strategy_parameters.clone();
            }
            "repair_strategy_stage" => {
                if self.strategy_candidate.is_empty() {
                    return Err("请选择本轮返修任务的生成候选。".into());
                }
                q["candidate_id"] = json!(self.strategy_candidate);
                q["feather"] = json!(self.feather);
                q["opacity"] = json!(self.opacity);
            }
            "repair_strategy_record" => {
                if self.staged_version.is_empty() || self.result_comparison.is_empty() {
                    return Err("请先完成暂存版的实际看图评审，再选择对应评审登记。".into());
                }
                q["version_id"] = json!(self.staged_version);
                q["comparison_id"] = json!(self.result_comparison);
            }
            _ => {}
        }
        Ok(q)
    }
    pub fn completed(
        &mut self,
        op: &str,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        if super::connection_finish::handles_response(op) {
            self.connection.completed(op, response, assets, ctx);
            return;
        }
        if op.starts_with("lighting_template_") {
            let authority=self.guided_response_authority.take();
            let photo = lighting_templates::Photo::new(&self.project, &self.base, self.dimensions);
            if self.lighting_templates.completed_with_authority(
                op, response, photo, &mut self.zones, &mut self.global, authority.as_ref(),
            ) {
                self.invalidate_pixels();
            }
            return;
        }
        let r = response.get("result").unwrap_or(&Value::Null);
        if matches!(
            op,
            "lighting_preview"
                | "selective_color_preview"
                | "registration_suggest"
                | "registration_preview"
                | "registration_preflight"
                | "repair_strategy_preview"
                | "repair_strategy_stage"
        ) {
            self.preflight = Value::Null;
            self.assets.clear();
            self.material_diagnostics = Value::Null;
        }
        if op == "treatment_state" {
            self.treatment = r
                .get("selected_treatment")
                .filter(|t| s(t, "source_version") == self.base)
                .cloned()
                .unwrap_or(Value::Null);
        }
        if op == "lighting_defaults" {
            self.defaults = r.clone();
        }
        if op == "lighting_preview" {
            self.material_diagnostics = r.get("diagnostics").cloned().unwrap_or(Value::Null);
        }
        if op == "registration_state" || op == "repair_strategy_state" {
            self.state = r.clone();
        }
        if let Some(registration) = r
            .get("registration")
            .filter(|v| s(v, "source_version") == self.base)
        {
            self.registration = registration.clone();
        }
        if let Some(p) = r.get("preflight") {
            self.preflight = p.clone();
            self.crop_index = 0;
        }
        if let Some(version) = r.pointer("/version/id").and_then(Value::as_str) {
            self.full_before = None;
            self.full_after = None;
            self.full_view = false;
            self.clear_review_handoff();
            self.preview_version = version.into();
            if op.starts_with("repair_strategy_")
                || (op == "registration_preview"
                    && s(&self.strategy, "method") == "registration"
                    && s(&r["registration"], "job_id") == s(&self.strategy, "job_id"))
            {
                self.staged_version = version.into();
                self.result_comparison.clear();
            }
        }
        if op == "treatment_recheck"
            && !self.staged_version.is_empty()
            && r.pointer("/comparison/version_ids")
                .and_then(Value::as_array)
                .is_some_and(|ids| ids.iter().any(|v| v.as_str() == Some(&self.staged_version)))
        {
            self.result_comparison = r
                .pointer("/comparison/id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into();
        }
        if op == "repair_strategy_options" {
            self.options = r.clone();
            self.choice.clear();
            self.strategy = Value::Null;
            self.invalidate_pixels();
            self.result_comparison.clear();
        }
        if op == "repair_strategy_cancel"
            && r.pointer("/cancellation/strategy_id")
                .and_then(Value::as_str)
                == self.strategy.get("id").and_then(Value::as_str)
        {
            self.strategy = Value::Null;
            self.choice.clear();
            self.result_comparison.clear();
            self.strategy_finished = false;
            self.repair_alignment_job.clear();
            self.repair_alignment_mask.clear();
            self.registration = Value::Null;
            self.invalidate_pixels();
        }
        if op == "repair_strategy_record"
            && r.pointer("/result/strategy_id").and_then(Value::as_str)
                == self.strategy.get("id").and_then(Value::as_str)
        {
            self.strategy_finished = true;
        }
        if let Some(strategy) = r.get("strategy") {
            self.strategy = strategy.clone();
            self.strategy_finished = false;
            if let Some(p) = strategy.get("parameters") {
                if s(strategy, "method") == "native_light" {
                    self.strategy_parameters = p.clone();
                }
                self.feather = p
                    .get("feather")
                    .and_then(Value::as_f64)
                    .unwrap_or(self.feather);
                self.opacity = p
                    .get("opacity")
                    .and_then(Value::as_f64)
                    .unwrap_or(self.opacity);
            }
        }
        if !assets.is_empty() {
            self.assets.clear();
        }
        for (role, p) in assets {
            let tex = ctx.load_texture(
                format!("natural-shaping-harmony-{role}"),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::LINEAR,
            );
            self.assets.insert(role, (p.path, tex));
        }
        if handles_response(op) {
            self.message = "已更新；暂存版请检查全图、妆造和连接细节后再采用。".into();
            self.error = false;
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        selected_version: &str,
    ) -> Option<Value> {
        self.controls = json!({"panel_clip_rect":rect(ui.clip_rect())});
        if self.project.is_empty() || self.base.is_empty() {
            ui.label("请先创建或打开自然美型项目。");
            return None;
        }
        if self.is_comparison() {
            self.full_comparison_ui(ui);
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            for (id, label) in [
                ("lighting", "全图联动光色"),
                ("selective", "蒙版限定调色"),
                ("alignment", "对齐与接缝预检"),
                ("strategy", "按原因返修"),
                ("connection", "腕袖／道具连接收尾"),
            ] {
                let b = ui.selectable_value(&mut self.view, id.into(), label);
                self.controls[format!("{id}_tab_rect")] = rect(b.rect);
            }
        });
        ui.separator();
        if self.view == "connection" {
            return self.connection.ui(ui, status, selected_version);
        }
        let mut request = None;
        match self.view.as_str() {
            "alignment" => self.alignment_ui(ui, status, selected_version, &mut request),
            "strategy" => self.strategy_ui(ui, status, &mut request),
            "selective" => self.selective_color_ui(ui, status, &mut request),
            _ => self.lighting_ui(ui, status, &mut request),
        }
        ui.separator();
        if !self.preview_version.is_empty() {
            let b = ui.add_enabled(
                self.can_compare(),
                egui::Button::new("查看暂存版完整720叠图"),
            );
            self.controls["compare_rect"] = rect(b.rect);
            if b.clicked() {
                self.open_loaded_comparison();
            }
        }
        if !self.preflight.is_null() {
            self.preflight_ui(ui);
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
    fn lighting_ui(&mut self, ui: &mut egui::Ui, status: &Value, request: &mut Option<Value>) {
        let authority=self.guided_authority(status);
        let masks=current_treatment_zone_masks(status,&self.base,&self.treatment);
        let photo = lighting_templates::Photo::new(&self.project, &self.base, self.dimensions);
        let guide = lighting_templates::GuideInputs {
            texture: self.guided_source.as_ref(),
            authority: authority.as_ref(),
            masks: &masks,
        };
        let (q, changed) = self.lighting_templates.ui(
            ui, photo, &mut self.zones, &mut self.global, guide, self.guided_busy,
        );
        if changed { self.invalidate_pixels(); }
        if let Some(q)=q { *request=Some(q); }
        ui.strong("一轮协调全图与分区增量");
        let copy_ready=self.fast_copy_parameters();
        let button=ui.add_enabled(copy_ready.is_ok() && request.is_none(),egui::Button::new("将快速调参七项数值复制到本光色面板（替换全局）"));
        self.controls["copy_fast_tones_rect"]=rect(button.rect);
        if button.clicked() {let _=self.copy_fast_tones();}
        ui.small("只复制七项全局数值，不复制快速调参的查看范围、蒙版或保护，也不修改照片。处理范围和路径不同，画面需重新检查。");
        if let Err(reason)=copy_ready {ui.small(reason);}
        ui.label("全局参数先作用，再叠加脸、颈、手、服装和背景的分区增量。保色度只约束分区调色。");
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("读取当前确认方案");
            self.controls["treatment_load_rect"] = rect(b.rect);
            if b.clicked() {
                *request = Some(self.request("treatment_state"));
            }
            let b = ui.button("读取光色配方");
            self.controls["lighting_defaults_rect"] = rect(b.rect);
            if b.clicked() {
                *request = Some(self.request("lighting_defaults"));
            }
            if ui.button("编辑确认方案").clicked() {
                self.navigate = Some("treatment".into());
            }
        });
        ui.small(format!(
            "当前方案：{} {}",
            s(&self.treatment, "id"),
            if self.treatment["confirmed"] == true {
                "已确认"
            } else {
                "未确认"
            }
        ));
        let mut changed = false;
        let presets = self
            .defaults
            .get("presets")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            for preset in &presets {
                let b = ui.small_button(s(preset, "label"));
                self.controls[format!("preset_{}_rect", s(preset, "id"))] = rect(b.rect);
                if b.clicked()
                    && let Some(p) = preset.get("global_parameters")
                {
                    self.global = p.clone();
                    changed = true;
                }
            }
        });
        changed |= tones_ui(ui, &mut self.global, "全局", &mut self.controls);
        ui.separator();
        ui.strong("分区增量");
        ui.small("每个区域单独调整光色；坐标均为原图像素。责任蒙版需先在质量与返修中保存，同一母版的蒙版才能使用。默认不修改几何。");
        changed |= zones_editor_ui(
            ui,
            &mut self.zones,
            self.dimensions,
            status,
            &self.base,
            &self.treatment,
            &mut self.controls,
        );
        egui::CollapsingHeader::new("高级：编辑分区 JSON")
            .id_salt("harmony-zones-json")
            .show(ui, |ui| {
                ui.small(
                    "保留原有 JSON 方式；结构编辑和本输入共用同一份数据。格式无效时先修正此处。",
                );
                let b = ui.add(
                    egui::TextEdit::multiline(&mut self.zones)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .desired_rows(7),
                );
                self.controls["zones_rect"] = rect(b.rect);
                changed |= b.changed();
            });
        let material_section = egui::CollapsingHeader::new("妆容与材质软保护（可选）")
            .id_salt("harmony-material-protection")
            .show(ui, |ui| {
                ui.label("以当前底图为参照，提亮同时保留唇妆颜色和原尺寸纹理。坐标需要按照片校正。");
                ui.small("color_preservation 保源色度；texture_preservation 保亮度细节；texture_radius 是原图像素半径。纹理也包含噪声，原图噪点多时降低纹理力度。");
                ui.horizontal_wrapped(|ui| {
                    let b = ui.small_button("填入坐标格式示例");
                    self.controls["material_example_rect"] = rect(b.rect);
                    if b.clicked() {
                        self.materials = material_example(self.dimensions);
                        changed = true;
                    }
                    let b = ui.small_button("关闭软保护");
                    self.controls["material_clear_rect"] = rect(b.rect);
                    if b.clicked() {
                        self.materials = "[]".into();
                        changed = true;
                    }
                });
                let b = ui.add(egui::TextEdit::multiline(&mut self.materials)
                    .font(egui::TextStyle::Monospace).desired_width(f32::INFINITY).desired_rows(5));
                self.controls["material_zones_rect"] = rect(b.rect);
                changed |= b.changed();
                ui.small("空数组关闭。示例位置不代表自动识别；完整冻结区仍以确认方案中的硬保护为准。");
            });
        self.controls["material_section_rect"] = rect(material_section.header_response.rect);
        let mut mask_changed = false;
        ui.horizontal(|ui| {
            ui.label("保存蒙版编号（可选）");
            let b = ui.text_edit_singleline(&mut self.mask);
            self.controls["mask_rect"] = rect(b.rect);
            mask_changed = b.changed();
            changed |= mask_changed;
        });
        if mask_changed {
            self.registration = Value::Null;
        }
        if changed {
            self.invalidate_pixels();
        }
        let b = ui.button("联动预览并暂存");
        self.controls["lighting_preview_rect"] = rect(b.rect);
        if b.clicked() {
            match self.lighting_request() {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        if let Some(statistics) = self
            .material_diagnostics
            .get("material_statistics")
            .and_then(Value::as_array)
            && !statistics.is_empty()
        {
            ui.collapsing("本轮妆材保护统计", |ui| {
                for zone in statistics {
                    ui.strong(format!("{} · {}", s(zone, "id"), s(zone, "role")));
                    egui::Grid::new(("material-statistics", s(zone, "id"))).show(ui, |ui| {
                        ui.label("指标");
                        ui.label("底图");
                        ui.label("仅光色");
                        ui.label("保护后");
                        ui.end_row();
                        for (key, label) in [
                            ("mean_luma", "平均明度"),
                            ("source_chroma_error", "偏离底图色度"),
                            ("source_luma_detail_error", "偏离底图细节"),
                        ] {
                            ui.label(label);
                            for side in ["source", "toned", "protected"] {
                                ui.label(
                                    zone.pointer(&format!("/metrics/{side}/{key}"))
                                        .map(Value::to_string)
                                        .unwrap_or_else(|| "—".into()),
                                );
                            }
                            ui.end_row();
                        }
                    });
                }
            });
        }
        ui.small("硬保护区域与透明像素沿用当前方案。预览不会自动采用，也不会改变人物几何。");
    }
    fn selective_color_ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        request: &mut Option<Value>,
    ) {
        ui.strong("蒙版内调色");
        ui.label("先在质量与返修中保存当前母版的责任蒙版，标记要保护的区域。");
        let previous_mode = self.use_hsl;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.use_hsl, false, "暖色压低");
            ui.selectable_value(&mut self.use_hsl, true, "色相 / 饱和度 / 明度");
        });
        if self.use_hsl {
            ui.small("蒙版内所有颜色都会调整。精修道具时注意避开手指、标志与反光。");
        } else {
            ui.colored_label(Color32::YELLOW, "相近颜色的皮肤和金饰也可能受影响，请检查蒙版边界。");
        }
        let masks = current_scope_masks(status, &self.base);
        let before = self.selective_mask.clone();
        let picker = egui::ComboBox::from_id_salt("selective-color-mask")
            .selected_text(if before.is_empty() {
                "选择已保存的责任蒙版"
            } else {
                &before
            })
            .width(430.0)
            .show_ui(ui, |ui| {
                for (id, job) in &masks {
                    let option = ui.selectable_value(
                        &mut self.selective_mask,
                        id.clone(),
                        format!("{id} · 任务 {job}"),
                    );
                    self.controls[format!("selective_mask_option_{id}_rect")] = rect(option.rect);
                }
            });
        self.controls["selective_mask_rect"] = rect(picker.response.rect);
        let mut changed = before != self.selective_mask || previous_mode != self.use_hsl;
        if masks.is_empty() {
            ui.small("当前母版没有已保存的责任蒙版。");
        }
        if !before.is_empty() && !masks.iter().any(|(id, _)| id == &before) {
            ui.colored_label(Color32::LIGHT_RED, "所选蒙版不属于当前母版，请重新选择。");
        }
        if self.use_hsl {
            for (i, label) in ["色相 °", "饱和度", "明度"].iter().enumerate() {
                let limit = if i == 0 { 180. } else { 100. };
                let b = ui.add(egui::Slider::new(&mut self.hsl[i], -limit..=limit).text(*label));
                self.controls[format!("selective_hsl_{i}_rect")] = rect(b.rect);
                changed |= b.changed();
            }
            if ui.button("归零").clicked() {
                self.hsl = [0.; 3];
                changed = true;
            }
        } else {
            let b = ui.add(egui::Slider::new(&mut self.selective_strength, 0.0..=1.0).text("暖色压低强度"));
            self.controls["selective_strength_rect"] = rect(b.rect);
            changed |= b.changed();
        }
        let b = ui.add(
            egui::DragValue::new(&mut self.selective_feather)
                .range(0.0..=256.0)
                .prefix("蒙版内侧羽化 ")
                .suffix(" px"),
        );
        self.controls["selective_feather_rect"] = rect(b.rect);
        changed |= b.changed();
        if changed {
            self.invalidate_pixels();
        }
        let b = ui.add_enabled(
            masks.iter().any(|(id, _)| id == &self.selective_mask),
            egui::Button::new("预览并暂存蒙版内调色"),
        );
        self.controls["selective_preview_rect"] = rect(b.rect);
        if b.clicked() {
            match self.selective_color_request(status) {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        ui.small("仅生成可回退的暂存版，不自动采用；请比较原图、完整画面和原尺寸局部。");
    }
    fn alignment_ui(
        &mut self,
        ui: &mut egui::Ui,
        status: &Value,
        selected_version: &str,
        request: &mut Option<Value>,
    ) {
        ui.strong("用保留锚点校准候选，检查实际回贴边界");
        ui.small("source 是原图原尺寸坐标；candidate 是候选文件实际像素坐标。至少3个非共线保留锚点；美型允许变化点标 authorized_change。");
        if !self.repair_alignment_job.is_empty() {
            ui.small(format!(
                "当前返修任务 {} · 保护蒙版 {}",
                self.repair_alignment_job, self.repair_alignment_mask
            ));
            if ui.button("退出返修范围，检查普通候选").clicked() {
                self.repair_alignment_job.clear();
                self.repair_alignment_mask.clear();
                self.candidate.clear();
                self.invalidate_alignment();
            }
        }
        let old = self.candidate.clone();
        candidate_picker(
            ui,
            status,
            &mut self.candidate,
            (!self.repair_alignment_job.is_empty()).then_some(self.repair_alignment_job.as_str()),
            &mut self.controls,
            "registration",
        );
        let b = ui.add(
            egui::TextEdit::multiline(&mut self.anchors)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .desired_rows(5),
        );
        self.controls["anchors_rect"] = rect(b.rect);
        let mut changed = b.changed() || old != self.candidate;
        ui.label("细节检查区（preserve 检查细节，authorized_change 允许设计变化）");
        let b = ui.add(
            egui::TextEdit::multiline(&mut self.regions)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .desired_rows(4),
        );
        self.controls["regions_rect"] = rect(b.rect);
        changed |= b.changed();
        if changed {
            self.invalidate_alignment();
        }
        ui.horizontal_wrapped(|ui| {
            let b = ui.button("计算受限对齐建议");
            self.controls["suggest_rect"] = rect(b.rect);
            if b.clicked() {
                match self.suggest_request() {
                    Ok(q) => *request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
            let b = ui.button("读取对齐记录");
            self.controls["registration_state_rect"] = rect(b.rect);
            if b.clicked() {
                *request = Some(self.request("registration_state"));
            }
        });
        if let Some((_, texture)) = self.assets.get("registration-overlay") {
            let fit = (ui.available_width() / texture.size_vec2().x)
                .min(420.0 / texture.size_vec2().y)
                .min(1.0);
            let b = ui.add(
                egui::Image::from_texture(texture).fit_to_exact_size(texture.size_vec2() * fit),
            );
            self.controls["registration_overlay_rect"] = rect(b.rect);
        }
        if !self.registration.is_null() {
            ui.monospace(format!(
                "对齐 {}　适用 {}\n变换 {}\n拟合 {}",
                s(&self.registration, "id"),
                self.registration["applicable"],
                self.registration["transform"],
                self.registration["fit"]
            ));
            for reason in self
                .registration
                .get("reasons")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                ui.label(reason.as_str().unwrap_or(""));
            }
        }
        ui.horizontal(|ui| {
            ui.label("羽化 px");
            let a = ui.add(egui::DragValue::new(&mut self.feather).range(0.0..=256.0));
            let b = ui.add(egui::Slider::new(&mut self.opacity, 0.0..=1.0).text("采用强度"));
            if a.changed() || b.changed() {
                self.invalidate_pixels();
            }
        });
        let b = ui.add_enabled(
            self.registration["applicable"] == true,
            egui::Button::new("按建议对齐并暂存"),
        );
        self.controls["registration_preview_rect"] = rect(b.rect);
        if b.clicked() {
            match self.registration_request() {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        let b = ui.button("检查当前所选版接缝与细节");
        self.controls["preflight_rect"] = rect(b.rect);
        if b.clicked() {
            let version = status
                .get("versions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|v| s(v, "id") == selected_version)
                .cloned()
                .unwrap_or(Value::Null);
            match self.preflight_request(&version) {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        ui.small("风险是检查线索；不把合理美型差异直接判为失败。对齐和融合均先暂存。");
    }
    fn strategy_ui(&mut self, ui: &mut egui::Ui, status: &Value, request: &mut Option<Value>) {
        ui.strong("失败原因决定下一步，减少同路重复尝试");
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("当前版已有问题");
            let picker = egui::ComboBox::from_id_salt("harmony-failed-issue")
                .selected_text(if self.issue.is_empty() {
                    "选择实际评审问题"
                } else {
                    &self.issue
                })
                .show_ui(ui, |ui| {
                    for issue in status
                        .get("quality_issues")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|i| {
                            s(i, "version_id") == self.base
                                && s(i, "state") == "open"
                                && !s(i, "treatment_objective").is_empty()
                        })
                    {
                        let id = s(issue, "id");
                        let b = ui.selectable_label(
                            self.issue == id,
                            format!("{} · {}", s(issue, "label"), id),
                        );
                        self.controls[format!("issue_option_{id}_rect")] = rect(b.rect);
                        if b.clicked() {
                            self.issue = id.into();
                            self.failed_version = s(issue, "version_id").into();
                            self.objective = s(issue, "treatment_objective").into();
                            self.comparison = if !s(issue, "treatment_comparison").is_empty() {
                                s(issue, "treatment_comparison").into()
                            } else {
                                status
                                    .get("treatment_comparisons")
                                    .and_then(Value::as_array)
                                    .into_iter()
                                    .flatten()
                                    .rev()
                                    .find(|c| {
                                        s(c, "treatment_id") == s(issue, "treatment_id")
                                            && c.get("version_ids")
                                                .and_then(Value::as_array)
                                                .is_some_and(|ids| {
                                                    ids.iter().any(|v| {
                                                        v.as_str() == Some(&self.failed_version)
                                                    })
                                                })
                                    })
                                    .map(|c| s(c, "id").to_string())
                                    .unwrap_or_default()
                            };
                            changed = true;
                        }
                    }
                });
            self.controls["issue_picker_rect"] = rect(picker.response.rect);
            let b = ui.button("读取返修记录");
            self.controls["strategy_state_rect"] = rect(b.rect);
            if b.clicked() {
                *request = Some(self.request("repair_strategy_state"));
            }
        });
        for (key, label, value) in [
            ("comparison", "失败评审编号", &mut self.comparison),
            ("failed_version", "失败版本编号", &mut self.failed_version),
            ("objective", "目标编号", &mut self.objective),
            ("issue", "具体问题编号", &mut self.issue),
        ] {
            ui.horizontal(|ui| {
                ui.label(label);
                let b = ui.text_edit_singleline(value);
                self.controls[format!("{key}_rect")] = rect(b.rect);
                changed |= b.changed();
            });
        }
        let old = self.reason.clone();
        let b = egui::ComboBox::from_id_salt("harmony-reason")
            .selected_text(reason_label(&self.reason))
            .show_ui(ui, |ui| {
                for id in [
                    "insufficient_benefit",
                    "alignment",
                    "seam",
                    "structure",
                    "detail_loss",
                ] {
                    let b = ui.selectable_value(&mut self.reason, id.into(), reason_label(id));
                    self.controls[format!("reason_{id}_rect")] = rect(b.rect);
                }
            });
        self.controls["reason_rect"] = rect(b.response.rect);
        changed |= old != self.reason;
        if changed {
            self.invalidate_strategy();
        }
        let b = ui.button("按实际问题读取返修方法");
        self.controls["strategy_options_rect"] = rect(b.rect);
        if b.clicked() {
            match self.strategy_request("repair_strategy_options") {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        let strategies = self
            .options
            .get("strategies")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if self
            .options
            .pointer("/stop/source_revisit_recommended")
            .and_then(Value::as_bool)
            == Some(true)
            || self
                .options
                .pointer("/stop/blocked")
                .and_then(Value::as_bool)
                == Some(true)
        {
            ui.colored_label(Color32::YELLOW, s(&self.options["stop"], "reason"));
        }
        let old = self.choice.clone();
        for strategy in &strategies {
            let b = ui
                .add_enabled_ui(strategy["blocked"] != true, |ui| {
                    ui.selectable_value(
                        &mut self.choice,
                        s(strategy, "id").into(),
                        s(strategy, "label"),
                    )
                })
                .inner;
            self.controls[format!("strategy_option_{}_rect", s(strategy, "id"))] = rect(b.rect);
            if strategy["blocked"] == true {
                ui.small("本方法连续两轮未改善，请回查稳定源并更换方法。");
            }
            if self.choice == s(strategy, "id") {
                ui.label(s(strategy, "guidance"));
            }
        }
        if old != self.choice {
            self.strategy = Value::Null;
            self.invalidate_pixels();
        }
        let b = ui.add_enabled(
            !self.choice.is_empty(),
            egui::Button::new("准备选定返修方法"),
        );
        self.controls["strategy_prepare_rect"] = rect(b.rect);
        if b.clicked() {
            match self.strategy_request("repair_strategy_prepare") {
                Ok(q) => *request = Some(q),
                Err(e) => self.aborted(&e),
            }
        }
        if !s(&self.strategy, "id").is_empty() {
            ui.label(format!(
                "本轮 {} · {}",
                s(&self.strategy, "id"),
                s(&self.strategy, "method")
            ));
            ui.collapsing("本轮约束与生成提示", |ui| {
                ui.label(s(&self.strategy, "prompt"));
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("放弃本轮原因");
                let b = ui.text_edit_singleline(&mut self.cancel_reason);
                self.controls["strategy_cancel_reason_rect"] = rect(b.rect);
                let b = ui.add_enabled(!self.strategy_finished, egui::Button::new("放弃待评轮次"));
                self.controls["strategy_cancel_rect"] = rect(b.rect);
                if b.clicked() {
                    match self.strategy_bound_request("repair_strategy_cancel") {
                        Ok(q) => *request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
            });
            if s(&self.strategy, "method") == "native_light" {
                if tones_ui(
                    ui,
                    &mut self.strategy_parameters,
                    "返修增量",
                    &mut self.controls,
                ) {
                    self.invalidate_pixels();
                }
                let b = ui.button("暂存本轮补光返修");
                self.controls["strategy_preview_rect"] = rect(b.rect);
                if b.clicked() {
                    match self.strategy_bound_request("repair_strategy_preview") {
                        Ok(q) => *request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
            } else if s(&self.strategy, "method") == "registration" {
                ui.label("本轮先使用对齐与接缝预检页，显式指定保留锚点；不把未配准候选直接回贴。");
                if ui.button("打开锚点对齐").clicked()
                    && let Err(e) = self.start_strategy_alignment()
                {
                    self.aborted(&e);
                }
            } else {
                ui.small("生成路线沿用模型与任务页的显式提交；完成后只选择本轮job候选。");
                if ui.button("打开模型与任务").clicked() {
                    self.navigate = Some("models".into());
                }
                let previous_candidate = self.strategy_candidate.clone();
                candidate_picker(
                    ui,
                    status,
                    &mut self.strategy_candidate,
                    Some(s(&self.strategy, "job_id")),
                    &mut self.controls,
                    "strategy",
                );
                let mut blend_changed = previous_candidate != self.strategy_candidate;
                ui.horizontal(|ui| {
                    ui.label("本轮羽化 px");
                    let a = ui.add(egui::DragValue::new(&mut self.feather).range(0.0..=256.0));
                    let b = ui
                        .add(egui::Slider::new(&mut self.opacity, 0.0..=1.0).text("本轮采用强度"));
                    self.controls["strategy_feather_rect"] = rect(a.rect);
                    self.controls["strategy_opacity_rect"] = rect(b.rect);
                    blend_changed |= a.changed() || b.changed();
                });
                if blend_changed {
                    self.invalidate_pixels();
                    self.result_comparison.clear();
                }
                let b = ui.button("按返修保护范围暂存候选");
                self.controls["strategy_stage_rect"] = rect(b.rect);
                if b.clicked() {
                    match self.strategy_bound_request("repair_strategy_stage") {
                        Ok(q) => *request = Some(q),
                        Err(e) => self.aborted(&e),
                    }
                }
            }
            let b = ui.add_enabled(
                !self.staged_version.is_empty(),
                egui::Button::new("准备本轮双基线复核"),
            );
            self.controls["strategy_recheck_rect"] = rect(b.rect);
            if b.clicked() {
                let mut q = self.request("treatment_recheck");
                q["comparison_id"] = self.strategy["comparison_id"].clone();
                q["version_id"] = json!(self.staged_version);
                q["objective_id"] = self.strategy["objective_id"].clone();
                q["issue_id"] = self.strategy["issue_id"].clone();
                *request = Some(q);
            }
            ui.horizontal(|ui| {
                ui.label("暂存版实际复核编号");
                let b = ui.text_edit_singleline(&mut self.result_comparison);
                self.controls["result_comparison_rect"] = rect(b.rect);
            });
            let b = ui.button("从实际复核登记本轮结果");
            self.controls["strategy_record_rect"] = rect(b.rect);
            if b.clicked() {
                match self.strategy_bound_request("repair_strategy_record") {
                    Ok(q) => *request = Some(q),
                    Err(e) => self.aborted(&e),
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("问题定位与返修记录").clicked() {
                self.navigate = Some("quality".into());
            }
            if ui.button("完整目标评审与看图").clicked() {
                self.navigate = Some("treatment".into());
            }
        });
        ui.small("只读取已记录的真实复核结果。连续无改善时停止同路重试，回查稳定源或换方法。");
    }
    fn full_comparison_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("联动与修复 · 全图叠图");
            let b = ui.button("返回调整与风险区");
            self.controls["editor_rect"] = rect(b.rect);
            if b.clicked() {
                self.full_view = false;
                self.scroll_top = true;
            }
            let toggle=ui.button(if self.full_blend>0.5 {"查看本步输入"} else {"查看暂存结果"});
            self.controls["compare_toggle_rect"]=rect(toggle.rect);
            if toggle.clicked() {self.full_blend=if self.full_blend>0.5 {0.0} else {1.0};}
            ui.add(egui::Slider::new(&mut self.full_blend, 0.0..=1.0).text("结果不透明度"));
            let review = ui.button("独立验收与采用");
            self.controls["review_handoff_rect"] = rect(review.rect);
            if review.clicked() {
                if self.is_comparison() && !self.project.is_empty() && !self.base.is_empty()
                    && !self.preview_version.is_empty() && self.preview_version != self.base {
                    self.review_handoff = Some(ReviewHandoff { project: self.project.clone(), base: self.base.clone(), candidate: self.preview_version.clone() });
                    self.navigate = Some("review".into());
                } else {
                    self.clear_review_handoff();
                    self.message = "当前对照来源不可核验，请刷新项目后重新打开对照。".into();
                    self.error = true;
                }
            }
        });
        if self.error && !self.message.is_empty() {
            ui.colored_label(Color32::LIGHT_RED, &self.message);
        }
        ui.small(format!(
            "参照当前底图 {} · 暂存 {} · 全图限高720物理像素",
            self.base, self.preview_version
        ));
        ui.small("处理前是本步输入，不一定是相机原片；按钮在同一画布切换处理前后。滑杆可查看叠图。");
        let (Some(a), Some(b)) = (&self.full_before, &self.full_after) else {
            ui.label("正在准备完整对照，请稍候。");
            return;
        };
        let dpi = ui.ctx().pixels_per_point().max(0.5);
        let fit = (720.0 / dpi / b.size_vec2().y)
            .min(ui.available_width() / b.size_vec2().x)
            .min(1.0);
        let (r, _) = ui.allocate_exact_size(b.size_vec2() * fit, egui::Sense::hover());
        self.controls["comparison_rect"] = rect(r);
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter().image(a.id(), r, uv, Color32::WHITE);
        ui.painter().image(
            b.id(),
            r,
            uv,
            Color32::WHITE.gamma_multiply(self.full_blend),
        );
        ui.small("完整看脸身与背景协调；返回后逐处检查原尺寸风险。尚未采用为母版。");
    }
    fn preflight_ui(&mut self, ui: &mut egui::Ui) {
        ui.strong("原尺寸风险与细节");
        let risks = self
            .preflight
            .get("risks")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if risks.is_empty() {
            ui.label("未发现自动风险线索；仍需查看妆造、连接和全图协调。");
        }
        for risk in &risks {
            let note = if s(risk, "label").is_empty() {
                s(risk, "reason")
            } else {
                s(risk, "label")
            };
            ui.label(format!("{} · {}", s(risk, "kind"), note));
        }
        let crops = self
            .preflight
            .get("crops")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if crops.is_empty() {
            return;
        }
        self.crop_index = self.crop_index.min(crops.len().saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            for (index, crop) in crops.iter().enumerate() {
                let b = ui.selectable_value(&mut self.crop_index, index, s(crop, "label"));
                self.controls[format!("crop_{index}_rect")] = rect(b.rect);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let b = ui.checkbox(&mut self.crop_overlay, "局部叠图");
            self.controls["crop_overlay_rect"] = rect(b.rect);
            let b = ui.checkbox(&mut self.crop_native, "原尺寸1:1");
            self.controls["crop_native_rect"] = rect(b.rect);
            if self.crop_overlay {
                ui.add(egui::Slider::new(&mut self.crop_blend, 0.0..=1.0).text("结果不透明度"));
            }
        });
        let keys = [
            format!("crop-{}-before", self.crop_index),
            format!("crop-{}-after", self.crop_index),
        ];
        let Some((_, a)) = self.assets.get(&keys[0]) else {
            return;
        };
        let Some((_, b)) = self.assets.get(&keys[1]) else {
            return;
        };
        let max_h = (720.0 / ui.ctx().pixels_per_point()).min(600.0);
        let crop_view = egui::ScrollArea::both()
            .id_salt("harmony-crop-pan")
            .max_height(max_h)
            // A nested scroller otherwise collapses to its default 64-point
            // minimum below the controls, leaving only a sliver of detail.
            // Reserve actual inspection space while keeping native 1:1 pixels;
            // the outer editor can still scroll on smaller screens.
            .min_scrolled_height((360.0 / ui.ctx().pixels_per_point()).min(max_h))
            .show(ui, |ui| {
                let fit = if self.crop_native {
                    1.0 / ui.ctx().pixels_per_point()
                } else {
                    ((ui.available_width() - 12.0)
                        / if self.crop_overlay {
                            b.size_vec2().x
                        } else {
                            b.size_vec2().x * 2.0
                        })
                    .min(max_h / b.size_vec2().y)
                    .min(1.0)
                };
                if self.crop_overlay {
                    let (r, _) = ui.allocate_exact_size(b.size_vec2() * fit, egui::Sense::hover());
                    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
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
                        for (label, t) in [("参照", a), ("结果", b)] {
                            ui.vertical(|ui| {
                                ui.label(label);
                                let r = ui.add(
                                    egui::Image::from_texture(t)
                                        .fit_to_exact_size(t.size_vec2() * fit),
                                );
                                self.controls[format!("crop_{label}_image_rect")] = rect(r.rect);
                            });
                        }
                    });
                }
            });
        self.controls["crop_scroll_rect"] = rect(crop_view.inner_rect);
        self.controls["crop_viewport_rect"] = rect(crop_view.inner_rect.intersect(ui.clip_rect()));
    }
}

fn zero_tones() -> Value {
    json!({"exposure":0.0,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0})
}
pub(crate) fn check_tones(v: &Value) -> Result<(), String> {
    let o = v.as_object().ok_or("参数必须是对象")?;
    for (key, value) in o {
        let Some((_, _, lo, hi)) = TONES.iter().find(|(k, _, _, _)| *k == key) else {
            return Err("参数含未知字段".into());
        };
        let n = value
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or("参数必须是有限数字")?;
        if n < *lo || n > *hi {
            return Err("参数超出允许范围".into());
        }
    }
    Ok(())
}
fn tones_ui(ui: &mut egui::Ui, v: &mut Value, prefix: &str, controls: &mut Value) -> bool {
    let mut changed = false;
    for (key, label, lo, hi) in TONES {
        let mut n = v.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let b = ui.add(egui::Slider::new(&mut n, lo..=hi).text(format!("{prefix} {label}")));
        controls[format!("{prefix}_{key}_rect")] = rect(b.rect);
        if b.changed() {
            v[key] = json!(n);
            changed = true;
        }
    }
    changed
}

const ZONE_ROLES: [(&str, &str); 7] = [
    ("face", "脸部"),
    ("neck", "颈肩"),
    ("skin", "皮肤"),
    ("hand", "手部"),
    ("cloth", "服装"),
    ("background", "背景"),
    ("other", "其他 / 手办材质"),
];

fn editable_zones(text: &str) -> Result<Vec<Value>, String> {
    // Decode with the same strict schema as the request, but defer validity
    // checks until preview so users can temporarily clear an editable field.
    let _: Vec<Zone> = parse_json(text)?;
    parse_json(text)
}

fn append_empty_zone(zones: &mut Vec<Value>) -> bool {
    if zones.len() >= 12 {
        return false;
    }
    let ids = zones
        .iter()
        .filter_map(|z| z.get("id").and_then(Value::as_str))
        .collect::<BTreeSet<_>>();
    let Some(id) = (1..=13)
        .map(|n| format!("zone-{n}"))
        .find(|id| !ids.contains(id.as_str()))
    else {
        return false;
    };
    zones.push(json!({"id":id,"role":"other","rect":[0,0,1,1],
        "shape":"ellipse","feather":48.0,"color_preservation":0.9,"parameters":{}}));
    true
}

// List filtering is only a usability aid. Immutable records, masks and source
// hashes are rechecked by the core when a preview is actually requested.
fn current_scope(status: &Value, base: &str) -> Option<(String, Option<String>)> {
    let versions = status.get("versions")?.as_array()?;
    let mut lineage = BTreeSet::new();
    let mut id = base.to_owned();
    while !id.is_empty() {
        if !lineage.insert(id.clone()) { return None; }
        let version = versions.iter().find(|v| s(v, "id") == id)?;
        id = s(version, "parent_id").to_owned();
    }
    let plan = status.get("plans")?.as_array()?.iter().rev()
        .find(|p| s(p, "state") == "confirmed" && lineage.contains(s(p, "base_version")))?;
    let plan_id = s(plan, "id");
    if plan_id.is_empty() { return None; }
    let applicable: Vec<&Value> = status.get("treatments").and_then(Value::as_array)
        .into_iter().flatten().filter(|t| lineage.contains(s(t, "source_version"))).collect();
    let confirmed = |t: &Value| !s(t, "content_sha256").is_empty() && status.get("treatment_confirmations").and_then(Value::as_array)
        .into_iter().flatten().any(|c| s(c, "treatment_id") == s(t, "id")
            && s(c, "treatment_sha256") == s(t, "content_sha256") && !s(t, "id").is_empty());
    if applicable.last().is_some_and(|t| !confirmed(t)) { return None; }
    let active = applicable.iter().rev().find(|t| s(t, "plan_id") == plan_id).copied();
    if active.is_some_and(|t| !confirmed(t)) { return None; }
    Some((plan_id.to_owned(), active.map(|t| s(t, "id").to_owned())))
}

fn current_scope_masks(status: &Value, base: &str) -> Vec<(String, String)> {
    let Some((plan_id, treatment_id)) = current_scope(status, base) else { return vec![]; };
    let jobs = status.get("jobs").and_then(Value::as_array).cloned().unwrap_or_default();
    status.get("quality_masks").and_then(Value::as_array).into_iter().flatten()
        .filter(|mask| {
            if s(mask,"base_version") != base || s(mask,"id").is_empty() { return false; }
            let Some(job) = jobs.iter().find(|job| s(job,"id") == s(mask,"job_id")) else { return false; };
            if s(job,"base_version") != base || s(job,"plan_id") != plan_id { return false; }
            if let Some(binding) = job.get("treatment_protection") {
                if !binding.is_object() || s(binding,"plan_id") != plan_id { return false; }
                match (binding.get("treatment_id"), treatment_id.as_deref()) {
                    (Some(Value::Null), None) => {},
                    (Some(Value::String(actual)), Some(expected)) if actual == expected => {},
                    _ => return false,
                }
            }
            true // Legacy jobs without structured bindings are still supported.
        })
        .map(|mask| (s(mask,"id").to_owned(),s(mask,"job_id").to_owned())).collect()
}

fn current_treatment_zone_masks(status: &Value, base: &str, treatment: &Value) -> Vec<(String, String)> {
    if treatment["confirmed"] != true || s(treatment,"source_version") != base { return vec![]; }
    let Some((plan, active)) = current_scope(status,base) else { return vec![]; };
    let Some(active) = active else { return vec![]; };
    if active != s(treatment,"id") || plan != s(treatment,"plan_id") { return vec![]; }
    let jobs = status.get("jobs").and_then(Value::as_array).cloned().unwrap_or_default();
    current_scope_masks(status,base).into_iter().filter(|(_,job_id)| {
        jobs.iter().find(|job| s(job,"id") == *job_id)
            .and_then(|job| job.get("treatment_protection"))
            .is_some_and(|binding| s(binding,"treatment_id") == active)
    }).collect()
}

fn zones_editor_ui(
    ui: &mut egui::Ui,
    text: &mut String,
    dimensions: [u32; 2],
    status: &Value,
    base: &str,
    treatment: &Value,
    controls: &mut Value,
) -> bool {
    let Ok(mut zones) = editable_zones(text) else {
        ui.colored_label(
            Color32::LIGHT_RED,
            "分区数据暂时无法显示。请在下方高级 JSON 中修正格式，原数据不会被清空。",
        );
        return false;
    };
    let masks = current_treatment_zone_masks(status, base, treatment);
    let mut changed = false;
    let add = ui.add_enabled(
        zones.len() < 12 && dimensions[0] > 0 && dimensions[1] > 0,
        egui::Button::new("新增光色分区"),
    );
    controls["zone_add_rect"] = rect(add.rect);
    if add.clicked() && append_empty_zone(&mut zones) {
        changed = true;
    }
    ui.small("新增分区从左上角 1×1 像素开始，请按本张照片设置范围；不会自动识别主体。");
    let mut remove = None;
    for (index, zone) in zones.iter_mut().enumerate() {
        ui.push_id(("harmony-zone", index), |ui| {
            let title = format!("分区 {} · {}", index + 1, s(zone, "id"));
            egui::CollapsingHeader::new(title).default_open(true).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label("编号（字母、数字、-、_）");
                    let mut id = s(zone, "id").to_owned();
                    let b = ui.text_edit_singleline(&mut id);
                    controls[format!("zone_{index}_id_rect")] = rect(b.rect);
                    if b.changed() { zone["id"] = json!(id); changed = true; }
                    let b = ui.small_button("删除此分区");
                    controls[format!("zone_{index}_remove_rect")] = rect(b.rect);
                    if b.clicked() { remove = Some(index); }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("类别");
                    let mut role = s(zone, "role").to_owned();
                    let label = ZONE_ROLES.iter().find(|(key, _)| *key == role)
                        .map(|(_, label)| *label).unwrap_or("请选择类别");
                    let box_response = egui::ComboBox::from_id_salt("role").selected_text(label).show_ui(ui, |ui| {
                        for (key, label) in ZONE_ROLES { if ui.selectable_value(&mut role, key.to_owned(), label).changed() {
                            zone["role"] = json!(role); changed = true;
                        }}
                    });
                    controls[format!("zone_{index}_role_rect")] = rect(box_response.response.rect);
                    let mut shape = zone.get("shape").and_then(Value::as_str).unwrap_or("ellipse").to_owned();
                    ui.label("形状");
                    let shape_response = egui::ComboBox::from_id_salt("shape")
                        .selected_text(if shape == "rect" { "矩形" } else { "椭圆" }).show_ui(ui, |ui| {
                            for (key, label) in [("ellipse", "椭圆"), ("rect", "矩形")] {
                                if ui.selectable_value(&mut shape, key.to_owned(), label).changed() {
                                    zone["shape"] = json!(shape); changed = true;
                                }
                            }
                        });
                    controls[format!("zone_{index}_shape_rect")] = rect(shape_response.response.rect);
                });
                let mut bounds: [i32; 4] = serde_json::from_value(zone["rect"].clone()).unwrap_or([0,0,1,1]);
                ui.horizontal_wrapped(|ui| {
                    for (part, label) in ["左 x", "上 y", "宽", "高"].into_iter().enumerate() {
                        let range = if part < 2 { 0..=i32::MAX } else { 1..=i32::MAX };
                        let b = ui.add(egui::DragValue::new(&mut bounds[part]).range(range).prefix(format!("{label} ")));
                        controls[format!("zone_{index}_rect_{part}_rect")] = rect(b.rect);
                        if b.changed() { changed = true; zone["rect"] = json!(bounds); }
                    }
                });
                if !valid_rect(bounds, dimensions) {
                    ui.colored_label(Color32::LIGHT_RED, "范围超出画布，请调整后预览。");
                }
                ui.horizontal_wrapped(|ui| {
                    let mut feather = zone.get("feather").and_then(Value::as_f64).unwrap_or(48.0);
                    let b = ui.add(egui::DragValue::new(&mut feather).range(0.0..=512.0).prefix("区域内侧羽化 ").suffix(" px"));
                    controls[format!("zone_{index}_feather_rect")] = rect(b.rect);
                    if b.changed() { zone["feather"] = json!(feather); changed = true; }
                    let mut preserve = zone.get("color_preservation").and_then(Value::as_f64).unwrap_or(0.9);
                    let b = ui.add(egui::Slider::new(&mut preserve,0.0..=1.0).text("保色度"));
                    controls[format!("zone_{index}_preserve_rect")] = rect(b.rect);
                    if b.changed() { zone["color_preservation"] = json!(preserve); changed = true; }
                });
                let selected = zone.get("mask_id").and_then(Value::as_str).unwrap_or("").to_owned();
                let mut next_mask = selected.clone();
                let b = egui::ComboBox::from_id_salt("responsibility-mask")
                    .selected_text(if selected.is_empty() { "不使用分区蒙版" } else { &selected })
                    .width(380.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut next_mask, String::new(), "不使用分区蒙版");
                        for (id, job) in &masks {
                            let option = ui.selectable_value(&mut next_mask, id.clone(), format!("{id} · 任务 {job}"));
                            controls[format!("zone_{index}_mask_option_{id}_rect")] = rect(option.rect);
                        }
                    });
                controls[format!("zone_{index}_mask_rect")] = rect(b.response.rect);
                if next_mask != selected {
                    if next_mask.is_empty() {
                        if let Some(o) = zone.as_object_mut() { o.remove("mask_id"); o.remove("mask_feather"); }
                    } else { zone["mask_id"] = json!(next_mask); }
                    changed = true;
                }
                if !selected.is_empty() && !masks.iter().any(|(id,_)| id == &selected) {
                    ui.colored_label(Color32::LIGHT_RED, "蒙版不属于当前确认方案或母版；请重新保存或选择当前方案的蒙版。");
                }
                if !zone.get("mask_id").and_then(Value::as_str).unwrap_or("").is_empty() {
                    let mut mf = zone.get("mask_feather").and_then(Value::as_f64).unwrap_or(0.0);
                    let b = ui.add(egui::DragValue::new(&mut mf).range(0.0..=256.0).prefix("蒙版内侧羽化 ").suffix(" px"));
                    controls[format!("zone_{index}_mask_feather_rect")] = rect(b.rect);
                    if b.changed() { zone["mask_feather"] = json!(mf); changed = true; }
                    ui.small("只在蒙版内部羽化；此分区不影响蒙版外和硬保护区。全局参数或其他分区仍可影响蒙版外。");
                }
                let mut params = zone.get("parameters").cloned().unwrap_or_else(|| json!({}));
                if tones_ui(ui, &mut params, &format!("分区{}", index+1), controls) {
                    zone["parameters"] = params; changed = true;
                }
            });
        });
    }
    if let Some(index) = remove {
        zones.remove(index);
        changed = true;
    }
    if changed {
        if let Ok(serialized) = serde_json::to_string(&zones) {
            *text = serialized;
        } else {
            ui.colored_label(Color32::LIGHT_RED, "分区数据无法保存，本轮修改未生效。");
            return false;
        }
    }
    changed
}
fn valid_rect(rect: [i32; 4], dimensions: [u32; 2]) -> bool {
    rect[0] >= 0
        && rect[1] >= 0
        && rect[2] > 0
        && rect[3] > 0
        && i64::from(rect[0]) + i64::from(rect[2]) <= i64::from(dimensions[0])
        && i64::from(rect[1]) + i64::from(rect[3]) <= i64::from(dimensions[1])
}
fn parse_json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    if text.len() > 128 * 1024 {
        return Err("结构化输入过大".into());
    }
    serde_json::from_str(text).map_err(|e| format!("结构化输入有误：{e}"))
}
fn validate_zones(text: &str, dimensions: [u32; 2]) -> Result<Value, String> {
    let zones: Vec<Zone> = parse_json(text)?;
    let values: Value = parse_json(text)?;
    if zones.len() > 12 {
        return Err("最多12个分区".into());
    }
    let mut ids = BTreeSet::new();
    for z in zones {
        if z.id.is_empty()
            || z.id.len() > 64
            || !z.id.as_bytes()[0].is_ascii_alphanumeric()
            || !z
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || !ids.insert(z.id)
            || !ZONE_ROLES.iter().any(|(role, _)| *role == z.role)
            || !valid_rect(z.rect, dimensions)
        {
            return Err("分区编号、角色或原图区域无效".into());
        }
        check_tones(&json!(z.parameters))?;
        if z.feather
            .is_some_and(|n| !n.is_finite() || !(0.0..=512.0).contains(&n))
            || z.color_preservation
                .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
            || z.shape
                .is_some_and(|s| !matches!(s.as_str(), "ellipse" | "rect"))
            || z.mask_id.as_ref().is_some_and(|id| id.trim().is_empty())
            || z.mask_feather.is_some_and(|n| {
                !n.is_finite() || !(0.0..=256.0).contains(&n) || z.mask_id.is_none()
            })
        {
            return Err("分区羽化、保色度或形状无效".into());
        }
    }
    // serde Option accepts explicit null, whereas the core requires an omitted
    // field or a nonempty string, and a finite number when feather is present.
    for z in values.as_array().ok_or("分区必须是数组")? {
        // Core defaults apply only when a field is omitted; explicit null is
        // invalid even though serde Option<T> deserializes it as None.
        if ["feather", "shape", "color_preservation"].iter().any(|key| z.get(key).is_some_and(Value::is_null)) {
            return Err("分区羽化、保色度或形状不能为 null；可省略以使用默认值".into());
        }
        if z.get("mask_id").is_some_and(|v| !v.is_string())
            || z.get("mask_feather").is_some_and(|v| !v.is_number())
        {
            return Err("分区蒙版和蒙版羽化格式无效".into());
        }
    }
    Ok(values)
}
fn material_example(dimensions: [u32; 2]) -> String {
    let [w, h] = dimensions;
    json!([{"id":"material-example","role":"other",
        "rect":[w/4,h/4,(w/8).max(1),(h/8).max(1)],"shape":"ellipse","feather":8,
        "color_preservation":0.85,"texture_preservation":0.5,"texture_radius":2.0}])
    .to_string()
}
fn validate_material_zones(text: &str, dimensions: [u32; 2]) -> Result<Value, String> {
    let zones: Vec<MaterialZone> = parse_json(text)?;
    if zones.len() > 12 {
        return Err("最多12个妆材保护区".into());
    }
    let mut ids = BTreeSet::new();
    for z in zones {
        if z.id.is_empty()
            || z.id.len() > 64
            || !z.id.as_bytes()[0].is_ascii_alphanumeric()
            || !z
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            || !ids.insert(z.id)
            || !matches!(
                z.role.as_str(),
                "lips" | "eyes" | "skin" | "hair" | "lace" | "reflective_cloth" | "cloth" | "other"
            )
            || !valid_rect(z.rect, dimensions)
        {
            return Err("妆材编号、类别或原图坐标无效".into());
        }
        if z.feather
            .is_some_and(|n| !n.is_finite() || !(0.0..=512.0).contains(&n))
            || z.color_preservation
                .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
            || z.texture_preservation
                .is_some_and(|n| !n.is_finite() || !(0.0..=1.0).contains(&n))
            || z.texture_radius
                .is_some_and(|n| !n.is_finite() || !(0.5..=12.0).contains(&n))
            || z.shape
                .is_some_and(|s| !matches!(s.as_str(), "ellipse" | "rect"))
        {
            return Err("妆材软保护力度、纹理半径、羽化或形状无效".into());
        }
    }
    parse_json(text)
}
fn validate_anchors(text: &str) -> Result<Value, String> {
    let anchors: Vec<Anchor> = parse_json(text)?;
    if !(3..=32).contains(&anchors.len()) {
        return Err("需3至32个锚点".into());
    }
    let mut ids = BTreeSet::new();
    let mut preserve = 0;
    for a in anchors {
        if a.id.trim().is_empty()
            || !ids.insert(a.id)
            || !matches!(a.role.as_str(), "preserve" | "authorized_change")
            || a.source
                .iter()
                .chain(a.candidate.iter())
                .any(|n| !n.is_finite() || *n < 0.0)
        {
            return Err("锚点编号、角色或坐标无效".into());
        }
        if a.role == "preserve" {
            preserve += 1;
        }
    }
    if preserve < 3 {
        return Err("至少需要3个保留锚点".into());
    }
    parse_json(text)
}
fn validate_regions(text: &str, dimensions: [u32; 2]) -> Result<Value, String> {
    let regions: Vec<DetailRegion> = parse_json(text)?;
    if regions.len() > 16 {
        return Err("最多16个细节区域".into());
    }
    let mut ids = BTreeSet::new();
    for r in regions {
        if r.id.trim().is_empty()
            || r.label.trim().is_empty()
            || !ids.insert(r.id)
            || !valid_rect(r.rect, dimensions)
            || !matches!(r.role.as_str(), "preserve" | "authorized_change")
        {
            return Err("细节检查区域无效".into());
        }
    }
    parse_json(text)
}
fn candidate_picker(
    ui: &mut egui::Ui,
    status: &Value,
    selected: &mut String,
    job: Option<&str>,
    controls: &mut Value,
    prefix: &str,
) {
    let b = egui::ComboBox::from_id_salt(format!("harmony-{prefix}-candidate"))
        .selected_text(if selected.is_empty() {
            "选择任务候选"
        } else {
            selected.as_str()
        })
        .show_ui(ui, |ui| {
            for c in status
                .get("candidates")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|c| job.is_none_or(|j| !j.is_empty() && s(c, "job_id") == j))
            {
                let b = ui.selectable_value(selected, s(c, "id").into(), s(c, "id"));
                controls[format!("{prefix}_candidate_{}_rect", s(c, "id"))] = rect(b.rect);
            }
        });
    controls[format!("{prefix}_candidate_rect")] = rect(b.response.rect);
}
fn reason_label(reason: &str) -> &str {
    match reason {
        "alignment" => "错位或轴线不合",
        "seam" => "边缘接缝不自然",
        "structure" => "结构或连接不成立",
        "detail_loss" => "妆造或纹理缺失",
        _ => "目标改善不足",
    }
}
fn rect(r: egui::Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}
pub fn handles_response(op: &str) -> bool {
    super::connection_finish::handles_response(op)
        || matches!(
            op,
            "lighting_defaults"
                | "lighting_template_list"
                | "lighting_template_save"
                | "lighting_template_load"
                | "lighting_preview"
                | "selective_color_defaults"
                | "selective_color_preview"
                | "registration_suggest"
                | "registration_preview"
                | "registration_preflight"
                | "registration_state"
                | "repair_strategy_options"
                | "repair_strategy_prepare"
                | "repair_strategy_preview"
                | "repair_strategy_stage"
                | "repair_strategy_record"
                | "repair_strategy_state"
                | "repair_strategy_cancel"
        )
}
pub fn allowed_fields(op: &str) -> Option<&'static [&'static str]> {
    if let Some(fields) = super::connection_finish::allowed_fields(op) {
        return Some(fields);
    }
    Some(match op {
        "lighting_defaults" | "selective_color_defaults" | "registration_state" => &[],
        "selective_color_preview" => &["mask_id", "strength", "mode", "feather", "hue", "saturation", "lightness"],
        "lighting_preview" => &[
            "treatment_id",
            "global_parameters",
            "zones",
            "mask_id",
            "material_zones",
        ],
        "registration_suggest" => &["candidate_id", "anchors", "mask_id", "detail_regions"],
        "registration_preview" => &["registration_id", "feather", "opacity"],
        "registration_preflight" => &["version_id", "registration_id", "detail_regions"],
        "repair_strategy_state" => &[],
        "repair_strategy_options" => &[
            "comparison_id",
            "version_id",
            "objective_id",
            "issue_id",
            "reason",
        ],
        "repair_strategy_prepare" => &[
            "comparison_id",
            "version_id",
            "objective_id",
            "issue_id",
            "reason",
            "strategy_id",
            "padding",
            "target_size",
        ],
        "repair_strategy_preview" => &["strategy_id", "parameters"],
        "repair_strategy_stage" => &["strategy_id", "candidate_id", "feather", "opacity"],
        "repair_strategy_record" => &["strategy_id", "version_id", "comparison_id"],
        "repair_strategy_cancel" => &["strategy_id", "reason"],
        _ => return None,
    })
}
pub fn asset_paths(op: &str, response: &Value) -> Vec<(String, String)> {
    if super::connection_finish::handles_response(op) {
        return super::connection_finish::asset_paths(op, response);
    }
    if !handles_response(op) {
        return vec![];
    }
    let r = &response["result"];
    let mut out = vec![];
    if let Some(crops) = r.pointer("/preflight/crops").and_then(Value::as_array) {
        for (i, c) in crops.iter().take(16).enumerate() {
            for (key, role) in [
                ("before_path", "before"),
                ("after_path", "after"),
                ("difference_path", "difference"),
            ] {
                if let Some(p) = c.get(key).and_then(Value::as_str) {
                    out.push((format!("crop-{i}-{role}"), p.into()));
                }
            }
        }
    }
    if let Some(p) = r
        .pointer("/registration/overlay_path")
        .and_then(Value::as_str)
    {
        out.push(("registration-overlay".into(), p.into()));
    }
    out
}

#[cfg(test)]
mod template_preview_tests {
    use super::*;
    #[test]
    fn zone_defaults_may_be_omitted_but_explicit_null_is_rejected() {
        let zone=json!({"id":"face","role":"face","rect":[10,12,30,40],"parameters":{"shadows":0.2}});
        assert!(validate_zones(&json!([zone.clone()]).to_string(),[128,96]).is_ok());
        for key in ["feather","shape","color_preservation"] {
            let mut invalid=zone.clone();invalid[key]=Value::Null;
            assert!(validate_zones(&json!([invalid]).to_string(),[128,96]).is_err(),"{key}");
        }
    }
    #[test]
    fn identical_or_rejected_template_keeps_preview_but_changed_parameters_invalidate_it() {
        let ctx=egui::Context::default();
        for scenario in ["same", "different", "invalid"] {
            let mut p=HarmonyPanel::default();p.sync("project","v1",[128,96]);
            p.zones=r#"[ { "id": "face", "role": "face", "rect": [10, 12, 30, 40], "parameters": { "shadows": 0.2 }, "mask_id": "current" } ]"#.into();
            let prior=p.zones.clone();p.preview_version="existing-preview".into();
            p.test_lighting_template_pending("project","v1","face");
            // Captured from an actual Python core save + load of a sparse
            // shadows-only zone: the core fills seven tones and zone defaults.
            let mut response:Value=serde_json::from_str(include_str!("../tests/fixtures/lighting-template-real-core-load.json")).unwrap();
            if scenario=="different" {response["result"]["preset"]["template"]["zones"][0]["parameters"]["shadows"]=json!(0.3);}
            if scenario=="invalid" {response["result"]["preset"]["template"]["zones"][0]["id"]=json!("other");}
            p.completed("lighting_template_load",&response,vec![],&ctx);
            if scenario=="different" {assert!(p.preview_version.is_empty());assert_ne!(p.zones,prior);} else {assert_eq!(p.preview_version,"existing-preview");assert_eq!(p.zones,prior);}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> HarmonyPanel {
        let mut p = HarmonyPanel::default();
        p.sync("p", "v1", [1000, 800]);
        p
    }
    fn scoped_status() -> Value {
        json!({"versions":[{"id":"v0","parent_id":null},{"id":"v1","parent_id":"v0"}],
            "plans":[{"id":"p0","base_version":"v0","state":"confirmed"},
                     {"id":"p1","base_version":"v1","state":"confirmed"}],
            "treatments":[{"id":"t","plan_id":"p1","source_version":"v1","content_sha256":"hash-t"}],
            "treatment_confirmations":[{"treatment_id":"t","treatment_sha256":"hash-t"}],
            "jobs":[{"id":"j0","base_version":"v0","plan_id":"p0"},
                    {"id":"j1","base_version":"v1","plan_id":"p1",
                     "treatment_protection":{"plan_id":"p1","treatment_id":"t"}},
                    {"id":"j-stale","base_version":"v1","plan_id":"p0",
                     "treatment_protection":{"plan_id":"p0","treatment_id":"t-old"}}],
            "quality_masks":[{"id":"old","base_version":"v0","job_id":"j0"},
                    {"id":"current","base_version":"v1","job_id":"j1"},
                    {"id":"old-plan","base_version":"v1","job_id":"j-stale"}]})
    }
    fn copy_fast_fixture() -> Value {
        json!({"project":"p","expected_version":"v1","kind":"tone","subject_kind":"portrait",
            "adjustments":{"exposure":0.0,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":-0.55,"tint":0.0,"saturation":0.0}})
    }
    #[test]
    fn fast_tone_copy_rejects_stale_incomplete_wrong_subject_or_out_of_range() {
        let source=copy_fast_fixture();
        for scenario in ["scope","project","base","kind","subject","missing","extra","non_number","range","guide"] {
            let mut p=panel();p.preview_version="existing".into();p.zones="[{\"id\":\"face\",\"role\":\"face\",\"rect\":[1,2,30,40]}]".into();
            let previous=p.zones.clone();let global=p.global.clone();let mut candidate=source.clone();
            match scenario {
                "project"=>candidate["project"]=json!("old"),"base"=>candidate["expected_version"]=json!("old"),
                "kind"=>candidate["kind"]=json!("skin"),"subject"=>candidate["subject_kind"]=json!("figurine"),
                "missing"=>{candidate["adjustments"].as_object_mut().unwrap().remove("tint");},
                "extra"=>candidate["adjustments"]["mask_id"]=json!("old-mask"),
                "non_number"=>candidate["adjustments"]["warmth"]=Value::Null,
                "range"=>candidate["adjustments"]["warmth"]=json!(2.0),
                "guide"=>p.lighting_templates.test_guided_in_progress(),_=>{}
            }
            p.sync_fast_copy(&candidate,scenario!="scope");
            assert!(p.copy_fast_tones().is_err(),"{scenario}");
            assert_eq!(p.global,global,"{scenario}");assert_eq!(p.zones,previous,"{scenario}");assert_eq!(p.preview_version,"existing","{scenario}");
        }
    }
    #[test]
    fn fast_tone_copy_only_invalidates_on_semantic_change() {
        let mut p=panel();p.zones="[{\"id\":\"face\",\"role\":\"face\",\"rect\":[1,2,30,40]}]".into();let zones=p.zones.clone();
        p.preview_version="existing".into();let candidate=copy_fast_fixture();p.sync_fast_copy(&candidate,true);
        assert_eq!(p.copy_fast_tones(),Ok(true));assert_eq!(p.global["warmth"],-0.55);assert_eq!(p.zones,zones);assert!(p.preview_version.is_empty());
        p.global=json!({"warmth":-0.55});p.preview_version="kept".into();
        assert_eq!(p.copy_fast_tones(),Ok(false));assert_eq!(p.preview_version,"kept");assert_eq!(p.zones,zones);
    }
    #[test]
    fn guided_authority_requires_the_same_confirmed_plan_and_source() {
        let sha="a".repeat(64);
        let mut status=json!({"schema_version":1,"plan_authority_complete":true,"project_path":"p","project_id":"project","current_version":"v1",
            "versions":[{"id":"v1","parent_id":null,"image":{"sha256":sha}}],
            "plans":[{"id":"p1","base_version":"v1","state":"confirmed"}],
            "treatments":[{"id":"t","plan_id":"p1","source_version":"v1","source_sha256":sha,"content_sha256":"t-hash"}],
            "treatment_confirmations":[{"treatment_id":"t","treatment_sha256":"t-hash","plan_id":"p1","source_version":"v1","source_sha256":sha}]});
        let mut p=panel();
        p.treatment=json!({"id":"t","plan_id":"p1","source_version":"v1","source_sha256":sha,"content_sha256":"t-hash","confirmed":true});
        let expected=p.guided_authority(&status).expect("matched current confirmation");
        p.treatment["content_sha256"]=json!("stale");assert!(p.guided_authority(&status).is_none());
        p.treatment["content_sha256"]=json!("t-hash");
        status["treatments"][0]["content_sha256"]=json!("new-hash");
        status["treatment_confirmations"][0]["treatment_sha256"]=json!("new-hash");
        assert!(p.guided_authority(&status).is_none());
        p.treatment["content_sha256"]=json!("new-hash");
        assert_ne!(p.guided_authority(&status).unwrap(),expected);
        status["current_version"]=json!("v2");assert!(p.guided_authority(&status).is_none());
    }
    #[test]
    fn zones_reject_paths_unknown_duplicate_and_outside() {
        for z in [
            r#"[{"id":"a","role":"face","rect":[0,0,40,40],"image":"escape"}]"#,
            r#"[{"id":"a","role":"face","rect":[999,0,40,40]}]"#,
            r#"[{"id":"a","role":"face","rect":[0,0,40,40]},{"id":"a","role":"neck","rect":[0,40,40,40]}]"#,
        ] {
            assert!(validate_zones(z, [1000, 800]).is_err());
        }
    }
    #[test]
    fn lighting_requires_exact_confirmed_treatment_and_does_not_expand() {
        let mut p = panel();
        assert!(p.lighting_request().is_err());
        p.treatment = json!({"id":"t","source_version":"v0","confirmed":true});
        assert!(p.lighting_request().is_err());
        p.treatment["source_version"] = json!("v1");
        p.zones=r#"[{"id":"face","role":"face","rect":[100,100,200,200],"parameters":{"exposure":0.15},"color_preservation":0.9}]"#.into();
        let q = p.lighting_request().unwrap();
        assert_eq!(q["zones"][0]["rect"], json!([100, 100, 200, 200]));
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn per_zone_masks_and_inside_feather_reach_real_request_without_weakening_old_json() {
        let mut p = panel();
        p.treatment = json!({"id":"t","source_version":"v1","confirmed":true});
        p.zones = r#"[{"id":"hair","role":"other","rect":[100,100,200,200],"parameters":{"exposure":0.4},"mask_id":"mask-123","mask_feather":12},{"id":"background","role":"background","rect":[0,0,400,500]}]"#.into();
        let q = p.lighting_request().unwrap();
        assert_eq!(q["zones"][0]["mask_id"], "mask-123");
        assert_eq!(q["zones"][0]["mask_feather"], 12);
        assert!(q["zones"][1].get("mask_id").is_none());
        assert!(q.get("adopt").is_none());
        for bad in [
            r#"[{"id":"a","role":"face","rect":[0,0,20,20],"mask_id":""}]"#,
            r#"[{"id":"a","role":"face","rect":[0,0,20,20],"mask_id":null}]"#,
            r#"[{"id":"a","role":"face","rect":[0,0,20,20],"mask_feather":12}]"#,
            r#"[{"id":"a","role":"face","rect":[0,0,20,20],"mask_id":"m","mask_feather":257}]"#,
            r#"[{"id":"a","role":"dragon","rect":[0,0,20,20]}]"#,
        ] {
            assert!(validate_zones(bad, [1000, 800]).is_err(), "{bad}");
        }
    }
    #[test]
    fn hsl_request_keeps_the_current_mask_and_excludes_warm_controls() {
        let mut p = panel();
        p.selective_mask = "current".into();
        p.use_hsl = true;
        p.hsl = [15., -20., -10.];
        let q = p.selective_color_request(&scoped_status()).unwrap();
        assert_eq!(q["mode"], "hsl");
        assert_eq!(q["mask_id"], "current");
        assert_eq!(q["lightness"], -10.);
        assert!(q.get("strength").is_none());
        p.hsl[1] = -101.;
        assert!(p.selective_color_request(&scoped_status()).is_err());
    }
    #[test]
    fn mask_picker_filters_other_versions_and_selective_request_is_explicit_and_bounded() {
        let status = scoped_status();
        assert_eq!(
            current_scope_masks(&status, "v1"),
            vec![("current".into(), "j1".into())]
        );
        let mut p = panel();
        p.selective_mask = "old".into();
        assert!(p.selective_color_request(&status).is_err());
        p.selective_mask = "current".into();
        let q = p.selective_color_request(&status).unwrap();
        assert_eq!(
            q,
            json!({"op":"selective_color_preview","project":"p","expected_version":"v1",
            "mask_id":"current","strength":0.7,"mode":"neutralize_warm","feather":0.0})
        );
        assert!(q.get("adopt").is_none());
        p.selective_strength = 1.01;
        assert!(p.selective_color_request(&status).is_err());
        p.selective_strength = 0.7;
        p.selective_feather = 257.0;
        assert!(p.selective_color_request(&status).is_err());
    }
    #[test]
    fn mask_scope_rejects_newer_plan_or_treatment_but_keeps_legacy_jobs() {
        let mut status = scoped_status();
        let selected = json!({"id":"t","source_version":"v1","plan_id":"p1","confirmed":true});
        assert_eq!(current_treatment_zone_masks(&status,"v1",&selected),vec![("current".into(),"j1".into())]);
        status["treatments"].as_array_mut().unwrap().push(json!({"id":"draft","plan_id":"p1","source_version":"v1","content_sha256":"draft-hash"}));
        assert!(current_scope_masks(&status,"v1").is_empty());
        status["treatments"].as_array_mut().unwrap().pop();
        status["plans"].as_array_mut().unwrap().push(json!({"id":"p2","base_version":"v1","state":"confirmed"}));
        assert!(current_scope_masks(&status,"v1").is_empty());
        assert!(current_treatment_zone_masks(&status,"v1",&selected).is_empty());
        status["plans"].as_array_mut().unwrap().pop();
        status["treatments"] = json!([]);
        status["treatment_confirmations"] = json!([]);
        status["jobs"][1].as_object_mut().unwrap().remove("treatment_protection");
        assert_eq!(current_scope_masks(&status,"v1"),vec![("current".into(),"j1".into())]);
        assert!(current_treatment_zone_masks(&status,"v1",&selected).is_empty());
    }
    #[test]
    fn same_source_reconfirmed_treatment_hides_old_bound_masks_but_keeps_legacy() {
        let mut status = scoped_status();
        status["jobs"].as_array_mut().unwrap().push(json!({"id":"legacy-job","base_version":"v1","plan_id":"p1"}));
        status["quality_masks"].as_array_mut().unwrap().push(json!({"id":"legacy-mask","base_version":"v1","job_id":"legacy-job"}));
        status["treatments"].as_array_mut().unwrap().push(json!({"id":"t2","plan_id":"p1","source_version":"v1","content_sha256":"hash-t2"}));
        status["treatment_confirmations"].as_array_mut().unwrap().push(json!({"treatment_id":"t2","treatment_sha256":"hash-t2"}));
        assert_eq!(current_scope_masks(&status,"v1"), vec![("legacy-mask".into(),"legacy-job".into())]);
        let selected = json!({"id":"t2","source_version":"v1","plan_id":"p1","confirmed":true});
        assert!(current_treatment_zone_masks(&status,"v1",&selected).is_empty());
        let mut p = panel();
        p.selective_mask = "current".into();
        assert!(p.selective_color_request(&status).is_err());
        p.selective_mask = "legacy-mask".into();
        assert_eq!(p.selective_color_request(&status).unwrap()["mask_id"], "legacy-mask");
    }
    #[test]
    fn actual_selective_preview_button_emits_current_mask_and_no_auto_adoption() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.view = "selective".into();
        p.selective_mask = "current".into();
        p.selective_strength = 0.8;
        p.selective_feather = 24.0;
        let status = scoped_status();
        let frame = |p: &mut HarmonyPanel, events| {
            let mut request = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 1200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    request = p.ui(ui, &status, "v1");
                },
            );
            output.textures_delta.clear();
            request
        };
        frame(&mut p, vec![]);
        let r = p.controls["selective_preview_rect"].as_array().unwrap();
        let pos = egui::pos2(
            ((r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) / 2.0) as f32,
            ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.0) as f32,
        );
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut p, vec![egui::Event::PointerMoved(pos), event(true)]);
        let q = frame(&mut p, vec![event(false)]).unwrap();
        assert_eq!(
            q,
            json!({"op":"selective_color_preview","project":"p","expected_version":"v1",
            "mask_id":"current","strength":0.8,"feather":24.0,"mode":"neutralize_warm"})
        );
        assert!(q.get("adopt").is_none());
        p.sync("p", "v2", [1000, 800]);
        assert!(p.selective_mask.is_empty());
        assert!(p.selective_color_request(&status).is_err());
    }
    #[test]
    fn actual_mask_picker_offers_current_mask_and_sends_selected_id() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.view = "selective".into();
        p.preview_version = "prior-preview".into();
        let status = scoped_status();
        let frame = |p: &mut HarmonyPanel, events| {
            let mut request = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 1200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    request = p.ui(ui, &status, "v1");
                },
            );
            output.textures_delta.clear();
            request
        };
        let center = |p: &HarmonyPanel, key: &str| {
            let r = p.controls[key].as_array().unwrap();
            egui::pos2(
                ((r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) / 2.0) as f32,
                ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.0) as f32,
            )
        };
        let click = |p: &mut HarmonyPanel, pos: egui::Pos2| {
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(p, vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(p, vec![event(false)])
        };
        frame(&mut p, vec![]);
        let picker = center(&p, "selective_mask_rect");
        click(&mut p, picker);
        frame(&mut p, vec![]);
        assert!(p.controls.get("selective_mask_option_old_rect").is_none());
        let option = center(&p, "selective_mask_option_current_rect");
        click(&mut p, option);
        assert_eq!(p.selective_mask, "current");
        assert!(p.preview_version.is_empty());
        let preview = center(&p, "selective_preview_rect");
        let request = click(&mut p, preview).unwrap();
        assert_eq!(request["mask_id"], "current");
        assert_eq!(request["expected_version"], "v1");
        assert!(request.get("adopt").is_none());
    }
    #[test]
    fn actual_zone_add_button_preserves_raw_data_and_invalidates_previous_preview() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.treatment = json!({"id":"t","source_version":"v1","plan_id":"p1","confirmed":true});
        p.zones = r#"[{"id":"face","role":"face","rect":[100,100,200,200],"parameters":{"exposure":0.4}}]"#.into();
        p.preview_version = "old-preview".into();
        let frame = |p: &mut HarmonyPanel, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 2200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = p.ui(ui, &json!({}), "v1");
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut p, vec![]);
        let r = p.controls["zone_add_rect"].as_array().unwrap();
        let pos = egui::pos2(
            ((r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) / 2.0) as f32,
            ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.0) as f32,
        );
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut p, vec![egui::Event::PointerMoved(pos), event(true)]);
        frame(&mut p, vec![event(false)]);
        let q = p.lighting_request().unwrap();
        assert_eq!(q["zones"].as_array().unwrap().len(), 2);
        assert_eq!(q["zones"][0]["parameters"]["exposure"], 0.4);
        assert_eq!(q["zones"][1]["rect"], json!([0, 0, 1, 1]));
        assert_eq!(q["zones"][1]["role"], "other");
        assert!(p.preview_version.is_empty());
    }
    #[test]
    fn actual_zone_mask_picker_binds_only_current_version_to_lighting_request() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.treatment = json!({"id":"t","source_version":"v1","plan_id":"p1","confirmed":true});
        p.zones = r#"[{"id":"hair","role":"other","rect":[100,100,200,200],"parameters":{"exposure":0.4}}]"#.into();
        let status = scoped_status();
        let frame = |p: &mut HarmonyPanel, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 2200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = p.ui(ui, &status, "v1");
                },
            );
            output.textures_delta.clear();
        };
        let center = |p: &HarmonyPanel, key: &str| {
            let r = p.controls[key].as_array().unwrap();
            egui::pos2(
                ((r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) / 2.0) as f32,
                ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.0) as f32,
            )
        };
        let click = |p: &mut HarmonyPanel, pos: egui::Pos2| {
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(p, vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(p, vec![event(false)]);
        };
        frame(&mut p, vec![]);
        let picker = center(&p, "zone_0_mask_rect");
        click(&mut p, picker);
        frame(&mut p, vec![]);
        assert!(p.controls.get("zone_0_mask_option_old_rect").is_none());
        let option = center(&p, "zone_0_mask_option_current_rect");
        click(&mut p, option);
        let q = p.lighting_request().unwrap();
        assert_eq!(q["zones"][0]["mask_id"], "current");
        assert_eq!(q["zones"][0]["parameters"]["exposure"], 0.4);
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn material_request_keeps_source_coordinates_and_independent_strengths() {
        let mut p = panel();
        p.treatment = json!({"id":"t","source_version":"v1","confirmed":true});
        p.materials = r#"[{"id":"lip","role":"lips","rect":[300,200,90,40],"color_preservation":0.9,"texture_preservation":0.25,"texture_radius":1.5,"shape":"ellipse","feather":8}]"#.into();
        let q = p.lighting_request().unwrap();
        assert_eq!(q["material_zones"][0]["rect"], json!([300, 200, 90, 40]));
        assert_eq!(q["material_zones"][0]["texture_radius"], 1.5);
        assert!(q.get("adopt").is_none());
        assert!(q.get("source_image").is_none());
        assert_eq!(p.inspect()["material_zones_json"], p.materials);
        p.materials = "[]".into();
        assert_eq!(p.lighting_request().unwrap()["material_zones"], json!([]));
    }
    #[test]
    fn material_regions_reject_unknown_paths_noise_controls_and_invalid_bounds() {
        for z in [
            r#"[{"id":"a","role":"lips","rect":[0,0,20,20],"image":"escape"}]"#,
            r#"[{"id":"a","role":"auto-lips","rect":[0,0,20,20]}]"#,
            r#"[{"id":"a","role":"lips","rect":[999,0,20,20]}]"#,
            r#"[{"id":"_a","role":"lips","rect":[0,0,20,20]}]"#,
            r#"[{"id":"a","role":"lips","rect":[0,0,20,20],"texture_radius":0.1}]"#,
            r#"[{"id":"a","role":"lips","rect":[0,0,20,20],"texture_radius":12.1}]"#,
            r#"[{"id":"a","role":"lips","rect":[0,0,20,20],"texture_preservation":1.1}]"#,
            r#"[{"id":"a","role":"lips","rect":[0,0,20,20]},{"id":"a","role":"eyes","rect":[20,0,20,20]}]"#,
        ] {
            assert!(validate_material_zones(z, [1000, 800]).is_err(), "{z}");
        }
        assert!(
            allowed_fields("lighting_preview")
                .unwrap()
                .contains(&"material_zones")
        );
        for dimensions in [[1, 1], [1440, 960], [3800, 4750]] {
            assert!(validate_material_zones(&material_example(dimensions), dimensions).is_ok());
        }
    }
    #[test]
    fn material_output_statistics_are_bound_to_preview_and_clear_with_pixels() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let metrics = json!({"material_statistics":[{"id":"lip","metrics":{"source":{"mean_luma":70},"toned":{"mean_luma":105},"protected":{"mean_luma":104}}}]});
        p.completed(
            "lighting_preview",
            &json!({"result":{"version":{"id":"v2"},"diagnostics":metrics}}),
            vec![],
            &ctx,
        );
        assert_eq!(p.inspect()["material_diagnostics"], metrics);
        p.invalidate_pixels();
        assert!(p.material_diagnostics.is_null());
        p.material_diagnostics = metrics;
        p.completed(
            "registration_preview",
            &json!({"result":{"version":{"id":"v3"}}}),
            vec![],
            &ctx,
        );
        assert!(p.material_diagnostics.is_null());
    }
    #[test]
    fn actual_material_example_and_clear_buttons_invalidate_old_preview() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.treatment = json!({"id":"t","source_version":"v1","confirmed":true});
        let frame = |p: &mut HarmonyPanel, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 1800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    p.ui(ui, &json!({}), "v1");
                },
            );
            output.textures_delta.clear();
        };
        let center = |v: &Value| {
            let a = v.as_array().unwrap();
            egui::pos2(
                ((a[0].as_f64().unwrap() + a[2].as_f64().unwrap()) / 2.) as f32,
                ((a[1].as_f64().unwrap() + a[3].as_f64().unwrap()) / 2.) as f32,
            )
        };
        let click = |p: &mut HarmonyPanel, key: &str| {
            let pos = center(&p.controls[key]);
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(p, vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(p, vec![event(false)]);
        };
        frame(&mut p, vec![]);
        click(&mut p, "material_section_rect");
        for _ in 0..4 {
            frame(&mut p, vec![]);
        }
        p.preview_version = "old".into();
        p.material_diagnostics = json!({"stale":true});
        click(&mut p, "material_example_rect");
        assert!(
            validate_material_zones(&p.materials, [1000, 800])
                .unwrap()
                .as_array()
                .unwrap()
                .len()
                == 1
        );
        assert!(p.preview_version.is_empty());
        assert!(p.material_diagnostics.is_null());
        p.preview_version = "old2".into();
        click(&mut p, "material_clear_rect");
        assert_eq!(p.materials, "[]");
        assert!(p.preview_version.is_empty());
    }
    #[test]
    fn anchors_must_explicitly_distinguish_allowed_design() {
        let mut p = panel();
        p.candidate = "c".into();
        p.anchors=r#"[{"id":"a","source":[0,0],"candidate":[0,0],"role":"preserve"},{"id":"b","source":[100,0],"candidate":[100,0],"role":"preserve"},{"id":"c","source":[0,100],"candidate":[0,100],"role":"authorized_change"}]"#.into();
        assert!(p.suggest_request().is_err());
        p.anchors = p.anchors.replace("authorized_change", "preserve");
        assert!(p.suggest_request().is_ok());
        p.anchors = p.anchors.replace("preserve", "guess");
        assert!(p.suggest_request().is_err());
    }
    #[test]
    fn controls_and_parameter_change_invalidate_old_pixels() {
        let mut p = panel();
        p.preview_version = "v2".into();
        p.registration = json!({"id":"r","source_version":"v1","applicable":true});
        p.invalidate_alignment();
        assert!(p.preview_version.is_empty());
        assert!(p.registration.is_null());
        assert!(p.registration_request().is_err());
    }
    #[test]
    fn project_and_master_change_clear_bound_state() {
        let mut p = panel();
        p.strategy = json!({"id":"s"});
        p.preview_version = "v2".into();
        p.sync("other", "v1", [1000, 800]);
        assert!(p.strategy.is_null());
        assert!(p.preview_version.is_empty());
        p.registration = json!({"id":"r"});
        p.sync("other", "v3", [1000, 800]);
        assert!(p.registration.is_null());
    }
    #[test]
    fn repair_options_require_all_actual_failure_keys_and_stop_prepare() {
        let mut p = panel();
        assert!(p.strategy_request("repair_strategy_options").is_err());
        p.comparison = "cmp".into();
        p.failed_version = "bad".into();
        p.objective = "o".into();
        p.issue = "i".into();
        p.choice = "s".into();
        assert!(p.strategy_request("repair_strategy_prepare").is_ok());
        p.options = json!({"stop":{"blocked":true}});
        assert!(p.strategy_request("repair_strategy_prepare").is_err());
    }
    #[test]
    fn repair_record_reads_review_instead_of_manual_success() {
        let mut p = panel();
        p.strategy = json!({"id":"s"});
        assert!(p.strategy_bound_request("repair_strategy_record").is_err());
        p.staged_version = "v2".into();
        p.result_comparison = "cmp2".into();
        let q = p.strategy_bound_request("repair_strategy_record").unwrap();
        assert_eq!(q["comparison_id"], "cmp2");
        assert!(q.get("success").is_none());
    }
    #[test]
    fn unknown_automation_fields_are_not_listed() {
        assert!(
            allowed_fields("lighting_preview")
                .unwrap()
                .contains(&"zones")
        );
        for op in [
            "lighting_preview",
            "registration_suggest",
            "repair_strategy_stage",
        ] {
            assert!(!allowed_fields(op).unwrap().contains(&"image"));
            assert!(!allowed_fields(op).unwrap().contains(&"destination"));
        }
    }
    #[test]
    fn assets_only_named_preflight_or_registration_fields() {
        let q = json!({"result":{"path":"secret","preflight":{"crops":[{"before_path":"a","after_path":"b"}]},"registration":{"overlay_path":"c"}}});
        assert_eq!(asset_paths("registration_preflight", &q).len(), 3);
        assert!(asset_paths("status", &q).is_empty());
    }
    #[test]
    fn invalid_alignment_cannot_preview() {
        let mut p = panel();
        p.registration = json!({"id":"r","source_version":"v1","applicable":false});
        assert!(p.registration_request().is_err());
        p.registration["applicable"] = json!(true);
        assert!(p.registration_request().is_ok());
        p.registration["source_version"] = json!("v0");
        assert!(p.registration_request().is_err());
    }
    #[test]
    fn focused_full_overlay_keeps_complete_720_physical_pixels() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let t = ctx.load_texture(
            "harmony720",
            egui::ColorImage::from_rgba_unmultiplied([64, 80], &vec![255; 64 * 80 * 4]),
            egui::TextureOptions::LINEAR,
        );
        p.preview_version = "v2".into();
        p.full_view = true;
        p.sync_comparison("v2", "v1", Some(&t), Some(&t));
        // Native fixture image is larger than the display target, as in real photos.
        let t = ctx.load_texture(
            "harmony720-native",
            egui::ColorImage::from_rgba_unmultiplied([640, 800], &vec![255; 640 * 800 * 4]),
            egui::TextureOptions::LINEAR,
        );
        p.sync_comparison("v2", "v1", Some(&t), Some(&t));
        for _ in 0..2 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 1000.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    p.ui(ui, &json!({}), "v2");
                },
            );
            output.textures_delta.clear();
        }
        let r = p.controls["comparison_rect"].as_array().unwrap();
        assert!((r[3].as_f64().unwrap() - r[1].as_f64().unwrap() - 720.0).abs() < 1.0);
        assert!(r[3].as_f64().unwrap() < 1000.0);
        p.invalidate_pixels();
        assert!(!p.is_comparison());
    }
    #[test]
    fn actual_lighting_button_emits_exact_confirmed_request() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.treatment = json!({"id":"t","source_version":"v1","confirmed":true});
        let frame = |p: &mut HarmonyPanel, events| {
            let mut request = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 1200.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    request = p.ui(ui, &json!({}), "v1");
                },
            );
            output.textures_delta.clear();
            request
        };
        frame(&mut p, vec![]);
        let r = p.controls["lighting_preview_rect"].as_array().unwrap();
        let pos = egui::pos2(
            ((r[0].as_f64().unwrap() + r[2].as_f64().unwrap()) / 2.0) as f32,
            ((r[1].as_f64().unwrap() + r[3].as_f64().unwrap()) / 2.0) as f32,
        );
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut p, vec![egui::Event::PointerMoved(pos), event(true)]);
        let q = frame(&mut p, vec![event(false)]).unwrap();
        assert_eq!(q["op"], "lighting_preview");
        assert_eq!(q["expected_version"], "v1");
        assert_eq!(q["treatment_id"], "t");
        assert!(q.get("adopt").is_none());
    }
    #[test]
    fn preflight_never_attaches_an_unrelated_remembered_registration() {
        let mut p = panel();
        p.registration = json!({"id":"r"});
        let lighting = json!({"id":"light","parameters":{"exposure":0.3}});
        assert!(
            p.preflight_request(&lighting)
                .unwrap()
                .get("registration_id")
                .is_none()
        );
        let registered = json!({"id":"aligned","parameters":{"registration_id":"r"}});
        assert_eq!(
            p.preflight_request(&registered).unwrap()["registration_id"],
            "r"
        );
    }
    #[test]
    fn repair_alignment_binds_exact_job_mask_and_clears_unrelated_fit() {
        let mut p = panel();
        p.strategy = json!({"id":"s","method":"registration","job_id":"job-repair","mask_id":"mask-protect"});
        p.candidate = "wrong".into();
        p.registration = json!({"id":"wrong"});
        p.mask = "manual-unrelated".into();
        p.start_strategy_alignment().unwrap();
        assert_eq!(p.repair_alignment_job, "job-repair");
        assert!(p.candidate.is_empty());
        assert!(p.registration.is_null());
        p.candidate = "right".into();
        p.anchors=r#"[{"id":"a","source":[0,0],"candidate":[0,0],"role":"preserve"},{"id":"b","source":[100,0],"candidate":[100,0],"role":"preserve"},{"id":"c","source":[0,100],"candidate":[0,100],"role":"preserve"}]"#.into();
        assert_eq!(p.suggest_request().unwrap()["mask_id"], "mask-protect");
        p.registration = json!({"id":"r","source_version":"v1","applicable":true,"job_id":"other","mask_id":"mask-protect"});
        assert!(p.registration_request().is_err());
    }
    #[test]
    fn new_version_without_matching_loaded_pixels_cannot_show_old_comparison() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let t = ctx.load_texture(
            "old-harmony",
            egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]),
            egui::TextureOptions::LINEAR,
        );
        p.preview_version = "old".into();
        p.sync_comparison("old", "v1", Some(&t), Some(&t));
        p.full_view = true;
        assert!(p.is_comparison());
        p.completed(
            "lighting_preview",
            &json!({"result":{"version":{"id":"new"}}}),
            vec![],
            &ctx,
        );
        assert_eq!(p.preview_version, "new");
        assert!(!p.can_compare());
        assert!(!p.is_comparison());
        p.sync_comparison("", "v1", Some(&t), None);
        assert!(!p.can_compare());
    }
    #[test]
    fn cancelling_pending_round_preserves_failure_scope_and_clears_only_round() {
        let ctx = egui::Context::default();
        let mut p = panel();
        p.strategy = json!({"id":"s"});
        p.comparison = "cmp".into();
        p.failed_version = "bad".into();
        p.issue = "i".into();
        p.objective = "o".into();
        p.staged_version = "staged".into();
        p.result_comparison = "cmp2".into();
        assert_eq!(
            p.strategy_bound_request("repair_strategy_cancel").unwrap()["strategy_id"],
            "s"
        );
        p.completed(
            "repair_strategy_cancel",
            &json!({"result":{"cancellation":{"id":"cancel","strategy_id":"s"}}}),
            vec![],
            &ctx,
        );
        assert!(p.strategy.is_null());
        assert!(p.staged_version.is_empty());
        assert!(p.result_comparison.is_empty());
        assert_eq!(p.comparison, "cmp");
        assert_eq!(p.issue, "i");
    }
    #[test]
    fn cancelling_recorded_round_or_without_reason_is_rejected_in_ui() {
        let mut p = panel();
        p.strategy = json!({"id":"s"});
        p.strategy_finished = true;
        assert!(p.strategy_bound_request("repair_strategy_cancel").is_err());
        p.strategy_finished = false;
        p.cancel_reason = "".into();
        assert!(p.strategy_bound_request("repair_strategy_cancel").is_err());
    }
    #[test]
    fn full_comparison_rejects_wrong_left_reference_even_when_candidate_matches() {
        let ctx = egui::Context::default();
        let mut p = panel();
        let t = ctx.load_texture(
            "wrong-reference",
            egui::ColorImage::from_rgba_unmultiplied([2, 2], &[255; 16]),
            egui::TextureOptions::LINEAR,
        );
        p.preview_version = "candidate".into();
        p.sync_comparison("candidate", "other-base", Some(&t), Some(&t));
        assert!(!p.can_compare());
        p.sync_comparison("candidate", "v1", Some(&t), Some(&t));
        assert!(p.can_compare());
    }

    #[test]
    fn nested_native_detail_keeps_useful_visible_pixels_at_screen_scales() {
        for dpi in [1.0, 1.25, 2.0] {
            for screen_height in [600.0, 1000.0] {
                let ctx = egui::Context::default();
                ctx.set_pixels_per_point(dpi);
                let mut p = panel();
                p.crop_native = true;
                p.preflight = json!({"crops":[{"label":"Actual boundary detail"}]});
                let t = ctx.load_texture(
                    "native-detail-layout",
                    egui::ColorImage::from_rgba_unmultiplied([384, 384], &vec![180; 384 * 384 * 4]),
                    egui::TextureOptions::LINEAR,
                );
                p.assets
                    .insert("crop-0-before".into(), ("before".into(), t.clone()));
                p.assets.insert("crop-0-after".into(), ("after".into(), t));
                for _ in 0..4 {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1200.0, screen_height),
                            )),
                            ..Default::default()
                        },
                        |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(screen_height - 80.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    ui.add_space(800.0);
                                    p.preflight_ui(ui);
                                });
                        },
                    );
                    output.textures_delta.clear();
                }
                let read_rect = |name: &str| {
                    let v = p.controls[name].as_array().unwrap();
                    egui::Rect::from_min_max(
                        egui::pos2(v[0].as_f64().unwrap() as f32, v[1].as_f64().unwrap() as f32),
                        egui::pos2(v[2].as_f64().unwrap() as f32, v[3].as_f64().unwrap() as f32),
                    )
                };
                let viewport = read_rect("crop_viewport_rect");
                for name in ["crop_参照_image_rect", "crop_结果_image_rect"] {
                    let image = read_rect(name);
                    assert!((image.width() * dpi - 384.0).abs() < 1.0);
                    assert!((image.height() * dpi - 384.0).abs() < 1.0);
                    assert!(
                        image.intersect(viewport).height() * dpi >= 300.0,
                        "dpi={dpi}, height={screen_height}, image={image:?}, viewport={viewport:?}"
                    );
                }
            }
        }
    }
}
