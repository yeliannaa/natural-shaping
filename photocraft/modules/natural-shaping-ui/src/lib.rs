//! Native workbench, intentionally independent of PhotoCraft's document and engine types.
//! The host provides a snapshot and handles explicit open/checkpoint events. All project
//! mutations go through the same JSON core used by the command-line/skill interface.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use egui::{Color32, TextureHandle, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
const PREVIEW_MAX_EDGE: u32 = 8192;
mod anchor_color;
mod verified_preview;
mod assist;
mod connection_finish;
mod execution;
mod fast_preview;
mod finishing;
mod geometry;
mod harmony;
mod linked_geometry;
mod mixed_preflight;
mod mask_inspect;
mod mask_refine;
mod protection_rect;
mod models;
mod model_candidate_handoff;
mod navigation;
mod one_click;
mod prop_completion;
mod quality;
mod edge_return;
mod face_preview;
mod edge_workflow;
mod image_handoff;
mod inline_review;
mod edge_trial;
mod photo_workflow;
mod patch_binding;
mod retouch;
mod shaping_assist;
mod treatment;
mod visual_review;
mod workflow_presets;
#[cfg(test)]
#[path = "fast_harmony_copy_tests.rs"]
mod fast_harmony_copy_tests;
#[cfg(test)]
#[path = "fast_busy_workbench_tests.rs"]
mod fast_busy_workbench_tests;
#[cfg(test)]
#[path = "review_handoff_workbench_tests.rs"]
mod review_handoff_workbench_tests;
#[cfg(test)]
#[path = "restore_comparison_tests.rs"]
mod restore_comparison_tests;
#[cfg(test)]
#[path = "delivery_display_tests.rs"]
mod delivery_display_tests;

pub use navigation::{MENU, MENU_ITEMS, menu_path};

#[derive(Clone, Debug, Default, Serialize)]
pub struct HostDocument {
    pub name: String,
    pub path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub dirty: bool,
}

#[derive(Clone, Debug)]
pub enum HostAction {
    /// Save a full snapshot of the live canvas (including unsaved changes), then send the
    /// exact JSON request to the core. This never renames or marks the host document saved.
    Checkpoint {
        destination: PathBuf,
        request: Value,
    },
    OpenImage {
        path: String,
    },
    OpenComparison {
        path: PathBuf,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub core_executable: String,
    pub core_arguments: Vec<String>,
    pub photocraft_cli: String,
    pub project_root: String,
    pub compare_height: u32,
    pub model_root: String,
    pub aesthetic_profile_path: String,
    pub aesthetic_profile_enabled: bool,
    /// Optional version-independent library. Empty preserves the existing
    /// per-installation library. Takes effect on the next workbench start.
    pub shared_presets_dir: String,
}

impl Default for Settings {
    fn default() -> Self {
        let base = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            core_executable: base
                .join("natural-shaping-core.exe")
                .to_string_lossy()
                .into_owned(),
            core_arguments: vec!["request".into()],
            photocraft_cli: base
                .join("photocraft-cli.exe")
                .to_string_lossy()
                .into_owned(),
            project_root: settings_path()
                .parent()
                .unwrap_or(&base)
                .join("projects")
                .to_string_lossy()
                .into_owned(),
            compare_height: 720,
            model_root: settings_path()
                .parent()
                .unwrap_or(&base)
                .join("models")
                .to_string_lossy()
                .into_owned(),
            aesthetic_profile_path: settings_path()
                .parent()
                .unwrap_or(&base)
                .join("aesthetics")
                .join("profile.json")
                .to_string_lossy()
                .into_owned(),
            aesthetic_profile_enabled: false,
            shared_presets_dir: String::new(),
        }
    }
}

fn settings_path() -> PathBuf {
    if let Some(path) = std::env::var_os("NATURAL_SHAPING_CONFIG") {
        return PathBuf::from(path);
    }
    let base = std::env::var_os("PHOTOCRAFT_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("NaturalShaping"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("natural-shaping-settings.json")
}

pub fn handles(id: &str) -> bool {
    MENU_ITEMS.iter().any(|(item, _, _)| *item == id)
        || matches!(
            id,
            "naturalShaping.execute" | "naturalShaping.inspect" | "naturalShaping.configure"
        )
}

struct PreviewPixels {
    slot: usize,
    path: String,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}
#[derive(Default)]
struct Completed {
    response: Value,
    status: Option<Value>,
    previews: Vec<PreviewPixels>,
    project: String,
    preview_version: String,
    preview_errors: Vec<String>,
    quality_previews: Vec<(String, PreviewPixels)>,
    retouch_previews: Vec<(String, PreviewPixels)>,
    geometry_previews: Vec<(String, PreviewPixels)>,
    linked_geometry_previews: Vec<(String, PreviewPixels)>,
    shaping_previews: Vec<(String, PreviewPixels)>,
    finishing_previews: Vec<(String, PreviewPixels)>,
    prop_previews: Vec<(String, PreviewPixels)>,
    fast_previews: Vec<(String, PreviewPixels)>,
    treatment_previews: Vec<(String, PreviewPixels)>,
    harmony_previews: Vec<(String, PreviewPixels)>,
    assist_previews: Vec<(String, PreviewPixels)>,
    execution_previews: Vec<(String, PreviewPixels)>,
    visual_ref_previews: Vec<(String, PreviewPixels)>,
    expected_version: String,
    guarded_refine_core: Option<GuardedCoreIdentity>,
}

#[derive(Clone)]
struct ModelFavoriteScope { project:String, base:String, source:(String,String), subject:String, valid:bool }

#[derive(Clone)]
struct ModelCandidateHandoffScope {
    project:String, model_root:String, core_executable:String, core_arguments:Vec<String>,
    base:String, source:(String,String), task_id:String, task:Value, job:String, candidate:String,
    original_sha:String, job_record:Value, candidate_record:Value,
    valid:bool,
}

// A presentation-only request, bound to the exact verified model handoff.
// It is consumed once and never chooses a mask or changes image pixels.
#[derive(Clone)]
struct ModelMaskScrollScope {
    project:String, project_id:String, base:String, task_id:String,
    job:String, candidate:String,
}

#[derive(Clone, Debug, PartialEq)]
struct RestoreComparisonScope {
    project: String, source: (String, String), base: String, candidate: String,
    original_sha: String, paths: [String;2], hashes: [String;2], native_size: [usize;2], preview_size: [usize;2], draft: Value,
    tab: String, valid: bool,
}

#[derive(Clone)]
struct DeliveryRequestScope { project:String, project_id:String, version:String, destination:String, format:String, accepted:bool }

pub struct Workbench {
    pub visible: bool,
    tab: String,
    one_click: one_click::OneClick,
    pub settings: Settings,
    settings_file: PathBuf,
    active_presets_root: Option<std::ffi::OsString>,
    pub project: String,
    source: String,
    name: String,
    status: Value,
    pub last_response: Value,
    message: String,
    error: bool,
    pending: Option<Receiver<Result<Completed, String>>>,
    pending_patch_request: Option<Value>,
    pending_workflow_draft: Option<(Value, Value)>,
    pending_workflow_source: Option<(String, String)>,
    pending_direct_management: Option<Value>,
    model_favorite_pending: Option<ModelFavoriteScope>,
    model_favorite_result: Option<(ModelFavoriteScope,Value)>,
    pending_quick_lighting: Option<Value>,
    pending_quick_subject: Option<String>,
    pending_quick_authority: Option<Value>,
    pending_quick_tab: Option<String>,
    pending_whole_frame_prepare: Option<Value>,
    pending_restore_comparison: Option<RestoreComparisonScope>,
    pending_model_candidate: Option<ModelCandidateHandoffScope>,
    pending_delivery_request: Option<DeliveryRequestScope>,
    last_delivery_completed: bool,
    #[cfg(test)]
    workflow_stage_rect: Option<[f32;4]>,
    #[cfg(test)]
    restore_comparison_rect: Option<[f32;4]>,
    busy_label: String,
    actions: Vec<HostAction>,
    selected_version: String,
    selected_candidate: String,
    selected_job: String,
    note: String,
    plan: String,
    risks: String,
    patch_rect: [i32; 4],
    patch_padding: [u32; 4],
    target_size: [u32; 2],
    candidate_path: String,
    candidate_crop_offset: [i32; 2],
    candidate_crop_texture: Option<egui::TextureHandle>,
    candidate_crop_preview_sha: String,
    mask_path: String,
    model_handoff_mask_pending: bool,
    model_mask_scroll: Option<ModelMaskScrollScope>,
    feather: f32,
    opacity: f32,
    review_section: String,
    review_state: String,
    risk_id: String,
    risk_label: String,
    export_path: String,
    export_format: String,
    export_quality: u8,
    accepted_only: bool,
    textures: [Option<TextureHandle>; 2],
    preview_paths: [String; 2],
    zoom: f32,
    blend: f32,
    compare_mode: String,
    advanced: String,
    core_args: String,
    selection_start: Option<egui::Pos2>,
    host_busy: bool,
    cancel: Option<Arc<AtomicBool>>,
    preview_version: String,
    loaded_project: String,
    target_long_edge: u32,
    target_aspect_lock: bool,
    canvas_temporary: Option<PathBuf>,
    compare_base_version: String,
    content_viewport_height: f32,
    content_top: f32,
    checkpoint_button_rect: Option<[f32; 4]>,
    models: models::ModelPanel,
    quality: quality::QualityPanel,
    guarded_refine_core: Option<GuardedCoreIdentity>,
    connection_authority_blocked: bool,
    retouch: retouch::RetouchPanel,
    geometry: geometry::GeometryPanel,
    linked_geometry: linked_geometry::LinkedGeometryPanel,
    shaping_assist: shaping_assist::ShapingAssistPanel,
    finishing: finishing::FinishingPanel,
    retouch_view: String,
    retouch_controls: Value,
    props: prop_completion::PropPanel,
    edge_return: edge_return::EdgeReturn,
    face_preview: face_preview::FacePreview,
    edge_workflow: edge_workflow::EdgeWorkflow,
    photo_workflow: photo_workflow::PhotoWorkflow,
    fast: fast_preview::FastPreviewPanel,
    workflow: workflow_presets::WorkflowPanel,
    patch_view: String,
    patch_controls: Value,
    geometry_view: String,
    geometry_controls: Value,
    treatment: treatment::TreatmentPanel,
    harmony: harmony::HarmonyPanel,
    assist: assist::AssistPanel,
    execution: execution::ExecutionPanel,
    visual_review: visual_review::VisualReviewPanel,
    execution_view: String,
    execution_controls: Value,
}

impl Default for Workbench {
    fn default() -> Self {
        let settings_file = settings_path();
        let loaded = std::fs::read(&settings_file)
            .ok()
            .and_then(|v| serde_json::from_slice::<Settings>(&v).ok());
        let settings = loaded.unwrap_or_default();
        // Capture once so changing a setting cannot mix previously loaded
        // preset lists and the newly selected library in the same session.
        let active_presets_root = presets_root_at_start(
            &settings.shared_presets_dir,
            std::env::var_os("NATURAL_SHAPING_PRESETS_DIR"),
        );
        let edge_workflow = edge_workflow::EdgeWorkflow::at_start();
        let edge_trial = edge_workflow.trial_enabled();
        Self {
            visible: edge_trial,
            tab: if edge_trial { "edge-workflow" } else { "home" }.into(),
            one_click: one_click::OneClick::default(),
            core_args: serde_json::to_string(&settings.core_arguments)
                .unwrap_or_else(|_| "[]".into()),
            settings,
            settings_file,
            active_presets_root,
            project: String::new(),
            source: String::new(),
            name: String::new(),
            status: Value::Null,
            last_response: Value::Null,
            message: String::new(),
            error: false,
            pending: None,
            pending_patch_request: None,
            pending_workflow_draft: None,
            pending_workflow_source: None,
            pending_direct_management: None,
            model_favorite_pending: None,
            model_favorite_result: None,
            pending_quick_lighting: None,
            pending_quick_subject: None,
            pending_quick_authority: None,
            pending_quick_tab: None,
            pending_whole_frame_prepare: None,
            pending_restore_comparison: None,
            pending_model_candidate: None,
            pending_delivery_request: None,
            last_delivery_completed: false,
            #[cfg(test)]
            workflow_stage_rect: None,
            #[cfg(test)]
            restore_comparison_rect: None,
            busy_label: String::new(),
            actions: Vec::new(),
            selected_version: String::new(),
            selected_candidate: String::new(),
            selected_job: String::new(),
            note: String::new(),
            plan: String::new(),
            risks: String::new(),
            patch_rect: [0, 0, 512, 512],
            patch_padding: [64; 4],
            target_size: [768; 2],
            candidate_path: String::new(),
            candidate_crop_offset: [0, 0],
            candidate_crop_texture: None,
            candidate_crop_preview_sha: String::new(),
            mask_path: String::new(),
            model_handoff_mask_pending: false,
            model_mask_scroll: None,
            feather: 6.0,
            opacity: 1.0,
            review_section: "visual".into(),
            review_state: "passed".into(),
            risk_id: String::new(),
            risk_label: String::new(),
            export_path: String::new(),
            export_format: "PNG".into(),
            export_quality: 95,
            accepted_only: true,
            textures: [None, None],
            preview_paths: [String::new(), String::new()],
            zoom: 1.0,
            blend: 0.5,
            compare_mode: "并排".into(),
            advanced: "{\n  \"op\": \"status\"\n}".into(),
            selection_start: None,
            host_busy: false,
            cancel: None,
            preview_version: String::new(),
            loaded_project: String::new(),
            target_long_edge: 768,
            target_aspect_lock: true,
            canvas_temporary: None,
            compare_base_version: String::new(),
            content_viewport_height: 480.0,
            content_top: 0.0,
            checkpoint_button_rect: None,
            models: models::ModelPanel::default(),
            quality: quality::QualityPanel::default(),
            guarded_refine_core: None,
            connection_authority_blocked: false,
            retouch: retouch::RetouchPanel::default(),
            geometry: geometry::GeometryPanel::default(),
            linked_geometry: linked_geometry::LinkedGeometryPanel::default(),
            shaping_assist: shaping_assist::ShapingAssistPanel::default(),
            finishing: finishing::FinishingPanel::default(),
            retouch_view: "retouch".into(),
            retouch_controls: json!({}),
            props: prop_completion::PropPanel::default(),
            edge_return: edge_return::EdgeReturn::default(),
            face_preview: face_preview::FacePreview::default(),
            edge_workflow,
            photo_workflow: photo_workflow::PhotoWorkflow::default(),
            fast: fast_preview::FastPreviewPanel::default(),
            workflow: workflow_presets::WorkflowPanel::default(),
            patch_view: "patch".into(),
            patch_controls: json!({}),
            geometry_view: "controls".into(),
            geometry_controls: json!({}),
            treatment: treatment::TreatmentPanel::default(),
            harmony: harmony::HarmonyPanel::default(),
            assist: assist::AssistPanel::default(),
            execution: execution::ExecutionPanel::default(),
            visual_review: visual_review::VisualReviewPanel::default(),
            execution_view: "execute".into(),
            execution_controls: json!({}),
        }
    }
}

impl Workbench {
    fn switch_tab(&mut self, tab: &str) {
        if self.tab != tab {
            if let Some(scope) = self.pending_model_candidate.as_mut() { scope.valid = false; }
            if let Some(scope) = self.pending_restore_comparison.as_mut() { scope.valid = false; }
        }
        if self.tab != tab || !self.visible {
            self.model_mask_scroll = None;
            self.linked_geometry.hide_preflight_controls();
        }
        self.tab = tab.into();
    }

    pub fn shutdown(&mut self) {
        self.one_click.stop_repair();
        self.models.shutdown();
        self.visual_review.reset();
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
    pub fn invoke(
        &mut self,
        id: &str,
        params: Value,
        ctx: &egui::Context,
    ) -> Result<Value, String> {
        if id == "naturalShaping.inspect" {
            if !self.visible || self.tab != "geometry" || self.geometry_view != "linked" || self.linked_geometry.is_comparison() {
                self.linked_geometry.hide_preflight_controls();
            }
            let mut state =
                json!({"visible":self.visible,"tab":self.tab,"busy":self.pending.is_some()||self.host_busy,"project":self.project,"loaded_project":self.loaded_project,"selected_version":self.selected_version,"preview_version":self.preview_version,"preview_paths":self.preview_paths,"preview_dimensions":self.textures.iter().map(|t|t.as_ref().map(TextureHandle::size)).collect::<Vec<_>>(),"status":self.status,"response":public_response(&self.last_response),"message":self.message,"error":self.error,"models":self.models.inspect(),"quality":self.quality.inspect(),"retouch":self.retouch.inspect(),"geometry":self.geometry.inspect(),"linked_geometry":self.linked_geometry.inspect(),"shaping_assist":self.shaping_assist.inspect(),"finishing":self.finishing.inspect(),"retouch_view":self.retouch_view,"retouch_controls":self.retouch_controls,"props":self.props.inspect(),"fast_preview":self.fast.inspect(),"selected_workflow":self.selected_workflow_for_model(),"session_favorite_starting_point":self.model_favorite_for_inspect(),"selected_lighting_template":self.selected_lighting_template_for_model(),"patch_view":self.patch_view,"patch_controls":self.patch_controls,"geometry_view":self.geometry_view,"geometry_controls":self.geometry_controls,"treatment":self.treatment.inspect(),"harmony":self.harmony.inspect(),"assist":self.assist.inspect(),"execution":self.execution.inspect(),"visual_review":self.visual_review.inspect(),"execution_view":self.execution_view,"execution_controls":self.execution_controls,"controls":{"checkpoint_button_rect":self.checkpoint_button_rect}});
            if self.tab == "edge-return" && self.visible {
                state["edge_return"] = self.edge_return.inspect();
            }
            if self.tab == "edge-workflow" && self.visible {
                state["edge_workflow"] = self.edge_workflow.inspect();
            }
            if self.tab == "photo-workflow" && self.visible {
                state["photo_workflow"] = self.photo_workflow.inspect();
                if matches!(self.busy_label.as_str(), photo_workflow::PREPARE | photo_workflow::READ | photo_workflow::RENDER | photo_workflow::ACCEPT)
                    && let Some(result) = state["response"].get_mut("result").and_then(Value::as_object_mut)
                {
                    result.remove("prompt");
                }
            }
            if self.tab == "one-click" && self.visible {
                state["one_click"] = self.one_click.inspect();
            }
            return Ok(state);
        }
        if id == "naturalShaping.configure" {
            if let Some(scope)=self.pending_model_candidate.as_mut() {scope.valid=false;}
            self.settings = serde_json::from_value(params).map_err(|e| e.to_string())?;
            self.core_args =
                serde_json::to_string(&self.settings.core_arguments).map_err(|e| e.to_string())?;
            self.save_settings()?;
            return Ok(json!({"configured":true}));
        }
        if id == "naturalShaping.execute" {
            if let Some(scope)=self.pending_model_candidate.as_mut() {scope.valid=false;}
            self.last_delivery_completed=false;
            let mut request = params.get("request").cloned().unwrap_or(params);
            if let Some(scope)=self.pending_restore_comparison.as_mut() {scope.valid=false;}
            if s(&request,"op")=="read_session_favorite" {
                let subject=model_favorite_subject_arg(&request)?;
                self.start_model_favorite(subject,ctx)?;
                return Ok(json!({"pending":true}));
            }
            if matches!(
                s(&request, "op"),
                "inspection_prepare"
                    | "treatment_prepare"
                    | "execution_reference_options"
                    | "execution_prepare"
            ) && request.get("profile_path").is_some()
            {
                // External automation gets a narrower reference-read scope than a native
                // user-selected profile. authorize_automation validates this directory.
                let parent = Path::new(&self.settings.aesthetic_profile_path)
                    .parent()
                    .ok_or("审美档案缺少父目录")?;
                request["profile_read_root"] = json!(parent);
            }
            if is_model_operation(s(&request, "op")) {
                self.models
                    .start(&self.settings, request, &self.project, ctx)?;
                return Ok(json!({"pending":true,"scope":"models"}));
            }
            self.start(request, ctx)?;
            return Ok(json!({"pending":true}));
        }
        if let Some((_, _, tab)) = MENU_ITEMS.iter().find(|(item, _, _)| *item == id) {
            self.switch_tab(tab);
            self.visible = true;
            ctx.request_repaint();
            return Ok(json!({"window":"natural-shaping","tab":tab}));
        }
        Err(format!("Unknown Natural Shaping command: {id}"))
    }

    /// Token-scoped automation cannot reconfigure executables or escape either the trusted
    /// Natural Shaping project root or the host's explicit read/write capability roots.
    pub fn authorize_automation(
        &self,
        id: &str,
        params: &Value,
        read_root: Option<&Path>,
        write_root: Option<&Path>,
    ) -> Result<(), String> {
        if id == "naturalShaping.configure" {
            return Err("自动化不能更改自然美型的核心程序或配置；请通过设置菜单配置".into());
        }
        if id == "naturalShaping.inspect" {
            if !self.project.is_empty() {
                require_within(
                    Path::new(&self.project),
                    Path::new(&self.settings.project_root),
                )?;
                require_within(
                    Path::new(&self.project),
                    read_root.ok_or("未设置自动化读取目录")?,
                )?;
            }
            if self.models.has_loaded_data() {
                require_within(
                    Path::new(&self.settings.model_root),
                    read_root.ok_or("未设置自动化读取目录")?,
                )?;
            }
            return Ok(());
        }
        if id != "naturalShaping.execute" {
            return Ok(());
        }
        let request = params.get("request").unwrap_or(params);
        if request.get("_cancel_file").is_some() {
            return Err("取消文件由自然美型内部管理".into());
        }
        if request.get("profile_read_root").is_some() {
            return Err("审美参考读取范围由自然美型内部指定".into());
        }
        let op = request
            .get("op")
            .and_then(Value::as_str)
            .ok_or("缺少核心操作")?;
        if op == face_preview::OP {
            return Err("人脸液化请在工作台选择母图、标记和预览目录。".into());
        }
        if op == edge_return::OP {
            return Err("边缘回贴请通过工作台，选择已保存的母版、候选和新的样张路径。".into());
        }
        if matches!(op, edge_workflow::PREPARE | edge_workflow::READ | edge_workflow::RENDER | edge_workflow::ACCEPT) {
            return Err("扩图任务请通过工作台选择文件并确认运行。".into());
        }
        if matches!(op, photo_workflow::PREPARE | photo_workflow::READ | photo_workflow::RENDER) {
            return Err("预设修图请通过工作台选择类别、原片和本图方案。".into());
        }
        if op=="read_session_favorite" {
            if params.get("request").is_some() && params.as_object().is_none_or(|m|m.len()!=1) {return Err("仅允许常用起点请求".into());}
            let subject=model_favorite_subject_arg(request)?;
            self.model_favorite_scope(subject)?;
            require_within(Path::new(&self.project),Path::new(&self.settings.project_root))?;
            require_within(Path::new(&self.project),read_root.ok_or("未设置自动化读取目录")?)?;
            return Ok(());
        }
        if matches!(
            op,
            "geometry_defaults"
                | "geometry_preview"
                | "render_stack_defaults"
                | "render_stack_preview"
        ) {
            let allowed = if matches!(op, "geometry_defaults" | "render_stack_defaults") {
                &["op", "project", "expected_version"][..]
            } else if op == "render_stack_preview" {
                &[
                    "op",
                    "project",
                    "expected_version",
                    "base_version",
                    "operations",
                    "mask_id",
                ][..]
            } else {
                &[
                    "op",
                    "project",
                    "expected_version",
                    "drags",
                    "scope",
                    "control_regions",
                    "strength",
                    "mask_id",
                    "feather",
                ][..]
            };
            if request
                .as_object()
                .is_some_and(|r| r.keys().any(|key| !allowed.contains(&key.as_str())))
            {
                return Err("美型自动化仅接受控制点、关联区域和项目内蒙版编号".into());
            }
        }
        if treatment::handles_response(op) {
            let mut allowed = vec!["op", "project", "expected_version"];
            allowed.extend_from_slice(match op {
                "treatment_prepare" => {
                    &["style", "objectives", "guides", "plan_id", "profile_path"][..]
                }
                "treatment_confirm" => &["treatment_id"][..],
                "treatment_state" => &["treatment_id", "comparison_id", "version_id"][..],
                "treatment_compare" => &["treatment_id", "version_ids"][..],
                "treatment_record" => &[
                    "comparison_id",
                    "observations",
                    "reviewer",
                    "observed_assets",
                ][..],
                "treatment_repair" => &[
                    "comparison_id",
                    "version_id",
                    "objective_id",
                    "issue_id",
                    "padding",
                    "target_size",
                ][..],
                "treatment_recheck" => {
                    &["comparison_id", "version_id", "objective_id", "issue_id"][..]
                }
                _ => &[],
            });
            if request
                .as_object()
                .is_some_and(|r| r.keys().any(|key| !allowed.contains(&key.as_str())))
            {
                return Err("方案评审仅接受项目内方案、候选和证据编号；审美档案由设置限定".into());
            }
        }
        if execution::handles_response(op)
            || visual_review::handles_response(op)
            || harmony::handles_response(op)
            || assist::handles_response(op)
            || linked_geometry::allowed_fields(op).is_some()
            || shaping_assist::allowed_fields(op).is_some()
            || finishing::allowed_fields(op).is_some()
            || prop_completion::allowed_fields(op).is_some()
            || fast_preview::allowed_fields(op).is_some()
        {
            self.authorize_workflow_automation(op, request, read_root, write_root)?;
        }
        if op == "quality_mask_inspect"
            && request.as_object().is_none_or(|v| {
                v.keys().any(|key| {
                    ![
                        "op",
                        "project",
                        "expected_version",
                        "job_id",
                        "mask_id",
                        "rect",
                    ]
                    .contains(&key.as_str())
                })
            })
        {
            return Err("蒙版检查仅接受当前项目、任务、蒙版和原图裁框".into());
        }
        if is_model_operation(op) {
            return self.authorize_model_automation(op, request, read_root, write_root);
        }
        if op == "capabilities" {
            return Ok(());
        }
        if ![
            "create",
            "open",
            "status",
            "checkpoint",
            "prepare_patch",
            "import_candidate",
            "composite",
            "adopt",
            "review",
            "risk",
            "plan",
            "confirm_plan",
            "export",
            "export_psd",
            "preview",
            "verify",
            "version_snapshot",
            "quality_state",
            "quality_mask_inspect",
            "quality_patch_probe",
            "region_mask",
            "plan_preview",
            "patch_preview",
            "quality_report",
            "issue_add",
            "issue_update",
            "issue_prepare",
            "preset_list",
            "preset_save",
            "preset_apply",
            "retouch_defaults",
            "retouch_preview",
            "retouch_heal",
            "geometry_defaults",
            "geometry_preview",
            "linked_geometry_defaults",
            "linked_geometry_preview",
            "finishing_defaults",
            "finishing_preview",
            "resize_prepare",
            "resize_preview",
            "resize_review",
            "resize_export",
            "prop_prepare",
            "prop_state",
            "prop_candidate_preview",
            "prop_stage",
            "fast_preview",
            "fast_preview_status",
            "fast_preview_clear",
            "render_stack_defaults",
            "render_stack_preview",
            "treatment_prepare",
            "treatment_confirm",
            "treatment_state",
            "treatment_compare",
            "treatment_record",
            "treatment_repair",
            "treatment_recheck",
            "execution_recipes",
            "execution_reference_options",
            "execution_prepare",
            "execution_preview",
            "execution_submit",
            "execution_stage",
            "execution_state",
            "visual_review_prepare",
            "visual_review_claim",
            "visual_review_complete",
            "visual_review_state",
            "visual_review_cancel",
            "visual_review_reopen",
            "lighting_defaults",
            "lighting_preview",
            "selective_color_defaults",
            "selective_color_preview",
            "region_assist_capabilities",
            "region_assist_prepare",
            "region_assist_import",
            "region_assist_refine",
            "region_assist_confirm",
            "region_assist_state",
            "shaping_assist_prepare",
            "shaping_assist_import",
            "shaping_assist_confirm",
            "shaping_assist_state",
            "shaping_variants_prepare",
            "shaping_variants_preview",
            "connection_finish_inspect",
            "connection_finish_preview",
            "connection_finish_state",
            "registration_suggest",
            "registration_preview",
            "registration_preflight",
            "registration_state",
            "repair_strategy_options",
            "repair_strategy_prepare",
            "repair_strategy_preview",
            "repair_strategy_stage",
            "repair_strategy_record",
            "repair_strategy_state",
            "repair_strategy_cancel",
            "inspection_guide",
            "inspection_prepare",
            "inspection_record",
            "inspection_status",
        ]
        .contains(&op)
        {
            return Err("自动化操作未在允许列表中".into());
        }
        let project = request
            .get("project")
            .and_then(Value::as_str)
            .ok_or("自动化操作必须指定项目目录")?;
        let configured = Path::new(&self.settings.project_root);
        let read = read_root.ok_or("未设置自动化读取目录")?;
        require_within(Path::new(project), configured)?;
        require_within(Path::new(project), read)?;
        if !matches!(
            op,
            "status"
                | "open"
                | "quality_state"
                | "quality_mask_inspect"
                | "quality_patch_probe"
                | "preset_list"
                | "retouch_defaults"
                | "geometry_defaults"
                | "linked_geometry_defaults"
                | "finishing_defaults"
                | "render_stack_defaults"
                | "treatment_state"
                | "prop_state"
                | "execution_state"
                | "execution_recipes"
                | "visual_review_state"
                | "lighting_defaults"
                | "region_assist_capabilities"
                | "region_assist_state"
                | "shaping_assist_state"
                | "shaping_variants_prepare"
                | "connection_finish_state"
                | "registration_state"
                | "repair_strategy_options"
                | "repair_strategy_state"
                | "inspection_guide"
                | "inspection_status"
        ) {
            require_within(
                Path::new(project),
                write_root.ok_or("未设置自动化写入目录")?,
            )?;
        }
        if let Some(path) = request.get("profile_path").and_then(Value::as_str) {
            if !matches!(
                op,
                "inspection_prepare"
                    | "treatment_prepare"
                    | "execution_reference_options"
                    | "execution_prepare"
            ) || !self.settings.aesthetic_profile_enabled
                || resolved_path(Path::new(path))?
                    != resolved_path(Path::new(&self.settings.aesthetic_profile_path))?
            {
                return Err("自动化仅可读取设置中已启用的个人审美档案".into());
            }
            require_within(Path::new(path), read)?;
            require_within(Path::new(path).parent().ok_or("审美档案缺少父目录")?, read)?;
        }
        for key in ["source", "image", "mask"] {
            if let Some(path) = request.get(key).and_then(Value::as_str) {
                require_within(Path::new(path), configured)?;
                require_within(Path::new(path), read)?;
            }
        }
        if let Some(path) = request.get("destination").and_then(Value::as_str) {
            require_within(Path::new(path), configured)?;
            require_within(Path::new(path), write_root.ok_or("未设置自动化写入目录")?)?;
        }
        if let Some(path) = request.get("output_directory").and_then(Value::as_str) {
            if op != "resize_export" {
                return Err("此操作不接受导出目录".into());
            }
            require_within(Path::new(path), configured)?;
            require_within(Path::new(path), write_root.ok_or("未设置自动化写入目录")?)?;
        }
        if let Some(cli) = request.get("photocraft_cli").and_then(Value::as_str)
            && (op != "finishing_preview"
                || resolved_path(Path::new(cli))?
                    != resolved_path(Path::new(&self.settings.photocraft_cli))?)
        {
            return Err("画质收尾仅可调用设置中的 PhotoCraft CLI".into());
        }
        if let Some(cli) = request.get("cli").and_then(Value::as_str)
            && (op != "export_psd"
                || resolved_path(Path::new(cli))?
                    != resolved_path(Path::new(&self.settings.photocraft_cli))?)
        {
            return Err("自动化仅可使用设置中已配置的 PhotoCraft CLI".into());
        }
        Ok(())
    }

    fn authorize_workflow_automation(
        &self,
        op: &str,
        request: &Value,
        read_root: Option<&Path>,
        write_root: Option<&Path>,
    ) -> Result<(), String> {
        let fields: &[&str] = if let Some(fields) = harmony::allowed_fields(op) {
            fields
        } else if let Some(fields) = assist::allowed_fields(op) {
            fields
        } else if let Some(fields) = fast_preview::allowed_fields(op) {
            fields
        } else if let Some(fields) = prop_completion::allowed_fields(op) {
            fields
        } else if let Some(fields) = finishing::allowed_fields(op) {
            fields
        } else if let Some(fields) = shaping_assist::allowed_fields(op) {
            fields
        } else if let Some(fields) = linked_geometry::allowed_fields(op) {
            fields
        } else {
            match op {
                "execution_recipes" => &["style", "kind", "conditions"],
                "execution_reference_options" => &["treatment_id", "profile_path"],
                "execution_prepare" => &[
                    "treatment_id",
                    "objective_ids",
                    "recipe_ids",
                    "conditions",
                    "target_size",
                    "references",
                    "profile_path",
                ],
                "execution_preview" => &["execution_id", "objective_id", "parameters"],
                "execution_submit" => {
                    &["execution_id", "objective_id", "model_root", "provider_ids"]
                }
                "execution_stage" => &["execution_id", "objective_id", "candidate_id", "feather"],
                "execution_state" => &["execution_id"],
                "visual_review_prepare" => &["comparison_id", "version_id"],
                "visual_review_claim" => &["review_id"],
                "visual_review_complete" => &[
                    "review_id",
                    "claim_token",
                    "observations",
                    "observed_assets",
                    "reviewer",
                    "observed_reference_ids",
                ],
                "visual_review_state" => &["review_id"],
                "visual_review_cancel" | "visual_review_reopen" => &["review_id", "reason"],
                _ => return Err("未知的执行或看图操作".into()),
            }
        };
        if request.as_object().is_none_or(|r| {
            r.keys().any(|k| {
                !["op", "project", "expected_version"].contains(&k.as_str())
                    && !fields.contains(&k.as_str())
            })
        }) {
            return Err(
                "执行与复核仅接受当前任务、项目内候选和结构化观察；不允许外部路径或配置字段".into(),
            );
        }
        let project = request
            .get("project")
            .and_then(Value::as_str)
            .ok_or("必须指定项目目录")?;
        if !self.project.is_empty() && !models::same_project(project, &self.project) {
            return Err("执行与复核必须绑定当前项目".into());
        }
        if op == "execution_submit" {
            let model_root = request
                .get("model_root")
                .and_then(Value::as_str)
                .ok_or("提交生成必须指定已配置的模型目录")?;
            if resolved_path(Path::new(model_root))?
                != resolved_path(Path::new(&self.settings.model_root))?
            {
                return Err("不能选择其他模型数据目录".into());
            }
            require_within(
                Path::new(model_root),
                read_root.ok_or("未设置自动化读取目录")?,
            )?;
            require_within(
                Path::new(model_root),
                write_root.ok_or("未设置自动化写入目录")?,
            )?;
        }
        Ok(())
    }

    fn authorize_model_automation(
        &self,
        op: &str,
        request: &Value,
        read_root: Option<&Path>,
        write_root: Option<&Path>,
    ) -> Result<(), String> {
        if op == "model_config_save" {
            return Err("自动化不能更改模型配置；请通过模型配置菜单修改".into());
        }
        if ![
            "model_config_get",
            "model_probe",
            "generation_enqueue",
            "generation_status",
            "generation_pause",
            "generation_resume",
            "generation_cancel",
            "generation_retry",
            "generation_claim",
            "generation_complete",
            "generation_fail",
        ]
        .contains(&op)
        {
            return Err("模型操作未在自动化允许列表中".into());
        }
        let root = request
            .get("model_root")
            .and_then(Value::as_str)
            .ok_or("模型操作必须指定可信模型数据目录")?;
        if resolved_path(Path::new(root))? != resolved_path(Path::new(&self.settings.model_root))? {
            return Err("自动化不能选择其他模型数据目录".into());
        }
        let read = read_root.ok_or("未设置自动化读取目录")?;
        let write = write_root.ok_or("未设置自动化写入目录")?;
        require_within(Path::new(root), read)?;
        require_within(Path::new(root), write)?;
        if op.starts_with("generation_") {
            if self.project.is_empty() {
                return Err("请先打开当前项目".into());
            }
            require_within(
                Path::new(&self.project),
                Path::new(&self.settings.project_root),
            )?;
            require_within(Path::new(&self.project), read)?;
            require_within(Path::new(&self.project), write)?;
            if let Some(project) = request.get("project").and_then(Value::as_str)
                && !models::same_project(project, &self.project)
            {
                return Err("生成操作必须属于当前项目".into());
            }
            if matches!(op, "generation_enqueue" | "generation_status")
                && request.get("project").and_then(Value::as_str).is_none()
            {
                return Err("生成提交与状态操作必须指定当前项目".into());
            }
            if let Some(task_id) = request.get("task_id").and_then(Value::as_str)
                && !self.models.known_task(task_id, &self.project)
            {
                return Err("任务不属于当前已加载的项目队列；请先刷新当前项目任务".into());
            }
            if let Some(image) = request.get("image").and_then(Value::as_str) {
                require_within(Path::new(image), Path::new(&self.settings.project_root))?;
                require_within(Path::new(image), read)?;
            }
        }
        Ok(())
    }

    pub fn take_actions(&mut self) -> Vec<HostAction> {
        std::mem::take(&mut self.actions)
    }
    pub fn host_finished(&mut self, result: Result<Value, String>, ctx: &egui::Context) {
        self.host_busy = false;
        match result {
            Ok(request) => {
                if let Err(e) = self.start(request, ctx) {
                    if let Some(path) = self.canvas_temporary.take() {
                        let _ = std::fs::remove_file(path);
                    }
                    self.fail(e);
                }
            }
            Err(e) => {
                if let Some(path) = self.canvas_temporary.take() {
                    let _ = std::fs::remove_file(path);
                }
                self.fail(e);
            }
        }
    }

    fn fail(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.error = true;
    }
    fn model_favorite_scope(&self,subject:&str)->Result<ModelFavoriteScope,String> {
        if self.workflow.model_favorite_subject()!=Some(subject) {return Err("请先由用户明确选择本会话主体类别。".into());}
        let base=self.current();
        if self.project.is_empty() || self.project!=self.loaded_project || base.is_empty() || self.selected_version!=base {return Err("请先打开并选中当前项目母版。".into());}
        let source=fast_source_snapshot(&self.status,&self.project,&base).ok_or("当前项目或母版身份不可核验。")?;
        Ok(ModelFavoriteScope{project:self.project.clone(),base,source,subject:subject.into(),valid:true})
    }
    fn reconcile_model_favorite(&mut self) {
        let project=self.project.clone();let loaded=self.loaded_project.clone();let base=self.current();let selected=self.selected_version.clone();
        let source=fast_source_snapshot(&self.status,&project,&base);let subject=self.workflow.model_favorite_subject().map(str::to_owned);
        let matches=|s:&ModelFavoriteScope| s.valid && s.project==project && project==loaded && s.base==base && selected==base && source.as_ref()==Some(&s.source) && subject.as_deref()==Some(s.subject.as_str());
        if self.model_favorite_pending.as_ref().is_some_and(|s| !matches(s))
            && let Some(pending) = self.model_favorite_pending.as_mut()
        {
            pending.valid = false;
        }
        if self.model_favorite_result.as_ref().is_some_and(|(s,_)|!matches(s)) {self.model_favorite_result=None;}
    }
    fn model_favorite_for_inspect(&mut self)->Value {
        self.reconcile_model_favorite();
        if self.pending.is_some() || self.host_busy {return Value::Null;}
        self.model_favorite_result.as_ref().map_or(Value::Null,|(_,value)|value.clone())
    }
    fn start_model_favorite(&mut self,subject:&str,ctx:&egui::Context)->Result<(),String> {
        if self.pending.is_some() || self.host_busy {return Err("请等待当前项目操作完成。".into());}
        let scope=self.model_favorite_scope(subject)?;
        if !Path::new(&self.settings.core_executable).is_file() {return Err("常用起点暂不可用。".into());}
        let root=settings_path().parent().unwrap_or_else(||Path::new(".")).join("personal-presets");
        let mut request=json!({"op":"workflow_preset_favorite_load","project":scope.project,"expected_version":scope.base,"subject_kind":subject,"library_root":root});
        bind_explicit_personal_presets_root(&mut request,self.active_presets_root.as_deref()).map_err(|_|"常用起点暂不可用。")?;
        let config=self.settings.clone();let preferred=scope.base.clone();let repaint=ctx.clone();
        let cancelled=Arc::new(AtomicBool::new(false));self.cancel=Some(Arc::clone(&cancelled));
        let(tx,rx)=mpsc::channel();std::thread::spawn(move||{
            let result=run_task(&config,&request,&cancelled,&preferred,"",None);
            let _=tx.send(result);repaint.request_repaint();
        });
        self.model_favorite_result=None;self.model_favorite_pending=Some(scope);self.pending=Some(rx);self.busy_label="read_session_favorite".into();
        self.message="正在读取本会话类别的常用起点。".into();self.error=false;ctx.request_repaint();Ok(())
    }
    fn clear_project_state(&mut self) {
        if let Some(scope)=self.pending_model_candidate.as_mut() {scope.valid=false;}
        self.last_delivery_completed=false;
        if let Some(scope)=self.pending_restore_comparison.as_mut() {scope.valid=false;}
        self.model_favorite_result=None;
        if let Some(scope)=self.model_favorite_pending.as_mut(){scope.valid=false;}
        self.workflow.sync("", "");
        self.quality.reset();
        self.guarded_refine_core = None;
        self.retouch.reset();
        self.geometry.reset();
        self.linked_geometry.reset();
        self.shaping_assist.reset();
        self.finishing.reset();
        self.props.reset();
        self.fast.reset();
        self.treatment.reset();
        self.execution.reset();
        self.visual_review.reset();
        self.harmony.reset();
        self.connection_authority_blocked = false;
        self.assist.reset();
        self.status = Value::Null;
        self.last_response = Value::Null;
        self.candidate_crop_texture = None;
        self.candidate_crop_preview_sha.clear();
        self.candidate_crop_offset = [0, 0];
        self.selected_version.clear();
        self.selected_job.clear();
        self.selected_candidate.clear();
        self.mask_path.clear();
        self.model_handoff_mask_pending = false;
        self.model_mask_scroll = None;
        self.textures = [None, None];
        self.preview_paths = [String::new(), String::new()];
        self.preview_version.clear();
        self.loaded_project.clear();
        self.plan.clear();
        self.risks.clear();
        self.compare_base_version.clear();
    }
    fn current(&self) -> String {
        self.status
            .get("current_version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .into()
    }
    fn versions(&self) -> Vec<Value> {
        self.status
            .get("versions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }
    fn request(&self, op: &str) -> Value {
        json!({"op":op,"project":self.project})
    }
    fn run(&mut self, request: Value, ctx: &egui::Context) {
        if let Some(scope)=self.pending_model_candidate.as_mut() {scope.valid=false;}
        self.last_delivery_completed=false;
        if let Some(scope)=self.pending_restore_comparison.as_mut() {scope.valid=false;}
        if is_model_operation(s(&request, "op")) {
            if let Err(e) = self
                .models
                .start(&self.settings, request, &self.project, ctx)
            {
                self.models.message = e;
                self.models.error = true;
            }
            return;
        }
        if let Err(e) = self.start(request, ctx) {
            self.fail(e);
        }
    }

    pub fn start(&mut self, mut request: Value, ctx: &egui::Context) -> Result<(), String> {
        if let Some(scope)=self.pending_model_candidate.as_mut() {scope.valid=false;}
        self.last_delivery_completed=false;
        if let Some(scope)=self.pending_restore_comparison.as_mut() {scope.valid=false;}
        // The saved category favorite can change even when a library operation
        // later fails or conflicts. Never revive a previously projected value,
        // including a read already in flight, after a local mutation starts.
        if matches!(s(&request,"op"),"workflow_preset_favorite_set"|"workflow_preset_favorite_save"|"workflow_preset_favorite_delete") {
            self.model_favorite_result=None;
            if let Some(scope)=self.model_favorite_pending.as_mut(){scope.valid=false;}
        }
        if self.pending.is_some() || self.host_busy {
            return Err("请等待当前项目操作完成".into());
        }
        bind_explicit_personal_presets_root(
            &mut request,
            self.active_presets_root.as_deref(),
        )?;
        if !Path::new(&self.settings.core_executable).is_file() {
            return Err("请在“设置”中指定自然美型核心程序".into());
        }
        if s(&request, "op") == "patch_preview" && patch_binding::normalized(&request).is_none() {
            return Err("回贴请求参数无效，未运行核心或生成版本。".into());
        }
        let workflow_source=if matches!(s(&request,"op"),"workflow_preset_load" | "workflow_preset_favorite_load") {
            let project=s(&request,"project");let base=s(&request,"expected_version");
            if project!=self.loaded_project {return Err("请先刷新当前项目，再载入组合。".into());}
            Some(fast_source_snapshot(&self.status,project,base).ok_or("当前项目或母版信息不完整；请刷新后载入组合。")?)
        } else {None};
        if let Some(project) = request.get("project").and_then(Value::as_str) {
            if self.loaded_project != project {
                self.clear_project_state();
            }
            self.project = project.into();
        }
        self.linked_geometry.submitted(&request);
        self.shaping_assist.submitted(&request);
        self.finishing.submitted(&request);
        if s(&request, "op") == "quality_source_preview" {
            self.quality.clear_source_locator();
        }
        self.busy_label = request
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("operation")
            .into();
        let config = self.settings.clone();
        let preferred_version = self.selected_version.clone();
        let comparison_base = staged_comparison_base(&request, &self.compare_base_version);
        if (harmony::handles_response(s(&request, "op")) && !s(&request, "op").starts_with("lighting_template_"))
            || linked_geometry::handles_response(s(&request, "op"))
        {
            self.compare_base_version = comparison_base.clone();
        }
        let cleanup = if s(&request, "op").starts_with("lighting_template_") { None } else { self.canvas_temporary.take() };
        let repaint = ctx.clone();
        if s(&request, "op") == "patch_preview" { self.quality.clear_review(); }
        self.pending_patch_request = (s(&request, "op") == "patch_preview").then(|| request.clone());
        self.pending_workflow_draft = matches!(s(&request,"op"), "workflow_preset_load" | "workflow_preset_favorite_load")
            .then(|| (self.quality.workflow_draft_identity(), self.fast.workflow_identity()));
        self.pending_workflow_source=workflow_source;
        self.pending_direct_management = matches!(s(&request,"op"), "workflow_preset_favorite_save" | "workflow_preset_favorite_delete").then(|| request.clone());
        self.pending_whole_frame_prepare = (s(&request,"op")=="treatment_prepare" && request["require_no_existing_plan"]==true).then(||request.clone());
        self.pending_delivery_request=matches!(s(&request,"op"),"export"|"export_psd").then(||DeliveryRequestScope {
            project:self.project.clone(),project_id:s(&self.status,"project_id").into(),
            version:if s(&request,"version_id").is_empty(){self.current()}else{s(&request,"version_id").into()},
            destination:s(&request,"destination").into(),
            format:if s(&request,"op")=="export_psd" {"PSD".into()}else if s(&request,"format").is_empty(){"PNG".into()}else{s(&request,"format").to_uppercase()},
            accepted:request.get("require_accepted").and_then(Value::as_bool).unwrap_or(true),
        });
        let cancelled = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancelled));
        let (tx, rx) = mpsc::channel();
        let expected_guard = self.guarded_refine_core.clone();
        std::thread::spawn(move || {
            let result = run_task(
                &config,
                &request,
                &cancelled,
                &preferred_version,
                &comparison_base,
                expected_guard.as_ref(),
            );
            if let Some(path) = cleanup {
                let _ = std::fs::remove_file(path);
            }
            let _ = tx.send(result);
            repaint.request_repaint();
        });
        self.pending = Some(rx);
        self.message.clear();
        self.error = false;
        ctx.request_repaint();
        Ok(())
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        self.reconcile_model_candidate_handoff();
        if let Some(scope)=self.pending_restore_comparison.as_ref()
            && !self.restore_comparison_scope_matches(scope, &self.status)
            && let Some(scope) = self.pending_restore_comparison.as_mut()
        {
            scope.valid = false;
        }
        // Host automation may tick without drawing a workbench frame.
        self.reconcile_selected_workflow();
        self.reconcile_selected_lighting_template();
        self.reconcile_model_favorite();
        self.models.tick(
            &self.settings,
            &self.project,
            self.visible && self.tab == "models",
            ctx,
        );
        self.reconcile_model_candidate_handoff();
        let received = self.pending.as_ref().and_then(|r| match r.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("项目操作进程意外结束".into())),
            Err(mpsc::TryRecvError::Empty) => None,
        });
        if let Some(result) = received {
            self.pending = None;
            self.cancel = None;
            let core_response = result.as_ref().ok().map(|done| &done.response);
            self.edge_workflow.record_result(&self.busy_label, core_response);
            let patch_request = self.pending_patch_request.take();
            let workflow_draft = self.pending_workflow_draft.take();
            let workflow_source = self.pending_workflow_source.take();
            let direct_management = self.pending_direct_management.take();
            let quick_lighting = self.pending_quick_lighting.take();
            let quick_subject = self.pending_quick_subject.take();
            let quick_authority = self.pending_quick_authority.take();
            let quick_tab = self.pending_quick_tab.take();
            let whole_frame_prepare = self.pending_whole_frame_prepare.take();
            let delivery_request = self.pending_delivery_request.take();
            let restore_comparison = self.pending_restore_comparison.take();
            if let Some(scope)=self.pending_model_candidate.take() {
                match result {
                    Ok(done) if scope.valid && done.project==scope.project
                        && self.model_candidate_scope_matches(&scope,&self.status)
                        && done.response["ok"]==true
                        && self.model_candidate_scope_matches(&scope,&done.response["result"])
                        && done.status.as_ref().is_some_and(|status|self.model_candidate_scope_matches(&scope,status)) => {
                            self.apply_model_candidate(&scope);
                        }
                    _ => self.fail("当前项目、母版或模型候选已变化或无法核验；未进入回贴，请刷新后重试。"),
                }
                ctx.request_repaint();return;
            }
            if let Some(scope)=restore_comparison {
                match result {
                    Ok(done) if scope.valid && done.project==scope.project
                        && self.restore_comparison_scope_matches(&scope,&self.status)
                        && done.status.as_ref().is_some_and(|st| self.restore_comparison_scope_matches(&scope,st))
                        && self.restore_comparison_scope_matches(&scope,&done.response["result"])
                        && done.response["ok"]==true && done.preview_version==scope.candidate
                        && done.preview_errors.is_empty() && restore_comparison_pixels_match(&scope,&done.previews) => {
                            let mut textures:[Option<TextureHandle>;2]=[None,None];
                            for p in done.previews {
                                textures[p.slot]=Some(ctx.load_texture(format!("natural-shaping-restore-{}",p.slot),
                                    egui::ColorImage::from_rgba_unmultiplied([p.width,p.height],&p.pixels),egui::TextureOptions::LINEAR));
                            }
                            let opened=match (&textures[0],&textures[1]) {
                                (Some(before),Some(after))=>self.harmony.restore_comparison(&scope.project,&scope.base,&scope.candidate,before,after),
                                _=>false,
                            };
                            if opened {
                                self.textures=textures;self.preview_paths=scope.paths.clone();
                                self.preview_version=scope.candidate.clone();self.compare_base_version=scope.base.clone();
                                if let Some(status)=done.status {self.status=status;}
                                self.message="已载入所选暂存版与它的本步输入；尚未认可或采用。".into();self.error=false;
                            } else {self.fail("对照来源不可核验，已保留当前草稿；请刷新后重试。");}
                        }
                    Err(_)=>self.fail("未能安全载入对照：请确认候选技术检查已通过、核心支持版本核验且项目来源未变化。草稿已保留。"),
                    _=>self.fail("项目、版本或光色草稿已变化，未载入旧对照；请刷新后重试。"),
                }
                ctx.request_repaint();return;
            }
            match result {
                Err(e) => {
                    if self.busy_label=="read_session_favorite" {
                        self.model_favorite_pending=None;self.model_favorite_result=None;
                        self.fail("常用起点不可读取，请检查本会话类别与常用设置。");ctx.request_repaint();return;
                    }
                    if whole_frame_prepare.is_some() {
                        self.treatment.aborted("未能生成确认图；当前草稿已保留，请刷新项目并检查是否已有方案。");
                        self.fail("未能生成确认图；当前草稿已保留，请刷新项目并检查是否已有方案。");
                        ctx.request_repaint();return;
                    }
                    if quick_lighting.is_some() {
                        self.fail("全图光色暂存失败；请检查当前确认方案、项目状态和图像格式，高位深图像需编辑器处理。");
                        ctx.request_repaint();return;
                    }
                    if self.busy_label.starts_with("lighting_template_") {
                        self.harmony.lighting_template_aborted();
                        self.last_response = Value::Null;
                        // The core error can include private library paths or labels;
                        // the workbench message is visible to authorized automation.
                        self.fail("分区光色模板操作失败；请检查预设库和输入后重试。");
                        ctx.request_repaint();
                        return;
                    }
                    if matches!(self.busy_label.as_str(), "tone_preset_update" | "tone_preset_delete") {
                        self.fast.preset_management_failed(&e);
                        self.last_response = Value::Null;
                        self.fail(e);
                        ctx.request_repaint();
                        return;
                    }
                    if self.busy_label.starts_with("workflow_preset_") {
                        self.workflow.aborted();
                        self.last_response = Value::Null;
                        if self.busy_label == "workflow_preset_favorite_save" {
                            self.fail("无法确认常用组合是否保存；请读取组合核对，并检查任务文字、名称和预设库。");
                        } else if self.busy_label == "workflow_preset_favorite_delete" {
                            self.fail("无法确认组合是否删除；请重新读取组合核对，已变化的条目不会被删除。");
                        } else if self.busy_label.starts_with("workflow_preset_favorite_") {
                            self.fail("常用组合未设置、已失效或预设库不可用；请在组合预设中检查后重试。");
                        } else { self.fail(&e); }
                        ctx.request_repaint();
                        return;
                    }
                    let e = candidate_crop_core_error(&self.busy_label, &e);
                    if self.busy_label == mixed_preflight::OP {
                        self.linked_geometry.preflight_failed(&e);
                        self.fail(mixed_preflight::friendly_error(&e));
                        ctx.request_repaint();
                        return;
                    }
                    if connection_finish::handles_response(&self.busy_label)
                        || matches!(self.busy_label.as_str(), "status" | "open")
                    {
                        self.connection_authority_blocked = true;
                        self.harmony.sync_connection_authority(&Value::Null);
                    }
                    self.quality.aborted(&e);
                    self.retouch.aborted(&e);
                    self.geometry.aborted(&e);
                    self.linked_geometry.aborted(&e);
                    if shaping_assist::handles_response(&self.busy_label)
                        || (self.busy_label == "treatment_state"
                            && self.shaping_assist.comparison_pending())
                    {
                        self.shaping_assist.aborted(&e);
                    }
                    self.finishing.aborted(&e);
                    self.props.aborted(&e);
                    self.fast.aborted(&e);
                    self.treatment.aborted(&e);
                    self.execution.aborted(&e);
                    self.visual_review.aborted(&e);
                    self.harmony.aborted(&e);
                    self.assist.aborted(&e);
                    self.fail(e);
                }
                Ok(done) => {
                    // Invalidate on observing a different source even when a later
                    // guard discards the response before it becomes current status.
                    if done.project==self.project && let Some(status)=done.status.as_ref() {
                        let base=self.current();
                        if fast_source_snapshot(&self.status,&self.project,&base)!=fast_source_snapshot(status,&self.project,&base) {
                            self.harmony.sync_lighting_model_source(None);
                            self.workflow.sync_model_source(None);
                            if let Some(scope)=self.model_favorite_pending.as_mut(){scope.valid=false;}
                            self.model_favorite_result=None;
                        }
                    }
                    if self.busy_label=="read_session_favorite" {
                        let scope=self.model_favorite_pending.take();
                        let result=scope.as_ref().filter(|s|s.valid && done.project==s.project && done.expected_version==s.base
                            && self.project==s.project && self.loaded_project==s.project && self.selected_version==s.base
                            && self.workflow.model_favorite_subject()==Some(s.subject.as_str())
                            && fast_source_snapshot(&self.status,&s.project,&s.base).as_ref()==Some(&s.source)
                            && done.status.as_ref().and_then(|status|fast_source_snapshot(status,&s.project,&s.base)).as_ref()==Some(&s.source))
                            .and_then(|s|workflow_presets::favorite_starting_point(&done.response,&s.subject,&s.base));
                        if let (Some(scope),Some(value))=(scope,result) {
                            self.model_favorite_result=Some((scope,value));self.message="已读取本会话类别的常用起点；尚未修改草稿或照片。".into();self.error=false;
                        } else {self.model_favorite_result=None;self.fail("常用起点不可读取，请检查本会话类别与当前项目。");}
                        ctx.request_repaint();return;
                    }
                    if let Some(request)=whole_frame_prepare.as_ref() {
                        let treatment_id=s(&done.response["result"]["treatment"],"id");
                        if done.project!=self.project || self.selected_version!=s(request,"expected_version")
                            || !self.treatment.shortcut_draft_matches(request)
                            || !done.treatment_previews.iter().any(|(role,_)|role==&format!("plan-{treatment_id}-annotation"))
                            || done.status.as_ref().is_none_or(|status|!whole_frame_prepare_response_matches(request,&done.response,status)) {
                            self.treatment.aborted("草稿或来源已变化，未覆盖当前编辑；核心可能已生成确认图，请读取方案核对。");
                            self.last_response=Value::Null;
                            self.fail("草稿或来源已变化，未覆盖当前编辑；核心可能已生成确认图，请读取方案核对。");
                            ctx.request_repaint();return;
                        }
                    }
                    if let Some(request)=quick_lighting.as_ref() {
                        let fast=self.fast.workflow_identity();
                        if s(request,"op")!="lighting_preview" || done.project!=self.project
                            || done.expected_version!=s(request,"expected_version")
                            || self.compare_base_version!=s(request,"expected_version")
                            || self.selected_version!=s(request,"expected_version")
                            || s(&fast,"project")!=self.project || s(&fast,"expected_version")!=s(request,"expected_version")
                            || quick_subject.as_deref().is_none_or(|subject|s(&fast,"subject_kind")!=subject)
                            || self.fast.inspect()["mask_id"].as_str()!=Some("")
                            || quick_authority.as_ref().is_none_or(|authority| done.status.as_ref().is_none_or(|st| !quick_lighting_status_matches(request,&done.response,st,authority)))
                            || !quick_lighting_response_matches(request,&done.response) {
                            self.last_response=Value::Null;
                            self.fail("暂存结果或当前选择已变化，未自动打开；核心可能已生成候选，请刷新项目核对。");
                            ctx.request_repaint();return;
                        }
                        if !quick_lighting_previews_ready(&done) {
                            self.last_response=Value::Null;
                            self.fail("已生成暂存，但对照预览未完整加载；保留原预览，请刷新项目检查。");
                            ctx.request_repaint();return;
                        }
                    }
                    if self.busy_label == "lighting_template_load"
                        && (done.project != self.project || done.expected_version.is_empty()
                            || done.status.as_ref().is_none_or(|st| s(st,"current_version") != done.expected_version)) {
                        self.harmony.lighting_template_aborted();
                        self.last_response = Value::Null;
                        self.fail("项目母版已改变或无法确认；未载入分区光色模板，请刷新项目。");
                        ctx.request_repaint();
                        return;
                    }
                    if matches!(self.busy_label.as_str(), "workflow_preset_load" | "workflow_preset_favorite_load")
                        && (done.project != self.project || done.expected_version.is_empty()
                            || done.status.as_ref().is_none_or(|st| s(st,"current_version") != done.expected_version)) {
                        self.workflow.aborted();
                        self.last_response = Value::Null;
                        self.fail("项目母版已改变或无法确认；未载入组合预设，请刷新项目。");
                        ctx.request_repaint();
                        return;
                    }
                    if matches!(self.busy_label.as_str(), "workflow_preset_load" | "workflow_preset_favorite_load")
                        && workflow_source.as_ref().is_none_or(|snapshot| done.status.as_ref().and_then(|status|fast_source_snapshot(status,&done.project,&done.expected_version)).as_ref()!=Some(snapshot)) {
                        self.workflow.aborted();
                        self.last_response=Value::Null;
                        self.fail("载入期间项目或母版来源已变化；保留当前草稿，请刷新后重试。");
                        ctx.request_repaint();
                        return;
                    }
                    if matches!(self.busy_label.as_str(), "workflow_preset_load" | "workflow_preset_favorite_load")
                        && workflow_draft.as_ref().is_none_or(|(quality,fast)| quality != &self.quality.workflow_draft_identity() || fast != &self.fast.workflow_identity()) {
                        self.workflow.aborted();
                        self.last_response=Value::Null;
                        self.fail("载入期间任务或光色草稿已改变；已保留当前草稿，请重新载入组合。");
                        ctx.request_repaint();
                        return;
                    }
                    if self.busy_label == "patch_preview" && (done.project != self.project
                        || patch_request.as_ref().is_none_or(|request| done.status.as_ref().is_none_or(|status| !patch_binding::matches(request, &done.response, status)))) {
                        self.last_response = Value::Null;
                        self.quality.clear_review();
                        self.quality.aborted("回贴结果无法匹配提交请求和当前状态，未显示；核心可能已生成待核查版本。");
                        self.fail("回贴结果无法匹配提交请求和当前状态，未显示；核心可能已生成待核查版本。");
                        return;
                    }
                    if self.busy_label == mixed_preflight::OP {
                        let valid_core=guarded_core_identity(&self.settings).ok()==done.guarded_refine_core && done.guarded_refine_core.is_some();
                        if done.project!=self.project || !valid_core || done.status.is_none() {
                            self.linked_geometry.preflight_failed("项目、核心或状态已变化，旧预检结果已丢弃；草稿保留。");
                        } else if let Some(status)=done.status.as_ref() {
                            self.linked_geometry.preflight_completed(&done.response,status);
                        }
                        ctx.request_repaint();
                        return;
                    }
                    // The core has already saved the captured library snapshot;
                    // report that fact even if the user changed projects meanwhile.
                    // This management operation never applies any project state.
                    if matches!(self.busy_label.as_str(), "workflow_preset_favorite_save" | "workflow_preset_favorite_delete") {
                        if direct_management.as_ref().is_none_or(|r| s(r,"op")!=self.busy_label || !workflow_presets::direct_management_response_matches(r,&done.response)) {
                            self.workflow.aborted();self.last_response=Value::Null;
                            self.fail("无法确认组合操作结果，核心可能已写入；请重新读取组合核对。");
                            ctx.request_repaint();return;
                        }
                        self.workflow.completed(&self.busy_label, &done.response);
                        self.last_response=Value::Null;
                        self.message=if self.busy_label=="workflow_preset_favorite_save" {"常用组合已保存，未修改照片。"} else {"所选组合已删除，未修改照片。"}.into();
                        self.error=false;
                        ctx.request_repaint();
                        return;
                    }
                    if !done.project.is_empty() && done.project != self.project {
                        self.fail("项目已切换，未套用旧项目结果");
                        return;
                    }
                    if self.busy_label.starts_with("lighting_template_") {
                        if self.busy_label=="lighting_template_load" {
                            let old=fast_source_snapshot(&self.status,&self.project,&done.expected_version);
                            let incoming=done.status.as_ref().and_then(|st|fast_source_snapshot(st,&done.project,&done.expected_version));
                            self.harmony.sync_lighting_model_source(if old==incoming {old} else {None});
                        }
                        self.harmony.bind_guided_response_authority(done.status.as_ref());
                        self.harmony.completed(&self.busy_label, &done.response, vec![], ctx);
                        self.last_response = Value::Null;
                        self.message = "分区光色模板操作完成".into();
                        self.error = false;
                        ctx.request_repaint();
                        return;
                    }
                    // Library-only management must not clear any photo previews,
                    // change selected versions or synchronize unrelated panels.
                    if matches!(self.busy_label.as_str(), "tone_preset_update" | "tone_preset_delete") {
                        self.fast.completed(&self.busy_label, &done.response, vec![], ctx);
                        self.last_response = Value::Null;
                        self.message = "光色预设操作完成".into();
                        self.error = false;
                        ctx.request_repaint();
                        return;
                    }
                    if matches!(self.busy_label.as_str(), "status" | "open")
                        && done.status.as_ref().is_none_or(|status| !self.connection_status_is_current(status))
                    {
                        self.connection_authority_blocked = true;
                        self.harmony.sync_connection_authority(&Value::Null);
                    }
                    let pinned_refine_response = self.busy_label == "quality_mask_refine_guarded"
                        || (self.busy_label == "quality_mask_refine" && done.guarded_refine_core.is_some());
                    let current_core = if pinned_refine_response || self.busy_label == "quality_mask_inspect" {
                        guarded_core_identity(&self.settings).ok()
                    } else { None };
                    if pinned_refine_response
                        && (done.guarded_refine_core.is_none() || done.guarded_refine_core != current_core)
                    {
                        self.quality.aborted("核心设置已改变，待恢复请求保留；请切回原核心核对。");
                        self.last_response = Value::Null;
                        self.fail("核心设置已改变，未套用旧核心结果；待恢复请求保留。");
                        return;
                    }
                    // A treatment_state response requested by shaping is tied to its source.
                    // Check before sync_geometry can reset and erase that request identity.
                    if self.busy_label == "treatment_state"
                        && self.shaping_assist.comparison_pending()
                        && (done.expected_version.is_empty()
                            || done
                                .status
                                .as_ref()
                                .is_none_or(|st| s(st, "current_version") != done.expected_version))
                    {
                        if let Some(status) = done.status {
                            self.status = status;
                            self.loaded_project = done.project;
                            self.reconcile_selected_workflow();
                            self.reconcile_selected_lighting_template();
                        }
                        self.shaping_assist
                            .aborted("底图已改变或状态不可用，旧对照未打开");
                        self.sync_geometry();
                        self.last_response = Value::Null;
                        self.fail("底图已改变或状态不可用，旧对照未打开；请重新读取当前方案。");
                        return;
                    }
                    if matches!(
                        self.busy_label.as_str(),
                        "quality_source_preview" | "quality_mask_inspect" | "quality_mask_refine" | "quality_mask_refine_guarded"
                    ) && (done.expected_version.is_empty()
                        || done
                            .status
                            .as_ref()
                            .is_none_or(|st| s(st, "current_version") != done.expected_version))
                    {
                        if let Some(status) = done.status {
                            self.status = status;
                            self.loaded_project = done.project;
                            self.reconcile_selected_workflow();
                            self.reconcile_selected_lighting_template();
                        }
                        self.sync_quality();
                        if self.busy_label == "quality_source_preview" {
                            self.quality.clear_source_locator();
                        }
                        self.quality.invalidate_mask_inspection();
                        self.last_response = Value::Null;
                        self.fail("母版已改变或状态不可用，已丢弃旧预览。");
                        return;
                    }
                    if connection_finish::handles_response(&self.busy_label)
                        && (done.expected_version.is_empty()
                            || done.status.as_ref().is_none_or(|st| s(st, "current_version") != done.expected_version))
                    {
                        self.connection_authority_blocked = true;
                        self.harmony.sync_connection_authority(&Value::Null);
                        if let Some(status) = done.status && self.connection_status_is_current(&status) {
                            self.status = status;
                            self.loaded_project = done.project;
                            self.reconcile_selected_workflow();
                            self.reconcile_selected_lighting_template();
                            // The result itself is discarded, but a newly returned,
                            // fully verified current status can establish the new scope.
                            self.connection_authority_blocked = false;
                            self.sync_execution();
                        }
                        self.harmony.aborted("当前来源或项目状态不可核验，请重新读取连接证据。");
                        self.last_response = Value::Null;
                        self.fail("当前来源或项目状态不可核验，已丢弃旧连接结果。");
                        return;
                    }
                    if (execution::handles_response(&self.busy_label)
                        || visual_review::handles_response(&self.busy_label)
                        || harmony::handles_response(&self.busy_label)
                        || assist::handles_response(&self.busy_label)
                        || linked_geometry::handles_response(&self.busy_label)
                        || shaping_assist::handles_response(&self.busy_label)
                        || finishing::handles_response(&self.busy_label)
                        || prop_completion::handles_response(&self.busy_label)
                        || fast_preview::handles_response(&self.busy_label))
                        && !done.expected_version.is_empty()
                        && done
                            .status
                            .as_ref()
                            .is_some_and(|st| s(st, "current_version") != done.expected_version)
                    {
                        if let Some(status) = done.status {
                            self.status = status;
                            self.loaded_project = done.project;
                            self.reconcile_selected_workflow();
                            self.reconcile_selected_lighting_template();
                        }
                        self.sync_execution();
                        self.last_response = Value::Null;
                        self.fail("当前底图已改变，未套用旧底图的执行或看图结果；请重新读取方案。");
                        return;
                    }
                    if self.busy_label == "quality_mask_inspect" {
                        self.guarded_refine_core = done.guarded_refine_core.clone()
                            .filter(|core| Some(core) == current_core.as_ref());
                    }
                    // An export belongs to the version selected at submission.
                    // Do not replace a later user selection or its preview when
                    // the asynchronous export result returns.
                    let delivery_selection_changed=delivery_request.as_ref().is_some_and(|scope|scope.version!=self.selected_version);
                    self.last_response = done.response;
                    if let Some(job) = self.last_response.pointer("/result/job") {
                        self.selected_job = s(job, "id").into();
                        self.mask_path = s(job, "mask_path").into();
                    }
                    if let Some(candidate) = self.last_response.pointer("/result/candidate") {
                        self.selected_candidate = s(candidate, "id").into();
                    }
                    if self.busy_label != "issue_update" && quick_lighting.is_none()
                        && let Some(version) = self.last_response.pointer("/result/version")
                    {
                        self.selected_version = s(version, "id").into();
                    }
                    let prop_status_available = done.status.is_some();
                    if let Some(status) = done.status {
                        if self.connection_authority_blocked && matches!(self.busy_label.as_str(), "status" | "open")
                            && self.connection_status_is_current(&status) {
                            self.connection_authority_blocked = false;
                        }
                        self.status = status;
                        self.loaded_project = done.project.clone();
                        self.reconcile_selected_workflow();
                        self.reconcile_selected_lighting_template();
                        if self.selected_version.is_empty()
                            || !self.versions().iter().any(|v| {
                                v.get("id").and_then(Value::as_str) == Some(&self.selected_version)
                            })
                        {
                            self.selected_version = self.current();
                        }
                    }
                    self.last_delivery_completed=prop_status_available && delivery_request.as_ref().is_some_and(|scope|
                        delivery_result_matches_request(scope,&self.last_response,&self.status,&self.project));
                    if !delivery_selection_changed && !self.busy_label.starts_with("workflow_preset_") && !matches!(
                        self.busy_label.as_str(),
                        "quality_source_preview" | "quality_mask_inspect" | "quality_mask_refine" | "quality_mask_refine_guarded"
                    ) {
                        self.preview_version = if done.previews.iter().any(|p| p.slot == 1) {
                            done.preview_version
                        } else {
                            String::new()
                        };
                    }
                    if !delivery_selection_changed && !self.busy_label.starts_with("workflow_preset_") && quick_lighting.is_none() && !self.preview_version.is_empty() {
                        self.selected_version = self.preview_version.clone();
                    }
                    if let Some(v) = self
                        .versions()
                        .iter()
                        .find(|v| s(v, "id") == self.current())
                    {
                        let width = v
                            .pointer("/image/width")
                            .and_then(Value::as_u64)
                            .unwrap_or(1)
                            .min(i32::MAX as u64) as i32;
                        let height = v
                            .pointer("/image/height")
                            .and_then(Value::as_u64)
                            .unwrap_or(1)
                            .min(i32::MAX as u64) as i32;
                        {
                            let [x, y, w, h] = &mut self.patch_rect;
                            *x = (*x).clamp(0, width.saturating_sub(1));
                            *y = (*y).clamp(0, height.saturating_sub(1));
                            *w = (*w).clamp(1, width - *x);
                            *h = (*h).clamp(1, height - *y);
                        }
                    }
                    if !delivery_selection_changed && !self.busy_label.starts_with("workflow_preset_") && !matches!(
                        self.busy_label.as_str(),
                        "quality_source_preview" | "quality_mask_inspect" | "quality_mask_refine" | "quality_mask_refine_guarded"
                    ) {
                        self.textures = [None, None];
                        self.preview_paths = [String::new(), String::new()];
                        for p in done.previews {
                            if let (Some(texture), Some(path)) = (
                                self.textures.get_mut(p.slot),
                                self.preview_paths.get_mut(p.slot),
                            ) {
                                *texture = Some(ctx.load_texture(
                                    format!("natural-shaping-preview-{}", p.slot),
                                    egui::ColorImage::from_rgba_unmultiplied(
                                        [p.width, p.height],
                                        &p.pixels,
                                    ),
                                    egui::TextureOptions::LINEAR,
                                ));
                                *path = p.path;
                            }
                        }
                    }
                    self.sync_quality();
                    self.sync_retouch();
                    self.sync_geometry();
                    self.sync_treatment();
                    self.sync_execution();
                    if self.busy_label.starts_with("workflow_preset_") {
                        let current = self.current();
                        self.workflow.sync(&self.project, &current);
                        if done.project == self.project
                            && let Some(preset) = self.workflow.completed(&self.busy_label, &self.last_response)
                        {
                            let dimensions = self.versions().iter().find(|v| s(v,"id")==current).map(|v| [v.pointer("/image/width").and_then(Value::as_u64).unwrap_or(1).min(u32::MAX as u64) as u32,v.pointer("/image/height").and_then(Value::as_u64).unwrap_or(1).min(u32::MAX as u64) as u32]).unwrap_or([1,1]);
                            let source=fast_source_identity(&self.status,&self.project,&current,dimensions);
                            self.fast.sync_with_source(&self.project, &current, dimensions,source.clone());
                            self.quality.apply_workflow_recipe(&preset["recipe"], s(&preset,"subject_kind"));
                            self.fast.apply_workflow_tone(&preset["parameters"], s(&preset,"subject_kind"));
                            self.fast.bind_explicit_workflow_source(source.clone());
                            self.workflow.sync_model_source(source);
                            self.workflow.capture_model_snapshot(self.quality.workflow_draft_identity(), &self.fast.workflow_identity());
                        }
                    }
                    if quality::handles_response(&self.busy_label) {
                        self.quality.completed_with_core(
                            &self.busy_label,
                            &self.last_response,
                            done.quality_previews,
                            ctx,
                            self.guarded_refine_core.as_ref(),
                        );
                    }
                    if retouch::handles_response(&self.busy_label) {
                        self.retouch.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.retouch_previews,
                            ctx,
                        );
                    }
                    if geometry::handles_response(&self.busy_label) {
                        self.geometry.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.geometry_previews,
                            ctx,
                        );
                    }
                    if fast_preview::handles_response(&self.busy_label) {
                        self.fast.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.fast_previews,
                            ctx,
                        );
                    }
                    if self.busy_label == "prop_state" && !prop_status_available {
                        self.props.aborted("任务恢复需要最新项目状态；旧结果未采用。");
                        self.fail("任务恢复需要最新项目状态；旧结果未采用。");
                        return;
                    }
                    if prop_completion::handles_response(&self.busy_label) {
                        self.props.bind_status(&self.status);
                        self.props.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.prop_previews,
                            ctx,
                        );
                    }
                    if finishing::handles_response(&self.busy_label) {
                        self.finishing.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.finishing_previews,
                            ctx,
                        );
                    }
                    if shaping_assist::handles_response(&self.busy_label) {
                        self.shaping_assist.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.shaping_previews,
                            ctx,
                        );
                    }
                    if linked_geometry::handles_response(&self.busy_label) {
                        self.linked_geometry.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.linked_geometry_previews,
                            ctx,
                        );
                    }
                    if self.busy_label == "treatment_state" {
                        match self.shaping_assist.comparison_response(&self.last_response) {
                            Some(false) => {
                                self.last_response = Value::Null;
                                self.fail(
                                    "当前方案或批次已变化，旧对照未打开。请重新读取当前方案。",
                                );
                                return;
                            }
                            Some(true) => self.tab = "treatment".into(),
                            None => {}
                        }
                    }
                    if treatment::handles_response(&self.busy_label) {
                        self.treatment.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.treatment_previews,
                            ctx,
                        );
                    }
                    if execution::handles_response(&self.busy_label)
                        || self.busy_label == "treatment_state"
                    {
                        self.execution.completed_with_assets(
                            &self.busy_label,
                            &self.last_response,
                            done.execution_previews,
                            ctx,
                        );
                    }
                    if harmony::handles_response(&self.busy_label)
                        || matches!(
                            self.busy_label.as_str(),
                            "treatment_state" | "treatment_recheck"
                        )
                    {
                        self.harmony.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.harmony_previews,
                            ctx,
                        );
                    }
                    if assist::handles_response(&self.busy_label) {
                        self.assist.completed(
                            &self.busy_label,
                            &self.last_response,
                            done.assist_previews,
                            ctx,
                        );
                    }
                    if visual_review::handles_response(&self.busy_label)
                        || self.busy_label == "treatment_state"
                    {
                        self.visual_review.completed_with_assets(
                            &self.busy_label,
                            &self.last_response,
                            done.visual_ref_previews,
                            ctx,
                        );
                    }
                    // Personal-library results have already been consumed by
                    // their panels above. They must not leak through the
                    // project-scoped automation inspect response.
                    self.last_response = public_completed_response(&self.busy_label, &self.last_response);
                    self.message = if done.preview_errors.is_empty() {
                        format!("{}完成", operation_label(&self.busy_label))
                    } else {
                        format!(
                            "{} 完成；预览未加载：{}",
                            operation_label(&self.busy_label),
                            done.preview_errors.join("；")
                        )
                    };
                    self.error = !done.preview_errors.is_empty();
                    if let Some(request)=quick_lighting {
                        let changed=!workflow_presets::same_json(&request["global_parameters"],&self.fast.workflow_identity()["adjustments"]);
                        if quick_tab.as_deref()==Some(self.tab.as_str()) {
                            self.harmony.sync_comparison(&self.preview_version,&self.compare_base_version,self.textures[0].as_ref(),self.textures[1].as_ref());
                            if self.harmony.open_loaded_comparison() {
                                self.tab="harmony".into();
                                self.message=if changed {"已按点击时的光色生成暂存；之后的调参未包含。请切换查看前后，再决定是否采用。"} else {"已生成全图光色暂存；请切换查看前后，再决定是否采用。"}.into();
                            } else {
                                self.error=true;self.message="已生成暂存，但无法打开对照；请刷新项目检查。".into();
                            }
                        } else {
                            self.message=if changed {"已按点击时的光色生成暂存；之后的调参未包含。可在光色页查看对照。"} else {"已生成全图光色暂存；可在光色页查看对照。"}.into();
                        }
                    }
                }
            }
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        if self.pending.is_none()
            && !self.host_busy
            && let Some(request) = self.shaping_assist.take_comparison_request()
            && let Err(error) = self.start(request, ctx)
        {
            self.shaping_assist.aborted(&error);
        }
        if self.pending.is_none()
            && !self.host_busy
            && let Some(request) = self.quality.take_followup()
            && let Err(error) = self.start(request, ctx)
        {
            self.quality.aborted(&error);
            self.fail(error);
        }
        if self.pending.is_none()
            && !self.host_busy
            && let Some(request) = self.visual_review.take_followup()
            && let Err(error) = self.start(request, ctx)
        {
            self.visual_review.aborted(&error);
            self.fail(error);
        }
        if self.pending.is_none()
            && !self.host_busy
            && let Some((project, status)) = self.models.take_project_refresh()
            && project == self.project
            && self.loaded_project == project
            && let Some(incoming) = status.get("candidates").and_then(Value::as_array)
        {
            let mut merged = self
                .status
                .get("candidates")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for candidate in incoming {
                if !merged.iter().any(|old| s(old, "id") == s(candidate, "id")) {
                    merged.push(candidate.clone());
                }
            }
            self.status["candidates"] = json!(merged);
        }
    }

    fn reconcile_selected_workflow(&mut self) {
        let current = self.current();
        if self.project != self.loaded_project || self.selected_version != current {
            self.workflow.sync_model_source(None);
            self.workflow.discard_model_snapshot();
            return;
        }
        let source=fast_source_identity(&self.status,&self.project,&current,self.fast.workflow_dimensions());
        self.workflow.sync_model_source(source.filter(|s|self.fast.workflow_source_identity()==Some(s)));
        let quality_identity = self.quality.workflow_draft_identity();
        let fast_identity = self.fast.workflow_identity();
        let _ = self.workflow.selected_for_model(&self.project, &current, &quality_identity, &fast_identity);
    }

    fn reconcile_selected_lighting_template(&mut self) {
        let current=self.current();
        if self.project!=self.loaded_project || self.selected_version!=current {
            self.harmony.sync_lighting_model_source(None);self.harmony.discard_selected_lighting_template();return;
        }
        let source=fast_source_snapshot(&self.status,&self.project,&current);
        self.harmony.sync_lighting_model_source(source);
        let _=self.harmony.selected_lighting_template(&self.project,&current);
    }

    fn selected_lighting_template_for_model(&mut self)->Value {
        self.reconcile_selected_lighting_template();
        if self.pending.is_some() || self.host_busy {return Value::Null;}
        let current=self.current();self.harmony.selected_lighting_template(&self.project,&current)
    }

    fn selected_workflow_for_model(&mut self) -> Value {
        self.reconcile_selected_workflow();
        if self.pending.is_some() || self.host_busy { return Value::Null; }
        let current = self.current();
        self.workflow.selected_for_model(&self.project, &current, &self.quality.workflow_draft_identity(), &self.fast.workflow_identity())
    }

    pub fn show(&mut self, ctx: &egui::Context, host: Option<HostDocument>) {
        if !self.visible || self.tab != "geometry" || self.geometry_view != "linked" {
            self.linked_geometry.hide_preflight_controls();
        }
        self.reconcile_selected_lighting_template();
        self.tick(ctx);
        self.reconcile_model_mask_scroll();
        self.reconcile_selected_workflow();
        self.reconcile_selected_lighting_template();
        self.one_click.update(&self.last_response, ctx, &self.settings);
        self.checkpoint_button_rect = None;
        if !self.visible {
            return;
        }
        let mut open = self.visible;
        let inline_review = match self.tab.as_str() {
            "one-click" => self.one_click.ready(),
            "edge-workflow" => {
                self.edge_workflow.update(&self.last_response);
                self.edge_workflow.has_inline_review()
            }
            "photo-workflow" => {
                self.photo_workflow.update(&self.last_response);
                self.photo_workflow.has_inline_review()
            }
            _ => false,
        };
        let focused_geometry = (self.tab == "geometry"
            && if self.geometry_view == "linked" {
                self.linked_geometry.is_comparison()
            } else {
                self.geometry.is_comparison()
            })
            || (self.tab == "treatment" && self.treatment.is_comparison())
            || (self.tab == "harmony" && self.harmony.is_comparison())
            || (self.tab == "retouch"
                && self.retouch_view == "finishing"
                && self.finishing.is_comparison());
        let window = egui::Window::new("自然美型 · 精修工作台")
            .id(egui::Id::new("natural-shaping-workbench"))
            .open(&mut open)
            .default_size(vec2(1060.0, 730.0))
            .min_size(vec2(640.0, 440.0));
        // Retain the requested 720 physical pixels. Expand the floating review
        // window when space permits instead of clipping the lower image behind
        // the edit form. Physically short windows keep normal vertical scrolling.
        let window = if focused_geometry || inline_review {
            let controls_height = if inline_review {
                if self.tab=="photo-workflow" { 500.0 } else { 424.0 }
            } else { 294.0 };
            window.min_height(
                (720.0 / ctx.pixels_per_point() + controls_height)
                    .min((ctx.content_rect().height() - 40.0).max(440.0)),
            )
        } else {
            window
        };
        window.show(ctx, |ui| {
            if let Some(tab) = navigation::bar(ui, &self.tab) {
                self.switch_tab(tab);
            }
            ui.separator();
            if !focused_geometry && let Some(h) = &host {
                ui.small(format!(
                    "当前画布：{}  {}×{}{}",
                    h.name,
                    h.width,
                    h.height,
                    if h.dirty {
                        " · 有未保存修改"
                    } else {
                        ""
                    }
                ));
            }
            if !focused_geometry && !matches!(self.tab.as_str(),
                "home" | "tools" | "results" | "one-click" | "photo-workflow" | "edge-workflow" | "edge-return")
            {
                ui.add_enabled_ui(self.pending.is_none() && !self.host_busy, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("项目");
                        if ui
                            .add(egui::TextEdit::singleline(&mut self.project).desired_width(500.0))
                            .changed()
                        {
                            self.clear_project_state();
                        }
                        if ui.button("打开项目").clicked()
                            && let Some(path) = rfd::FileDialog::new().pick_folder()
                        {
                            self.project = path.to_string_lossy().into_owned();
                            self.clear_project_state();
                            self.run(self.request("open"), ctx);
                        }
                        if ui.button("项目位置").clicked()
                            && let Some(path) = rfd::FileDialog::new()
                                .set_directory(&self.settings.project_root)
                                .pick_folder()
                        {
                            self.project = path.to_string_lossy().into_owned();
                            self.clear_project_state();
                        }
                        if ui
                            .add_enabled(
                                !self.project.is_empty() && self.pending.is_none(),
                                egui::Button::new("刷新"),
                            )
                            .clicked()
                        {
                            self.run(self.request("status"), ctx);
                        }
                    });
                });
            }
            if self.pending.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!(
                        "正在处理{}，可继续查看画布",
                        operation_label(&self.busy_label)
                    ));
                    if self.busy_label == one_click::PREVIEW
                        && let Some(cancel) = &self.cancel
                        && ui.button("取消试修").clicked()
                    {
                        cancel.store(true, Ordering::Relaxed);
                    }
                });
            }
            if !self.message.is_empty() && (!focused_geometry || self.error) {
                ui.colored_label(
                    if self.error {
                        Color32::LIGHT_RED
                    } else {
                        ui.visuals().text_color()
                    },
                    &self.message,
                );
            }
            ui.separator();
            let body_height = ui.available_height();
            let scroll_fade = ui.spacing().scroll.fade.strength;
            if focused_geometry {
                ui.spacing_mut().scroll.fade.strength = 0.0;
            }
            let mut main_scroll = egui::ScrollArea::vertical()
                .id_salt(("natural-shaping-main-scroll", self.tab.as_str()));
            if (self.tab == "treatment" && self.treatment.take_scroll_to_top())
                || (self.tab == "retouch"
                    && self.retouch_view == "finishing"
                    && self.finishing.take_scroll_to_top())
                || (self.tab == "geometry"
                    && if self.geometry_view == "linked" {
                        self.linked_geometry.take_scroll_to_top()
                    } else {
                        self.geometry.take_scroll_to_top()
                    })
                || (self.tab == "harmony" && self.harmony.take_scroll_to_top())
            {
                main_scroll = main_scroll.vertical_scroll_offset(0.0);
            }
            main_scroll.show(ui, |ui| {
                self.content_viewport_height = body_height;
                self.content_top = ui.cursor().top();
                // Allow only the fast panel's sliders to continue changing while
                // its own disposable preview is in flight. The panel gates all
                // other controls, and no such exception applies to host work.
                let fast_adjustable = self.tab == "retouch" && self.retouch_view == "fast"
                    && self.pending.is_some() && self.busy_label == "fast_preview" && !self.host_busy;
                ui.add_enabled_ui((self.pending.is_none() && !self.host_busy) || fast_adjustable, |ui| {
                    match self.tab.as_str() {
                        "home" => {
                            if let Some(tab) = navigation::home(ui) { self.switch_tab(tab); }
                        }
                        "tools" => {
                            if let Some(tab) = navigation::tools(ui) { self.switch_tab(tab); }
                        }
                        "results" => {
                            self.photo_workflow.update(&self.last_response);
                            self.edge_workflow.update(&self.last_response);
                            if let Some(tab) = navigation::results(
                                ui, self.one_click.ready(), self.photo_workflow.has_inline_review(),
                                self.edge_workflow.has_inline_review(),
                            ) {
                                if tab == "recent-one-click" {
                                    let request = self.one_click.recent_request(&self.settings.project_root);
                                    self.last_response = Value::Null;
                                    self.switch_tab("one-click");
                                    self.run(request, ctx);
                                } else {
                                    self.switch_tab(tab);
                                }
                            }
                        }
                        "one-click" => {
                            match self.one_click.ui(ui, Path::new(&self.settings.project_root)) {
                                Some(one_click::Action::Manual) => self.switch_tab("photo-workflow"),
                                Some(one_click::Action::OpenImage(action)) => self.actions.push(action),
                                Some(one_click::Action::Request(request)) => {
                                    self.last_response = Value::Null;
                                    self.run(request, ctx);
                                }
                                None => {}
                            }
                        }
                        "patch" => self.patch_ui(ui, ctx),
                        "edge-return" => {
                            let (request, open) = self.edge_return.ui(ui, &self.last_response);
                            if let Some(request) = request {
                                self.last_response = Value::Null;
                                self.run(request, ctx);
                            }
                            if let Some(path) = open {
                                self.actions.push(HostAction::OpenImage { path });
                            }
                        }
                        "edge-workflow" => {
                            let (request, open) =
                                self.edge_workflow.ui(ui, Path::new(&self.settings.project_root));
                            if let Some(request) = request {
                                self.last_response = Value::Null;
                                let op = s(&request, "op").to_owned();
                                self.edge_workflow.record_request(&request);
                                if let Err(message) = self.start(request, ctx) {
                                    self.edge_workflow.record_result(&op, None);
                                    self.fail(message);
                                }
                            }
                            if let Some(action) = open {
                                self.actions.push(action);
                            }
                        }
                        "photo-workflow" => {
                            let library = self.settings_file.parent().unwrap_or_else(|| Path::new(".")).join("personal-presets");
                            let (request, open) = self.photo_workflow.ui(ui, Path::new(&self.settings.project_root), &library);
                            if let Some(request) = request {
                                self.last_response = Value::Null;
                                self.run(request, ctx);
                            }
                            if let Some(action) = open {
                                self.actions.push(action);
                            }
                        }
                        "review" => self.review_ui(ui, ctx),
                        "delivery" => self.delivery_ui(ui, ctx),
                        "settings" => self.settings_ui(ui, ctx),
                        "models" => {
                            self.models
                                .ui(ui, ctx, &self.settings, &self.project, &self.status);
                            if let Some(task_id) = self.models.take_candidate_handoff() {
                                self.open_model_candidate(&task_id,ctx);
                            }
                        }
                        "quality" => self.quality_ui(ui, ctx),
                        "retouch" => self.retouch_ui(ui, ctx),
                        "geometry" => self.geometry_ui(ui, ctx),
                        "treatment" => self.treatment_ui(ui, ctx),
                        "execution" => self.execution_ui(ui, ctx),
                        "harmony" => self.harmony_ui(ui, ctx),
                        "assist" => self.assist_ui(ui, ctx),
                        _ => self.project_ui(ui, ctx, host.as_ref()),
                    }
                });
            });
            ui.spacing_mut().scroll.fade.strength = scroll_fade;
        });
        if self.visible && !open {
            self.visual_review.clear_private_claim();
        }
        // User edits can happen between automation reads; invalidate the shared starting
        // point at each visible frame, not only when an external caller asks to inspect it.
        self.reconcile_selected_workflow();
        self.reconcile_selected_lighting_template();
        self.reconcile_model_favorite();
        self.reconcile_model_candidate_handoff();
        self.visible = open;
        if !self.visible || self.tab != "geometry" || self.geometry_view != "linked" || self.linked_geometry.is_comparison() {
            self.linked_geometry.hide_preflight_controls();
        }
    }

    fn sync_quality(&mut self) {
        self.quality.set_large_refine_capability(self.guarded_refine_core.as_ref().is_some_and(|core| core.matches_settings(&self.settings)));
        let current = self.current();
        let dimensions = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == current)
            .map(|v| {
                [
                    v.pointer("/image/width")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                    v.pointer("/image/height")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                ]
            })
            .unwrap_or([1, 1]);
        let texture = if self.preview_version == current {
            self.textures[1].as_ref()
        } else {
            None
        };
        self.quality
            .sync(&self.project, &current, dimensions, texture);
        let source_hash = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == current)
            .and_then(|v| v.pointer("/image/sha256"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        self.quality.bind_source_hash(&source_hash);
        self.quality.sync_mask_inspection(&self.status);
    }

    fn quality_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_quality();
        let current = self.current();
        self.workflow.sync(&self.project, &current);
        self.reconcile_selected_workflow();
        let quality_draft = self.quality.workflow_draft_identity();
        let fast_draft = self.fast.workflow_identity();
        let workflow_scope_ready = !self.project.is_empty() && !current.is_empty()
            && self.project == self.loaded_project && self.selected_version == current;
        if let Some(request) = self.workflow.ui(ui, self.pending.is_some() || self.host_busy, workflow_scope_ready, &quality_draft, &fast_draft) {
            self.run(request, ctx);
            return;
        }
        if self.quick_lighting_ui(ui,ctx,None) {return;}
        if let Some(request) = self.quality.ui(
            ui,
            &self.status,
            self.settings.compare_height,
            self.content_viewport_height,
            self.content_top,
            workflow_scope_ready && self.pending.is_none() && !self.host_busy,
            &self.settings,
            &mut self.guarded_refine_core,
        ) {
            self.run(request, ctx);
        }
    }
    /// Shared by the draft page and the currently displayed confirmed plan.
    fn quick_lighting_ui(&mut self, ui:&mut egui::Ui, ctx:&egui::Context, shown_treatment:Option<&str>) -> bool {
        let current=self.current();let quality_draft=self.quality.workflow_draft_identity();let fast_draft=self.fast.workflow_identity();
        let scope_ready=!self.project.is_empty() && !current.is_empty() && self.project==self.loaded_project
            && self.selected_version==current && self.quality.workflow_scope_matches(&self.project,&current);
        let stage = if scope_ready {quick_lighting_request(&self.status,&self.project,&self.selected_version,&quality_draft,&fast_draft,&self.fast.inspect())}
            else {Err("请先打开项目并选中当前母版。".into())};
        let stage=stage.and_then(|q|if shown_treatment.is_some_and(|shown|shown!=s(&q,"treatment_id")) {Err("请先读取当前母版的最新确认方案。".into())} else {Ok(q)});
        let b=ui.add_enabled(self.pending.is_none() && !self.host_busy && stage.is_ok(),egui::Button::new("按当前光色生成全图暂存"));
        #[cfg(test)] {self.workflow_stage_rect=Some([b.rect.min.x,b.rect.min.y,b.rect.max.x,b.rect.max.y]);}
        if b.clicked() && let Ok(request)=stage.as_ref() {
            match self.start(request.clone(),ctx) {
                Ok(()) => {
                    let source=self.status["versions"].as_array().and_then(|v|v.iter().find(|v|s(v,"id")==current)).map(|v|s(&v["image"],"sha256")).unwrap_or("");
                    self.pending_quick_authority=quality::plan_authority(&self.status,&self.project,&current,source);
                    self.pending_quick_lighting=Some(request.clone());self.pending_quick_subject=Some(s(&fast_draft,"subject_kind").into());self.pending_quick_tab=Some(self.tab.clone());self.fast.stop_live_for_full_stage();
                }
                Err(e) => self.fail(e),
            }
            return true;
        }
        ui.small("作用于全图，遵守当前确认方案的硬保护；快速调参查看矩形不限制全尺寸范围。已选局部蒙版时请用原有蒙版流程。任务文字不会自动执行，不自动采用。");
        ui.small("此快捷入口暂限 2400 万像素，非内存保障；沿用核心 8 位限制与 ICC 处理。快速预览和暂存仍需看图比较。");
        if let Err(reason)=stage {ui.small(reason);}
        false
    }

    fn sync_retouch(&mut self) {
        let current = self.current();
        let dimensions = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == current)
            .map(|v| {
                [
                    v.pointer("/image/width")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                    v.pointer("/image/height")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                ]
            })
            .unwrap_or([1, 1]);
        let texture = if self.preview_version == current {
            self.textures[1].as_ref()
        } else {
            None
        };
        self.retouch
            .sync(&self.project, &current, dimensions, texture);
    }
    fn retouch_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_retouch();
        let busy = self.pending.is_some() || self.host_busy;
        ui.add_enabled_ui(!busy, |ui| ui.horizontal_wrapped(|ui| {
            let button =
                ui.selectable_value(&mut self.retouch_view, "retouch".into(), "精修与逐项复核");
            self.retouch_controls["retouch_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
            let button =
                ui.selectable_value(&mut self.retouch_view, "finishing".into(), "降噪与尺寸收尾");
            self.retouch_controls["finishing_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
            let button = ui.selectable_value(&mut self.retouch_view, "fast".into(), "快速调参");
            self.retouch_controls["fast_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
        }));
        if self.retouch_view == "fast" {
            let current = self.current();
            let dimensions = self
                .versions()
                .iter()
                .find(|v| s(v, "id") == current)
                .map(|v| {
                    [
                        v.pointer("/image/width")
                            .and_then(Value::as_u64)
                            .unwrap_or(1) as u32,
                        v.pointer("/image/height")
                            .and_then(Value::as_u64)
                            .unwrap_or(1) as u32,
                    ]
                })
                .unwrap_or([1, 1]);
            let source=fast_source_identity(&self.status,&self.project,&current,dimensions);
            self.fast.sync_with_source(&self.project, &current, dimensions,source);
            if let Some(request) =
                self.fast
                    .ui(ui, self.content_viewport_height, self.content_top, busy)
            {
                match s(&request, "op") {
                    "retouch_preview" => self.retouch_view = "retouch".into(),
                    "finishing_preview" => {
                        let texture = if self.preview_version == current {
                            self.textures[1].as_ref()
                        } else {
                            None
                        };
                        self.finishing
                            .sync(&self.project, &current, dimensions, texture);
                        self.retouch_view = "finishing".into();
                    }
                    _ => {}
                }
                self.run(request, ctx);
            }
            return;
        }
        if self.retouch_view == "finishing" {
            let current = self.current();
            let dimensions = self
                .versions()
                .iter()
                .find(|v| s(v, "id") == current)
                .map(|v| {
                    [
                        v.pointer("/image/width")
                            .and_then(Value::as_u64)
                            .unwrap_or(1) as u32,
                        v.pointer("/image/height")
                            .and_then(Value::as_u64)
                            .unwrap_or(1) as u32,
                    ]
                })
                .unwrap_or([1, 1]);
            let texture = if self.preview_version == current {
                self.textures[1].as_ref()
            } else {
                None
            };
            self.finishing
                .sync(&self.project, &current, dimensions, texture);
            if let Some(mut request) =
                self.finishing
                    .ui(ui, self.content_viewport_height, self.content_top)
            {
                if s(&request, "photocraft_cli") == "__configured_host_cli__" {
                    request["photocraft_cli"] = json!(self.settings.photocraft_cli);
                }
                self.run(request, ctx);
            }
            if let Some(tab) = self.finishing.take_tab() {
                self.tab = tab;
            }
            return;
        }
        let profile = self
            .settings
            .aesthetic_profile_enabled
            .then_some(self.settings.aesthetic_profile_path.as_str());
        if let Some(request) = self.retouch.ui(
            ui,
            &self.status,
            self.content_viewport_height,
            self.content_top,
            profile,
        ) {
            self.run(request, ctx);
        }
    }

    fn sync_geometry(&mut self) {
        let current = self.current();
        let dimensions = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == current)
            .map(|v| {
                [
                    v.pointer("/image/width")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                    v.pointer("/image/height")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                ]
            })
            .unwrap_or([1, 1]);
        let texture = if self.preview_version == current {
            self.textures[1].as_ref()
        } else {
            None
        };
        self.geometry
            .sync(&self.project, &current, dimensions, texture);
        self.linked_geometry
            .sync(&self.project, &current, dimensions, texture);
        self.linked_geometry.bind_preflight_status(&self.status);
        self.shaping_assist
            .sync(&self.project, &current, dimensions);
        self.shaping_assist.sync_scope(&self.status);
    }

    fn geometry_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_geometry();
        ui.horizontal_wrapped(|ui| {
            let button = ui.selectable_value(
                &mut self.geometry_view,
                "controls".into(),
                "控制点与稳定重算",
            );
            self.geometry_controls["controls_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
            let button =
                ui.selectable_value(&mut self.geometry_view, "linked".into(), "脸部与身形联动组");
            self.geometry_controls["linked_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
            let button =
                ui.selectable_value(&mut self.geometry_view, "assist".into(), "整体美型辅助");
            self.geometry_controls["assist_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
            ui.selectable_value(&mut self.geometry_view, "face-preview".into(), "人脸液化");
        });
        if self.geometry_view == "face-preview" {
            let (request, open) = self.face_preview.ui(ui, &self.last_response);
            if let Some(request) = request {
                self.last_response = Value::Null;
                self.run(request, ctx);
            }
            if let Some(path) = open {
                self.actions.push(HostAction::OpenImage { path });
            }
            return;
        }
        let request = if self.geometry_view == "assist" {
            self.shaping_assist.ui(ui, &self.status)
        } else if self.geometry_view == "linked" {
            self.linked_geometry
                .ui(ui, self.content_viewport_height, self.content_top)
        } else {
            self.geometry
                .ui(ui, self.content_viewport_height, self.content_top)
        };
        if let Some(recipe) = self.shaping_assist.take_recipe() {
            match self.linked_geometry.load_assisted_recipe(&recipe) {
                Ok(()) => self.geometry_view = "linked".into(),
                Err(error) => self.shaping_assist.aborted(&error),
            }
        }
        if let Some(tab) = self.linked_geometry.take_tab() {
            self.tab = tab;
        }
        if let Some(request) = request {
            if s(&request, "op") == "treatment_state" {
                self.tab = "treatment".into();
            }
            if s(&request, "op") == "linked_geometry_preview" {
                self.compare_base_version = s(&request, "base_version").into();
            }
            self.run(request, ctx);
        }
    }
    fn sync_treatment(&mut self) {
        let current = self.current();
        let dimensions = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == current)
            .map(|v| {
                [
                    v.pointer("/image/width")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                    v.pointer("/image/height")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                ]
            })
            .unwrap_or([1, 1]);
        let texture = if self.preview_version == current {
            self.textures[1].as_ref()
        } else {
            None
        };
        self.treatment
            .sync(&self.project, &current, dimensions, texture);
    }
    fn treatment_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_treatment();
        if let Some(tab)=self.treatment.take_tab() {self.tab=tab;return;}
        let displayed=self.treatment.inspect();
        if s(&displayed,"view")=="plan" && displayed["treatment"]["confirmed"]==true
            && s(&displayed["treatment"],"source_version")==self.current() {
            let shown=s(&displayed["treatment"],"id").to_owned();
            if !shown.is_empty() && self.quick_lighting_ui(ui,ctx,Some(&shown)) {return;}
        }
        let profile = self
            .settings
            .aesthetic_profile_enabled
            .then_some(self.settings.aesthetic_profile_path.as_str());
        let shortcut_scope_ready=self.pending.is_none() && !self.host_busy && !self.project.is_empty()
            && self.project==self.loaded_project && self.selected_version==self.current();
        let request = self.treatment.ui(
            ui,
            &self.status,
            self.content_viewport_height,
            self.content_top,
            profile,
            shortcut_scope_ready,
        );
        if let Some(tab) = self.treatment.take_tab() {
            self.tab = tab;
        }
        if let Some(request) = request {
            self.run(request, ctx);
        }
    }

    fn sync_execution(&mut self) {
        let current = self.current();
        self.execution.sync(&self.project, &current);
        self.visual_review.sync(&self.project, &current);
        let dimensions = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == current)
            .map(|v| {
                [
                    v.pointer("/image/width")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                    v.pointer("/image/height")
                        .and_then(Value::as_u64)
                        .unwrap_or(1) as u32,
                ]
            })
            .unwrap_or([1, 1]);
        self.harmony.sync(&self.project, &current, dimensions);
        if self.connection_authority_blocked {
            self.harmony.sync_connection_authority(&Value::Null);
        } else {
            self.harmony.sync_connection_authority(&self.status);
        }
        self.assist.sync(&self.project, &current, dimensions);
    }
    fn connection_status_is_current(&self, status: &Value) -> bool {
        let base = s(status, "current_version");
        let source_hash = status["versions"].as_array()
            .and_then(|versions| versions.iter().find(|v| s(v, "id") == base))
            .map(|v| s(&v["image"], "sha256")).unwrap_or("");
        quality::plan_authority(status, &self.project, base, source_hash)
            .is_some_and(|authority| !s(&authority, "plan_id").is_empty())
    }
    fn execution_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_execution();
        ui.horizontal_wrapped(|ui| {
            let b = ui.selectable_value(&mut self.execution_view, "execute".into(), "确认方案执行");
            self.execution_controls["execute_tab_rect"] =
                json!([b.rect.min.x, b.rect.min.y, b.rect.max.x, b.rect.max.y]);
            let b = ui.selectable_value(&mut self.execution_view, "visual".into(), "主动看图复核");
            self.execution_controls["visual_tab_rect"] =
                json!([b.rect.min.x, b.rect.min.y, b.rect.max.x, b.rect.max.y]);
        });
        ui.separator();
        let request = if self.execution_view == "visual" {
            self.visual_review.ui(ui)
        } else {
            self.execution.ui(
                ui,
                &self.settings,
                &self.models.config,
                self.models.inspect()["config_dirty"] == true,
            )
        };
        if let Some(tab) = self
            .execution
            .take_tab()
            .or_else(|| self.visual_review.take_tab())
        {
            self.tab = tab;
        }
        if let Some(mut request) = request {
            if let Err(error) = self.bind_execution_reference_config(&mut request) {
                self.execution.aborted(&error);
                return;
            }
            if matches!(s(&request, "op"), "execution_preview" | "execution_stage") {
                self.compare_base_version = self.current();
            }
            self.run(request, ctx);
        }
    }

    fn bind_execution_reference_config(&self, request: &mut Value) -> Result<(), String> {
        let needs_references = s(request, "op") == "execution_reference_options"
            || (s(request, "op") == "execution_prepare"
                && request
                    .get("references")
                    .and_then(Value::as_array)
                    .is_some_and(|v| !v.is_empty()));
        if !needs_references {
            return Ok(());
        }
        if !self.settings.aesthetic_profile_enabled
            || self.settings.aesthetic_profile_path.is_empty()
        {
            return Err("请先在设置中启用本地审美档案，再选择图片参考".into());
        }
        let path = Path::new(&self.settings.aesthetic_profile_path);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or("审美档案缺少明确的参考读取目录")?;
        request["profile_path"] = json!(path);
        request["profile_read_root"] = json!(parent);
        Ok(())
    }

    fn restore_comparison_scope_matches(&self, scope:&RestoreComparisonScope, status:&Value) -> bool {
        if !scope.valid || self.project!=scope.project || self.loaded_project!=scope.project
            || self.selected_version!=scope.candidate || self.tab!=scope.tab || self.host_busy
            || self.harmony.restore_draft_identity()!=scope.draft {return false;}
        comparison_restore_scope(status,&scope.project,&scope.candidate).is_some_and(|candidate|restore_comparison_same_source(scope,&candidate))
    }
    fn start_restore_comparison(&mut self, ctx:&egui::Context) -> Result<(),String> {
        if let Some(scope)=self.pending_restore_comparison.as_mut() {scope.valid=false;}
        if self.pending.is_some() || self.host_busy || self.project!=self.loaded_project || self.harmony.is_comparison() {
            return Err("请等待当前操作完成并返回调整页面。".into());
        }
        let mut scope=comparison_restore_scope(&self.status,&self.project,&self.selected_version)
            .ok_or("请选择当前母版直接生成、画幅一致的暂存版本。")?;
        scope.draft=self.harmony.restore_draft_identity();scope.tab=self.tab.clone();
        let settings=self.settings.clone();let worker_scope=scope.clone();let repaint=ctx.clone();
        let cancelled=Arc::new(AtomicBool::new(false));self.cancel=Some(Arc::clone(&cancelled));
        let(tx,rx)=mpsc::channel();std::thread::spawn(move || {
            let result=run_restore_comparison_task(&settings,&worker_scope,&cancelled);
            let _=tx.send(result);repaint.request_repaint();
        });
        self.pending=Some(rx);self.busy_label="restore_comparison".into();self.pending_restore_comparison=Some(scope);
        self.message="正在核验暂存版本和本步输入。".into();self.error=false;ctx.request_repaint();
        Ok(())
    }
    fn harmony_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_execution();
        if !self.harmony.is_comparison() && !self.project.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("恢复已暂存版本的对照");
                self.version_picker(ui);
                let enabled=self.pending.is_none() && !self.host_busy && self.project==self.loaded_project
                    && comparison_restore_scope(&self.status,&self.project,&self.selected_version).is_some();
                let b=ui.add_enabled(enabled,egui::Button::new("对照所选版本与本步输入"));
                #[cfg(test)] {self.restore_comparison_rect=Some([b.rect.min.x,b.rect.min.y,b.rect.max.x,b.rect.max.y]);}
                if b.clicked() && let Err(error) = self.start_restore_comparison(ctx) {
                    self.fail(error);
                }
            });
            ui.small("选择当前母版直接生成且技术检查通过的暂存版；只查看该版本和它的父版本，不会认可或采用。旧核心不支持安全核验时不可用。");
            if self.selected_version!=self.current() && !self.selected_version.is_empty()
                && self.versions().iter().find(|v|s(v,"id")==self.selected_version)
                    .is_some_and(|v|s(&v["reviews"]["technical"],"state")!="passed") {
                ui.colored_label(Color32::YELLOW,"所选版本尚未通过技术检查或缺少检查记录；请在验收页检查该版本后再恢复对照。");
            }
        }
        // A template binding canvas must show this project's current input,
        // never a candidate or a previous project's cached texture.
        let current=self.current();
        let fast_identity=self.fast.workflow_identity();
        let source=self.status["versions"].as_array().and_then(|versions|versions.iter().find(|v|s(v,"id")==current));
        let authority=fast_source_identity(&self.status,&self.project,&current,self.fast.workflow_dimensions());
        let valid_source=authority.is_some() && self.fast.workflow_source_identity()==authority.as_ref();
        let fast_copy_scope=self.pending.is_none() && !self.host_busy && !self.project.is_empty()
            && !current.is_empty() && self.project==self.loaded_project && self.selected_version==current
            && quality::same_project_path(s(&self.status,"project_path"),&self.project) && valid_source;
        self.harmony.sync_fast_copy(&fast_identity,fast_copy_scope);
        let guided_texture=source.and_then(|version| {
            let width=version["image"]["width"].as_u64()?;
            let height=version["image"]["height"].as_u64()?;
            let texture=self.textures[1].as_ref()?;
            (self.project==self.loaded_project && self.selected_version==current
                && self.preview_version==current && !current.is_empty()
                && !s(version,"image_path").is_empty() && self.preview_paths[1]==s(version,"image_path")
                && width>0 && height>0 && width.checked_mul(height).is_some_and(|n|n<=32_000_000)
                && texture.size()==[width as usize,height as usize]).then_some(texture)
        });
        self.harmony.sync_guided_source(guided_texture,self.pending.is_some() || self.host_busy);
        self.harmony.sync_comparison(
            &self.preview_version,
            &self.compare_base_version,
            self.textures[0].as_ref(),
            self.textures[1].as_ref(),
        );
        if self.pending_restore_comparison.is_some() {ui.small("正在载入对照；调整区暂不可编辑。");}
        let request = ui.add_enabled_ui(self.pending_restore_comparison.is_none(), |ui|
            self.harmony.ui(ui, &self.status, &self.selected_version)).inner;
        let tab = self.harmony.take_tab();
        let handoff = self.harmony.take_review_handoff();
        match (tab, handoff) {
            (Some(tab), Some(handoff)) if tab == "review" => {
                if self.review_handoff_matches(&handoff) {
                    self.selected_version = handoff.candidate;
                    self.tab = tab;
                    self.message = "已选中刚才对照的暂存版本；请分别检查并决定是否认可或采用。".into();
                    self.error = false;
                } else {
                    self.fail("对照版本或项目来源已变化，未切换验收目标；请刷新项目并重新打开对照。");
                }
            }
            (Some(tab), None) => self.tab = tab,
            (_, Some(_)) => self.fail("无法确认当前对照的验收目标；请刷新项目并重新打开对照。"),
            (None, None) => {}
        }
        if let Some(request) = request {
            if matches!(
                s(&request, "op"),
                "lighting_preview"
                    | "selective_color_preview"
                    | "registration_preview"
                    | "repair_strategy_preview"
                    | "repair_strategy_stage"
            ) {
                self.compare_base_version = self.current();
            }
            self.run(request, ctx);
        }
    }

    /// A review selection is only a navigation convenience. It never records
    /// a review, adopts a candidate, or exports any image.
    fn review_handoff_matches(&self, handoff: &harmony::ReviewHandoff) -> bool {
        let base = &handoff.base;
        let candidate = &handoff.candidate;
        if self.pending.is_some() || self.host_busy || self.project.is_empty()
            || self.project != self.loaded_project || self.project != handoff.project
            || base.is_empty() || candidate.is_empty() || candidate == base
            || self.current() != *base || self.compare_base_version != *base
            || self.preview_version != *candidate || !self.harmony.is_comparison()
            || (self.selected_version != *base && self.selected_version != *candidate)
            || fast_source_snapshot(&self.status, &self.project, base).is_none() {
            return false;
        }
        let Some(versions) = self.status["versions"].as_array() else {return false;};
        let mut sources = versions.iter().filter(|v|s(v,"id")==base);
        let Some(source) = sources.next() else {return false;};
        if sources.next().is_some() {return false;}
        let mut candidates = versions.iter().filter(|v|s(v,"id")==candidate);
        let Some(result) = candidates.next() else {return false;};
        if candidates.next().is_some() || s(result,"parent_id")!=base {return false;}
        let dims = |v:&Value| -> Option<[usize;2]> {
            let width=usize::try_from(v["image"]["width"].as_u64()?).ok()?;
            let height=usize::try_from(v["image"]["height"].as_u64()?).ok()?;
            (width>0 && height>0).then_some([width,height])
        };
        let sha=s(&result["image"],"sha256");
        let Some(size)=dims(source) else {return false;};
        let Some(before)=self.textures[0].as_ref() else {return false;};
        let Some(after)=self.textures[1].as_ref() else {return false;};
        let Some(display_size)=preview_dimensions_for_source(size) else {return false;};
        sha.len()==64 && sha.bytes().all(|b|b.is_ascii_hexdigit())
            && dims(result)==Some(size) && before.size()==display_size && after.size()==display_size
            && !s(source,"image_path").is_empty() && !s(result,"image_path").is_empty()
            && self.preview_paths[0]==s(source,"image_path") && self.preview_paths[1]==s(result,"image_path")
    }

    fn assist_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.sync_execution();
        if let Some(request) = self.assist.ui(ui, &self.status, &self.selected_version) {
            self.run(request, ctx);
        }
    }

    fn project_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, host: Option<&HostDocument>) {
        ui.strong("创建项目与画布快照");
        path_field(ui, "原图", &mut self.source, false);
        ui.horizontal(|ui| {
            ui.label("名称");
            ui.text_edit_singleline(&mut self.name);
        });
        ui.horizontal(|ui| {
            if ui.button("从原图创建").clicked() { self.run(json!({"op":"create","project":self.project,"source":self.source,"name":self.name}),ctx); }
            if ui.add_enabled(host.is_some(),egui::Button::new("从当前画布创建")).clicked() {
                self.checkpoint_action(true,host);
            }
            let checkpoint=ui.add_enabled(host.is_some() && !self.current().is_empty(),egui::Button::new("保存当前画布为新版本"));
            self.checkpoint_button_rect=Some([checkpoint.rect.min.x,checkpoint.rect.min.y,checkpoint.rect.max.x,checkpoint.rect.max.y]);
            if checkpoint.clicked(){self.checkpoint_action(false,host);}
        });
        ui.label("画布快照包含未保存的图层修改；不会覆盖原图或改变当前文档的保存位置。");
        ui.horizontal(|ui| {
            ui.label("版本备注");
            ui.add(egui::TextEdit::singleline(&mut self.note).desired_width(650.0));
        });
        ui.separator();
        ui.strong("构图与精修计划");
        ui.add(
            egui::TextEdit::multiline(&mut self.plan)
                .hint_text("构图、美型、光线、背景、保留区域与本次修改范围")
                .desired_rows(3)
                .desired_width(f32::INFINITY),
        );
        ui.add(
            egui::TextEdit::multiline(&mut self.risks)
                .hint_text("本图验收重点，每行一个，例如：眼妆保留；手腕与袖口连接")
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        if ui.button("记录待确认计划").clicked() {
            let risks: Vec<Value> = self
                .risks
                .lines()
                .filter(|s| !s.trim().is_empty())
                .enumerate()
                .map(|(i, s)| json!({"id":format!("risk-{}",i+1),"label":s.trim()}))
                .collect();
            self.run(
                json!({"op":"plan","project":self.project,"summary":self.plan,"risks":risks}),
                ctx,
            );
        }
        for p in self
            .status
            .get("plans")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{} · {}",
                    state_label(s(&p, "state")),
                    s(&p, "summary")
                ));
                if s(&p, "state") == "draft" && ui.button("确认此计划").clicked() {
                    self.run(
                        json!({"op":"confirm_plan","project":self.project,"plan_id":p.get("id")}),
                        ctx,
                    );
                }
            });
        }
        ui.separator();
        self.version_picker(ui);
        ui.horizontal(|ui| {
            if ui.button("打开所选版本到画布").clicked()
                && let Some(v)=self.versions().iter().find(|v|s(v,"id")==self.selected_version) {
                    let path=s(v,"image_path"); if !path.is_empty(){self.actions.push(HostAction::OpenImage{path:path.into()});}
                }
            if ui.button("将所选版本设为母版").clicked() { self.run(json!({"op":"adopt","project":self.project,"version_id":self.selected_version,"expected_version":self.current()}),ctx); }
        });
        egui::CollapsingHeader::new("项目记录").show(ui, |ui| {
            ui.monospace(serde_json::to_string_pretty(&self.status).unwrap_or_default());
        });
    }

    fn checkpoint_action(&mut self, create: bool, host: Option<&HostDocument>) {
        if self.project.trim().is_empty() {
            self.fail("请先填写新项目文件夹");
            return;
        }
        if host.is_none() {
            self.fail("没有打开的画布");
            return;
        }
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let destination = std::env::temp_dir()
            .join("natural-shaping-canvas")
            .join(format!("canvas-{nonce}.png"));
        let request = if create {
            json!({"op":"create","project":self.project,"source":destination,"name":self.name})
        } else {
            json!({"op":"checkpoint","project":self.project,"image":destination,"note":self.note,"expected_version":self.current()})
        };
        self.actions.push(HostAction::Checkpoint {
            destination: destination.clone(),
            request,
        });
        self.canvas_temporary = Some(destination);
        self.host_busy = true;
        self.message = "正在保存当前画布快照".into();
    }

    fn version_picker(&mut self, ui: &mut egui::Ui) {
        let versions = self.versions();
        let previous = self.selected_version.clone();
        let selected_label = versions
            .iter()
            .enumerate()
            .find(|(_, v)| s(v, "id") == self.selected_version)
            .map(|(i, v)| version_label(v, i))
            .unwrap_or_else(|| "选择版本".into());
        egui::ComboBox::from_id_salt("ns-version")
            .selected_text(selected_label)
            .width(460.0)
            .show_ui(ui, |ui| {
                for (index, v) in versions.iter().enumerate() {
                    let id = s(v, "id");
                    let label = format!(
                        "{}{}",
                        if id == self.current() {
                            "母版 · "
                        } else {
                            ""
                        },
                        version_label(v, index)
                    );
                    ui.selectable_value(&mut self.selected_version, id.into(), label)
                        .on_hover_text(id);
                }
            });
        if self.selected_version != previous {
            if let Some(scope)=self.pending_restore_comparison.as_mut() {scope.valid=false;}
            self.textures[1] = None;
            self.preview_version.clear();
        }
    }

    fn model_candidate_scope(&self,task_id:&str) -> Option<ModelCandidateHandoffScope> {
        let base=self.current();
        let source=fast_source_snapshot(&self.status,&self.project,&base)?;
        let task=self.models.candidate_handoff_task(task_id,&self.project,&self.settings.model_root)?;
        let (job,candidate)=model_candidate_handoff::target(&task,&self.project,&self.status)?;
        let job_record=self.status["jobs"].as_array()?.iter().find(|v|s(v,"id")==job)?.clone();
        let candidate_record=self.status["candidates"].as_array()?.iter().find(|v|s(v,"id")==candidate)?.clone();
        let original_sha=s(&self.status["source"],"sha256");
        if original_sha.len()!=64 || !original_sha.bytes().all(|b|b.is_ascii_hexdigit()) {return None;}
        Some(ModelCandidateHandoffScope {project:self.project.clone(),model_root:self.settings.model_root.clone(),
            core_executable:self.settings.core_executable.clone(),core_arguments:self.settings.core_arguments.clone(),
            base,source,task_id:task_id.into(),task,job,candidate,original_sha:original_sha.into(),job_record,candidate_record,valid:true})
    }
    fn model_candidate_project_status_matches(&self,scope:&ModelCandidateHandoffScope,status:&Value)->bool {
        if fast_source_snapshot(status,&scope.project,&scope.base).as_ref()!=Some(&scope.source)
            || s(&status["source"],"sha256")!=scope.original_sha
            || model_candidate_handoff::target(&scope.task,&scope.project,status)!=Some((scope.job.clone(),scope.candidate.clone())) {
            return false;
        }
        status["jobs"].as_array().is_some_and(|items|items.iter().find(|v|s(v,"id")==scope.job)==Some(&scope.job_record))
            && status["candidates"].as_array().is_some_and(|items|items.iter().find(|v|s(v,"id")==scope.candidate)==Some(&scope.candidate_record))
    }
    fn model_candidate_scope_matches(&self,scope:&ModelCandidateHandoffScope,status:&Value)->bool {
        if !scope.valid || !self.visible || self.tab!="models" || self.host_busy
            || self.project!=scope.project || self.loaded_project!=scope.project || self.selected_version!=scope.base
            || self.settings.model_root!=scope.model_root || self.settings.core_executable!=scope.core_executable
            || self.settings.core_arguments!=scope.core_arguments
            || self.models.candidate_handoff_task(&scope.task_id,&scope.project,&scope.model_root).as_ref()!=Some(&scope.task)
            || !self.model_candidate_project_status_matches(scope,status) {
            return false;
        }
        self.models.pending_project_refresh().is_none_or(|(project,latest)|project==scope.project
            && self.model_candidate_project_status_matches(scope,latest))
    }
    fn reconcile_model_candidate_handoff(&mut self) {
        if self.pending_model_candidate.as_ref().is_some_and(|scope|!self.model_candidate_scope_matches(scope,&self.status))
            && let Some(scope) = self.pending_model_candidate.as_mut()
        {
            scope.valid = false;
        }
    }
    fn open_model_candidate(&mut self, task_id: &str, ctx:&egui::Context) {
        if self.pending.is_some() || self.host_busy || self.project.is_empty()
            || self.project != self.loaded_project || self.selected_version != self.current() {
            self.fail("当前项目或母版尚未就绪；请刷新后再进入候选回贴。");
            return;
        }
        let Some(scope)=self.model_candidate_scope(task_id) else {
            self.fail("无法确认候选与当前项目、母版及任务一致；请刷新并核对后重试。");
            return;
        };
        if !self.model_candidate_scope_matches(&scope,&self.status) || !Path::new(&self.settings.core_executable).is_file() {
            self.fail("当前项目或核心不可核验；请刷新后重试。");return;
        }
        let settings=self.settings.clone();let project=scope.project.clone();let repaint=ctx.clone();
        let cancelled=Arc::new(AtomicBool::new(false));self.cancel=Some(Arc::clone(&cancelled));
        let (tx,rx)=mpsc::channel();
        std::thread::spawn(move || {
            let result=run_core(&settings,&json!({"op":"status","project":project}),&cancelled).and_then(|response| {
                let status=response.get("result").cloned().ok_or("项目状态返回为空")?;
                Ok(Completed{response,status:Some(status),project,..Default::default()})
            });
            let _=tx.send(result);repaint.request_repaint();
        });
        self.pending=Some(rx);self.pending_model_candidate=Some(scope);self.busy_label="model_candidate_handoff".into();
        self.message="正在核验当前母版及候选关联信息；尚未回贴。".into();self.error=false;ctx.request_repaint();
    }
    fn apply_model_candidate(&mut self, scope:&ModelCandidateHandoffScope) {
        // Never retain another task's file paths, crop plan or blending values.
        // The user must explicitly provide a mask for this source photo.
        self.selected_job = scope.job.clone();
        self.selected_candidate = scope.candidate.clone();
        self.mask_path.clear();
        self.model_handoff_mask_pending = true;
        self.candidate_path.clear();
        self.candidate_crop_offset = [0, 0];
        self.candidate_crop_texture = None;
        self.candidate_crop_preview_sha.clear();
        self.last_response = Value::Null;
        self.patch_rect = [0, 0, 0, 0];
        self.patch_padding = [64; 4];
        self.target_size = [768; 2];
        self.feather = 6.0;
        self.opacity = 1.0;
        self.patch_view = "patch".into();
        self.tab = "patch".into();
        self.model_mask_scroll = Some(ModelMaskScrollScope {
            project:scope.project.clone(), project_id:scope.source.0.clone(), base:scope.base.clone(),
            task_id:scope.task_id.clone(), job:scope.job.clone(), candidate:scope.candidate.clone(),
        });
        self.message = "已定位此任务的候选；请选择并核对本图蒙版，尚未回贴。".into();
        self.error = false;
    }

    fn model_mask_scroll_matches(&self, scope:&ModelMaskScrollScope) -> bool {
        if !self.visible || self.tab!="patch" || self.patch_view!="patch"
            || self.project!=scope.project || self.loaded_project!=scope.project
            || self.current()!=scope.base || self.selected_version!=scope.base
            || s(&self.status,"project_id")!=scope.project_id
            || self.selected_job!=scope.job || self.selected_candidate!=scope.candidate
            || !self.model_handoff_mask_pending || !self.mask_path.is_empty()
            || self.pending.is_some() || self.host_busy {return false;}
        let Some(task)=self.models.candidate_handoff_task(&scope.task_id,&scope.project,&self.settings.model_root) else {return false;};
        model_candidate_handoff::target(&task,&scope.project,&self.status)
            ==Some((scope.job.clone(),scope.candidate.clone()))
    }

    fn reconcile_model_mask_scroll(&mut self) {
        if self.model_mask_scroll.as_ref().is_some_and(|scope|!self.model_mask_scroll_matches(scope)) {
            self.model_mask_scroll=None;
        }
    }

    fn patch_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if let Some(controls) = self.patch_controls.as_object_mut() {
            controls.remove("candidate_crop_path");
            controls.remove("candidate_crop_inspect");
            controls.remove("candidate_crop_import");
        }
        ui.horizontal_wrapped(|ui| {
            let button =
                ui.selectable_value(&mut self.patch_view, "patch".into(), "局部输入与回贴");
            self.patch_controls["patch_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
            let button =
                ui.selectable_value(&mut self.patch_view, "prop".into(), "道具完整扩图与裁回");
            self.patch_controls["prop_tab_rect"] = json!([
                button.rect.min.x,
                button.rect.min.y,
                button.rect.max.x,
                button.rect.max.y
            ]);
        });
        if self.patch_view == "prop" {
            let current = self.current();
            let dimensions = self
                .versions()
                .iter()
                .find(|v| s(v, "id") == current)
                .map(|v| {
                    [
                        v.pointer("/image/width")
                            .and_then(Value::as_u64)
                            .unwrap_or(1) as u32,
                        v.pointer("/image/height")
                            .and_then(Value::as_u64)
                            .unwrap_or(1) as u32,
                    ]
                })
                .unwrap_or([1, 1]);
            let texture = if self.preview_version == current {
                self.textures[1].as_ref()
            } else {
                None
            };
            self.props
                .sync(&self.project, &current, dimensions, texture);
            if let Some(request) = self.props.ui(ui, &self.status) {
                self.run(request, ctx);
            }
            if let Some((job, prompt)) = self.props.take_model_job() {
                self.models.select_prepared_job(&job, &prompt);
                self.tab = "models".into();
            }
            if let Some((source, candidate)) = self.props.take_quality_handoff() {
                self.selected_candidate = candidate;
                self.tab = "quality".into();
                self.message = format!(
                    "接缝返修来源：{source}。先核对当前工作母版，再框选连接点准备局部任务。"
                );
            }
            return;
        }
        self.patch_legacy_ui(ui, ctx);
    }
    fn patch_legacy_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.strong("1 · 准备带上下文的局部输入");
        ui.label("坐标使用当前母版像素；padding 保留周边上下文，回贴只影响有效蒙版。");
        if ui.button("刷新当前母版预览").clicked() {
            self.run(json!({"op":"preview","project":self.project,"version_id":self.current(),"max_height":self.settings.compare_height}), ctx);
        }
        self.selection_ui(ui);
        ui.horizontal(|ui| {
            for (i, label) in ["X", "Y", "宽", "高"].iter().enumerate() {
                ui.label(*label);
                if let Some(n) = self.patch_rect.get_mut(i) {
                    ui.add(egui::DragValue::new(n).range(0..=100000));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("上下文边距");
            for (i, label) in ["左", "上", "右", "下"].iter().enumerate() {
                ui.label(*label);
                if let Some(n) = self.patch_padding.get_mut(i) {
                    ui.add(egui::DragValue::new(n).range(0..=4096));
                }
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.target_aspect_lock, "保持上下文画幅比例");
            ui.label("输入长边");
            ui.add(egui::DragValue::new(&mut self.target_long_edge).range(64..=8192));
        });
        if self.target_aspect_lock {
            self.target_size =
                fit_target_size(self.patch_rect, self.patch_padding, self.target_long_edge);
        }
        ui.horizontal(|ui| {ui.label("生成输入");ui.add_enabled_ui(!self.target_aspect_lock,|ui|{for n in &mut self.target_size{ui.add(egui::DragValue::new(n).range(1..=8192));}});if ui.button("准备局部输入").clicked(){self.run(json!({"op":"prepare_patch","project":self.project,"rect":self.patch_rect,"padding":self.patch_padding,"target_size":self.target_size,"expected_version":self.current()}),ctx);}});
        let jobs = self
            .status
            .get("jobs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let previous_job = self.selected_job.clone();
        let selected_label = jobs
            .iter()
            .enumerate()
            .find(|(_, j)| s(j, "id") == self.selected_job)
            .map(|(i, j)| job_label(j, i))
            .unwrap_or_else(|| "选择局部任务".into());
        egui::ComboBox::from_id_salt("ns-jobs")
            .selected_text(selected_label)
            .width(460.0)
            .show_ui(ui, |ui| {
                for (index, j) in jobs.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected_job,
                        s(j, "id").into(),
                        job_label(j, index),
                    )
                    .on_hover_text(s(j, "id"));
                }
            });
        if previous_job != self.selected_job {
            self.selected_candidate.clear();
            self.candidate_path.clear();
            self.model_handoff_mask_pending = false;
            self.mask_path = jobs
                .iter()
                .find(|j| s(j, "id") == self.selected_job)
                .map(|j| s(j, "mask_path").into())
                .unwrap_or_default();
        }
        if let Some(j) = jobs.iter().find(|j| s(j, "id") == self.selected_job) {
            ui.label(format!("输入：{}", s(j, "input_path")));
            if self.mask_path.is_empty() && !self.model_handoff_mask_pending {
                self.mask_path = s(j, "mask_path").into();
            }
        }
        ui.separator();
        ui.strong("2 · 导入生成候选");
        ui.horizontal(|ui| {
            ui.label("候选图");
            let field = ui.add(egui::TextEdit::singleline(&mut self.candidate_path).desired_width(620.0));
            self.patch_controls["candidate_crop_path"] = json!([field.rect.min.x, field.rect.min.y, field.rect.max.x, field.rect.max.y]);
            if ui.button("选择…").clicked()
                && let Some(path) = rfd::FileDialog::new().pick_file()
            {
                self.candidate_path = path.to_string_lossy().into_owned();
            }
        });
        ui.label("若比例不符，可先查看建议裁切；只裁边，不拉伸。候选文件变化后需重新检查。比例一致不代表内容已对齐，回贴前仍需检查。 ");
        if let Some(limits) = self.last_response.pointer("/result/crop_plan")
            .and_then(|plan| candidate_crop_offset_limits(plan, &self.selected_job, &self.current(), &self.candidate_path)) {
            ui.label(format!("上次检查的可调偏移（候选像素）：横向 {} 至 {}，纵向 {} 至 {}。修改后须重新检查；文件内容变化也须重新检查。",
                limits[0].0, limits[0].1, limits[1].0, limits[1].1));
            if (0..2).any(|i| i64::from(self.candidate_crop_offset[i]) < limits[i].0 || i64::from(self.candidate_crop_offset[i]) > limits[i].1) {
                ui.colored_label(egui::Color32::YELLOW, "当前偏移超出上次检查的范围，请调整后重新检查。");
            }
        }
        ui.horizontal(|ui| {
            ui.label("裁框偏移（候选像素）：横向");
            ui.add(egui::DragValue::new(&mut self.candidate_crop_offset[0]).range(-8192..=8192));
            ui.label("纵向");
            ui.add(egui::DragValue::new(&mut self.candidate_crop_offset[1]).range(-8192..=8192));
        });
        let inspect_crop = ui.button("检查候选画幅并建议裁切");
        self.patch_controls["candidate_crop_inspect"] = json!([inspect_crop.rect.min.x, inspect_crop.rect.min.y, inspect_crop.rect.max.x, inspect_crop.rect.max.y]);
        if inspect_crop.clicked() {
            self.last_response = Value::Null;
            self.candidate_crop_texture = None;
            self.candidate_crop_preview_sha.clear();
            self.run(json!({"op":"inspect_candidate_crop","project":self.project,"job_id":self.selected_job,"image":self.candidate_path,"expected_version":self.current(),"offset":self.candidate_crop_offset,"frame_in_ui":true}),ctx);
        }
        let crop_plan = self.last_response.pointer("/result/crop_plan").cloned();
        if let Some(plan) = crop_plan.filter(|p| crop_plan_matches(p, &self.selected_job, &self.current(), &self.candidate_path, self.candidate_crop_offset)) {
            let field = |name: &str| plan.get(name).map(Value::to_string).unwrap_or_else(|| "未知".into());
            ui.label(format!("候选尺寸 {}；任务尺寸 {}；裁框 [左,上,宽,高] {}；四边裁去 [左,上,右,下] {}", field("source_size"), field("target_size"), field("crop_rect"), field("discarded_edges")));
            ui.label(format!("色彩：{}；坐标为方向归正后的候选像素。", s(&plan,"color_policy")));
            let asset = &plan["preview_asset"];
            let preview_sha = s(asset, "sha256");
            if self.candidate_crop_preview_sha != preview_sha || self.candidate_crop_texture.is_none() {
                self.candidate_crop_texture = None;
                self.candidate_crop_preview_sha.clear();
                match verified_preview::load(s(&plan,"preview_path"), asset, &self.project, true) {
                    Ok(pixels) => {
                        let color = egui::ColorImage::from_rgba_unmultiplied([pixels.width, pixels.height], &pixels.pixels);
                        self.candidate_crop_texture = Some(ctx.load_texture("candidate-crop-preview", color, egui::TextureOptions::LINEAR));
                        self.candidate_crop_preview_sha = preview_sha.into();
                    }
                    Err(error) => { ui.colored_label(egui::Color32::RED, format!("裁框预览不可用：{error}")); }
                }
            }
            let mut frame_valid = false;
            if let Some(texture) = &self.candidate_crop_texture {
                ui.label("红框内保留；修改偏移后须重新检查。");
                frame_valid = paint_candidate_crop_preview(ui, texture, &plan);
                if !frame_valid { ui.colored_label(egui::Color32::RED, "裁框坐标无效，请重新检查候选。"); }
            }
            let import_crop = ui.add_enabled(frame_valid, egui::Button::new("按建议裁切并导入新候选"));
            self.patch_controls["candidate_crop_import"] = json!([import_crop.rect.min.x, import_crop.rect.min.y, import_crop.rect.max.x, import_crop.rect.max.y]);
            if import_crop.clicked() {
                self.run(json!({"op":"import_cropped_candidate","project":self.project,"job_id":self.selected_job,"image":self.candidate_path,"crop_rect":plan.get("crop_rect"),"expected_sha256":s(&plan,"source_sha256"),"expected_version":self.current(),"expected_input_sha256":s(&plan,"job_input_sha256"),"note":self.note}),ctx);
            }
        }
        if ui.button("导入为该任务的候选").clicked() {
            self.run(json!({"op":"import_candidate","project":self.project,"job_id":self.selected_job,"image":self.candidate_path,"note":self.note}),ctx);
        }
        let candidates = self
            .status
            .get("candidates")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let selected_label = candidates
            .iter()
            .enumerate()
            .find(|(_, c)| s(c, "id") == self.selected_candidate)
            .map(|(i, c)| candidate_label(c, i))
            .unwrap_or_else(|| "选择候选".into());
        egui::ComboBox::from_id_salt("ns-candidates")
            .selected_text(selected_label)
            .width(460.0)
            .show_ui(ui, |ui| {
                for (index, c) in candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| s(c, "job_id") == self.selected_job)
                {
                    ui.selectable_value(
                        &mut self.selected_candidate,
                        s(c, "id").into(),
                        candidate_label(c, index),
                    )
                    .on_hover_text(s(c, "id"));
                }
            });
        ui.separator();
        let mask_heading=ui.strong("3 · 蒙版回贴，生成待验收版本");
        self.reconcile_model_mask_scroll();
        if self.model_mask_scroll.take().is_some() {
            // Instant, one-shot navigation leaves any later manual scrolling alone.
            mask_heading.scroll_to_me_animation(Some(egui::Align::TOP),egui::style::ScrollAnimation::none());
        }
        self.patch_controls["handoff_default_mask_rect"] = Value::Null;
        if self.model_handoff_mask_pending {
            let job_summary=jobs.iter().enumerate().find(|(_,job)|s(job,"id")==self.selected_job)
                .map(|(index,job)|job_label(job,index)).unwrap_or_else(||"任务未选择".into());
            let candidate_summary=candidates.iter().position(|candidate|s(candidate,"id")==self.selected_candidate)
                .map(|index|format!("候选{}",index+1)).unwrap_or_else(||"候选未选择".into());
            ui.small(format!("当前：{job_summary} · {candidate_summary}"));
            ui.colored_label(Color32::YELLOW, "请为本图选择并核对蒙版；未沿用其他任务的蒙版。默认蒙版不等于已确认的保护范围。");
            let default_mask = jobs.iter().find(|job| s(job,"id")==self.selected_job)
                .map(|job| s(job,"mask_path")).unwrap_or("");
            let choose_default = ui.add_enabled(!default_mask.is_empty(), egui::Button::new("选择本任务默认蒙版"));
            self.patch_controls["handoff_default_mask_rect"] = json!([choose_default.rect.min.x,choose_default.rect.min.y,choose_default.rect.max.x,choose_default.rect.max.y]);
            if choose_default.clicked() {
                self.mask_path = default_mask.into();
            }
        }
        path_field(ui, "蒙版", &mut self.mask_path, false);
        ui.horizontal(|ui| {
            ui.label("边缘羽化 px");
            ui.add(egui::DragValue::new(&mut self.feather).range(0.0..=200.0));
            ui.add(egui::Slider::new(&mut self.opacity, 0.0..=1.0).text("强度"));
        });
        let can_composite = !self.model_handoff_mask_pending || !self.mask_path.trim().is_empty();
        let composite = ui.add_enabled(can_composite,egui::Button::new("回贴到母版副本"));
        self.patch_controls["handoff_composite_rect"] = json!([composite.rect.min.x,composite.rect.min.y,composite.rect.max.x,composite.rect.max.y]);
        self.patch_controls["handoff_composite_enabled"] = json!(can_composite);
        if composite.clicked() {
            self.run(json!({"op":"composite","project":self.project,"candidate_id":self.selected_candidate,"mask":self.mask_path,"feather":self.feather,"opacity":self.opacity,"expected_version":self.current()}),ctx);
        }
        ui.label("回贴先生成候选版本；通过验收后再设为母版。过期任务不会套用到另一母版。");
        self.patch_controls["handoff_state"] = json!({"job_id":self.selected_job,"candidate_id":self.selected_candidate,
            "mask_selected":!self.mask_path.trim().is_empty(),"mask_requires_selection":self.model_handoff_mask_pending,
            "crop_offset":self.candidate_crop_offset,"has_candidate_file":!self.candidate_path.is_empty(),
            "has_crop_plan":self.last_response.pointer("/result/crop_plan").is_some(),
            "feather":self.feather,"opacity":self.opacity});
    }

    fn review_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let versions = self.versions();
        let previous = self.compare_base_version.clone();
        ui.horizontal(|ui| {
            ui.label("左侧参照");
            let selected_label = versions
                .iter()
                .enumerate()
                .find(|(_, v)| s(v, "id") == self.compare_base_version)
                .map(|(i, v)| version_label(v, i))
                .unwrap_or_else(|| "原图".into());
            egui::ComboBox::from_id_salt("ns-left-version")
                .selected_text(selected_label)
                .width(360.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.compare_base_version, String::new(), "原图");
                    for (index, v) in versions.iter().enumerate() {
                        let id = s(v, "id");
                        ui.selectable_value(
                            &mut self.compare_base_version,
                            id.into(),
                            version_label(v, index),
                        )
                        .on_hover_text(id);
                    }
                });
        });
        if previous != self.compare_base_version {
            self.textures[0] = None;
        }
        self.version_picker(ui);
        ui.horizontal(|ui| {
            if ui.button("加载原图与所选版本").clicked(){self.run(json!({"op":"preview","project":self.project,"version_id":self.selected_version,"max_height":self.settings.compare_height}),ctx);}
            ui.selectable_value(&mut self.compare_mode,"并排".into(),"并排");ui.selectable_value(&mut self.compare_mode,"叠图".into(),"叠图");
            ui.add(egui::Slider::new(&mut self.zoom,0.5..=4.0).text("同步缩放"));
        });
        if self.compare_mode == "叠图" {
            ui.add(egui::Slider::new(&mut self.blend, 0.0..=1.0).text("结果不透明度"));
        }
        ui.small(format!(
            "对照最高 {} px；窗口较小时适配。放大后可滚动查看细节。",
            self.settings.compare_height
        ));
        self.compare_ui(ui);
        ui.separator();
        ui.strong("分开记录技术检查、视觉检查、用户认可和训练授权");
        if ui.button("运行所选版本技术检查").clicked() {
            self.run(
                json!({"op":"verify","project":self.project,"version_id":self.selected_version}),
                ctx,
            );
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("ns-review-section").selected_text(section_label(&self.review_section)).show_ui(ui,|ui|{for (id,label) in [("technical","技术检查"),("visual","视觉检查"),("user","用户认可"),("training","训练授权")]{ui.selectable_value(&mut self.review_section,id.into(),label);}});
            let choices:&[&str]=match self.review_section.as_str(){"technical"=>&["pending","failed"],"user"=>&["pending","accepted","rejected"],"training"=>&["not_authorized","authorized","excluded"],_=>&["pending","passed","failed"]};
            if !choices.contains(&self.review_state.as_str()){self.review_state=choices.first().copied().unwrap_or("pending").into();}
            egui::ComboBox::from_id_salt("ns-review-state").selected_text(state_label(&self.review_state)).show_ui(ui,|ui|{for id in choices{ui.selectable_value(&mut self.review_state,(*id).into(),state_label(id));}});
            if ui.button("记录所选版本验收").clicked(){self.run(json!({"op":"review","project":self.project,"version_id":self.selected_version,"section":self.review_section,"state":self.review_state,"notes":self.note}),ctx);}
        });
        ui.horizontal(|ui| {
            ui.label("备注");
            ui.add(egui::TextEdit::singleline(&mut self.note).desired_width(650.0));
        });
        if let Some(v) = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == self.selected_version)
        {
            ui.horizontal_wrapped(|ui| {
                for section in ["technical", "visual", "user", "training"] {
                    let state = v
                        .get("reviews")
                        .and_then(|r| r.get(section))
                        .map(|r| s(r, "state"))
                        .unwrap_or("pending");
                    ui.label(format!(
                        "{}：{}",
                        section_label(section),
                        state_label(state)
                    ));
                }
            });
            egui::CollapsingHeader::new("技术记录").show(ui, |ui| {
                ui.monospace(
                    serde_json::to_string_pretty(v.get("reviews").unwrap_or(&Value::Null))
                        .unwrap_or_default(),
                );
            });
            for risk in v
                .get("risks")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
            {
                ui.horizontal_wrapped(|ui|{ui.label(format!("{} · {}",state_label(s(&risk,"state")),s(&risk,"label")));for state in ["pending","passed","failed"]{if ui.small_button(state_label(state)).clicked(){self.run(json!({"op":"risk","project":self.project,"version_id":self.selected_version,"id":risk.get("id"),"label":risk.get("label"),"state":state}),ctx);}}});
            }
        }
        egui::CollapsingHeader::new("新增本图检查点").show(ui,|ui|{ui.horizontal(|ui|{ui.label("标识");ui.text_edit_singleline(&mut self.risk_id);ui.label("检查点");ui.text_edit_singleline(&mut self.risk_label);});if ui.button("添加检查点").clicked(){self.run(json!({"op":"risk","project":self.project,"version_id":self.selected_version,"id":self.risk_id,"label":self.risk_label,"state":"pending"}),ctx);}});
    }

    fn compare_ui(&self, ui: &mut egui::Ui) {
        if self.textures.iter().any(Option::is_none) {
            ui.label("加载后可并排查看或叠图检查。预览默认限高 720 px。");
            return;
        }
        // Keep the entire image visible at fit zoom, including on a high-DPI display.
        // The relative content position cancels the parent scroll offset, so scrolling
        // cannot make this frame grow/shrink and feed back into the scroll layout.
        let above = (ui.cursor().top() - self.content_top).max(0.0);
        let remaining = (self.content_viewport_height - above - 64.0).max(120.0);
        let pixels_per_point = ui.ctx().pixels_per_point().max(0.5);
        let max_height = (self.settings.compare_height.clamp(240, 1440) as f32 / pixels_per_point)
            .min(remaining);
        egui::ScrollArea::both()
            .id_salt("ns-compare-pan")
            .max_height(max_height + 40.0)
            .show(ui, |ui| {
                if self.compare_mode == "并排" {
                    let panel_width = (ui.available_width() / 2.0 - 12.0).max(120.0);
                    ui.horizontal_top(|ui| {
                        for (index, title) in [
                            if self.compare_base_version.is_empty() {
                                "原图"
                            } else {
                                "参照版本"
                            },
                            "所选版本",
                        ]
                        .iter()
                        .enumerate()
                        {
                            if let Some(Some(tex)) = self.textures.get(index) {
                                ui.vertical(|ui| {
                                    ui.label(*title);
                                    let fit = (panel_width / tex.size_vec2().x)
                                        .min(max_height / tex.size_vec2().y)
                                        .min(1.0);
                                    ui.add(
                                        egui::Image::from_texture(tex)
                                            .fit_to_exact_size(tex.size_vec2() * fit * self.zoom),
                                    );
                                });
                            }
                        }
                    });
                } else if let (Some(Some(a)), Some(Some(b))) =
                    (self.textures.first(), self.textures.get(1))
                {
                    let fit = (ui.available_width() / b.size_vec2().x)
                        .min(max_height / b.size_vec2().y)
                        .min(1.0);
                    let size = b.size_vec2() * fit * self.zoom;
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                    ui.painter().image(a.id(), rect, uv, Color32::WHITE);
                    ui.painter()
                        .image(b.id(), rect, uv, Color32::WHITE.gamma_multiply(self.blend));
                }
            });
    }

    fn selection_ui(&mut self, ui: &mut egui::Ui) {
        let current = self.current();
        if self.preview_version != current {
            ui.label("请刷新当前母版预览，再拖动选择区域。");
            return;
        }
        let dimensions = self
            .versions()
            .iter()
            .find(|v| s(v, "id") == current)
            .and_then(|v| {
                Some((
                    v.pointer("/image/width")?.as_u64()? as f32,
                    v.pointer("/image/height")?.as_u64()? as f32,
                ))
            });
        let Some((width, height)) = dimensions else {
            return;
        };
        let Some(Some(tex)) = self.textures.get(1) else {
            return;
        };
        ui.label("在母版预览中拖动选择区域；下方数值可继续微调。");
        let fit = (ui.available_width().min(620.0) / tex.size_vec2().x)
            .min(360.0 / tex.size_vec2().y)
            .min(1.0);
        let response = ui.add(
            egui::Image::from_texture(tex)
                .fit_to_exact_size(tex.size_vec2() * fit)
                .sense(egui::Sense::drag()),
        );
        let screen = response.rect;
        if response.drag_started() {
            self.selection_start = response.interact_pointer_pos();
        }
        if response.dragged()
            && let (Some(start), Some(end)) =
                (self.selection_start, response.interact_pointer_pos())
        {
            let chosen = egui::Rect::from_two_pos(start, end).intersect(screen);
            let x = ((chosen.left() - screen.left()) / screen.width() * width)
                .clamp(0.0, width)
                .round() as i32;
            let y = ((chosen.top() - screen.top()) / screen.height() * height)
                .clamp(0.0, height)
                .round() as i32;
            let w = (chosen.width() / screen.width() * width).max(1.0).round() as i32;
            let h = (chosen.height() / screen.height() * height)
                .max(1.0)
                .round() as i32;
            self.patch_rect = [x, y, w, h];
        }
        if response.drag_stopped() {
            self.selection_start = None;
        }
        let [x, y, w, h] = self.patch_rect;
        let selection = egui::Rect::from_min_size(
            screen.min
                + vec2(
                    x as f32 / width * screen.width(),
                    y as f32 / height * screen.height(),
                ),
            vec2(
                w as f32 / width * screen.width(),
                h as f32 / height * screen.height(),
            ),
        );
        ui.painter().rect_stroke(
            selection.intersect(screen),
            0.0,
            egui::Stroke::new(2.0, Color32::from_rgb(80, 190, 240)),
            egui::StrokeKind::Inside,
        );
    }

    fn delivery_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.version_picker(ui);
        ui.horizontal(|ui| {
            ui.label("新交付文件夹");
            ui.add(egui::TextEdit::singleline(&mut self.export_path).desired_width(620.0));
            if ui.button("选择父目录…").clicked()
                && let Some(parent) = rfd::FileDialog::new().pick_folder()
            {
                let leaf = if self.selected_version.is_empty() {
                    "delivery".to_string()
                } else {
                    format!("{}-delivery", self.selected_version)
                };
                self.export_path = parent.join(leaf).to_string_lossy().into_owned();
            }
        });
        ui.small("填写尚不存在的文件夹；其中同时保存成图和交付记录。");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.export_format, "PNG".into(), "PNG");
            ui.selectable_value(&mut self.export_format, "JPEG".into(), "JPEG");
            ui.selectable_value(&mut self.export_format, "PSD".into(), "分层 PSD");
            if self.export_format == "JPEG" {
                ui.add(egui::Slider::new(&mut self.export_quality, 60..=100).text("质量"));
            }
        });
        ui.checkbox(&mut self.accepted_only, "仅允许导出已验收版本");
        if ui.button("导出所选版本").clicked() {
            let request = if self.export_format == "PSD" {
                json!({"op":"export_psd","project":self.project,"version_id":self.selected_version,"destination":self.export_path,"cli":self.settings.photocraft_cli,"require_accepted":self.accepted_only,"timeout":120})
            } else {
                json!({"op":"export","project":self.project,"destination":self.export_path,"version_id":self.selected_version,"format":self.export_format,"quality":self.export_quality,"require_accepted":self.accepted_only})
            };
            self.run(request, ctx);
        }
        ui.label("原始文件、母版、候选和终稿分别保存；导出不会覆盖项目中的素材。");
        ui.separator();
        if let Some((path, candidate)) = completed_delivery_path(self) {
            ui.label(format!("{}：{path}", if candidate {"候选导出位置"} else {"交付位置"}));
        }
        egui::CollapsingHeader::new("技术记录").show(ui, |ui| {
            ui.monospace(serde_json::to_string_pretty(&self.last_response).unwrap_or_default());
        });
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if ui.button("打开模型与任务配置").clicked() {
            self.tab = "models".into();
        }
        path_field(ui, "核心程序", &mut self.settings.core_executable, false);
        path_field(
            ui,
            "PhotoCraft CLI",
            &mut self.settings.photocraft_cli,
            false,
        );
        ui.horizontal(|ui| {
            ui.label("模型数据目录");
            ui.add(egui::TextEdit::singleline(&mut self.settings.model_root).desired_width(500.0));
            if ui.button("选择模型数据位置…").clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                self.settings.model_root = path.to_string_lossy().into_owned();
            }
        });
        ui.label("启动参数（JSON 数组；打包程序使用 [\"request\"]）");
        ui.text_edit_singleline(&mut self.core_args);
        ui.horizontal(|ui| {
            ui.label("项目目录");
            ui.text_edit_singleline(&mut self.settings.project_root);
            if ui.button("选择").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.settings.project_root = p.to_string_lossy().into_owned();
            }
        });
        ui.horizontal(|ui| {
            ui.label("共享预设库目录");
            ui.add(egui::TextEdit::singleline(&mut self.settings.shared_presets_dir).desired_width(400.0));
            if ui.button("选择预设库…").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.settings.shared_presets_dir = p.to_string_lossy().into_owned();
            }
        });
        ui.small("留空使用当前版本的预设库。选择已有的绝对目录；保存设置后重启生效，不会复制或合并已有预设。");
        if let Some(parent) = self.settings_file.parent() {
            ui.small(format!("当前版本默认预设库：{}", parent.join("personal-presets").display()));
        }
        if std::env::var_os("NATURAL_SHAPING_PRESETS_DIR").is_some() {
            ui.small("当前启动环境指定了预设库目录，优先使用启动环境中的目录。");
        }
        ui.add(
            egui::Slider::new(&mut self.settings.compare_height, 480..=1080)
                .text("对照显示高度 px"),
        );
        ui.separator();
        ui.checkbox(
            &mut self.settings.aesthetic_profile_enabled,
            "读取本地个人审美档案",
        );
        path_field(
            ui,
            "审美档案 JSON",
            &mut self.settings.aesthetic_profile_path,
            false,
        );
        ui.small("档案缺失时使用通用复核规则。内容留在本机，不写入预设、导出图片或软件包。");
        if ui.button("保存设置").clicked() {
            if !self.settings.shared_presets_dir.is_empty() {
                let mut check = json!({"op":"tone_preset_list"});
                if let Err(e) = bind_explicit_personal_presets_root(
                    &mut check,
                    Some(std::ffi::OsStr::new(&self.settings.shared_presets_dir)),
                ) {
                    self.fail(e);
                    return;
                }
            }
            match serde_json::from_str::<Vec<String>>(&self.core_args) {
                Ok(args) => {
                    self.settings.core_arguments = args;
                    match self.save_settings() {
                        Ok(()) => {
                            self.message = "设置已保存；共享预设库目录将在重启后生效".into();
                            self.error = false;
                        }
                        Err(e) => self.fail(e),
                    }
                }
                Err(e) => self.fail(format!("启动参数需要 JSON 数组：{e}")),
            }
        }
        ui.small(format!("配置：{}", self.settings_file.display()));
        ui.separator();
        ui.label("模型生成保持独立。第一批功能处理项目、候选回贴、验收和交付，无需加载本地模型。");
        egui::CollapsingHeader::new("高级 · JSON 核心操作").show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut self.advanced)
                    .code_editor()
                    .desired_rows(8)
                    .desired_width(f32::INFINITY),
            );
            if ui.button("执行 JSON 操作").clicked() {
                match serde_json::from_str::<Value>(&self.advanced) {
                    Ok(mut r) => {
                        if r.get("project").is_none() {
                            r["project"] = json!(self.project);
                        }
                        self.run(r, ctx);
                    }
                    Err(e) => self.fail(e.to_string()),
                }
            }
            ui.monospace(serde_json::to_string_pretty(&self.last_response).unwrap_or_default());
        });
    }

    fn save_settings(&self) -> Result<(), String> {
        let value = settings_for_storage(&self.settings, std::env::var_os("NATURAL_SHAPING_MANAGED_BUNDLE").is_some())
            .map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
        if let Some(p) = self.settings_file.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let temp = self.settings_file.with_extension("json.tmp");
        std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(temp, &self.settings_file).map_err(|e| e.to_string())
    }
}

fn settings_for_storage(settings: &Settings, managed_bundle: bool) -> serde_json::Result<Value> {
    let mut value = serde_json::to_value(settings)?;
    if managed_bundle && let Some(fields) = value.as_object_mut() {
        let defaults = Settings::default();
        if Path::new(&settings.core_executable) == Path::new(&defaults.core_executable)
            && settings.core_arguments == defaults.core_arguments
        {
            fields.remove("core_executable");
        }
        if Path::new(&settings.photocraft_cli) == Path::new(&defaults.photocraft_cli) {
            fields.remove("photocraft_cli");
        }
    }
    Ok(value)
}

fn copy_image_task(ui: &egui::Ui, guide: &str, prompt: &str) {
    ui.ctx().copy_text(format!("参考图\n{guide}\n\nImage 提示词\n{prompt}"));
}

fn s<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn trimmed_json(value:&Value) -> Value {
    match value {
        Value::String(v)=>json!(v.trim()),
        Value::Array(a)=>Value::Array(a.iter().map(trimmed_json).collect()),
        Value::Object(m)=>Value::Object(m.iter().map(|(k,v)|(k.clone(),trimmed_json(v))).collect()),
        _=>value.clone(),
    }
}

fn whole_frame_prepare_response_matches(request:&Value,response:&Value,status:&Value) -> bool {
    let base=s(request,"expected_version");let sha=s(request,"expected_source_sha256");let t=&response["result"]["treatment"];
    if request["require_no_existing_plan"]!=true || sha.len()!=64 || s(t,"id").is_empty() || s(t,"content_sha256").is_empty()
        || s(t,"source_version")!=base || s(t,"source_sha256")!=sha || t["confirmed"]!=false || s(t,"style")!=s(request,"style")
        || !workflow_presets::same_json(&trimmed_json(&t["objectives"]),&trimmed_json(&request["objectives"]))
        || !workflow_presets::same_json(&trimmed_json(&t["guides"]),&trimmed_json(&request["guides"]))
        || status["schema_version"].as_u64()!=Some(1) || status["plan_authority_complete"]!=true
        || !quality::same_project_path(s(status,"project_path"),s(request,"project")) || s(status,"current_version")!=base {return false;}
    let Some(versions)=status["versions"].as_array() else {return false;};
    let Some(source)=versions.iter().find(|v|s(v,"id")==base && s(&v["image"],"sha256")==sha) else {return false;};
    if t["native_size"]!=json!([source["image"]["width"],source["image"]["height"]]) {return false;}
    let Some(plans)=status["plans"].as_array() else {return false;};
    let Some(treatments)=status["treatments"].as_array() else {return false;};
    let Some(confirmations)=status["treatment_confirmations"].as_array() else {return false;};
    plans.len()==1 && treatments.len()==1 && confirmations.is_empty()
        && s(&plans[0],"id")==s(t,"plan_id") && s(&plans[0],"state")=="draft"
        && s(&treatments[0],"id")==s(t,"id") && s(&treatments[0],"content_sha256")==s(t,"content_sha256")
}

/// Builds only the explicit whole-frame shortcut. Project status is a UI
/// precondition; lighting_preview independently revalidates authority and
/// protection under the project lock before it writes a staged version.
fn quick_lighting_request(status:&Value, project:&str, selected:&str, quality:&Value, fast:&Value, fast_view:&Value) -> Result<Value,String> {
    let base=s(status,"current_version");
    if project.is_empty() || base.is_empty() || selected!=base {return Err("请先打开项目并选中当前母版。".into());}
    if s(fast,"project")!=project || s(fast,"expected_version")!=base || s(fast,"kind")!="tone" {
        return Err("请先在当前母版的快速调参中选择光色。".into());
    }
    if !matches!(s(quality,"subject_kind"),"portrait"|"figurine") || s(fast,"subject_kind")!=s(quality,"subject_kind") {
        return Err("任务与光色调参的主体类别须一致。".into());
    }
    let mask=fast_view.get("mask_id").and_then(Value::as_str).ok_or("无法核对当前蒙版。")?;
    if !mask.is_empty() {return Err("已选择局部蒙版，不能使用全图快捷入口；请用原有蒙版流程。".into());}
    let parameters=&fast["adjustments"];
    if parameters.as_object().is_none_or(|o|o.len()!=7) || harmony::check_tones(parameters).is_err() {
        return Err("当前光色参数无效，请检查快速调参。".into());
    }
    if !parameters.as_object().is_some_and(|p|p.values().any(|v|v.as_f64().is_some_and(|n|n!=0.0))) {
        return Err("当前光色参数均为零，无需生成暂存。".into());
    }
    let versions=status["versions"].as_array().ok_or("请刷新项目状态。")?;
    let version=versions.iter().find(|v|s(v,"id")==base).ok_or("请刷新当前母版。")?;
    let image=&version["image"];
    let w=image["width"].as_u64().filter(|n|*n>0).ok_or("母版尺寸不可用。")?;
    let h=image["height"].as_u64().filter(|n|*n>0).ok_or("母版尺寸不可用。")?;
    if w.checked_mul(h).is_none_or(|pixels|pixels>24_000_000) {return Err("此快捷入口暂限 2400 万像素；可使用原有流程。".into());}
    let authority=quality::plan_authority(status,project,base,s(image,"sha256")).ok_or("请刷新项目并确认当前全图方案。")?;
    let treatment_id=s(&authority,"treatment_id");
    let treatment=status["treatments"].as_array().and_then(|a|a.iter().rev().find(|t|s(t,"source_version")==base));
    let treatment=treatment.filter(|t|!treatment_id.is_empty() && s(t,"id")==treatment_id).ok_or("请先确认当前母版的全图方案。")?;
    if !treatment["objectives"].as_array().is_some_and(|a|a.iter().any(|o|s(o,"kind")=="canvas" && o["rect"]==json!([0,0,w,h]))) {
        return Err("当前确认方案没有覆盖全画幅的目标。".into());
    }
    Ok(json!({"op":"lighting_preview","project":project,"expected_version":base,"treatment_id":treatment_id,
        "global_parameters":parameters,"zones":[],"material_zones":[]}))
}

/// Show only a completed export result bound to the currently loaded project.
/// Other successful operations can also contain `result.path` (for example a
/// preview), so the path alone is not evidence of an export.
fn delivery_result_matches_request(scope:&DeliveryRequestScope,response:&Value,status:&Value,current_project:&str)->bool {
    let result=&response["result"];let manifest=&result["manifest"];
    response["ok"]==true && !scope.project_id.is_empty() && scope.project==current_project
        && quality::same_project_path(&scope.project,s(status,"project_path")) && s(status,"project_id")==scope.project_id
        && s(manifest,"project_id")==scope.project_id && s(manifest,"version_id")==scope.version
        && s(manifest,"format")==scope.format && s(manifest,"delivery_state")==if scope.accepted {"accepted_final"} else {"candidate"}
        && quality::same_project_path(s(result,"directory"),&scope.destination)
}
fn completed_delivery_path(w:&Workbench)->Option<(&str,bool)> {
    if !w.last_delivery_completed || !matches!(w.busy_label.as_str(),"export"|"export_psd") || w.pending.is_some() || w.host_busy
        || w.project.is_empty() || !quality::same_project_path(&w.project,&w.loaded_project)
        || !quality::same_project_path(&w.project,s(&w.status,"project_path")) || w.last_response["ok"]!=true {return None;}
    let result=&w.last_response["result"];let manifest=&result["manifest"];
    let project_id=s(&w.status,"project_id");let version_id=s(manifest,"version_id");
    if project_id.is_empty() || s(manifest,"project_id")!=project_id || version_id.is_empty() || version_id!=w.selected_version {return None;}
    let mut versions=w.status["versions"].as_array()?.iter().filter(|v|s(v,"id")==version_id);
    let version=versions.next()?;if versions.next().is_some(){return None;}
    let master_sha=s(manifest,"master_sha256");
    if master_sha.len()!=64 || !master_sha.bytes().all(|b|b.is_ascii_hexdigit()) || master_sha!=s(&version["image"],"sha256") {return None;}
    let candidate=match s(manifest,"delivery_state") {"candidate"=>true,"accepted_final"=>false,_=>return None};
    let path=s(result,"path");let directory=s(result,"directory");let manifest_path=s(result,"manifest_path");
    if path.is_empty() || directory.is_empty() || manifest_path.is_empty() || !Path::new(path).is_absolute()
        || Path::new(path).parent()!=Some(Path::new(directory))
        || Path::new(manifest_path)!=Path::new(directory).join("manifest.json") {return None;}
    match (w.busy_label.as_str(),s(manifest,"format")) {
        ("export","PNG"|"JPEG") if Path::new(path).file_name().and_then(|v|v.to_str())==Some(s(manifest,"file"))=>{},
        ("export_psd","PSD") if s(result,"psd_path")==path=>{},
        _=>return None,
    }
    Some((path,candidate))
}

fn comparison_restore_scope(status:&Value,project:&str,candidate:&str) -> Option<RestoreComparisonScope> {
    let base=s(status,"current_version");
    if project.is_empty() || candidate.is_empty() || candidate==base {return None;}
    let source=fast_source_snapshot(status,project,base)?;
    let versions=status["versions"].as_array()?;
    let mut sources=versions.iter().filter(|v|s(v,"id")==base);
    let original=sources.next()?;if sources.next().is_some(){return None;}
    let mut candidates=versions.iter().filter(|v|s(v,"id")==candidate);
    let result=candidates.next()?;if candidates.next().is_some() || s(result,"parent_id")!=base
        || s(&result["reviews"]["technical"],"state")!="passed" {return None;}
    let size=|v:&Value|->Option<[usize;2]>{Some([usize::try_from(v["image"]["width"].as_u64()?).ok()?,usize::try_from(v["image"]["height"].as_u64()?).ok()?])};
    let native=size(original)?;if size(result)?!=native{return None;}
    let preview_size=preview_dimensions_for_source(native)?;
    let source_path=s(original,"image_path");let candidate_path=s(result,"image_path");
    let original_sha=s(&status["source"],"sha256");
    let candidate_sha=s(&result["image"],"sha256");
    if source_path.is_empty() || candidate_path.is_empty() || original_sha.len()!=64 || !original_sha.bytes().all(|b|b.is_ascii_hexdigit())
        || candidate_sha.len()!=64 || !candidate_sha.bytes().all(|b|b.is_ascii_hexdigit()) {return None;}
    Some(RestoreComparisonScope{project:project.into(),source:source.clone(),base:base.into(),candidate:candidate.into(),
        original_sha:original_sha.into(),paths:[source_path.into(),candidate_path.into()],hashes:[source.1.clone(),candidate_sha.into()],native_size:native,preview_size,draft:Value::Null,tab:String::new(),valid:true})
}
fn restore_comparison_same_source(a:&RestoreComparisonScope,b:&RestoreComparisonScope)->bool {
    a.project==b.project && a.source==b.source && a.base==b.base && a.candidate==b.candidate
        && a.original_sha==b.original_sha && a.paths==b.paths && a.hashes==b.hashes
        && a.native_size==b.native_size && a.preview_size==b.preview_size
}
fn restore_snapshot_matches(scope:&RestoreComparisonScope,response:&Value)->bool {
    let r=&response["result"];
    response["ok"]==true && s(r,"id")==scope.candidate && s(r,"parent_id")==scope.base
        && s(r,"project_id")==scope.source.0 && s(r,"source_sha256")==scope.original_sha
        && s(r,"image_path")==scope.paths[1] && s(&r["image"],"sha256")==scope.hashes[1]
        && r["image"]["width"].as_u64()==Some(scope.native_size[0] as u64)
        && r["image"]["height"].as_u64()==Some(scope.native_size[1] as u64)
        && s(&r["reviews"]["technical"],"state")=="passed"
}
fn restore_read_verified_preview(scope:&RestoreComparisonScope,slot:usize)->Result<PreviewPixels,String> {
    const MAX_ENCODED_BYTES:u64=256*1024*1024;
    let path=scope.paths.get(slot).ok_or("invalid slot")?;
    let expected=scope.hashes.get(slot).ok_or("invalid slot")?;
    let file=std::fs::File::open(path).map_err(|_|"preview unavailable")?;
    if !file.metadata().map_err(|_|"preview unavailable")?.is_file() {return Err("preview unavailable".into());}
    let mut bytes=Vec::new();file.take(MAX_ENCODED_BYTES+1).read_to_end(&mut bytes).map_err(|_|"preview unavailable")?;
    if bytes.len() as u64>MAX_ENCODED_BYTES || !format!("{:x}",Sha256::digest(&bytes)).eq_ignore_ascii_case(expected) {
        return Err("preview hash mismatch".into());
    }
    // Both the dimensions check and the decode use this one verified byte buffer.
    let reader=||image::ImageReader::new(std::io::Cursor::new(bytes.as_slice())).with_guessed_format();
    let (w,h)=reader().map_err(|_|"invalid preview")?.into_dimensions().map_err(|_|"invalid preview")?;
    if [w as usize,h as usize]!=scope.native_size || u64::from(w)*u64::from(h)>32_000_000 {return Err("invalid preview size".into());}
    let mut decoder=reader().map_err(|_|"invalid preview")?;let mut limits=image::Limits::default();
    limits.max_alloc=Some(256*1024*1024);decoder.limits(limits);
    let decoded=decoder.decode().map_err(|_|"invalid preview")?;
    if decoded.width()!=w || decoded.height()!=h {return Err("invalid preview size".into());}
    let image=if w>PREVIEW_MAX_EDGE || h>PREVIEW_MAX_EDGE {decoded.thumbnail(PREVIEW_MAX_EDGE,PREVIEW_MAX_EDGE).into_rgba8()} else {decoded.into_rgba8()};
    if [image.width() as usize,image.height() as usize]!=scope.preview_size {return Err("invalid preview size".into());}
    Ok(PreviewPixels{slot,path:path.clone(),width:image.width() as usize,height:image.height() as usize,pixels:image.into_raw()})
}
fn run_restore_comparison_task(settings:&Settings,scope:&RestoreComparisonScope,cancelled:&Arc<AtomicBool>)->Result<Completed,String> {
    let core=guarded_core_identity(settings).map_err(|_|"core identity unavailable")?;
    let snapshot_request=json!({"op":"version_snapshot","project":scope.project,"version_id":scope.candidate,"require_accepted":false});
    let status_request=json!({"op":"status","project":scope.project});
    let snapshot=run_core(settings,&snapshot_request,cancelled).map_err(|_|"candidate verification unavailable")?;
    let status=run_core(settings,&status_request,cancelled).map_err(|_|"status unavailable")?;
    if !restore_snapshot_matches(scope,&snapshot) || status["ok"]!=true
        || !comparison_restore_scope(&status["result"],&scope.project,&scope.candidate).is_some_and(|v|restore_comparison_same_source(scope,&v))
        || guarded_core_identity(settings).ok().as_ref()!=Some(&core) {return Err("source changed".into());}
    let before=restore_read_verified_preview(scope,0)?;
    let after=restore_read_verified_preview(scope,1)?;
    let final_snapshot=run_core(settings,&snapshot_request,cancelled).map_err(|_|"candidate verification unavailable")?;
    let final_status=run_core(settings,&status_request,cancelled).map_err(|_|"status unavailable")?;
    if !restore_snapshot_matches(scope,&final_snapshot) || final_status["ok"]!=true
        || !comparison_restore_scope(&final_status["result"],&scope.project,&scope.candidate).is_some_and(|v|restore_comparison_same_source(scope,&v))
        || guarded_core_identity(settings).ok().as_ref()!=Some(&core) {return Err("source changed".into());}
    Ok(Completed{response:final_status.clone(),status:Some(final_status["result"].clone()),previews:vec![before,after],
        project:scope.project.clone(),preview_version:scope.candidate.clone(),preview_errors:vec![],quality_previews:vec![],
        retouch_previews:vec![],geometry_previews:vec![],linked_geometry_previews:vec![],shaping_previews:vec![],
        finishing_previews:vec![],prop_previews:vec![],fast_previews:vec![],treatment_previews:vec![],harmony_previews:vec![],
        assist_previews:vec![],execution_previews:vec![],visual_ref_previews:vec![],expected_version:scope.base.clone(),guarded_refine_core:None})
}
fn restore_comparison_pixels_match(scope:&RestoreComparisonScope, previews:&[PreviewPixels])->bool {
    if previews.len()!=2 {return false;}
    (0..2).all(|slot| previews.iter().filter(|p|p.slot==slot).count()==1
        && previews.iter().find(|p|p.slot==slot).is_some_and(|p|p.path==scope.paths[slot]
            && [p.width,p.height]==scope.preview_size
            && p.width.checked_mul(p.height).and_then(|n|n.checked_mul(4))==Some(p.pixels.len())))
}

fn fast_source_snapshot(status:&Value,project:&str,base:&str) -> Option<(String,String)> {
    let version=status["versions"].as_array()?.iter().find(|v|s(v,"id")==base)?;
    let width=u32::try_from(version["image"]["width"].as_u64()?).ok()?;
    let height=u32::try_from(version["image"]["height"].as_u64()?).ok()?;
    fast_source_identity(status,project,base,[width,height])
}
fn fast_source_identity(status:&Value,project:&str,base:&str,dimensions:[u32;2]) -> Option<(String,String)> {
    if base.is_empty() || s(status,"current_version")!=base || !quality::same_project_path(s(status,"project_path"),project)
        || s(status,"project_id").is_empty() || dimensions[0]==0 || dimensions[1]==0 {return None;}
    let mut versions=status["versions"].as_array()?.iter().filter(|v|s(v,"id")==base);
    let version=versions.next()?;
    if versions.next().is_some() {return None;}
    let image=&version["image"];let sha=s(image,"sha256");
    if sha.len()!=64 || !sha.bytes().all(|b|b.is_ascii_hexdigit())
        || image["width"].as_u64()!=Some(u64::from(dimensions[0]))
        || image["height"].as_u64()!=Some(u64::from(dimensions[1])) {return None;}
    Some((s(status,"project_id").to_owned(),sha.to_owned()))
}

fn quick_lighting_response_matches(request:&Value,response:&Value) -> bool {
    let r=&response["result"];let d=&r["diagnostics"];
    !s(&r["version"],"id").is_empty() && s(&r["version"],"parent_id")==s(request,"expected_version")
        && s(&r["version"]["parameters"],"treatment_id")==s(request,"treatment_id")
        && !s(d,"treatment_sha256").is_empty() && s(&r["version"]["parameters"],"treatment_sha256")==s(d,"treatment_sha256")
        && workflow_presets::same_json(&r["version"]["parameters"]["global_parameters"],&request["global_parameters"])
        && s(d,"source_version")==s(request,"expected_version")
        && s(d,"treatment_id")==s(request,"treatment_id")
        && workflow_presets::same_json(&d["global_parameters"],&request["global_parameters"])
        && d["zones"]==json!([]) && d["material_zones"]==json!([]) && d["mask_id"].is_null()
        && d["frame_preserved"]==true && d["alpha_preserved"]==true && d["icc_preserved"]==true
        && d["hard_protection_rgba_exact"]==true && d["geometry_changed"]==false && d["automatic_adoption"]==false
}

fn quick_lighting_status_matches(request:&Value,response:&Value,status:&Value,expected_authority:&Value) -> bool {
    let base=s(request,"expected_version");let project=s(request,"project");
    let Some(versions)=status["versions"].as_array() else {return false;};
    let Some(source)=versions.iter().find(|v|s(v,"id")==base) else {return false;};
    if !versions.iter().any(|v|s(v,"id")==s(&response["result"]["version"],"id") && s(v,"parent_id")==base) {return false;}
    let Some(authority)=quality::plan_authority(status,project,base,s(&source["image"],"sha256")) else {return false;};
    authority==*expected_authority && s(&authority,"source_sha256")==s(&response["result"]["diagnostics"],"source_sha256")
        && s(&authority,"treatment_id")==s(request,"treatment_id")
        && s(&authority,"treatment_hash")==s(&response["result"]["diagnostics"],"treatment_sha256")
}

fn quick_lighting_previews_ready(done:&Completed) -> bool {
    if !done.preview_errors.is_empty() {return false;}
    let stage=s(&done.response["result"]["version"],"id");
    if stage.is_empty() || done.preview_version!=stage {return false;}
    let Some(versions)=done.status.as_ref().and_then(|s|s["versions"].as_array()) else {return false;};
    let Some(source)=versions.iter().find(|v|s(v,"id")==done.expected_version) else {return false;};
    let Some(candidate)=versions.iter().find(|v|s(v,"id")==stage) else {return false;};
    let source_path=s(source,"image_path");let candidate_path=s(candidate,"image_path");
    if source_path.is_empty() || candidate_path.is_empty() {return false;}
    let before:Vec<_>=done.previews.iter().filter(|p|p.slot==0).collect();
    let after:Vec<_>=done.previews.iter().filter(|p|p.slot==1).collect();
    before.len()==1 && after.len()==1 && before[0].path==source_path && after[0].path==candidate_path
        && before[0].width>0 && before[0].height>0 && before[0].width==after[0].width && before[0].height==after[0].height
}
fn crop_plan_matches(plan: &Value, job: &str, version: &str, path: &str, offset: [i32; 2]) -> bool {
    !job.is_empty() && !version.is_empty() && !path.is_empty()
        && s(plan, "job_id") == job && s(plan, "base_version") == version
        && s(plan, "image_path") == path
        && plan.get("offset") == Some(&json!(offset))
        && !s(plan, "source_sha256").is_empty() && !s(plan, "job_input_sha256").is_empty()
        && plan.get("crop_rect").and_then(Value::as_array).is_some_and(|r| r.len() == 4)
}

/// The previous checked plan can guide an offset edit, but never authorizes an
/// import after the edit. Reject malformed/inconsistent geometry instead of
/// displaying a guessed range, and match the editor's explicit i32 limits.
fn candidate_crop_offset_limits(plan: &Value, job: &str, version: &str, path: &str) -> Option<[(i64, i64); 2]> {
    let size = plan.get("source_size")?.as_array()?;
    let crop = plan.get("crop_rect")?.as_array()?;
    let offset = plan.get("offset")?.as_array()?;
    if size.len() != 2 || crop.len() != 4 || offset.len() != 2 { return None; }
    let ox = i32::try_from(offset[0].as_i64()?).ok()?;
    let oy = i32::try_from(offset[1].as_i64()?).ok()?;
    if !crop_plan_matches(plan, job, version, path, [ox, oy]) { return None; }
    let (sw, sh) = (size[0].as_i64()?, size[1].as_i64()?);
    let (x, y, w, h) = (crop[0].as_i64()?, crop[1].as_i64()?, crop[2].as_i64()?, crop[3].as_i64()?);
    if sw <= 0 || sh <= 0 || sw > 32_000_000 || sh > 32_000_000 || w <= 0 || h <= 0
        || x < 0 || y < 0 || x.checked_add(w)? > sw || y.checked_add(h)? > sh { return None; }
    let (cx, cy) = ((sw - w) / 2, (sh - h) / 2);
    if x != cx + i64::from(ox) || y != cy + i64::from(oy) { return None; }
    Some([((-cx).max(-8192), (sw - w - cx).min(8192)),
          ((-cy).max(-8192), (sh - h - cy).min(8192))])
}

fn candidate_crop_core_error(op: &str, error: &str) -> String {
    if op == "inspect_candidate_crop" && error.starts_with("invalid_argument:")
        && error.contains("unexpected keyword argument") && error.contains("frame_in_ui") {
        return format!("当前核心不支持新版裁幅预览，请使用配套的界面与核心版本。{error}");
    }
    error.to_owned()
}

/// Allocate the exact drawing rectangle explicitly: in justified egui layouts
/// Response.rect can be larger than the rectangle used to paint the image.
fn paint_candidate_crop_preview(ui: &mut egui::Ui, texture: &egui::TextureHandle, plan: &Value) -> bool {
    let source = texture.size_vec2();
    if source.x <= 0.0 || source.y <= 0.0 { return false; }
    let scale = (512.0 / source.x).min(512.0 / source.y)
        .min(ui.available_width().max(0.0) / source.x).min(1.0);
    if scale <= 0.0 { return false; }
    let (image_rect, _) = ui.allocate_exact_size(source * scale, egui::Sense::hover());
    ui.painter().image(texture.id(), image_rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    let Some(frame) = candidate_crop_frame(plan, image_rect) else { return false; };
    match plan.get("frame_in_ui") {
        Some(Value::Bool(true)) => { ui.painter().rect_stroke(frame, 0.0, egui::Stroke::new(2.0, egui::Color32::from_rgb(255, 30, 30)), egui::StrokeKind::Inside); }
        None | Some(Value::Bool(false)) => (), // Older plans contain an already-painted rectangle.
        _ => return false,
    }
    true
}

/// Map the validated oriented-source crop to the on-screen thumbnail, never
/// using thumbnail pixels as a substitute for source crop coordinates.
fn candidate_crop_frame(plan: &Value, image_rect: egui::Rect) -> Option<egui::Rect> {
    let size = plan.get("source_size")?.as_array()?;
    let crop = plan.get("crop_rect")?.as_array()?;
    if size.len() != 2 || crop.len() != 4 || !image_rect.is_positive() { return None; }
    let (sw, sh) = (size[0].as_u64()?, size[1].as_u64()?);
    let (x, y, w, h) = (crop[0].as_u64()?, crop[1].as_u64()?, crop[2].as_u64()?, crop[3].as_u64()?);
    if sw == 0 || sh == 0 || w == 0 || h == 0 || sw > 32_000_000 || sh > 32_000_000
        || x.checked_add(w)? > sw || y.checked_add(h)? > sh { return None; }
    let to_pos = |px: u64, py: u64| egui::pos2(
        image_rect.left() + image_rect.width() * (px as f32 / sw as f32),
        image_rect.top() + image_rect.height() * (py as f32 / sh as f32));
    Some(egui::Rect::from_min_max(to_pos(x, y), to_pos(x + w, y + h)))
}

fn model_favorite_subject_arg(request:&Value)->Result<&str,String> {
    let object=request.as_object().ok_or("常用起点请求格式无效。")?;
    if object.len()!=2 || !object.contains_key("op") || !object.contains_key("subject_kind") {return Err("常用起点只接受主体类别。".into());}
    let subject=s(request,"subject_kind");
    if !matches!(subject,"portrait"|"figurine") {return Err("主体类别不明确。".into());}
    Ok(subject)
}

fn is_personal_library_operation(op: &str) -> bool {
    matches!(op, "personal_preset_list" | "personal_preset_save" | "personal_preset_apply"
        | "tone_preset_list" | "tone_preset_save" | "tone_preset_update" | "tone_preset_delete"
        | "workflow_preset_list" | "workflow_preset_save" | "workflow_preset_load" | "workflow_preset_favorite_set" | "workflow_preset_favorite_load" | "workflow_preset_favorite_save" | "workflow_preset_favorite_delete"
        | "lighting_template_list" | "lighting_template_save" | "lighting_template_load")
}

fn presets_root_at_start(saved: &str, environment: Option<std::ffi::OsString>) -> Option<std::ffi::OsString> {
    environment.or_else(|| (!saved.is_empty()).then(|| std::ffi::OsString::from(saved)))
}

/// A version-independent personal library is opt-in. Keep the legacy request
/// untouched when no override is supplied, so existing installations retain
/// their current per-settings-directory library. Never silently fall back if
/// an override is present but unusable.
fn bind_explicit_personal_presets_root(
    request: &mut Value,
    override_root: Option<&std::ffi::OsStr>,
) -> Result<(), String> {
    if !is_personal_library_operation(s(request, "op")) && s(request, "op") != photo_workflow::PREPARE {
        return Ok(());
    }
    let Some(value) = override_root else { return Ok(()); };
    let raw = value.to_str().ok_or("个人预设库路径不是有效的文本路径。")?;
    if raw.trim().is_empty() {
        return Err("个人预设库路径为空；请指定已有的绝对目录。".into());
    }
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err("个人预设库必须使用已有目录的绝对路径。".into());
    }
    if !path.is_dir() {
        return Err("指定的个人预设库目录不存在或无法访问；未使用其他目录。".into());
    }
    let root = std::fs::canonicalize(path)
        .map_err(|_| "无法解析个人预设库目录；未使用其他目录。".to_string())?;
    let root = root.to_str().ok_or("个人预设库路径不是有效的文本路径。")?;
    request["library_root"] = json!(root);
    Ok(())
}

fn public_completed_response(op: &str, value: &Value) -> Value {
    if is_personal_library_operation(op) { Value::Null } else { public_response(value) }
}

fn public_response(value: &Value) -> Value {
    fn redact(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.remove("claim_token");
                for item in map.values_mut() {
                    redact(item);
                }
            }
            Value::Array(items) => {
                for item in items {
                    redact(item);
                }
            }
            _ => {}
        }
    }
    let mut result = value.clone();
    redact(&mut result);
    result
}
fn is_model_operation(op: &str) -> bool {
    op.starts_with("model_") || op.starts_with("generation_")
}

fn section_label(section: &str) -> &str {
    match section {
        "technical" => "技术检查",
        "visual" => "视觉检查",
        "user" => "用户认可",
        "training" => "训练授权",
        _ => section,
    }
}
fn state_label(state: &str) -> &str {
    match state {
        "pending" => "待检查",
        "passed" => "通过",
        "failed" => "未通过",
        "accepted" => "已认可",
        "rejected" => "不采用",
        "authorized" => "已授权",
        "not_authorized" => "未授权",
        "excluded" => "排除",
        "draft" => "待确认",
        "confirmed" => "已确认",
        _ => state,
    }
}
fn operation_label(op: &str) -> &str {
    match op {
        one_click::PREVIEW => "一键试修",
        one_click::HIGH_PREPARE => "准备高 P 原幅裁片",
        one_click::HIGH_PREVIEW => "检查保护和对位",
        one_click::HIGH_EXPORT => "另存高 P 成片",
        one_click::EXPORT => "另存成片",
        one_click::RECENT => "打开上次试修",
        "create" => "创建项目",
        "open" | "status" => "刷新项目",
        "checkpoint" => "保存画布快照",
        "prepare_patch" => "准备局部输入",
        "prop_candidate_preview" => "道具预览",
        "import_candidate" => "导入候选",
        "inspect_candidate_crop" => "检查候选画幅",
        "import_cropped_candidate" => "裁切并导入候选",
        "composite" => "局部回贴",
        "adopt" => "切换母版",
        "quality_state" => "刷新质量记录",
        "region_mask" => "保存责任区与保护区",
        "plan_preview" => "生成确认草图",
        "quality_patch_probe" => "试算局部",
        "quality_coverage_check" => "预查选区遗漏",
        "quality_selection_draft" => "从标记生成选区草稿",
        "patch_preview" => "生成对齐融合版本",
        "quality_report" => "生成细节复核",
        "issue_add" => "记录定点问题",
        "issue_update" => "更新返修证据",
        "issue_prepare" => "准备局部返修",
        "preset_list" => "读取基础配方",
        "preset_save" => "保存本地配方",
        "retouch_defaults" => "读取精修参数",
        "series_match" => "拟合同组光色",
        "retouch_preview" => "生成光色候选",
        "retouch_heal" => "生成纹理修复候选",
        "geometry_defaults" => "读取美型控制范围",
        "geometry_preview" => "生成可控美型候选",
        "render_stack_defaults" => "读取连续几何轮次",
        "render_stack_preview" => "从稳定底图重算候选",
        "treatment_prepare" => "生成美型确认图",
        "treatment_confirm" => "确认美型方案",
        "treatment_state" => "读取方案与候选",
        "treatment_compare" => "准备同基线目标对照",
        "treatment_record" => "保存目标评审",
        "treatment_repair" => "准备目标局部返修",
        "treatment_recheck" => "复查目标修复",
        "lighting_defaults" => "读取联动光色配方",
        "lighting_preview" => "暂存全图联动光色",
        "selective_color_defaults" => "读取蒙版限定调色设置",
        "selective_color_preview" => "暂存蒙版限定调色",
        "registration_suggest" => "计算受限对齐建议",
        "registration_preview" => "暂存对齐候选",
        "registration_preflight" => "预检接缝与细节",
        "registration_state" => "读取对齐预检",
        "repair_strategy_options" => "按原因选择返修方法",
        "repair_strategy_prepare" => "准备原因返修",
        "repair_strategy_preview" => "暂存本轮补光",
        "repair_strategy_stage" => "暂存返修候选",
        "repair_strategy_record" => "读取实际复核结果",
        "repair_strategy_state" => "读取返修策略记录",
        "repair_strategy_cancel" => "放弃待评返修轮次",
        "execution_recipes" => "检索条件配方",
        "linked_geometry_defaults" => "读取联动美型与固定底图",
        "linked_geometry_preview" => "暂存联动美型",
        "execution_reference_options" => "加载已选审美参考",
        "region_assist_capabilities" => "读取区域助手能力",
        "region_assist_prepare" => "准备看图定位",
        "region_assist_import" => "保存定位建议",
        "region_assist_refine" => "预览像素引导蒙版",
        "region_assist_confirm" => "保存校正后的蒙版",
        "region_assist_state" => "读取区域与蒙版建议",
        "shaping_assist_prepare" => "准备整体美型看图任务",
        "shaping_assist_import" => "生成整体美型建议草图",
        "shaping_assist_confirm" => "确认建议并载入联动编辑",
        "shaping_assist_state" => "读取整体美型建议",
        "shaping_variants_prepare" => "检查已确认方案的多力度范围",
        "shaping_variants_preview" => "暂存多力度候选与对照",
        "connection_finish_inspect" => "查看完整连接与接缝",
        "connection_finish_preview" => "暂存连接处色调收尾",
        "execution_prepare" => "准备确认方案执行",
        "execution_preview" => "暂存原生执行预览",
        "execution_submit" => "提交明确生成路线",
        "execution_stage" => "按保存蒙版暂存候选",
        "execution_state" => "读取执行与候选",
        "visual_review_prepare" => "准备完整看图任务",
        "visual_review_claim" => "领取看图任务",
        "visual_review_complete" => "记录实际看图观察",
        "visual_review_state" => "读取看图任务",
        "visual_review_cancel" => "取消看图任务",
        "visual_review_reopen" => "重新开放看图任务",
        "inspection_guide" => "读取复核规则",
        "inspection_prepare" => "准备版本复核证据",
        "inspection_record" => "保存实际观察",
        "inspection_status" => "读取复核记录",
        "preset_apply" => "应用精修配方",
        "review" => "记录验收",
        "risk" => "更新检查点",
        "plan" => "记录计划",
        "confirm_plan" => "确认计划",
        "export" | "export_psd" => "导出交付",
        "preview" => "加载对照",
        "verify" => "技术检查",
        _ => op,
    }
}
fn version_label(v: &Value, index: usize) -> String {
    let kind = match s(v, "kind") {
        "source" => "原图",
        "checkpoint" => "画布快照",
        "composite" if s(&v["parameters"], "lighting") == "linked_v1" => "光色版本",
        "composite" => "修图版本",
        _ => "修图版本",
    };
    let state = if v.pointer("/reviews/user/state").and_then(Value::as_str) == Some("accepted") {
        "已认可"
    } else if v
        .pointer("/reviews/technical/state")
        .and_then(Value::as_str)
        == Some("failed")
        || v.pointer("/reviews/visual/state").and_then(Value::as_str) == Some("failed")
    {
        "未通过"
    } else {
        "待验收"
    };
    format!("版本{} · {kind} · {state}", index + 1)
}
fn job_label(job: &Value, index: usize) -> String {
    let n = |i| {
        job.get("rect")
            .and_then(Value::as_array)
            .and_then(|a| a.get(i))
            .and_then(Value::as_i64)
            .unwrap_or(0)
    };
    format!("任务{} · {},{} · {}×{}", index + 1, n(0), n(1), n(2), n(3))
}
fn candidate_label(candidate: &Value, index: usize) -> String {
    let note = s(candidate, "note");
    if note.is_empty() {
        format!("候选{}", index + 1)
    } else {
        format!("候选{} · {note}", index + 1)
    }
}

fn resolved_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("路径为空或包含上级目录跳转".into());
    }
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    if !absolute.is_absolute() {
        return Err("无法确定绝对路径".into());
    }
    let mut ancestor = absolute.clone();
    let mut suffix = Vec::new();
    for _ in 0..512 {
        match std::fs::symlink_metadata(&ancestor) {
            Ok(_) => {
                let mut canonical = ancestor
                    .canonicalize()
                    .map_err(|e| format!("无法解析路径：{e}"))?;
                for part in suffix.iter().rev() {
                    canonical.push(part);
                }
                return Ok(canonical);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let part = ancestor
                    .file_name()
                    .ok_or("无法解析路径根目录")?
                    .to_os_string();
                suffix.push(part);
                if !ancestor.pop() {
                    return Err("无法解析路径父目录".into());
                }
            }
            Err(e) => return Err(format!("无法检查路径：{e}")),
        }
    }
    Err("路径层级过深".into())
}

fn require_within(path: &Path, root: &Path) -> Result<(), String> {
    let path = resolved_path(path)?;
    let root = resolved_path(root)?;
    #[cfg(target_os = "windows")]
    let allowed = {
        let p = path.to_string_lossy().to_lowercase();
        let r = root
            .to_string_lossy()
            .to_lowercase()
            .trim_end_matches('\\')
            .to_string();
        p == r
            || p.strip_prefix(&r)
                .is_some_and(|rest| rest.starts_with('\\'))
    };
    #[cfg(not(target_os = "windows"))]
    let allowed = path.starts_with(&root);
    if allowed {
        Ok(())
    } else {
        Err("自动化路径超出允许的项目或读写目录".into())
    }
}

fn path_field(ui: &mut egui::Ui, label: &str, path: &mut String, save: bool) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(path).desired_width(620.0));
        if ui.button("选择…").clicked() {
            let selected = if save {
                rfd::FileDialog::new().save_file()
            } else {
                rfd::FileDialog::new().pick_file()
            };
            if let Some(p) = selected {
                *path = p.to_string_lossy().into_owned();
            }
        }
    });
}

impl Drop for Workbench {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

fn read_capped(
    mut pipe: impl Read,
    limit: usize,
    overflow: Arc<AtomicBool>,
) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = pipe.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if bytes.len().saturating_add(n) > limit {
            overflow.store(true, Ordering::Relaxed);
        } else if let Some(chunk) = buf.get(..n) {
            bytes.extend_from_slice(chunk);
        }
    }
    Ok(bytes)
}

fn run_core(
    settings: &Settings,
    request: &Value,
    cancelled: &Arc<AtomicBool>,
) -> Result<Value, String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("操作已取消".into());
    }
    let mut wire = request.clone();
    let cancel_file = if matches!(request.get("op").and_then(Value::as_str), Some("export_psd" | one_click::PREVIEW | one_click::REFINE)) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |v| v.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "natural-shaping-cancel-{}-{nonce}",
            std::process::id()
        ));
        wire["_cancel_file"] = json!(path);
        Some(CancelSentinel(path))
    } else {
        None
    };
    let bytes = serde_json::to_vec(&wire).map_err(|e| e.to_string())?;
    if bytes.len() > 1024 * 1024 {
        return Err("操作请求过大".into());
    }
    let mut cmd = Command::new(&settings.core_executable);
    cmd.args(&settings.core_arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动自然美型核心：{e}"))?;
    let overflow = Arc::new(AtomicBool::new(false));
    let stdout = child.stdout.take().ok_or("核心输出不可用")?;
    let stderr = child.stderr.take().ok_or("核心诊断输出不可用")?;
    let of = Arc::clone(&overflow);
    let out_reader = std::thread::spawn(move || read_capped(stdout, 16 * 1024 * 1024, of));
    let of = Arc::clone(&overflow);
    let err_reader = std::thread::spawn(move || read_capped(stderr, 1024 * 1024, of));
    let write = child
        .stdin
        .take()
        .ok_or("核心输入不可用".to_string())
        .and_then(|mut input| input.write_all(&bytes).map_err(|e| e.to_string()));
    if let Err(e) = write {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    let timeout = std::time::Duration::from_secs(
        if matches!(
            request.get("op").and_then(Value::as_str),
            Some("export" | "export_psd" | one_click::PREVIEW | one_click::REFINE)
        ) {
            600
        } else {
            180
        },
    );
    let began = std::time::Instant::now();
    let mut stopping: Option<std::time::Instant> = None;
    let status = loop {
        if cancelled.load(Ordering::Relaxed)
            || overflow.load(Ordering::Relaxed)
            || began.elapsed() > timeout
        {
            if let Some(sentinel) = &cancel_file
                && stopping.is_none()
            {
                let _ = std::fs::write(&sentinel.0, b"cancel");
                stopping = Some(std::time::Instant::now());
            }
            if cancel_file.is_none()
                || stopping.is_some_and(|when| when.elapsed() > std::time::Duration::from_secs(3))
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if overflow.load(Ordering::Relaxed) {
                    "核心返回内容过大"
                } else if cancelled.load(Ordering::Relaxed) {
                    "操作已取消"
                } else {
                    "核心操作超时，已结束该进程"
                }
                .into());
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(40)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
    };
    let stdout = out_reader.join().map_err(|_| "核心输出读取异常")??;
    let stderr = err_reader.join().map_err(|_| "核心诊断读取异常")??;
    if overflow.load(Ordering::Relaxed) {
        return Err("核心返回内容过大".into());
    }
    let response: Value = serde_json::from_slice(&stdout).map_err(|e| {
        format!(
            "核心返回格式错误：{e} {}",
            String::from_utf8_lossy(&stderr)
                .chars()
                .take(500)
                .collect::<String>()
        )
    })?;
    if response.get("ok").and_then(Value::as_bool) != Some(true) {
        let message = response
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("核心操作失败");
        let code = response
            .pointer("/error/code")
            .and_then(Value::as_str)
            .unwrap_or("core_failed");
        return Err(format!("{code}: {message}"));
    }
    if !status.success() {
        return Err(format!("核心进程退出：{status}"));
    }
    Ok(response)
}

struct CancelSentinel(PathBuf);
impl Drop for CancelSentinel {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct GuardedCoreIdentity {
    configured: String,
    canonical: PathBuf,
    arguments: Vec<String>,
    sha256: String,
}

impl GuardedCoreIdentity {
    fn matches_settings(&self, settings: &Settings) -> bool {
        self.configured == settings.core_executable && self.arguments == settings.core_arguments
    }
}

fn guarded_core_identity(settings: &Settings) -> Result<GuardedCoreIdentity, String> {
    let path = Path::new(&settings.core_executable);
    if !path.is_absolute() || !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("natural-shaping-core.exe"))
        || settings.core_arguments != ["request"] {
        return Err("大图实验需要固定的核心可执行文件；草稿已保留。".into());
    }
    let canonical = path.canonicalize().map_err(|_| "无法确认大图实验核心文件。")?;
    let mut file = std::fs::File::open(&canonical).map_err(|_| "无法读取大图实验核心文件。")?;
    if !file.metadata().map_err(|_| "无法检查大图实验核心文件。")?.is_file() {
        return Err("无法确认大图实验核心文件。".into());
    }
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = file.read(&mut buf).map_err(|_| "无法读取大图实验核心文件。")?;
        if n == 0 { break; }
        hash.update(&buf[..n]);
    }
    Ok(GuardedCoreIdentity { configured: settings.core_executable.clone(), canonical, arguments: settings.core_arguments.clone(), sha256: format!("{:x}", hash.finalize()) })
}

fn mixed_preflight_capabilities(response:&Value)->bool {
    let r=&response["result"];let c=&r["mixed_material_preflight"];
    response["ok"]==true && r["operations"].as_array().is_some_and(|ops| ["mixed_material_preflight_context","mixed_material_preflight"].iter().all(|name|ops.iter().any(|op|op.as_str()==Some(name))))
        && c["operation"]=="mixed_material_preflight" && c["context_operation"]=="mixed_material_preflight_context"
        && c["advisory_only"]==true && c["enforced_on_preview"]==false && c["continuous_upper_bound_certified"]==false
        && c["max_source_pixels"]==16_000_000 && c["max_rect_side"]==1024 && c["max_samples"]==100000 && c["max_field_terms"]==1_200_000
        && c["sampling_budget_scope"]=="grid_samples_only" && c["freeze_boundary_scan_budgeted"]==false
}

/// Protection removal is optional and must never be inferred from ordinary
/// mask refinement support. A capability failure occurs before this attempt
/// invokes the writing operation; it says nothing about a prior interrupted
/// attempt recorded in the UI journal.
fn user_protection_erase_capabilities(response: &Value) -> bool {
    let result = &response["result"];
    let contract = &result["user_protection_erase"];
    let has_ops = |value: &Value| value.as_array().is_some_and(|ops|
        ["quality_mask_refine", "quality_mask_refine_guarded"]
            .iter().all(|name| ops.iter().any(|item| item.as_str() == Some(name))));
    response["ok"] == true && has_ops(&result["operations"]) && has_ops(&contract["operations"])
        && contract["schema_version"] == 1
        && contract["explicit_opt_in"] == true
        && contract["mandatory_protection_reapplied"] == true
        && contract["parent_mask_immutable"] == true
        && contract["same_request_target_add_forbidden"] == true
        && contract["save_idempotent"] == true
        && contract["ui_runtime_binding_validated"] == true
}

// The present onedir runtime contains mutable files outside the exe digest.
// Keep writes and recovery disabled until the whole runtime is bound and tested.
const USER_ERASE_RUNTIME_BINDING_READY: bool = false;

fn checked_user_erase_core<I, C>(runtime_binding_ready: bool, mut identity: I, mut capabilities: C) -> Result<GuardedCoreIdentity, String>
where I: FnMut() -> Result<GuardedCoreIdentity, String>, C: FnMut() -> Result<Value, String> {
    let unavailable = "保护擦除核心能力不可确认；本次未提交，原有待恢复记录和草稿保留。";
    if !runtime_binding_ready { return Err(unavailable.into()); }
    let initial = identity().map_err(|_| unavailable)?;
    let response = capabilities().map_err(|_| unavailable)?;
    if identity().ok().as_ref() != Some(&initial) || !user_protection_erase_capabilities(&response) {
        return Err(unavailable.into());
    }
    Ok(initial)
}

fn run_mixed_preflight_task(settings:&Settings,request:&Value,cancelled:&Arc<AtomicBool>)->Result<Completed,String> {
    let core=guarded_core_identity(settings).map_err(|_|"请使用已配置的隔离自然美型核心；预检草稿保留。")?;
    let capabilities=run_core(settings,&json!({"op":"capabilities"}),cancelled)?;
    if !mixed_preflight_capabilities(&capabilities) || guarded_core_identity(settings).ok().as_ref()!=Some(&core) {
        return Err("当前核心不支持该只读预检，或核心已变化；草稿保留。".into());
    }
    let project=s(request,"project");let version=s(request,"expected_version");
    let context_request=json!({"op":"mixed_material_preflight_context","project":project,"expected_version":version});
    let context=run_core(settings,&context_request,cancelled)?;
    let identity=&context["result"];
    let treatment_pair=(identity["expected_treatment_id"].is_null() && identity["expected_treatment_sha256"].is_null())
        || (!s(identity,"expected_treatment_id").is_empty() && mixed_preflight::is_sha256(&identity["expected_treatment_sha256"]));
    if identity["expected_version"]!=request["expected_version"] || identity["base_version"]!=request["base_version"]
        || identity["source_sha256"]!=request["source_sha256"] || !mixed_preflight::is_sha256(&identity["source_sha256"])
        || s(identity,"expected_plan_id").is_empty() || !mixed_preflight::is_sha256(&identity["expected_plan_sha256"]) || !treatment_pair
        || identity["snapshot_only"]!=true || identity["future_preflight_rechecks_authority"]!=true {
        return Err("当前底图与预检草稿不一致；请刷新项目。".into());
    }
    let mut q=request.clone();q["op"]=json!("mixed_material_preflight");q.as_object_mut().ok_or("预检请求无效")?.remove("source_sha256");
    for key in ["expected_plan_id","expected_plan_sha256","expected_treatment_id","expected_treatment_sha256"] {
        q[key]=identity.get(key).cloned().ok_or("预检上下文缺少方案身份")?;
    }
    let response=run_core(settings,&q,cancelled)?;
    let result_identity=&response["result"]["identity"];
    for (expected,actual) in [("expected_plan_id","plan_id"),("expected_plan_sha256","plan_sha256"),("expected_treatment_id","treatment_id"),("expected_treatment_sha256","treatment_sha256")] {
        if identity[expected]!=result_identity[actual] {return Err("预检返回的方案身份不一致；结果未显示。".into());}
    }
    let status=run_core(settings,&json!({"op":"status","project":project}),cancelled)?["result"].clone();
    let after=run_core(settings,&context_request,cancelled)?;
    if after["result"]!=*identity || guarded_core_identity(settings).ok().as_ref()!=Some(&core) {
        return Err("预检期间核心、底图或方案已改变；旧结果未显示。".into());
    }
    Ok(Completed { response,status:Some(status),previews:vec![],project:project.into(),preview_version:String::new(),preview_errors:vec![],quality_previews:vec![],retouch_previews:vec![],geometry_previews:vec![],linked_geometry_previews:vec![],shaping_previews:vec![],finishing_previews:vec![],prop_previews:vec![],fast_previews:vec![],treatment_previews:vec![],harmony_previews:vec![],assist_previews:vec![],execution_previews:vec![],visual_ref_previews:vec![],expected_version:version.into(),guarded_refine_core:Some(core) })
}

fn set_inspection_user_erase_support(response: &mut Value, verified: bool) {
    if let Some(result) = response.get_mut("result").and_then(Value::as_object_mut) {
        result.insert("_ui_user_protection_erase_supported".into(), json!(verified));
    }
}

fn run_task(
    settings: &Settings,
    request: &Value,
    cancelled: &Arc<AtomicBool>,
    preferred_version: &str,
    comparison_base: &str,
    expected_guard: Option<&GuardedCoreIdentity>,
) -> Result<Completed, String> {
    let op = s(request, "op");
    if op == mixed_preflight::OP {
        return run_mixed_preflight_task(settings,request,cancelled);
    }
    let before_inspection = if op == "quality_mask_inspect" { guarded_core_identity(settings).ok() } else { None };
    let mut guarded_refine_core = None;
    if op == "quality_mask_refine_guarded" {
        let identity = guarded_core_identity(settings)?;
        if expected_guard != Some(&identity) { return Err("核心已改变，待恢复请求和草稿已保留。".into()); }
        let capabilities = run_core(settings, &json!({"op":"capabilities"}), cancelled);
        if guarded_core_identity(settings).ok().as_ref() != Some(&identity) { return Err("核心已改变，待恢复请求和草稿已保留。".into()); }
        let capabilities = capabilities?;
        if !guarded_refine_capabilities(&capabilities) {
            return Err("大图实验核心不可用，待恢复请求和草稿已保留。".into());
        }
        guarded_refine_core = Some(identity);
    }
    let user_erase_core = if matches!(op, "quality_mask_refine" | "quality_mask_refine_guarded")
        && request["allow_protection_erase"] == true {
        Some(checked_user_erase_core(USER_ERASE_RUNTIME_BINDING_READY, || guarded_core_identity(settings),
            || run_core(settings, &json!({"op":"capabilities"}), cancelled))?)
    } else { None };
    if user_erase_core.is_some() && user_erase_core.as_ref() != expected_guard {
        return Err("保护擦除的原检查核心身份不一致；本次未提交，待恢复记录和草稿保留。".into());
    }
    if user_erase_core.is_some() { guarded_refine_core = user_erase_core.clone(); }
    if user_erase_core.is_some() && guarded_core_identity(settings).ok() != user_erase_core {
        return Err("核心在提交前发生变化；原有待恢复记录和草稿保留。".into());
    }
    let result = run_core(settings, request, cancelled);
    if op == "quality_mask_refine_guarded" && guarded_core_identity(settings).ok() != guarded_refine_core {
        return Err("核心执行前后内容发生变化，结果待核对，恢复请求已保留。".into());
    }
    if user_erase_core.is_some() && guarded_core_identity(settings).ok() != user_erase_core {
        return Err("保护擦除执行时核心发生变化，结果待核对，恢复请求已保留。".into());
    }
    let mut response = result?;
    if op == "quality_mask_inspect" {
        // This is application-owned UI metadata, never trust a core-provided
        // value. It becomes true only after the same executable independently
        // proves both required contracts below.
        set_inspection_user_erase_support(&mut response, false);
        let dimensions = response.pointer("/result/native_size").and_then(Value::as_array);
        let pixels = dimensions.and_then(|d| d.first()?.as_u64()?.checked_mul(d.get(1)?.as_u64()?));
        if before_inspection.is_some() && pixels.is_some_and(|n| n <= 64_000_000 && (n > 8_000_000 || (USER_ERASE_RUNTIME_BINDING_READY && n > 0))) {
            let capabilities = run_core(settings, &json!({"op":"capabilities"}), cancelled);
            if let Ok(c) = capabilities && guarded_core_identity(settings).ok() == before_inspection {
                if inspection_can_pin_refine_core(&c, pixels) {
                    guarded_refine_core = before_inspection;
                }
                if USER_ERASE_RUNTIME_BINDING_READY && guarded_refine_capabilities(&c) && user_protection_erase_capabilities(&c) {
                    set_inspection_user_erase_support(&mut response, true);
                }
            }
        }
    }
    let project = request.get("project").and_then(Value::as_str).unwrap_or("");
    // Personal presets are not project/image changes. Avoid turning a successful
    // library write into an error because a subsequent project status read or a
    // large image preview failed; the UI continues with its current project state.
    let status = if !project.is_empty() && (!is_personal_library_operation(op) || matches!(op, "workflow_preset_load" | "workflow_preset_favorite_load" | "lighting_template_load")) {
        Some(
            run_core(
                settings,
                &json!({"op":"status","project":project}),
                cancelled,
            )?
            .get("result")
            .cloned()
            .ok_or("项目状态返回为空")?,
        )
    } else {
        None
    };
    let response_version = displayed_response_version(request, &response);
    let mut preview_version = response_version.unwrap_or(preferred_version).to_string();
    if let Some(st) = &status
        && !st
            .get("versions")
            .and_then(Value::as_array)
            .is_some_and(|vs| vs.iter().any(|v| s(v, "id") == preview_version))
    {
        preview_version = s(st, "current_version").into();
    }
    let mut previews = Vec::new();
    let mut preview_errors = Vec::new();
    let mut quality_previews = if s(request, "op") == "quality_mask_inspect" {
        mask_inspect::decode_outputs(&mut response)?
    } else {
        Vec::new()
    };
    let mut retouch_previews = Vec::new();
    let mut geometry_previews = Vec::new();
    let mut linked_geometry_previews = Vec::new();
    let mut shaping_previews = Vec::new();
    let mut finishing_previews = Vec::new();
    let mut prop_previews = Vec::new();
    let mut fast_previews = Vec::new();
    let mut treatment_previews = Vec::new();
    let mut harmony_previews = Vec::new();
    let mut assist_previews = Vec::new();
    let mut execution_previews = Vec::new();
    let mut visual_ref_previews = Vec::new();
    for (role, path) in quality::asset_paths(s(request, "op"), &response) {
        let loaded = if role == "quality-source-locator" {
            load_quality_locator(
                &path,
                response.get("result").unwrap_or(&Value::Null),
                project,
            )
        } else {
            load_preview(&path, settings.compare_height, 0)
        };
        match loaded {
            Ok(pixels) => quality_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("质量预览 {role}：{error}")),
        }
    }
    for (role, path) in retouch::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => retouch_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("精修复核预览 {role}：{error}")),
        }
    }
    for (role, path) in geometry::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => geometry_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("美型预览 {role}：{error}")),
        }
    }
    for (role, path) in fast_preview::asset_paths(s(request, "op"), &response) {
        let loaded = fast_preview::load_cache_preview(&path, &response, project, &role);
        match loaded {
            Ok(pixels) => fast_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("临时调参预览 {role}：{error}")),
        }
    }
    for (role, path) in prop_completion::asset_paths(s(request, "op"), &response) {
        let loaded = if role.starts_with("anchor_") {
            prop_completion::load_anchor_preview(&path, &response["result"]["assets"][&role], project, &role)
        } else {
            load_preview(&path, settings.compare_height, 0)
        };
        match loaded {
            Ok(pixels) => prop_previews.push((role, pixels)),
            Err(error) => append_prop_preview_error(&mut preview_errors, &role, &error),
        }
    }
    for (role, path) in finishing::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => finishing_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("画质与尺寸预览 {role}：{error}")),
        }
    }
    for (role, path) in shaping_assist::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => shaping_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("整体美型建议 {role}：{error}")),
        }
    }
    for (role, path) in linked_geometry::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => linked_geometry_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("联动美型预览 {role}：{error}")),
        }
    }
    for (role, path) in treatment::asset_paths(request, &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => treatment_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("方案评审预览 {role}：{error}")),
        }
    }
    let mut connection_color_failed = false;
    for (role, path) in harmony::asset_paths(s(request, "op"), &response) {
        let loaded = if let Some(asset) = connection_finish::gray_asset(&role, &response) {
            verified_preview::load(&path, asset, s(request, "project"), false)
        } else if let Some(asset) = connection_finish::color_asset(&role, &response) {
            verified_preview::load(&path, asset, s(request, "project"), true)
        } else {
            load_preview(&path, settings.compare_height, 0)
        };
        match loaded {
            Ok(pixels) => harmony_previews.push((role, pixels)),
            Err(error) => {
                if connection_finish::color_asset(&role, &response).is_some() {
                    connection_color_failed = true;
                    eprintln!("接点彩色上下文 {role}: {error}");
                } else {
                    preview_errors.push(format!("联动复核预览 {role}：{error}"));
                }
            }
        }
    }
    let connection_roles: Vec<_> = harmony_previews.iter().map(|(role, _)| role.clone()).collect();
    if connection_color_failed || !connection_finish::color_batch_complete(s(request, "op"), &response, &connection_roles) {
        harmony_previews.retain(|(role, _)| !connection_finish::is_color_context(role));
        preview_errors.push("连接彩色上下文色彩配置或资产无效，未加载该组证据；整图普通预览仍可查看。".into());
    }
    for (role, path) in assist::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => assist_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("区域助手预览 {role}：{error}")),
        }
    }
    for (role, path) in execution::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => execution_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("审美参考预览 {role}：{error}")),
        }
    }
    for (role, path) in visual_review::asset_paths(s(request, "op"), &response) {
        match load_preview(&path, settings.compare_height, 0) {
            Ok(pixels) => visual_ref_previews.push((role, pixels)),
            Err(error) => preview_errors.push(format!("复核参考预览 {role}：{error}")),
        }
    }
    if !matches!(op, "workflow_preset_load" | "workflow_preset_favorite_load" | "lighting_template_load") && !matches!(
        s(request, "op"),
        "quality_source_preview" | "quality_mask_inspect" | "quality_mask_refine" | "quality_mask_refine_guarded"
    ) && let Some(st) = &status
        && let Some(first) = st.get("versions").and_then(Value::as_array).and_then(|v| {
            if comparison_base.is_empty() {
                v.first()
            } else {
                v.iter().find(|item| s(item, "id") == comparison_base)
            }
        })
        && let Some(path) = first.get("image_path").and_then(Value::as_str)
    {
        match load_preview(path, settings.compare_height, 0) {
            Ok(p) => previews.push(p),
            Err(e) => preview_errors.push(format!("参照图：{e}")),
        }
    }
    if !matches!(op, "workflow_preset_load" | "workflow_preset_favorite_load" | "lighting_template_load") && !matches!(
        s(request, "op"),
        "quality_source_preview" | "quality_mask_inspect" | "quality_mask_refine" | "quality_mask_refine_guarded"
    ) && let Some(st) = &status
        && let Some(v) = st
            .get("versions")
            .and_then(Value::as_array)
            .and_then(|vs| vs.iter().find(|v| s(v, "id") == preview_version))
        && let Some(path) = v.get("image_path").and_then(Value::as_str)
    {
        match load_preview(path, settings.compare_height, 1) {
            Ok(p) => previews.push(p),
            Err(e) => preview_errors.push(format!("所选版本：{e}")),
        }
    }
    if op == "quality_mask_refine_guarded" && guarded_core_identity(settings).ok() != guarded_refine_core {
        return Err("核心内容发生变化，结果待核对，恢复请求已保留。".into());
    }
    if user_erase_core.is_some() && guarded_core_identity(settings).ok() != user_erase_core {
        return Err("保护擦除后核心发生变化，结果待核对，恢复请求已保留。".into());
    }
    Ok(Completed {
        response,
        status,
        previews,
        project: project.into(),
        preview_version,
        preview_errors,
        quality_previews,
        retouch_previews,
        geometry_previews,
        linked_geometry_previews,
        shaping_previews,
        finishing_previews,
        prop_previews,
        fast_previews,
        treatment_previews,
        harmony_previews,
        assist_previews,
        execution_previews,
        visual_ref_previews,
        expected_version: s(request, "expected_version").into(),
        guarded_refine_core,
    })
}

fn guarded_refine_capabilities(response: &Value) -> bool {
    let result = &response["result"];
    let admission = &result["experimental_large_refinement_admission"];
    response["ok"] == true
        && result["operations"].as_array().is_some_and(|ops| ops.iter().any(|v| v.as_str() == Some("quality_mask_refine_guarded")))
        && admission["operation"] == "quality_mask_refine_guarded"
        && admission["source_pixels_threshold"] == 8_000_000
        && admission["max_source_pixels"] == 64_000_000
        && admission["windows_only_above_threshold"] == true
        && admission["mutex_scope"] == "same_windows_session_opt_in_callers_only"
        && admission["resource_reservation"] == false
        && admission["process_tree_memory_limit"] == false
        && admission.get("ui_enabled").is_none()
}

/// Large refinement keeps its existing capability contract. Small images pin
/// an identity only when the core supports *both* contracts, because this
/// identity is also consumed by the existing large-image UI gate.
fn inspection_can_pin_refine_core(response: &Value, pixels: Option<u64>) -> bool {
    guarded_refine_capabilities(response) && pixels.is_some_and(|n|
        (8_000_001..=64_000_000).contains(&n)
        || ((1..=8_000_000).contains(&n) && user_protection_erase_capabilities(response)))
}

fn staged_comparison_base(request: &Value, previous: &str) -> String {
    if s(request, "op") == "linked_geometry_preview" && !s(request, "base_version").is_empty() {
        return s(request, "base_version").into();
    }
    if matches!(
        s(request, "op"),
        "lighting_preview"
            | "selective_color_preview"
            | "connection_finish_preview"
            | "registration_preview"
            | "repair_strategy_preview"
            | "repair_strategy_stage"
    ) {
        s(request, "expected_version").into()
    } else {
        previous.into()
    }
}

fn displayed_response_version<'a>(request: &'a Value, response: &'a Value) -> Option<&'a str> {
    if s(request, "op") == "issue_update" {
        return request.get("repaired_version").and_then(Value::as_str);
    }
    response
        .pointer("/result/report/version_id")
        .and_then(Value::as_str)
        .or_else(|| {
            response
                .pointer("/result/version/id")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            if s(request, "op") == "preview" {
                response
                    .pointer("/result/version_id")
                    .and_then(Value::as_str)
            } else {
                None
            }
        })
}

fn append_prop_preview_error(errors: &mut Vec<String>, role: &str, error: &str) {
    if prop_completion::is_anchor_color_error(role, error) {
        eprintln!("道具锚点色彩诊断 {role}: {error}");
        let notice = "锚点图色彩配置无效或不支持，未加载锚点证据；普通预览仍可查看。".to_owned();
        if !errors.contains(&notice) { errors.push(notice); }
    } else {
        errors.push(format!("道具扩裁预览 {role}：{error}"));
    }
}

#[cfg(test)]
mod anchor_error_tests {
    use super::{append_prop_preview_error, operation_label};

    #[test]
    fn anchor_color_error_is_chinese_deduplicated_and_unknown_kept() {
        let mut errors = Vec::new();
        append_prop_preview_error(&mut errors, "anchor_0_source", "ICC 无效：Invalid ICC profile");
        append_prop_preview_error(&mut errors, "anchor_0_mapped_donor", "ICC 无效：Invalid ICC profile");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0], "锚点图色彩配置无效或不支持，未加载锚点证据；普通预览仍可查看。");
        append_prop_preview_error(&mut errors, "anchor_0_source", "未知解码异常");
        assert_eq!(errors[1], "道具扩裁预览 anchor_0_source：未知解码异常");
        append_prop_preview_error(&mut errors, "masked_preview", "ICC 无效：unknown");
        assert_eq!(errors[2], "道具扩裁预览 masked_preview：ICC 无效：unknown");
        assert_eq!(operation_label("prop_candidate_preview"), "道具预览");
    }
}

/// Matches image 0.25's `DynamicImage::thumbnail` fit and round behavior.
/// The caller also requires the source and candidate native dimensions to match.
fn preview_dimensions_for_source(size: [usize;2]) -> Option<[usize;2]> {
    let width=u32::try_from(size[0]).ok()?;
    let height=u32::try_from(size[1]).ok()?;
    if width==0 || height==0 || u64::from(width)*u64::from(height)>32_000_000 {return None;}
    if width<=PREVIEW_MAX_EDGE && height<=PREVIEW_MAX_EDGE {return Some(size);}
    let ratio=(f64::from(PREVIEW_MAX_EDGE)/f64::from(width)).min(f64::from(PREVIEW_MAX_EDGE)/f64::from(height));
    Some([(f64::from(width)*ratio).round().max(1.0) as usize,(f64::from(height)*ratio).round().max(1.0) as usize])
}

fn load_preview(path: &str, _max_height: u32, slot: usize) -> Result<PreviewPixels, String> {
    // Reject oversized native textures before decoding them; quality's
    // separate locator request is the only downsampled source path.
    let (width, height) = image::image_dimensions(path).map_err(|e| e.to_string())?;
    if u64::from(width) * u64::from(height) > 32_000_000 {
        return Err("高清预览超过 3200 万像素，请使用局部图检查".into());
    }
    let reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    let mut reader = reader;
    reader.limits(limits);
    let decoded = reader.decode().map_err(|e| e.to_string())?;
    if u64::from(decoded.width()) * u64::from(decoded.height()) > 32_000_000 {
        return Err("高清预览超过 3200 万像素，请使用局部图检查".into());
    }
    let image = if decoded.width() > PREVIEW_MAX_EDGE || decoded.height() > PREVIEW_MAX_EDGE {
        decoded.thumbnail(PREVIEW_MAX_EDGE, PREVIEW_MAX_EDGE).into_rgba8()
    } else {
        decoded.into_rgba8()
    };
    Ok(PreviewPixels {
        slot,
        path: path.into(),
        width: image.width() as usize,
        height: image.height() as usize,
        pixels: image.into_raw(),
    })
}

fn load_quality_locator(
    path: &str,
    metadata: &Value,
    project: &str,
) -> Result<PreviewPixels, String> {
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let sha = s(metadata, "preview_sha256");
    if sha.len() != 64
        || !sha
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err("缩略图哈希无效".into());
    }
    let assets =
        std::fs::canonicalize(Path::new(project).join("assets")).map_err(|e| e.to_string())?;
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    if canonical != assets.join(format!("{sha}.png")) {
        return Err("缩略图路径与项目资产不一致".into());
    }
    let file = std::fs::File::open(&canonical).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES || format!("{:x}", Sha256::digest(&bytes)) != sha {
        return Err("缩略图内容过大或哈希不一致".into());
    }
    let expected = metadata
        .get("preview_size")
        .and_then(Value::as_array)
        .ok_or("缩略图尺寸缺失")?;
    let width = expected
        .first()
        .and_then(Value::as_u64)
        .ok_or("缩略图宽度无效")?;
    let height = expected
        .get(1)
        .and_then(Value::as_u64)
        .ok_or("缩略图高度无效")?;
    if expected.len() != 2 || width == 0 || height == 0 || width > 2048 || height > 2048 {
        return Err("缩略图尺寸超出限制".into());
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|e| e.to_string())?;
    if u64::from(decoded.width()) != width || u64::from(decoded.height()) != height {
        return Err("缩略图尺寸与记录不一致".into());
    }
    Ok(PreviewPixels {
        slot: 0,
        path: path.into(),
        width: width as usize,
        height: height as usize,
        pixels: decoded.into_rgba8().into_raw(),
    })
}

fn fit_target_size(rect: [i32; 4], padding: [u32; 4], long_edge: u32) -> [u32; 2] {
    let [_, _, w, h] = rect;
    let [l, t, r, b] = padding;
    let width = (i64::from(w).max(1) + i64::from(l) + i64::from(r)) as f64;
    let height = (i64::from(h).max(1) + i64::from(t) + i64::from(b)) as f64;
    let scale = f64::from(long_edge.max(1)) / width.max(height);
    [
        (width * scale).round().max(1.0) as u32,
        (height * scale).round().max(1.0) as u32,
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn managed_bundle_defaults_do_not_pin_shared_settings_to_one_installation() {
        use super::{Settings, settings_for_storage};

        let mut settings = Settings {
            shared_presets_dir: "existing-personal-presets".into(),
            ..Settings::default()
        };
        let portable = settings_for_storage(&settings, true).unwrap();
        assert!(portable.get("core_executable").is_none());
        assert!(portable.get("photocraft_cli").is_none());
        assert_eq!(portable["shared_presets_dir"], settings.shared_presets_dir);
        assert!(settings_for_storage(&settings, false).unwrap().get("core_executable").is_some());

        settings.core_arguments = vec!["custom-command".into()];
        settings.photocraft_cli = "custom-cli.exe".into();
        let custom = settings_for_storage(&settings, true).unwrap();
        assert_eq!(custom["core_executable"], settings.core_executable);
        assert_eq!(custom["photocraft_cli"], settings.photocraft_cli);
    }

    #[test]
    fn version_label_uses_real_lighting_marker_and_neutral_fallback() {
        use super::{json, version_label};
        let lighting = json!({"kind":"composite","parameters":{"lighting":"linked_v1"},"reviews":{"user":{"state":"pending"}}});
        assert_eq!(version_label(&lighting, 2), "版本3 · 光色版本 · 待验收");
        let accepted = json!({"kind":"composite","parameters":{"lighting":"linked_v1"},"reviews":{"user":{"state":"accepted"}}});
        assert_eq!(version_label(&accepted, 0), "版本1 · 光色版本 · 已认可");
        for parameters in [json!({}), json!({"lighting":"future_v2"}), json!({"lighting":true})] {
            let other = json!({"kind":"composite","parameters":parameters});
            assert_eq!(version_label(&other, 0), "版本1 · 修图版本 · 待验收");
        }
        assert_eq!(version_label(&json!({"kind":"source"}), 0), "版本1 · 原图 · 待验收");
    }
    #[test]
    #[ignore = "requires a fresh explicitly prepared synthetic project and Python core"]
    fn whole_frame_seed_button_runs_real_core_and_shows_unconfirmed_annotation() {
        use super::*;
        let root=std::fs::canonicalize(std::env::var_os("NS_CANVAS_PROJECT").expect("synthetic project")).unwrap();
        let safe=std::fs::canonicalize("../../tests/.tmp").unwrap();assert!(root.starts_with(&safe));
        let python=std::env::var("NS_CANVAS_PYTHON").expect("Python path");assert!(Path::new(&python).is_file());
        let project=root.to_string_lossy().into_owned();let ctx=egui::Context::default();let mut w=Workbench::default();
        w.settings.core_executable=python;w.settings.core_arguments=vec!["-m".into(),"natural_shaping".into(),"request".into()];
        w.status=run_core(&w.settings,&json!({"op":"status","project":project}),&Arc::new(AtomicBool::new(false))).unwrap()["result"].clone();
        w.project=project.clone();w.loaded_project=project.clone();let base=w.current();w.selected_version=base.clone();w.preview_version=base.clone();
        let texture=ctx.load_texture("synthetic-project-source",egui::ColorImage::from_rgba_unmultiplied([1,1],&[80,90,100,255]),egui::TextureOptions::LINEAR);w.textures[1]=Some(texture);
        w.content_viewport_height=900.0;w.content_top=0.0;
        let frame=|w:&mut Workbench,events:Vec<egui::Event>| {let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1400.0,1200.0))),events,..Default::default()};let mut out=ctx.run_ui(input,|ui|w.treatment_ui(ui,&ctx));out.textures_delta.clear();};
        let center=|w:&Workbench,key:&str| {let state=w.treatment.inspect();let r=state["controls"][key].as_array().expect("control");egui::pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32)};
        let click=|w:&mut Workbench,p:egui::Pos2| {let button=|pressed|egui::Event::PointerButton{pos:p,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};frame(w,vec![egui::Event::PointerMoved(p),button(true)]);frame(w,vec![button(false)]);};
        frame(&mut w,vec![]);let seed=center(&w,"whole_frame_seed_rect");click(&mut w,seed);assert!(w.pending.is_none());
        let draft=w.treatment.inspect();assert_eq!(draft["objectives"][0]["rect"],json!([0,0,128,96]));assert_eq!(draft["objectives"][0]["protect"],json!([]));
        frame(&mut w,vec![]);let tool=center(&w,"protect_tool_rect");click(&mut w,tool);frame(&mut w,vec![]);
        let state=w.treatment.inspect();let image=state["controls"]["image_rect"].as_array().unwrap();let left=image[0].as_f64().unwrap() as f32;let top=image[1].as_f64().unwrap() as f32;let width=(image[2].as_f64().unwrap()-image[0].as_f64().unwrap()) as f32;let height=(image[3].as_f64().unwrap()-image[1].as_f64().unwrap()) as f32;
        let from=egui::pos2(left+width*0.15,top+height*0.15);let to=egui::pos2(left+width*0.4,top+height*0.4);
        let button=|pos,pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        frame(&mut w,vec![egui::Event::PointerMoved(from),button(from,true)]);frame(&mut w,vec![egui::Event::PointerMoved(to)]);frame(&mut w,vec![button(to,false)]);
        assert_eq!(w.treatment.inspect()["objectives"][0]["protect"].as_array().unwrap().len(),1);
        frame(&mut w,vec![]);let prepare=center(&w,"prepare_button_rect");click(&mut w,prepare);assert!(w.pending.is_some());
        let until=std::time::Instant::now()+std::time::Duration::from_secs(60);while w.pending.is_some() && std::time::Instant::now()<until {std::thread::sleep(std::time::Duration::from_millis(20));w.tick(&ctx);}
        assert!(w.pending.is_none(),"core did not complete");assert!(!w.error,"{}",w.message);assert_eq!(w.current(),base);
        let state=w.treatment.inspect();assert_eq!(state["view"],"plan");assert_eq!(state["treatment"]["confirmed"],false);assert_eq!(state["treatment"]["objectives"][0]["rect"],json!([0,0,128,96]));
        assert_eq!(state["treatment"]["objectives"][0]["protect"].as_array().unwrap().len(),1);
        assert!(state["assets"].as_array().unwrap().iter().any(|a|s(a,"role").ends_with("-annotation")));
    }
    #[test]
    fn whole_frame_prepare_late_or_unviewable_result_never_overwrites_user_draft() {
        use super::*;let ctx=egui::Context::default();
        for scenario in ["draft","drag","source","new-plan","missing-annotation"] {
            let project=std::env::current_dir().unwrap().to_string_lossy().into_owned();let sha="a".repeat(64);
            let status=json!({"schema_version":1,"plan_authority_complete":true,"project_path":project,"project_id":"p","current_version":"v1","versions":[{"id":"v1","parent_id":null,"image":{"width":128,"height":96,"sha256":sha}}],"plans":[],"treatments":[],"treatment_confirmations":[]});
            let mut w=Workbench::default();w.project=project.clone();w.loaded_project=project.clone();w.status=status.clone();w.selected_version="v1".into();
            let texture=ctx.load_texture("synthetic-shortcut",egui::ColorImage::from_rgba_unmultiplied([1,1],&[10,20,30,255]),egui::TextureOptions::LINEAR);
            w.treatment.sync(&project,"v1",[128,96],Some(&texture));let q=w.treatment.test_seed_whole_frame(&status);
            if scenario=="draft" {w.treatment.test_edit_shortcut_target("用户更新后的光色草稿");}
            if scenario=="drag" {w.treatment.test_begin_shortcut_drag();}
            let before=w.treatment.inspect()["objectives"].clone();
            let t=json!({"id":"t","plan_id":"plan","source_version":"v1","source_sha256":sha,"content_sha256":"thash","native_size":[128,96],"style":"natural","objectives":q["objectives"],"guides":q["guides"],"confirmed":false});
            let mut returned=status.clone();returned["plans"]=json!([{"id":"plan","state":"draft"}]);returned["treatments"]=json!([t]);
            let mut response=json!({"result":{"treatment":t}});
            if scenario=="source" {response["result"]["treatment"]["source_sha256"]=json!("b".repeat(64));}
            if scenario=="new-plan" {returned["plans"].as_array_mut().unwrap().push(json!({"id":"other","state":"draft"}));}
            let pixels=PreviewPixels{slot:0,path:"synthetic.png".into(),width:1,height:1,pixels:vec![10,20,30,255]};
            let previews=if scenario=="missing-annotation" {vec![]} else {vec![("plan-t-annotation".into(),pixels)]};
            w.pending_whole_frame_prepare=Some(q);w.busy_label="treatment_prepare".into();let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),response,status:Some(returned),treatment_previews:previews,..Default::default()})).unwrap();w.pending=Some(rx);
            w.tick(&ctx);assert!(w.error,"{scenario}");assert_eq!(w.treatment.inspect()["objectives"],before);assert!(w.treatment.inspect()["treatment"].is_null());assert!(w.message.contains("可能已生成"));
        }
    }
    fn quick_stage_fixture() -> (String, serde_json::Value, serde_json::Value, serde_json::Value, serde_json::Value) {
        use serde_json::json;
        let project=std::env::current_dir().unwrap().to_string_lossy().into_owned();let sha="a".repeat(64);
        let status=json!({"schema_version":1,"plan_authority_complete":true,"project_path":project,"project_id":"p","current_version":"v1",
            "versions":[{"id":"v1","parent_id":null,"image":{"width":128,"height":96,"sha256":sha}}],
            "plans":[{"id":"plan","state":"confirmed","base_version":"v1"}],
            "treatments":[{"id":"t","plan_id":"plan","source_version":"v1","source_sha256":sha,"content_sha256":"thash","objectives":[{"id":"canvas","kind":"canvas","rect":[0,0,128,96]}]}],
            "treatment_confirmations":[{"treatment_id":"t","treatment_sha256":"thash","plan_id":"plan","source_version":"v1","source_sha256":sha}]});
        let quality=json!({"subject_kind":"portrait"});
        let fast=json!({"project":project,"expected_version":"v1","subject_kind":"portrait","kind":"tone","adjustments":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}});
        let view=json!({"mask_id":"","crop_rect":[10,20,30,40]});
        (project,status,quality,fast,view)
    }
    #[test]
    fn quick_lighting_reuses_only_current_confirmed_whole_frame_and_never_mask_or_roi() {
        use super::*;let (project,status,quality,fast,view)=quick_stage_fixture();
        let q=quick_lighting_request(&status,&project,"v1",&quality,&fast,&view).unwrap();
        assert_eq!(q["op"],"lighting_preview");assert_eq!(q["treatment_id"],"t");assert_eq!(q["global_parameters"]["exposure"],0.4);
        assert!(q.get("mask_id").is_none());assert!(q.get("crop_rect").is_none());assert!(q.get("adopt").is_none());assert_eq!(q["zones"],json!([]));
        let mut masked=view.clone();masked["mask_id"]=json!("current-mask");assert!(quick_lighting_request(&status,&project,"v1",&quality,&fast,&masked).is_err());
        assert!(quick_lighting_request(&status,&project,"other",&quality,&fast,&view).is_err());
        let mut big=status.clone();big["versions"][0]["image"]["width"]=json!(24000001);assert!(quick_lighting_request(&big,&project,"v1",&quality,&fast,&view).is_err());
        let mut fig=quality.clone();fig["subject_kind"]=json!("figurine");assert!(quick_lighting_request(&status,&project,"v1",&fig,&fast,&view).is_err());
        let mut missing=status.clone();missing["treatment_confirmations"]=json!([]);assert!(quick_lighting_request(&missing,&project,"v1",&quality,&fast,&view).is_err());
        let mut bad=status.clone();bad["treatments"][0]["objectives"][0]["rect"]=json!([0,0,127,96]);assert!(quick_lighting_request(&bad,&project,"v1",&quality,&fast,&view).is_err());
        let mut zero=fast.clone();zero["adjustments"]["exposure"]=json!(0);assert!(quick_lighting_request(&status,&project,"v1",&quality,&zero,&view).is_err());
        let mut response=json!({"result":{"version":{"id":"staged","parent_id":"v1","parameters":{"treatment_id":"t","treatment_sha256":"thash","global_parameters":q["global_parameters"]}},"diagnostics":{"source_version":"v1","source_sha256":"a".repeat(64),"treatment_id":"t","treatment_sha256":"thash","global_parameters":q["global_parameters"],"zones":[],"material_zones":[],"mask_id":null,"frame_preserved":true,"alpha_preserved":true,"icc_preserved":true,"hard_protection_rgba_exact":true,"geometry_changed":false,"automatic_adoption":false}}});
        assert!(quick_lighting_response_matches(&q,&response));
        let authority=quality::plan_authority(&status,&project,"v1",&"a".repeat(64)).unwrap();
        let mut current=status.clone();current["versions"].as_array_mut().unwrap().push(json!({"id":"staged","parent_id":"v1"}));
        assert!(quick_lighting_status_matches(&q,&response,&current,&authority));
        let mut wrong_source=response.clone();wrong_source["result"]["diagnostics"]["source_sha256"]=json!("b".repeat(64));assert!(!quick_lighting_status_matches(&q,&wrong_source,&current,&authority));
        let mut wrong_status=current.clone();wrong_status["versions"][0]["image"]["sha256"]=json!("b".repeat(64));assert!(!quick_lighting_status_matches(&q,&response,&wrong_status,&authority));
        wrong_status["treatments"][0]["source_sha256"]=json!("b".repeat(64));wrong_status["treatment_confirmations"][0]["source_sha256"]=json!("b".repeat(64));
        assert!(quality::plan_authority(&wrong_status,&project,"v1",&"b".repeat(64)).is_some());assert!(!quick_lighting_status_matches(&q,&wrong_source,&wrong_status,&authority));
        current["treatments"][0]["content_sha256"]=json!("changed");
        current["treatment_confirmations"][0]["treatment_sha256"]=json!("changed");
        let new_authority=quality::plan_authority(&current,&project,"v1",&"a".repeat(64)).unwrap();assert_ne!(new_authority,authority);
        let mut new_response=response.clone();new_response["result"]["diagnostics"]["treatment_sha256"]=json!("changed");new_response["result"]["version"]["parameters"]["treatment_sha256"]=json!("changed");
        assert!(quick_lighting_response_matches(&q,&new_response));assert!(!quick_lighting_status_matches(&q,&new_response,&current,&authority));
        response["result"]["diagnostics"]["geometry_changed"]=json!(true);assert!(!quick_lighting_response_matches(&q,&response));
    }
    #[test]
    fn quick_lighting_result_does_not_switch_view_after_mask_subject_or_plan_changes() {
        use super::*;let ctx=egui::Context::default();
        for scenario in ["mask","subject","plan","source","source-consistent","missing-authority"] {
            let (project,status,quality,fast,view)=quick_stage_fixture();let q=quick_lighting_request(&status,&project,"v1",&quality,&fast,&view).unwrap();
            let mut w=Workbench::default();w.project=project.clone();w.loaded_project=project.clone();w.status=status.clone();w.selected_version="v1".into();w.tab="quality".into();
            w.compare_base_version="v1".into();w.pending_quick_tab=Some("quality".into());
            w.fast.sync(&project,"v1",[128,96]);w.fast.apply_workflow_tone(&fast["adjustments"],"portrait");
            if scenario=="mask" {w.fast.test_current_photo_scope([5,6,30,40],"new-mask");}
            if scenario=="subject" {w.fast.apply_workflow_tone(&fast["adjustments"],"figurine");}
            let before=w.fast.inspect();w.pending_quick_lighting=Some(q.clone());w.pending_quick_subject=Some("portrait".into());if scenario!="missing-authority" {w.pending_quick_authority=quality::plan_authority(&status,&project,"v1",&"a".repeat(64));}w.busy_label="lighting_preview".into();
            let mut response=json!({"result":{"version":{"id":"staged","parent_id":"v1","parameters":{"treatment_id":"t","treatment_sha256":"thash","global_parameters":q["global_parameters"]}},"diagnostics":{"source_version":"v1","source_sha256":"a".repeat(64),"treatment_id":"t","treatment_sha256":"thash","global_parameters":q["global_parameters"],"zones":[],"material_zones":[],"mask_id":null,"frame_preserved":true,"alpha_preserved":true,"icc_preserved":true,"hard_protection_rgba_exact":true,"geometry_changed":false,"automatic_adoption":false}}});
            let mut returned=status.clone();returned["versions"].as_array_mut().unwrap().push(json!({"id":"staged","parent_id":"v1"}));
            if scenario=="plan" {returned["treatments"][0]["content_sha256"]=json!("changed");returned["treatment_confirmations"][0]["treatment_sha256"]=json!("changed");response["result"]["diagnostics"]["treatment_sha256"]=json!("changed");response["result"]["version"]["parameters"]["treatment_sha256"]=json!("changed");}
            if scenario=="source" {response["result"]["diagnostics"]["source_sha256"]=json!("b".repeat(64));}
            if scenario=="source-consistent" {returned["versions"][0]["image"]["sha256"]=json!("b".repeat(64));returned["treatments"][0]["source_sha256"]=json!("b".repeat(64));returned["treatment_confirmations"][0]["source_sha256"]=json!("b".repeat(64));response["result"]["diagnostics"]["source_sha256"]=json!("b".repeat(64));}
            let (tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(returned),response,..Default::default()})).unwrap();
            w.pending=Some(rx);w.tick(&ctx);assert!(w.error,"{scenario}");assert_eq!(w.tab,"quality");assert_eq!(w.selected_version,"v1");assert_eq!(w.fast.inspect(),before);assert!(w.last_response.is_null());
        }
    }
    #[test]
    fn quick_lighting_failed_comparison_load_preserves_old_preview_and_selection() {
        use super::*;let ctx=egui::Context::default();
        for scenario in ["missing","wrong-path","wrong-size","preview-error","wrong-version"] {
            let (project,mut status,quality,fast,view)=quick_stage_fixture();status["versions"][0]["image_path"]=json!("before.png");
            let q=quick_lighting_request(&status,&project,"v1",&quality,&fast,&view).unwrap();let authority=quality::plan_authority(&status,&project,"v1",&"a".repeat(64)).unwrap();
            let mut w=Workbench::default();w.project=project.clone();w.loaded_project=project.clone();w.status=status.clone();w.selected_version="v1".into();w.tab="quality".into();w.compare_base_version="v1".into();
            w.fast.sync(&project,"v1",[128,96]);w.fast.apply_workflow_tone(&fast["adjustments"],"portrait");let fast_before=w.fast.inspect();
            w.preview_version="previous".into();w.preview_paths=["old-a".into(),"old-b".into()];
            let old=ctx.load_texture("old-comparison",egui::ColorImage::from_rgba_unmultiplied([1,1],&[10,20,30,255]),egui::TextureOptions::LINEAR);w.textures=[Some(old.clone()),Some(old)];
            w.pending_quick_lighting=Some(q.clone());w.pending_quick_subject=Some("portrait".into());w.pending_quick_authority=Some(authority);w.pending_quick_tab=Some("quality".into());w.busy_label="lighting_preview".into();
            let response=json!({"result":{"version":{"id":"staged","parent_id":"v1","parameters":{"treatment_id":"t","treatment_sha256":"thash","global_parameters":q["global_parameters"]}},"diagnostics":{"source_version":"v1","source_sha256":"a".repeat(64),"treatment_id":"t","treatment_sha256":"thash","global_parameters":q["global_parameters"],"zones":[],"material_zones":[],"mask_id":null,"frame_preserved":true,"alpha_preserved":true,"icc_preserved":true,"hard_protection_rgba_exact":true,"geometry_changed":false,"automatic_adoption":false}}});
            let mut returned=status.clone();returned["versions"].as_array_mut().unwrap().push(json!({"id":"staged","parent_id":"v1","image_path":"after.png"}));
            let a=PreviewPixels{slot:0,path:"before.png".into(),width:1,height:1,pixels:vec![1,2,3,255]};let mut b=PreviewPixels{slot:1,path:"after.png".into(),width:1,height:1,pixels:vec![3,2,1,255]};
            if scenario=="wrong-path" {b.path="wrong.png".into();}
            if scenario=="wrong-size" {b.width=2;}
            let previews=if scenario=="missing" {vec![a]} else {vec![a,b]};let errors=if scenario=="preview-error" {vec!["failed".into()]} else {vec![]};
            let (tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(returned),response,previews,preview_version:if scenario=="wrong-version" {"other".into()} else {"staged".into()},preview_errors:errors,..Default::default()})).unwrap();
            w.pending=Some(rx);w.tick(&ctx);assert!(w.error,"{scenario}");assert_eq!(w.tab,"quality");assert_eq!(w.selected_version,"v1");assert_eq!(w.preview_version,"previous");assert_eq!(w.preview_paths,["old-a","old-b"]);assert!(w.textures.iter().all(Option::is_some));assert_eq!(w.fast.inspect(),fast_before);
        }
    }
    /// Opt-in integration: requires an explicitly prepared synthetic project
    /// in the workspace test directory and a local Python core, never user data.
    #[test]
    #[ignore = "requires an explicitly prepared synthetic project and Python core"]
    fn quick_lighting_button_runs_real_core_and_opens_existing_comparison() {
        use super::*;
        let root=std::fs::canonicalize(std::env::var_os("NS_QUICK_STAGE_PROJECT").expect("synthetic project")).unwrap();
        let safe=std::fs::canonicalize("../../tests/.tmp").unwrap();assert!(root.starts_with(&safe));
        let python=std::env::var("NS_QUICK_STAGE_PYTHON").expect("Python path");assert!(Path::new(&python).is_file());
        let project=root.to_string_lossy().into_owned();let ctx=egui::Context::default();let mut w=Workbench::default();
        w.settings.core_executable=python;w.settings.core_arguments=vec!["-m".into(),"natural_shaping".into(),"request".into()];
        let response=run_core(&w.settings,&json!({"op":"status","project":project}),&Arc::new(AtomicBool::new(false))).unwrap();
        w.status=response["result"].clone();w.project=project.clone();w.loaded_project=project.clone();let base=w.current();w.selected_version=base.clone();w.tab="quality".into();
        w.fast.sync(&project,&base,[128,96]);w.fast.apply_workflow_tone(&json!({"exposure":0.3,"shadows":0.1,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}),"portrait");
        let frame=|w:&mut Workbench,events:Vec<egui::Event>| {let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1200.0,1000.0))),events,..Default::default()};let mut out=ctx.run_ui(input,|ui|w.quality_ui(ui,&ctx));out.textures_delta.clear();};
        w.fast.test_current_photo_scope([5,6,30,40],"current-mask");
        frame(&mut w,vec![]);let rect=w.workflow_stage_rect.expect("button drawn");let point=egui::pos2((rect[0]+rect[2])/2.0,(rect[1]+rect[3])/2.0);
        let mouse=|pressed|egui::Event::PointerButton{pos:point,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        frame(&mut w,vec![egui::Event::PointerMoved(point),mouse(true)]);frame(&mut w,vec![mouse(false)]);
        assert!(w.pending.is_none(),"selected local mask must disable whole-frame shortcut");
        w.fast.test_current_photo_scope([5,6,30,40],"");frame(&mut w,vec![]);
        frame(&mut w,vec![egui::Event::PointerMoved(point),mouse(true)]);frame(&mut w,vec![mouse(false)]);
        assert!(w.pending.is_some(),"button did not start a real request");
        let until=std::time::Instant::now()+std::time::Duration::from_secs(60);
        while w.pending.is_some() && std::time::Instant::now()<until {std::thread::sleep(std::time::Duration::from_millis(20));w.tick(&ctx);}
        assert!(w.pending.is_none(),"core did not complete");assert!(!w.error,"{}",w.message);
        assert_eq!(w.current(),base);assert_eq!(w.selected_version,base);assert_eq!(w.tab,"harmony");assert_ne!(w.preview_version,base);assert!(w.harmony.is_comparison(),"comparison should open automatically");
        assert!(w.textures[0].is_some() && w.textures[1].is_some(),"both comparison images should load");
        w.harmony.sync_comparison(&w.preview_version,&w.compare_base_version,w.textures[0].as_ref(),w.textures[1].as_ref());
        assert!(w.harmony.test_can_compare(),"existing comparison must be available");
        let view=|w:&mut Workbench,events:Vec<egui::Event>| {let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1200.0,4000.0))),events,..Default::default()};let mut out=ctx.run_ui(input,|ui|w.harmony_ui(ui,&ctx));out.textures_delta.clear();};
        let center=|w:&Workbench,key:&str| {let state=w.harmony.inspect();let r=state["controls"][key].as_array().expect("comparison control");egui::pos2(((r[0].as_f64().unwrap()+r[2].as_f64().unwrap())/2.0) as f32,((r[1].as_f64().unwrap()+r[3].as_f64().unwrap())/2.0) as f32)};
        let click=|w:&mut Workbench,p:egui::Pos2| {let button=|pressed|egui::Event::PointerButton{pos:p,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};view(w,vec![egui::Event::PointerMoved(p),button(true)]);view(w,vec![button(false)]);};
        view(&mut w,vec![]);assert_eq!(w.harmony.test_full_blend(),1.0);
        let toggle=center(&w,"compare_toggle_rect");click(&mut w,toggle);assert_eq!(w.harmony.test_full_blend(),0.0);
        view(&mut w,vec![]);let toggle=center(&w,"compare_toggle_rect");click(&mut w,toggle);assert_eq!(w.harmony.test_full_blend(),1.0);
    }
    #[test]
    #[ignore = "requires an explicitly prepared synthetic project and Python core"]
    fn confirmed_plan_page_stages_real_core_without_page_hijack() {
        use super::*;
        let root=std::fs::canonicalize(std::env::var_os("NS_QUICK_STAGE_PROJECT").expect("synthetic project")).unwrap();
        assert!(root.starts_with(std::fs::canonicalize("../../tests/.tmp").unwrap()));
        let python=std::env::var("NS_QUICK_STAGE_PYTHON").expect("Python path");assert!(Path::new(&python).is_file());
        let project=root.to_string_lossy().into_owned();let ctx=egui::Context::default();
        for switched in [false,true] {
            let mut w=Workbench::default();w.settings.core_executable=python.clone();w.settings.core_arguments=vec!["-m".into(),"natural_shaping".into(),"request".into()];
            w.status=run_core(&w.settings,&json!({"op":"status","project":project}),&Arc::new(AtomicBool::new(false))).unwrap()["result"].clone();
            w.project=project.clone();w.loaded_project=project.clone();let base=w.current();w.selected_version=base.clone();w.tab="treatment".into();
            w.sync_quality();w.fast.sync(&project,&base,[128,96]);w.fast.apply_workflow_tone(&json!({"exposure":0.3,"shadows":0.1,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}),"portrait");
            let state=run_core(&w.settings,&json!({"op":"treatment_state","project":project,"expected_version":base}),&Arc::new(AtomicBool::new(false))).unwrap();
            w.treatment.sync(&project,&base,[128,96],None);w.treatment.completed("treatment_state",&state,vec![],&ctx);
            assert_eq!(w.treatment.inspect()["treatment"]["confirmed"],true);
            let frame=|w:&mut Workbench,events:Vec<egui::Event>| {let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1200.0,1000.0))),events,..Default::default()};let mut out=ctx.run_ui(input,|ui|w.treatment_ui(ui,&ctx));out.textures_delta.clear();};
            frame(&mut w,vec![]);let r=w.workflow_stage_rect.expect("plan page button");let p=egui::pos2((r[0]+r[2])/2.0,(r[1]+r[3])/2.0);
            let mouse=|pressed|egui::Event::PointerButton{pos:p,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
            frame(&mut w,vec![egui::Event::PointerMoved(p),mouse(true)]);frame(&mut w,vec![mouse(false)]);assert!(w.pending.is_some(),"plan page must start real request");
            if switched {w.tab="project".into();}
            let until=std::time::Instant::now()+std::time::Duration::from_secs(60);while w.pending.is_some() && std::time::Instant::now()<until {std::thread::sleep(std::time::Duration::from_millis(20));w.tick(&ctx);}
            assert!(w.pending.is_none());assert!(!w.error,"{}",w.message);assert_eq!(w.current(),base);assert_eq!(w.selected_version,base);assert_ne!(w.preview_version,base);
            if switched {assert_eq!(w.tab,"project");assert!(!w.harmony.is_comparison());} else {assert_eq!(w.tab,"harmony");assert!(w.harmony.is_comparison());}
        }
    }
    use super::*;
    #[test]
    fn candidate_crop_proposal_is_bound_to_current_job_source_and_path() {
        let plan = json!({"job_id":"job1", "base_version":"v1", "image_path":"candidate.png", "offset":[0,0],
                          "source_sha256":"abc", "job_input_sha256":"def", "crop_rect":[0,1,20,18]});
        assert!(crop_plan_matches(&plan, "job1", "v1", "candidate.png", [0,0]));
        assert!(!crop_plan_matches(&plan, "job2", "v1", "candidate.png", [0,0]));
        assert!(!crop_plan_matches(&plan, "job1", "v2", "candidate.png", [0,0]));
        assert!(!crop_plan_matches(&plan, "job1", "v1", "other.png", [0,0]));
        assert!(!crop_plan_matches(&plan, "job1", "v1", "candidate.png", [0,1]));
        assert!(!crop_plan_matches(&Value::Null, "", "", "", [0,0]));
    }
    #[test]
    fn candidate_crop_offset_guidance_uses_checked_geometry_and_never_authorizes_stale_plan() {
        let mut plan = json!({"job_id":"job1", "base_version":"v1", "image_path":"candidate.png",
            "source_sha256":"abc", "job_input_sha256":"def", "source_size":[1323,1189],
            "crop_rect":[0,1,1323,1187], "offset":[0,0]});
        assert_eq!(candidate_crop_offset_limits(&plan, "job1", "v1", "candidate.png"), Some([(0,0),(-1,1)]));
        // User input changing does not make the previous plan valid for import.
        assert!(!crop_plan_matches(&plan, "job1", "v1", "candidate.png", [0,2]));
        assert!(candidate_crop_offset_limits(&plan, "job2", "v1", "candidate.png").is_none());
        assert!(candidate_crop_offset_limits(&plan, "job1", "v2", "candidate.png").is_none());
        assert!(candidate_crop_offset_limits(&plan, "job1", "v1", "other.png").is_none());
        plan["offset"] = json!([0,1]);
        plan["crop_rect"] = json!([0,2,1323,1187]);
        assert_eq!(candidate_crop_offset_limits(&plan, "job1", "v1", "candidate.png"), Some([(0,0),(-1,1)]));
        plan["crop_rect"] = json!([0,3,1323,1187]); // outside the source
        assert!(candidate_crop_offset_limits(&plan, "job1", "v1", "candidate.png").is_none());
        plan["crop_rect"] = json!([0,1,1323,1187]); // inconsistent with offset
        assert!(candidate_crop_offset_limits(&plan, "job1", "v1", "candidate.png").is_none());
        plan["offset"] = json!([0,true]);
        assert!(candidate_crop_offset_limits(&plan, "job1", "v1", "candidate.png").is_none());
    }
    #[test]
    fn candidate_crop_overlay_uses_source_coordinates_and_rejects_bad_rectangles() {
        let display = egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(210.0, 120.0));
        let plan = json!({"source_size":[400,200], "crop_rect":[20,10,360,180]});
        let frame = candidate_crop_frame(&plan, display).unwrap();
        assert_eq!(frame.min, egui::pos2(20.0, 25.0));
        assert_eq!(frame.max, egui::pos2(200.0, 115.0));
        let full = json!({"source_size":[400,200], "crop_rect":[0,0,400,200]});
        assert_eq!(candidate_crop_frame(&full, display), Some(display));
        for crop in [json!([0,0,401,200]), json!([0,0,0,10]), json!([-1,0,2,2]), json!([true,0,2,2])] {
            assert!(candidate_crop_frame(&json!({"source_size":[400,200], "crop_rect":crop}), display).is_none());
        }
    }
    #[test]
    fn candidate_crop_overlay_tracks_painted_texture_in_justified_layout() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture("crop-frame-test", egui::ColorImage::filled([100, 50], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
        let plan = json!({"frame_in_ui":true, "source_size":[100,50], "crop_rect":[10,5,80,40]});
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center).with_main_justify(true), |ui| {
                assert!(paint_candidate_crop_preview(ui, &texture, &plan));
            });
        });
        let image = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) if mesh.texture_id == texture.id() => Some(mesh.calc_bounds()), _ => None,
        }).expect("texture must be painted");
        let frame = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.stroke.color == egui::Color32::from_rgb(255,30,30) => Some(rect.rect), _ => None,
        }).expect("frame must be painted");
        output.textures_delta.clear();
        assert_eq!(frame, candidate_crop_frame(&plan, image).unwrap());
        assert_eq!(image.size(), egui::vec2(100.0, 50.0));
    }
    #[test]
    fn candidate_crop_old_core_error_is_actionable_and_other_errors_preserved() {
        let old = "invalid_argument: got an unexpected keyword argument 'frame_in_ui'";
        assert!(candidate_crop_core_error("inspect_candidate_crop", old).contains("配套的界面与核心版本"));
        assert_eq!(candidate_crop_core_error("inspect_candidate_crop", "source_changed: changed"), "source_changed: changed");
        assert_eq!(candidate_crop_core_error("status", old), old);
    }
    #[test]
    fn candidate_crop_invalid_legacy_and_overlay_plans_cannot_enable_import() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture("crop-invalid-test", egui::ColorImage::filled([20, 20], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
        for plan in [json!({"source_size":[20,20],"crop_rect":[0,0,21,20]}),
                     json!({"frame_in_ui":false,"source_size":[20,20],"crop_rect":[0,0,21,20]}),
                     json!({"frame_in_ui":true,"source_size":[20,20],"crop_rect":[0,0,21,20]}),
                     json!({"frame_in_ui":"false","source_size":[20,20],"crop_rect":[0,0,20,20]})] {
            let mut enabled = true;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                enabled = paint_candidate_crop_preview(ui, &texture, &plan);
            });
            output.textures_delta.clear();
            assert!(!enabled);
        }
    }
    #[test]
    #[ignore = "requires isolated frozen core and two synthetic project copies"]
    fn patch_binding_runs_through_start_and_authorized_automation() {
        let root=std::path::PathBuf::from(std::env::var("NS_PATCH_TEST_ROOT").unwrap());
        let pairs:Value=serde_json::from_slice(&std::fs::read(std::env::var("NS_PATCH_PAIRS").unwrap()).unwrap()).unwrap();
        let core=std::env::var("NS_PATCH_CORE").unwrap();
        for (name, automation) in [("ui_project",false),("automation_project",true)] {
            let project=root.join(name);let case=if automation {"automation_driver_shape"} else {"defaults"};
            let mut q=pairs["cases"][case]["request"].clone();q["project"]=json!(project);
            let ctx=egui::Context::default();let mut w=Workbench::default();
            w.settings.core_executable=core.clone();w.settings.project_root=root.to_string_lossy().into();
            if automation {
                let params=json!({"request":q});
                w.authorize_automation("naturalShaping.execute",&params,Some(&root),Some(&root)).unwrap();
                w.invoke("naturalShaping.execute",params,&ctx).unwrap();
            } else { w.start(q,&ctx).unwrap(); }
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(60);
            while w.pending.is_some() && std::time::Instant::now()<deadline {w.tick(&ctx);std::thread::sleep(std::time::Duration::from_millis(50));}
            assert!(w.pending.is_none(),"{name}: timed out");
            assert!(!w.error,"{name}: {}",w.message);
            assert!(!s(&w.last_response["result"]["report"],"id").is_empty(),"{name}: {}",w.message);
            assert_eq!(w.quality.inspect()["report_id"],w.last_response["result"]["report"]["id"]);
            let before=w.status["versions"].as_array().unwrap().len();
            let mut bad=pairs["cases"]["defaults"]["request"].clone();bad["project"]=json!(project);bad["opacity"]=json!(true);
            let result=if automation {w.invoke("naturalShaping.execute",json!({"request":bad}),&ctx).map(|_|())} else {w.start(bad,&ctx)};
            assert!(result.is_err() && w.pending.is_none(),"{name}: invalid request must stop before core");
            assert_eq!(w.status["versions"].as_array().unwrap().len(),before);
        }
    }
    #[test]
    fn hidden_workbench_tab_does_not_expose_stale_preflight_controls() {
        let ctx=egui::Context::default();let mut w=Workbench::default();
        let texture=ctx.load_texture("synthetic-preflight-source",egui::ColorImage::from_rgba_unmultiplied([4,4],&[255;64]),egui::TextureOptions::LINEAR);
        w.linked_geometry.sync("p","v",[4,4],Some(&texture));
        let mut output=ctx.run_ui(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(900.0,1000.0))),..Default::default()},|ui|{let _=w.linked_geometry.ui(ui,1000.0,0.0);});output.textures_delta.clear();
        assert!(w.linked_geometry.inspect()["mixed_preflight"]["controls"]["run_rect"].is_array());
        let form=w.linked_geometry.inspect()["mixed_preflight"]["form"].clone();w.visible=true;w.tab="review".into();
        let inspected=w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap();
        assert_eq!(inspected["linked_geometry"]["mixed_preflight"]["controls"],json!({}));assert_eq!(inspected["linked_geometry"]["mixed_preflight"]["form"],form);
        w.invoke("naturalShaping.geometry",Value::Null,&ctx).unwrap();
        let inspected=w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap();assert_eq!(inspected["linked_geometry"]["mixed_preflight"]["controls"],json!({}));
    }
    #[test]
    fn mixed_preflight_capability_probe_rejects_missing_or_misleading_core() {
        let good=json!({"ok":true,"result":{"operations":["mixed_material_preflight_context","mixed_material_preflight"],"mixed_material_preflight":{"operation":"mixed_material_preflight","context_operation":"mixed_material_preflight_context","advisory_only":true,"enforced_on_preview":false,"continuous_upper_bound_certified":false,"max_source_pixels":16000000,"max_rect_side":1024,"max_samples":100000,"max_field_terms":1200000,"sampling_budget_scope":"grid_samples_only","freeze_boundary_scan_budgeted":false}}});
        assert!(mixed_preflight_capabilities(&good));
        for (key,value) in [("advisory_only",json!(false)),("enforced_on_preview",json!(true)),("sampling_budget_scope",json!("global")),("freeze_boundary_scan_budgeted",json!(true))] {
            let mut bad=good.clone();bad["result"]["mixed_material_preflight"][key]=value;assert!(!mixed_preflight_capabilities(&bad));
        }
        let mut bad=good;bad["result"]["operations"]=json!(["mixed_material_preflight"]);assert!(!mixed_preflight_capabilities(&bad));
    }
    #[test]
    fn mixed_preflight_error_isolated_from_other_workbench_panels_and_previews() {
        let ctx=egui::Context::default();let mut w=Workbench::default();
        w.preview_version="keep-preview".into();w.selected_version="keep-selected".into();w.preview_paths=["a".into(),"b".into()];
        let quality=w.quality.inspect();let geometry=w.geometry.inspect();let retouch=w.retouch.inspect();
        let (tx,rx)=mpsc::channel();tx.send(Err("deliberate preflight failure".into())).unwrap();w.pending=Some(rx);w.busy_label=mixed_preflight::OP.into();w.tick(&ctx);
        assert_eq!(w.quality.inspect(),quality);assert_eq!(w.geometry.inspect(),geometry);assert_eq!(w.retouch.inspect(),retouch);
        assert_eq!(w.preview_version,"keep-preview");assert_eq!(w.selected_version,"keep-selected");assert_eq!(w.preview_paths,["a","b"]);
    }
    #[test]
    fn mixed_preflight_budget_error_is_chinese_in_global_and_panel_message_only() {
        let ctx=egui::Context::default();let mut w=Workbench::default();let quality=w.quality.inspect();
        let (tx,rx)=mpsc::channel();tx.send(Err("preflight_budget_exceeded: grid too large".into())).unwrap();w.pending=Some(rx);w.busy_label=mixed_preflight::OP.into();w.tick(&ctx);
        assert!(w.message.contains("增大采样间距"));assert_eq!(w.linked_geometry.inspect()["mixed_preflight"]["message"],json!(w.message));assert_eq!(w.quality.inspect(),quality);
    }
    #[test]
    fn mixed_preflight_success_branch_does_not_change_other_panels_or_main_previews() {
        let ctx=egui::Context::default();let mut w=Workbench::default();
        let dir=std::env::temp_dir().join(format!("ns-preflight-core-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();let core=dir.join("natural-shaping-core.exe");std::fs::write(&core,b"synthetic-core-identity").unwrap();
        w.settings.core_executable=core.to_string_lossy().into_owned();w.settings.core_arguments=vec!["request".into()];w.project="synthetic-project".into();
        w.preview_version="keep-preview".into();w.selected_version="keep-selected".into();w.preview_paths=["a".into(),"b".into()];
        let quality=w.quality.inspect();let geometry=w.geometry.inspect();let retouch=w.retouch.inspect();let guard=guarded_core_identity(&w.settings).unwrap();
        let done=Completed{project:w.project.clone(),status:Some(json!({"current_version":"v1"})),response:json!({"ok":true,"result":{}}),guarded_refine_core:Some(guard),..Default::default()};
        let (tx,rx)=mpsc::channel();tx.send(Ok(done)).unwrap();w.pending=Some(rx);w.busy_label=mixed_preflight::OP.into();w.tick(&ctx);
        assert_eq!(w.quality.inspect(),quality);assert_eq!(w.geometry.inspect(),geometry);assert_eq!(w.retouch.inspect(),retouch);
        assert_eq!(w.preview_version,"keep-preview");assert_eq!(w.selected_version,"keep-selected");assert_eq!(w.preview_paths,["a","b"]);
        std::fs::remove_file(core).unwrap();std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    #[ignore = "requires isolated frozen core and synthetic fixture environment"]
    fn mixed_preflight_real_frozen_core_worker_roundtrip() {
        let core=std::env::var("NATURAL_SHAPING_TEST_PREFLIGHT_CORE").expect("core");
        let request_path=std::env::var("NATURAL_SHAPING_TEST_PREFLIGHT_REQUEST").expect("request");
        let request:Value=serde_json::from_slice(&std::fs::read(request_path).expect("fixture")).expect("json");
        let settings = Settings { core_executable: core, core_arguments: vec!["request".into()], ..Default::default() };
        let result=run_mixed_preflight_task(&settings,&request,&Arc::new(AtomicBool::new(false))).expect("preflight worker");
        assert_eq!(result.response["result"]["identity"]["source_sha256"],request["source_sha256"]);
        assert_eq!(result.response["result"]["advisory_only"],true);assert_eq!(result.response["result"]["enforced_on_preview"],false);
        assert_eq!(result.status.unwrap()["current_version"],request["expected_version"]);assert!(result.previews.is_empty());assert!(result.guarded_refine_core.is_some());
    }
    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn workbench_async_reinspection_checks_journal_core_and_preserves_small_compatibility() {
        let ctx=egui::Context::default();
        for case in 0..4 {
            let dir=std::env::temp_dir().join(format!("ns-tick-inspect-{}-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),case));
            std::fs::create_dir(&dir).unwrap();
            let first=dir.join("natural-shaping-core.exe");std::fs::write(&first,b"first core").unwrap();
            let original_settings=Settings {core_executable:first.to_string_lossy().into_owned(),..Default::default()};
            let original=guarded_core_identity(&original_settings).unwrap();
            let mut settings=original_settings;
            if case==1 {std::fs::write(&first,b"replacement core").unwrap();}
            if case==2 {let other=dir.join("other");std::fs::create_dir(&other).unwrap();let exe=other.join("natural-shaping-core.exe");std::fs::write(&exe,b"other core").unwrap();settings.core_executable=exe.to_string_lossy().into_owned();}
            let actual=guarded_core_identity(&settings).unwrap();
            let project=dir.to_string_lossy().into_owned();
            let (quality,response,assets)=quality::QualityPanel::tick_reinspection_fixture(&project,&original,case!=3);
            let status=mask_inspect::tests::status();
            let mut workbench=Workbench::default();workbench.project=project.clone();workbench.loaded_project=project.clone();workbench.settings=settings;
            workbench.status=status.clone();workbench.quality=quality;workbench.busy_label="quality_mask_inspect".into();
            let (tx,rx)=mpsc::channel();workbench.pending=Some(rx);
            let done=Completed {response,status:Some(status),project,expected_version:"v1".into(),quality_previews:assets,guarded_refine_core:Some(actual),..Default::default()};
            std::thread::spawn(move||tx.send(Ok(done)).unwrap()).join().unwrap();
            workbench.tick(&ctx);
            assert_eq!(dir.join(".natural-shaping-mask-refine-pending.json").exists(),matches!(case,1|2),"case {case}: {}",workbench.quality.inspect());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    fn guarded_refine_capability_requires_complete_exact_contract() {
        let good=json!({"ok":true,"result":{"operations":["quality_mask_refine_guarded"],"experimental_large_refinement_admission":{
            "operation":"quality_mask_refine_guarded","source_pixels_threshold":8_000_000,"max_source_pixels":64_000_000,
            "windows_only_above_threshold":true,"mutex_scope":"same_windows_session_opt_in_callers_only",
            "resource_reservation":false,"process_tree_memory_limit":false}}});
        assert!(guarded_refine_capabilities(&good));
        for (key,value) in [("source_pixels_threshold",json!(7_000_000)),("max_source_pixels",json!(100_000_000)),
            ("windows_only_above_threshold",json!(false)),("mutex_scope",json!("global")),("resource_reservation",Value::Null)] {
            let mut bad=good.clone();bad["result"]["experimental_large_refinement_admission"][key]=value;
            assert!(!guarded_refine_capabilities(&bad),"{key}");
        }
        let mut bad=good.clone();bad["result"]["experimental_large_refinement_admission"]["ui_enabled"]=json!(false);
        assert!(!guarded_refine_capabilities(&bad));
        bad=good.clone();bad["result"]["operations"]=json!([]);assert!(!guarded_refine_capabilities(&bad));
        assert!(!guarded_refine_capabilities(&Value::Null));
    }
    #[test]
    fn user_protection_erase_requires_complete_explicit_contract() {
        let good = json!({"ok":true,"result":{"operations":["quality_mask_refine","quality_mask_refine_guarded"],
            "user_protection_erase":{"schema_version":1,"explicit_opt_in":true,
            "mandatory_protection_reapplied":true,"parent_mask_immutable":true,
            "same_request_target_add_forbidden":true,"save_idempotent":true,"ui_runtime_binding_validated":true,
            "operations":["quality_mask_refine","quality_mask_refine_guarded"]}}});
        assert!(user_protection_erase_capabilities(&good));
        for (key, value) in [("schema_version",json!(2)),("explicit_opt_in",json!(false)),
            ("mandatory_protection_reapplied",Value::Null),("parent_mask_immutable",json!(false)),
            ("same_request_target_add_forbidden",json!(false)),("save_idempotent",json!(false)),("ui_runtime_binding_validated",json!(false)),
            ("operations",json!(["quality_mask_refine"]))] {
            let mut bad = good.clone();bad["result"]["user_protection_erase"][key]=value;
            assert!(!user_protection_erase_capabilities(&bad),"{key}");
        }
        let mut bad = good;bad["result"]["operations"] = json!(["quality_mask_refine"]);
        assert!(!user_protection_erase_capabilities(&bad));
        assert!(!user_protection_erase_capabilities(&Value::Null));
    }
    #[test]
    fn user_protection_erase_preflight_rejects_changed_core_before_write() {
        use std::cell::Cell;
        let identity = |hash: &str| GuardedCoreIdentity { configured:"core".into(),
            canonical:PathBuf::from("core"),arguments:vec!["request".into()],sha256:hash.into() };
        let first = identity("first");let second = identity("second");let calls=Cell::new(0);
        let good=json!({"ok":true,"result":{"operations":["quality_mask_refine","quality_mask_refine_guarded"],
            "user_protection_erase":{"schema_version":1,"explicit_opt_in":true,"mandatory_protection_reapplied":true,
            "parent_mask_immutable":true,"same_request_target_add_forbidden":true,"save_idempotent":true,"ui_runtime_binding_validated":true,
            "operations":["quality_mask_refine","quality_mask_refine_guarded"]}}});
        let value=checked_user_erase_core(true,||Ok(first.clone()),||Ok(good.clone())).unwrap();
        assert_eq!(value,first);
        let failed=checked_user_erase_core(true,||{let n=calls.get();calls.set(n+1);Ok(if n==0 {first.clone()} else {second.clone()})},||Ok(good.clone()));
        assert!(failed.is_err());assert_eq!(calls.get(),2);
        let failed=checked_user_erase_core(true,||Ok(first.clone()),||Ok(json!({"ok":true,"result":{}})));
        assert!(failed.is_err());
        let failed=checked_user_erase_core(false,||Ok(first.clone()),||Ok(good.clone()));
        assert!(failed.is_err());
    }
    #[test]
    fn small_inspection_pins_only_both_complete_contracts_and_large_unchanged() {
        let mut forged = json!({"result":{"_ui_user_protection_erase_supported":true}});
        set_inspection_user_erase_support(&mut forged, false);
        assert_eq!(forged["result"]["_ui_user_protection_erase_supported"], false);
        let mut good = json!({"ok":true,"result":{"operations":["quality_mask_refine","quality_mask_refine_guarded"],
            "experimental_large_refinement_admission":{"operation":"quality_mask_refine_guarded",
            "source_pixels_threshold":8_000_000,"max_source_pixels":64_000_000,
            "windows_only_above_threshold":true,"mutex_scope":"same_windows_session_opt_in_callers_only",
            "resource_reservation":false,"process_tree_memory_limit":false},
            "user_protection_erase":{"schema_version":1,"explicit_opt_in":true,
            "mandatory_protection_reapplied":true,"parent_mask_immutable":true,
            "same_request_target_add_forbidden":true,"save_idempotent":true,"ui_runtime_binding_validated":true,
            "operations":["quality_mask_refine","quality_mask_refine_guarded"]}}});
        assert!(inspection_can_pin_refine_core(&good,Some(1)));
        assert!(inspection_can_pin_refine_core(&good,Some(8_000_000)));
        assert!(inspection_can_pin_refine_core(&good,Some(8_000_001)));
        assert!(!inspection_can_pin_refine_core(&good,Some(0)));
        assert!(!inspection_can_pin_refine_core(&good,Some(64_000_001)));
        good["result"].as_object_mut().unwrap().remove("user_protection_erase");
        assert!(!inspection_can_pin_refine_core(&good,Some(1)));
        assert!(inspection_can_pin_refine_core(&good,Some(8_000_001)));
        good["result"]["experimental_large_refinement_admission"]["resource_reservation"]=json!(true);
        assert!(!inspection_can_pin_refine_core(&good,Some(8_000_001)));
    }
    #[test]
    fn guarded_result_is_rejected_after_core_or_source_changes() {
        let ctx=egui::Context::default();
        let dir=std::env::temp_dir().join(format!("ns-core-identity-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path=dir.join("natural-shaping-core.exe");std::fs::write(&path,b"first").unwrap();
        for changed_core in [true,false] {
            let mut w=Workbench::default();w.project="p".into();w.loaded_project="p".into();
            w.settings.core_executable=path.to_string_lossy().into_owned();w.settings.core_arguments=vec!["request".into()];
            w.status=json!({"current_version":"v1","versions":[]});w.busy_label="quality_mask_refine_guarded".into();
            std::fs::write(&path,b"first").unwrap();let identity=guarded_core_identity(&w.settings).unwrap();
            if changed_core {std::fs::write(&path,b"second").unwrap();}
            let status=if changed_core {json!({"current_version":"v1","versions":[]})} else {json!({"current_version":"v2","versions":[]})};
            let (tx,rx)=mpsc::channel();w.pending=Some(rx);
            tx.send(Ok(Completed{response:json!({"result":{"mask":{"id":"must-not-land"}}}),status:Some(status),project:"p".into(),expected_version:"v1".into(),guarded_refine_core:Some(identity),..Default::default()})).unwrap();
            w.tick(&ctx);assert!(w.error && w.last_response.is_null());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn small_pinned_protection_erase_result_is_rejected_after_core_change() {
        let ctx=egui::Context::default();
        let dir=std::env::temp_dir().join(format!("ns-small-erase-core-{}",std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path=dir.join("natural-shaping-core.exe");std::fs::write(&path,b"first").unwrap();
        let mut w=Workbench::default();w.project="p".into();w.loaded_project="p".into();
        w.settings.core_executable=path.to_string_lossy().into_owned();w.settings.core_arguments=vec!["request".into()];
        w.status=json!({"current_version":"v1","versions":[]});w.busy_label="quality_mask_refine".into();
        let identity=guarded_core_identity(&w.settings).unwrap();std::fs::write(&path,b"second").unwrap();
        let (tx,rx)=mpsc::channel();w.pending=Some(rx);
        tx.send(Ok(Completed{response:json!({"result":{"mask":{"id":"must-not-land"}}}),
            status:Some(json!({"current_version":"v1","versions":[]})),project:"p".into(),
            expected_version:"v1".into(),guarded_refine_core:Some(identity),..Default::default()})).unwrap();
        w.tick(&ctx);assert!(w.error && w.last_response.is_null());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn guarded_identity_rejects_mutable_python_launcher() {
        let settings=Settings {core_executable:"python.exe".into(),core_arguments:vec!["-m".into(),"natural_shaping".into(),"request".into()],..Default::default()};
        assert!(guarded_core_identity(&settings).is_err());
    }
    #[test]
    #[ignore = "requires NS_GUARDED_FIXTURE and NS_TEST_PYTHON: isolated synthetic 9MP project"]
    fn large_inspection_with_mutable_launcher_stays_read_only() {
        let project=std::env::var("NS_GUARDED_FIXTURE").unwrap();
        let python=std::env::var("NS_TEST_PYTHON").unwrap();
        let manifest:Value=serde_json::from_slice(&std::fs::read(Path::new(&project).join("project.json")).unwrap()).unwrap();
        let mask=manifest["quality_masks"].as_array().unwrap().first().unwrap();
        let base=s(&manifest,"current_version");
        let settings=Settings {core_executable:python,core_arguments:vec!["-m".into(),"natural_shaping".into(),"request".into()],..Default::default()};
        let request=json!({"op":"quality_mask_inspect","project":project,"expected_version":base,"job_id":mask["job_id"],"mask_id":mask["id"],"rect":[0,0,256,256]});
        let done=run_task(&settings,&request,&Arc::new(AtomicBool::new(false)),base,"",None).unwrap();
        assert_eq!(done.guarded_refine_core,None);
        let ctx=egui::Context::default();let mut w=Workbench::default();w.project=project.clone();w.loaded_project=project;w.settings=settings;
        w.busy_label="quality_mask_inspect".into();let(tx,rx)=mpsc::channel();w.pending=Some(rx);tx.send(Ok(done)).unwrap();w.tick(&ctx);w.sync_quality();
        assert!(!w.error);assert_eq!(w.quality.inspect()["mask_refine"]["experimental_large_available"],false);
        w.settings.core_arguments.push("changed".into());w.sync_quality();
        assert_eq!(w.quality.inspect()["mask_refine"]["experimental_large_available"],false);
    }
    #[test]
    #[ignore = "requires NS_GUARDED_FIXTURE and NS_GUARDED_CORE: isolated synthetic 9MP project and frozen core"]
    fn large_inspection_binds_frozen_core_identity() {
        let project=std::env::var("NS_GUARDED_FIXTURE").unwrap();
        let core=std::env::var("NS_GUARDED_CORE").unwrap();
        let manifest:Value=serde_json::from_slice(&std::fs::read(Path::new(&project).join("project.json")).unwrap()).unwrap();
        let mask=manifest["quality_masks"].as_array().unwrap().first().unwrap();let base=s(&manifest,"current_version");
        let settings=Settings {core_executable:core,core_arguments:vec!["request".into()],..Default::default()};
        let started=std::time::Instant::now();let identity=guarded_core_identity(&settings).unwrap();
        eprintln!("frozen core SHA256 {} in {:?}",identity.sha256,started.elapsed());
        let request=json!({"op":"quality_mask_inspect","project":project,"expected_version":base,"job_id":mask["job_id"],"mask_id":mask["id"],"rect":[0,0,256,256]});
        let done=run_task(&settings,&request,&Arc::new(AtomicBool::new(false)),base,"",None).unwrap();
        assert_eq!(done.guarded_refine_core,Some(identity));
    }
    #[test]
    fn quality_locator_does_not_replace_other_module_textures() {
        let ctx = egui::Context::default();
        let mut w = Workbench::default();
        w.project = "p".into();
        w.loaded_project = "p".into();
        w.status = json!({"current_version":"v1","versions":[{"id":"v1","image":{"width":1,"height":1,"sha256":"hash1"}}]});
        w.preview_version = "v1".into();
        w.selected_version = "v1".into();
        let texture = ctx.load_texture(
            "unchanged-global",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[1, 2, 3, 255]),
            egui::TextureOptions::LINEAR,
        );
        let prior = texture.id();
        w.textures[1] = Some(texture);
        w.preview_paths[1] = "native.png".into();
        w.busy_label = "quality_source_preview".into();
        let (tx, rx) = mpsc::channel();
        w.pending = Some(rx);
        tx.send(Ok(Completed {
            response:json!({"result":{"path":"small.png","source_version":"v1","source_sha256":"hash1","native_size":[1,1],"preview_size":[1,1],"display_only":true,"color_policy":"embedded_icc_to_srgb"}}),
            status:Some(w.status.clone()), project:"p".into(), expected_version:"v1".into(),
            quality_previews:vec![("quality-source-locator".into(), PreviewPixels{slot:0,path:"small.png".into(),width:1,height:1,pixels:vec![1,2,3,255]})],
            ..Default::default()
        })).unwrap();
        w.tick(&ctx);
        assert_eq!(w.textures[1].as_ref().unwrap().id(), prior);
        assert_eq!(w.preview_paths[1], "native.png");
        assert_eq!(w.preview_version, "v1");
        assert!(!w.error);
    }
    #[test]
    fn connection_tick_rejects_old_plan_but_keeps_matching_result() {
        let ctx = egui::Context::default();
        let status = |plan: &str| json!({"schema_version":1,"plan_authority_complete":true,
            "project_id":"p1","project_path":"p","current_version":"v1",
            "versions":[{"id":"v1","parent_id":null,"image":{"sha256":"a".repeat(64),"width":1000,"height":800}}],
            "plans":[{"id":plan,"base_version":"v1","state":"confirmed"}],"treatments":[],"treatment_confirmations":[]});
        for (new_plan, accepted) in [("plan1", true), ("plan2", false)] {
            let mut w = Workbench::default();
            w.project = "p".into();
            w.loaded_project = "p".into();
            w.status = status("plan1");
            w.sync_execution();
            w.harmony.pending_connection_preview_fixture();
            w.busy_label = "connection_finish_preview".into();
            let (tx, rx) = mpsc::channel();
            w.pending = Some(rx);
            tx.send(Ok(Completed {response:json!({"result":{"inspection":{"id":"i","source_version":"v1","version_id":"staged"},"version":{"id":"candidate"}}}),
                status:Some(status(new_plan)),project:"p".into(),expected_version:"v1".into(),..Default::default()})).unwrap();
            w.tick(&ctx);
            let connection = &w.harmony.inspect()["connection_finish"];
            assert_eq!(s(connection, "preview_version") == "candidate", accepted);
            assert_eq!(s(connection, "input_version"), "staged");
        }
    }
    #[test]
    fn connection_callback_rejects_missing_or_changed_status() {
        for op in ["connection_finish_inspect", "connection_finish_preview"] {
            for status in [None, Some(json!({"current_version":"v2","versions":[]}))] {
                let ctx = egui::Context::default();
                let mut w = Workbench::default();
                w.project = "p".into();
                w.loaded_project = "p".into();
                w.busy_label = op.into();
                let (tx, rx) = mpsc::channel();
                w.pending = Some(rx);
                tx.send(Ok(Completed {response:json!({"result":{}}),status,project:"p".into(),expected_version:"v1".into(),..Default::default()})).unwrap();
                w.tick(&ctx);
                assert!(w.error && w.last_response.is_null());
            }
        }
    }
    #[test]
    fn connection_missing_status_stays_blocked_until_fresh_status() {
        let ctx = egui::Context::default();
        let status = json!({"schema_version":1,"plan_authority_complete":true,
            "project_id":"p1","project_path":"p","current_version":"v1",
            "versions":[{"id":"v1","parent_id":null,"image":{"sha256":"a".repeat(64),"width":1000,"height":800}}],
            "plans":[{"id":"plan1","base_version":"v1","state":"confirmed"}],"treatments":[],"treatment_confirmations":[]});
        let mut w = Workbench::default();
        w.project = "p".into();
        w.loaded_project = "p".into();
        w.status = status.clone();
        w.sync_execution();
        w.harmony.pending_connection_preview_fixture();
        w.busy_label = "connection_finish_preview".into();
        let (tx, rx) = mpsc::channel();
        w.pending = Some(rx);
        tx.send(Ok(Completed {response:json!({"result":{}}),status:None,project:"p".into(),expected_version:"v1".into(),..Default::default()})).unwrap();
        w.tick(&ctx);
        for _ in 0..2 {w.sync_execution();}
        let connection = &w.harmony.inspect()["connection_finish"];
        assert_eq!(connection["authority_ready"], false);
        assert_eq!(s(connection, "input_version"), "staged");

        // An old connection callback carrying the previous A status is not a refresh.
        let (tx, rx) = mpsc::channel();
        w.pending = Some(rx);
        w.busy_label = "connection_finish_preview".into();
        tx.send(Ok(Completed {response:json!({"result":{"inspection":{"id":"old","source_version":"v1","version_id":"staged"},"version":{"id":"old"}}}),status:Some(status.clone()),project:"p".into(),expected_version:"v1".into(),..Default::default()})).unwrap();
        w.tick(&ctx);
        w.sync_execution();
        let connection = &w.harmony.inspect()["connection_finish"];
        assert_eq!(connection["authority_ready"], false);
        assert_eq!(s(connection, "preview_version"), "");
        assert_eq!(s(connection, "input_version"), "staged");

        // A separate successful status request is a fresh validation.
        let (tx, rx) = mpsc::channel();
        w.pending = Some(rx);
        w.busy_label = "status".into();
        tx.send(Ok(Completed {response:json!({"result":status.clone()}),status:Some(status),project:"p".into(),..Default::default()})).unwrap();
        w.tick(&ctx);
        w.sync_execution();
        let connection = &w.harmony.inspect()["connection_finish"];
        assert_eq!(connection["authority_ready"], true);
        assert_eq!(s(connection, "input_version"), "staged");
        assert!(connection["inspection"].is_null());
    }
    #[test]
    fn connection_changed_source_installs_verified_new_status() {
        let ctx = egui::Context::default();
        let status = |base: &str| json!({"schema_version":1,"plan_authority_complete":true,
            "project_id":"p1","project_path":"p","current_version":base,
            "versions":[{"id":base,"parent_id":null,"image":{"sha256":"a".repeat(64),"width":1000,"height":800}}],
            "plans":[{"id":"plan","base_version":base,"state":"confirmed"}],"treatments":[],"treatment_confirmations":[]});
        let mut w = Workbench::default();
        w.project = "p".into();
        w.loaded_project = "p".into();
        w.status = status("v1");
        w.sync_execution();
        w.harmony.pending_connection_preview_fixture();
        w.busy_label = "connection_finish_preview".into();
        let (tx, rx) = mpsc::channel();
        w.pending = Some(rx);
        tx.send(Ok(Completed {response:json!({"result":{}}),status:Some(status("v2")),project:"p".into(),expected_version:"v1".into(),..Default::default()})).unwrap();
        w.tick(&ctx);
        assert_eq!(w.current(), "v2");
        assert!(!w.connection_authority_blocked);
        assert!(w.last_response.is_null());
        let connection = &w.harmony.inspect()["connection_finish"];
        assert_eq!(s(connection, "source_version"), "v2");
        assert_eq!(connection["authority_ready"], true);
        assert_eq!(s(connection, "input_version"), "");
    }
    #[test]
    fn connection_and_refresh_errors_keep_authority_blocked_across_frames() {
        let ctx = egui::Context::default();
        let status = json!({"schema_version":1,"plan_authority_complete":true,
            "project_id":"p1","project_path":"p","current_version":"v1",
            "versions":[{"id":"v1","parent_id":null,"image":{"sha256":"a".repeat(64),"width":1000,"height":800}}],
            "plans":[{"id":"plan","base_version":"v1","state":"confirmed"}],"treatments":[],"treatment_confirmations":[]});
        for op in ["connection_finish_inspect", "connection_finish_preview", "status", "open"] {
            let mut w = Workbench::default();
            w.project = "p".into();
            w.loaded_project = "p".into();
            w.status = status.clone();
            w.sync_execution();
            w.harmony.pending_connection_preview_fixture();
            w.busy_label = op.into();
            let (tx, rx) = mpsc::channel();
            w.pending = Some(rx);
            tx.send(Err("synthetic status failure".into())).unwrap();
            w.tick(&ctx);
            for _ in 0..2 {w.sync_execution();}
            let connection = &w.harmony.inspect()["connection_finish"];
            assert_eq!(connection["authority_ready"], false, "{op}");
            assert_eq!(s(connection, "input_version"), "staged", "{op}");
            assert!(connection["inspection"].is_null(), "{op}");
            let (tx, rx) = mpsc::channel();
            w.pending = Some(rx);
            w.busy_label = "status".into();
            tx.send(Ok(Completed {response:json!({"result":status.clone()}),status:Some(status.clone()),project:"p".into(),..Default::default()})).unwrap();
            w.tick(&ctx);
            w.sync_execution();
            let connection = &w.harmony.inspect()["connection_finish"];
            assert_eq!(connection["authority_ready"], true, "{op}");
            assert!(connection["inspection"].is_null(), "{op}");
        }
    }
    #[test]
    fn connection_refresh_success_without_status_keeps_authority_blocked() {
        let ctx = egui::Context::default();
        let status = json!({"schema_version":1,"plan_authority_complete":true,
            "project_id":"p1","project_path":"p","current_version":"v1",
            "versions":[{"id":"v1","parent_id":null,"image":{"sha256":"a".repeat(64),"width":1000,"height":800}}],
            "plans":[{"id":"plan","base_version":"v1","state":"confirmed"}],"treatments":[],"treatment_confirmations":[]});
        for op in ["status", "open"] {
                let mut w = Workbench::default();
                w.project = "p".into();
                w.loaded_project = "p".into();
                w.status = status.clone();
                w.sync_execution();
                w.harmony.pending_connection_preview_fixture();
                w.busy_label = op.into();
                let (tx, rx) = mpsc::channel();
                w.pending = Some(rx);
                tx.send(Ok(Completed {response:json!({"result":{}}),status:None,project:"p".into(),..Default::default()})).unwrap();
                w.tick(&ctx);
                for _ in 0..2 {w.sync_execution();}
                let connection = &w.harmony.inspect()["connection_finish"];
                assert_eq!(connection["authority_ready"], false, "{op}");
                assert!(connection["inspection"].is_null(), "{op}");
                assert_eq!(s(connection, "input_version"), "staged", "{op}");
                let (tx, rx) = mpsc::channel();
                w.pending = Some(rx);
                w.busy_label = "status".into();
                tx.send(Ok(Completed {response:json!({"result":status.clone()}),status:Some(status.clone()),project:"p".into(),..Default::default()})).unwrap();
                w.tick(&ctx);
                w.sync_execution();
                assert_eq!(w.harmony.inspect()["connection_finish"]["authority_ready"], true, "{op}");
        }
    }
    #[test]
    fn quality_locator_rejects_missing_or_changed_async_status() {
        for op in ["quality_source_preview", "quality_mask_inspect"] {
            for status in [None, Some(json!({"current_version":"v2","versions":[]}))] {
                let ctx = egui::Context::default();
                let mut w = Workbench::default();
                w.project = "p".into();
                w.loaded_project = "p".into();
                w.busy_label = op.into();
                let (tx, rx) = mpsc::channel();
                w.pending = Some(rx);
                tx.send(Ok(Completed {
                    response: json!({"result":{}}),
                    status,
                    project: "p".into(),
                    expected_version: "v1".into(),
                    ..Default::default()
                }))
                .unwrap();
                w.tick(&ctx);
                assert!(w.error && w.last_response.is_null());
            }
        }
    }
    #[test]
    fn quality_locator_binds_asset_bytes_path_and_dimensions() {
        let dir = std::env::temp_dir().join(format!("ns-locator-check-{}", std::process::id()));
        let assets = dir.join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let temp = assets.join("original.png");
        image::save_buffer(&temp, &[100, 40, 10, 255], 1, 1, image::ColorType::Rgba8).unwrap();
        let bytes = std::fs::read(&temp).unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let path = assets.join(format!("{hash}.png"));
        std::fs::write(&path, &bytes).unwrap();
        std::fs::remove_file(&temp).unwrap();
        let path_text = path.to_string_lossy();
        let project_text = dir.to_string_lossy();
        let mut metadata = json!({"preview_sha256":hash,"preview_size":[1,1]});
        assert!(load_quality_locator(&path_text, &metadata, &project_text).is_ok());
        metadata["preview_size"] = json!([2, 1]);
        assert!(load_quality_locator(&path_text, &metadata, &project_text).is_err());
        metadata["preview_size"] = json!([1, 1]);
        let unrelated = dir.join("unrelated.png");
        std::fs::write(&unrelated, &bytes).unwrap();
        assert!(
            load_quality_locator(&unrelated.to_string_lossy(), &metadata, &project_text).is_err()
        );
        std::fs::write(&path, b"changed bytes").unwrap();
        assert!(load_quality_locator(&path_text, &metadata, &project_text).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&unrelated).unwrap();
        std::fs::remove_dir(&assets).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
    #[test]
    fn oversize_native_texture_is_rejected_from_header_before_decoding() {
        // IHDR advertises 6144x8160; IDAT intentionally contains one pixel.
        // A size error proves we refused it before attempting invalid full decode.
        let bytes: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 24, 0, 0, 0, 31,
            224, 8, 6, 0, 0, 0, 168, 108, 174, 57, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 96,
            96, 96, 96, 0, 0, 0, 5, 0, 1, 165, 246, 69, 64, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
            96, 130,
        ];
        let path =
            std::env::temp_dir().join(format!("ns-oversize-header-{}.png", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let error = load_preview(&path.to_string_lossy(), 720, 0).err().unwrap();
        assert!(error.contains("3200"), "{error}");
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn menu_has_independent_stable_ids() {
        assert!(handles("naturalShaping.patch"));
        assert!(handles("naturalShaping.execute"));
        assert!(!handles("file.save"));
        let expected = [
            ("open", "home"), ("project", "project"), ("patch", "patch"),
            ("edgeReturn", "edge-return"), ("edgeWorkflow", "edge-workflow"),
            ("photoWorkflow", "photo-workflow"), ("review", "review"), ("delivery", "delivery"),
            ("models", "models"), ("quality", "quality"), ("retouch", "retouch"),
            ("geometry", "geometry"), ("treatment", "treatment"), ("execution", "execution"),
            ("harmony", "harmony"), ("assist", "assist"), ("settings", "settings"),
            ("results", "results"), ("tools", "tools"), ("oneClick", "one-click"),
        ];
        let ctx = egui::Context::default();
        let mut workbench = Workbench::default();
        assert_eq!(MENU_ITEMS.len(), expected.len());
        for (command, tab) in expected {
            let opened = workbench.invoke(&format!("naturalShaping.{command}"), json!({}), &ctx).unwrap();
            assert_eq!(opened["tab"], tab);
        }
        assert!(handles("naturalShaping.assist"));
        assert!(handles("naturalShaping.harmony"));
        assert!(handles("naturalShaping.quality"));
        assert!(handles("naturalShaping.execution"));
        assert_eq!(menu_path("one-click"), [MENU]);
        assert_eq!(menu_path("photo-workflow"), [MENU, "更多工具", "生成与回贴"]);
        assert_eq!(menu_path("review"), [MENU, "对照与导出"]);
        assert_eq!(menu_path("assist"), [MENU, "更多工具", "蒙版与局部精修"]);
        assert_eq!(menu_path("settings"), [MENU, "更多工具", "项目与设置"]);
    }
    #[test]
    fn native_execution_reference_request_uses_only_enabled_configured_profile() {
        let mut workbench = Workbench::default();
        let mut options = json!({"op":"execution_reference_options","treatment_id":"t"});
        assert!(
            workbench
                .bind_execution_reference_config(&mut options)
                .is_err()
        );
        workbench.settings.aesthetic_profile_enabled = true;
        let profile = std::env::temp_dir()
            .join("natural-shaping-reference-config")
            .join("profile.json");
        workbench.settings.aesthetic_profile_path = profile.to_string_lossy().into_owned();
        options["profile_path"] = json!("unexpected-profile.json");
        workbench
            .bind_execution_reference_config(&mut options)
            .expect("configured profile");
        assert_eq!(options["profile_path"], json!(profile));
        assert_eq!(options["profile_read_root"], json!(profile.parent()));
        let mut prepare = json!({"op":"execution_prepare","references":[{"id":"selected"}]});
        workbench
            .bind_execution_reference_config(&mut prepare)
            .expect("selected reference");
        assert_eq!(prepare["profile_path"], options["profile_path"]);
        assert_eq!(prepare["profile_read_root"], options["profile_read_root"]);
        workbench.settings.aesthetic_profile_enabled = false;
        let mut plain = json!({"op":"execution_prepare","references":[]});
        workbench
            .bind_execution_reference_config(&mut plain)
            .expect("no reference read needed");
        assert!(plain.get("profile_path").is_none());
    }
    #[test]
    fn region_assist_automation_requires_current_project_and_rejects_path_fields() {
        let root = std::env::temp_dir();
        let mut workbench = Workbench::default();
        workbench.settings.project_root = root.to_string_lossy().into_owned();
        workbench.project = root
            .join("ns-region-project")
            .to_string_lossy()
            .into_owned();
        for op in [
            "region_assist_prepare",
            "region_assist_import",
            "region_assist_refine",
            "region_assist_confirm",
        ] {
            let mut request = json!({"op":op,"project":workbench.project,"expected_version":"v1"});
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&root),
                        Some(&root)
                    )
                    .is_ok()
            );
            assert!(
                workbench
                    .authorize_automation("naturalShaping.execute", &request, Some(&root), None)
                    .is_err()
            );
            request["source_path"] = json!(root.join("unexpected.png"));
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&root),
                        Some(&root)
                    )
                    .is_err()
            );
            request
                .as_object_mut()
                .expect("request object")
                .remove("source_path");
            request["project"] = json!(root.join("ns-other-project"));
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&root),
                        Some(&root)
                    )
                    .is_err()
            );
        }
        let request = json!({"op":"region_assist_state","project":workbench.project});
        assert!(
            workbench
                .authorize_automation("naturalShaping.execute", &request, Some(&root), None)
                .is_ok()
        );
    }
    #[test]
    fn execution_reference_automation_reads_only_enabled_exact_profile_and_cannot_set_read_root() {
        let root = std::env::temp_dir();
        let mut workbench = Workbench::default();
        workbench.settings.project_root = root.to_string_lossy().into_owned();
        workbench.project = root
            .join("ns-reference-project")
            .to_string_lossy()
            .into_owned();
        workbench.settings.aesthetic_profile_path = root
            .join("ns-reference-profile.json")
            .to_string_lossy()
            .into_owned();
        for op in ["execution_reference_options", "execution_prepare"] {
            let mut request = json!({"op":op,"project":workbench.project,"expected_version":"v1","profile_path":workbench.settings.aesthetic_profile_path});
            workbench.settings.aesthetic_profile_enabled = false;
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&root),
                        Some(&root)
                    )
                    .is_err()
            );
            workbench.settings.aesthetic_profile_enabled = true;
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&root),
                        Some(&root)
                    )
                    .is_ok()
            );
            request["profile_read_root"] = json!(root);
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&root),
                        Some(&root)
                    )
                    .is_err()
            );
            request
                .as_object_mut()
                .expect("request object")
                .remove("profile_read_root");
            request["profile_path"] = json!(root.join("different-profile.json"));
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&root),
                        Some(&root)
                    )
                    .is_err()
            );
        }
    }
    #[test]
    fn config_uses_structured_arguments() {
        let s: Settings = serde_json::from_value(
            json!({"core_executable":"core.exe","core_arguments":["--json"],"compare_height":720}),
        )
        .expect("fixture");
        assert_eq!(s.core_arguments, vec!["--json"]);
        assert_eq!(s.compare_height, 720);
    }
    #[test]
    fn padded_crop_keeps_target_aspect() {
        let target = fit_target_size([0, 0, 700, 300], [20, 40, 60, 80], 768);
        assert_eq!(target, [768, 414]);
        assert!((i64::from(target[0]) * 420 - i64::from(target[1]) * 780).abs() <= 780);
    }
    #[test]
    fn capped_reader_flags_overflow() {
        let overflow = Arc::new(AtomicBool::new(false));
        let bytes =
            read_capped(&b"0123456789"[..], 4, Arc::clone(&overflow)).expect("memory input");
        assert!(overflow.load(Ordering::Relaxed));
        assert!(bytes.len() <= 4);
    }
    #[test]
    fn automation_rejects_executable_reconfiguration() {
        let w = Workbench::default();
        assert!(
            w.authorize_automation("naturalShaping.configure", &json!({}), None, None)
                .is_err()
        );
    }
    #[test]
    fn automation_rejects_escape_and_missing_capabilities() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        let project = temp.join("natural-shaping-scope-fixture");
        let request = json!({"op":"status","project":project});
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, None, None)
                .is_err()
        );
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), None)
                .is_ok()
        );
        assert!(require_within(&temp.join(".."), &temp).is_err());
        assert!(
            w.authorize_automation(
                "naturalShaping.execute",
                &json!({"op":"create","project":project,"source":temp.join("fixture.png")}),
                Some(&temp),
                None
            )
            .is_err()
        );
    }
    #[test]
    fn phase1_settings_gain_independent_model_root() {
        let settings: Settings =
            serde_json::from_value(json!({"core_executable":"core.exe","project_root":"projects"}))
                .expect("legacy settings");
        assert!(Path::new(&settings.model_root).ends_with("models"));
    }
    #[test]
    fn model_automation_rejects_configuration_and_foreign_tasks() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        w.settings.model_root = temp
            .join("natural-shaping-models")
            .to_string_lossy()
            .into_owned();
        w.project = temp
            .join("natural-shaping-current")
            .to_string_lossy()
            .into_owned();
        let request =
            json!({"op":"model_config_save","model_root":w.settings.model_root,"config":{}});
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
        let request = json!({"op":"generation_cancel","model_root":w.settings.model_root,"task_id":"not-loaded"});
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
        let request = json!({"op":"generation_status","model_root":temp.join("untrusted"),"project":w.project});
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
    }
    #[test]
    fn quality_automation_requires_project_scope_and_write_for_image_results() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        let project = temp.join("natural-shaping-quality-test");
        let result = w.authorize_automation(
            "naturalShaping.execute",
            &json!({"op":"quality_state","project":project}),
            Some(&temp),
            None,
        );
        assert!(result.is_ok(), "{result:?}");
        for op in [
            "region_mask",
            "plan_preview",
            "patch_preview",
            "quality_report",
            "issue_add",
            "issue_update",
            "issue_prepare",
            "preset_save",
            "preset_apply",
        ] {
            let request = json!({"op":op,"project":project});
            assert!(
                w.authorize_automation("naturalShaping.execute", &request, Some(&temp), None)
                    .is_err()
            );
            assert!(
                w.authorize_automation(
                    "naturalShaping.execute",
                    &request,
                    Some(&temp),
                    Some(&temp)
                )
                .is_ok()
            );
        }
        assert!(
            w.authorize_automation(
                "naturalShaping.execute",
                &json!({"op":"quality_state","project":temp.join("../outside")}),
                Some(&temp),
                Some(&temp)
            )
            .is_err()
        );
    }
    #[test]
    fn issue_updates_never_revert_display_to_old_issue_pixels() {
        let response =
            json!({"result":{"version":{"id":"old"},"issue":{"repaired_version":"new"}}});
        assert_eq!(
            displayed_response_version(
                &json!({"op":"issue_update","state":"resolved","repaired_version":"new"}),
                &response
            ),
            Some("new")
        );
        assert_eq!(
            displayed_response_version(
                &json!({"op":"issue_update","state":"dismissed"}),
                &response
            ),
            None
        );
        assert_eq!(
            displayed_response_version(&json!({"op":"issue_update","state":"open"}), &response),
            None
        );
        assert_eq!(
            displayed_response_version(
                &json!({"op":"quality_report"}),
                &json!({"result":{"report":{"version_id":"reviewed","reference_version":"parent"}}})
            ),
            Some("reviewed")
        );
    }
    #[test]
    fn prop_state_automation_is_read_only_and_scoped() {
        let root = std::env::temp_dir();
        let project = root.join("prop-state-read-only-fixture");
        let mut workbench = Workbench::default();
        workbench.settings.project_root = root.to_string_lossy().into_owned();
        let request = json!({"op":"prop_state","project":project,"expected_version":"v1","prop_id":"p1"});
        assert!(workbench.authorize_automation("naturalShaping.execute", &request, Some(&root), None).is_ok());
        let mut extra = request.clone();
        extra["path"] = json!("outside.png");
        assert!(workbench.authorize_automation("naturalShaping.execute", &extra, Some(&root), None).is_err());
        assert!(workbench.authorize_automation("naturalShaping.execute", &request, None, None).is_err());
    }
    #[test]
    fn finishing_and_inspection_automation_require_project_capabilities() {
        let temp = std::env::temp_dir();
        let project = temp.join("ns-finish-scope");
        let mut workbench = Workbench::default();
        workbench.settings.project_root = temp.to_string_lossy().into_owned();
        for op in [
            "retouch_defaults",
            "inspection_guide",
            "inspection_status",
            "geometry_defaults",
        ] {
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &json!({"op":op,"project":project}),
                        Some(&temp),
                        None
                    )
                    .is_ok()
            );
        }
        for op in [
            "retouch_preview",
            "retouch_heal",
            "geometry_preview",
            "inspection_prepare",
            "inspection_record",
        ] {
            let request = json!({"op":op,"project":project});
            assert!(
                workbench
                    .authorize_automation("naturalShaping.execute", &request, Some(&temp), None)
                    .is_err()
            );
            assert!(
                workbench
                    .authorize_automation(
                        "naturalShaping.execute",
                        &request,
                        Some(&temp),
                        Some(&temp)
                    )
                    .is_ok()
            );
        }
    }
    #[test]
    fn optional_aesthetic_profile_needs_exact_native_configuration_and_read_scope() {
        let temp = std::env::temp_dir();
        let profile = temp.join("ns-aesthetics").join("profile.json");
        let project = temp.join("ns-aesthetic-project");
        let mut workbench = Workbench::default();
        workbench.settings.project_root = temp.to_string_lossy().into_owned();
        workbench.settings.aesthetic_profile_path = profile.to_string_lossy().into_owned();
        let mut request =
            json!({"op":"inspection_prepare","project":project,"profile_path":profile});
        assert!(
            workbench
                .authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
        workbench.settings.aesthetic_profile_enabled = true;
        assert!(
            workbench
                .authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_ok()
        );
        request["profile_read_root"] = json!(temp);
        assert!(
            workbench
                .authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
        request
            .as_object_mut()
            .expect("object")
            .remove("profile_read_root");
        request["profile_path"] = json!(temp.join("other.json"));
        assert!(
            workbench
                .authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
    }
    #[test]
    fn geometry_automation_cannot_introduce_external_asset_paths() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        let mut request = json!({"op":"geometry_preview","project":temp.join("ns-geometry"),"expected_version":"v1","scope":"body","drags":[],"control_regions":[],"mask_id":"m1"});
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_ok()
        );
        request["image"] = json!(temp.join("external.png"));
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
        request.as_object_mut().unwrap().remove("image");
        request["profile_path"] = json!(temp.join("profile.json"));
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
    }
    #[test]
    fn focused_geometry_keeps_full_720_pixel_comparison_inside_visible_viewport() {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(1.25);
        let mut workbench = Workbench::default();
        workbench.visible = true;
        workbench.tab = "geometry".into();
        workbench.project = "fixture-project".into();
        workbench.loaded_project = "fixture-project".into();
        workbench.status = json!({"current_version":"v1","versions":[{"id":"v1","image":{"width":640,"height":800}},{"id":"v2","image":{"width":640,"height":800}}]});
        workbench
            .geometry
            .sync("fixture-project", "v1", [640, 800], None);
        let assets = [("geometry-before", 120), ("geometry-after", 150)]
            .into_iter()
            .map(|(role, value)| {
                (
                    role.into(),
                    PreviewPixels {
                        slot: 0,
                        path: format!("{role}.png"),
                        width: 8,
                        height: 10,
                        pixels: vec![value; 8 * 10 * 4],
                    },
                )
            })
            .collect();
        workbench.geometry.completed(
            "geometry_preview",
            &json!({"result":{"version":{"id":"v2"}}}),
            assets,
            &ctx,
        );
        for _ in 0..4 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(1400.0, 1000.0),
                    )),
                    ..Default::default()
                },
                |ui| workbench.show(ui.ctx(), None),
            );
            output.textures_delta.clear();
        }
        let inspected = workbench.geometry.inspect();
        let controls = &inspected["controls"];
        let rect = controls["comparison_rect"].as_array().unwrap();
        let clip = controls["comparison_clip_rect"].as_array().unwrap();
        let image = controls["comparison_image_rect"].as_array().unwrap();
        assert!(
            (rect[3].as_f64().unwrap() - rect[1].as_f64().unwrap())
                * f64::from(ctx.pixels_per_point())
                >= 719.0
        );
        assert!(image[1].as_f64().unwrap() >= clip[1].as_f64().unwrap());
        assert!(image[3].as_f64().unwrap() <= clip[3].as_f64().unwrap() - 32.0);
        assert_eq!(controls["comparison_fade_strength"], 0.0);
        assert!(!inspected["show_before"].as_bool().unwrap());
        assert!(controls.get("editor_button_rect").is_some());
        assert!(controls.get("adopt_button_rect").is_some());
    }
    #[test]
    fn treatment_automation_limits_fields_profiles_and_write_capabilities() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        for op in [
            "treatment_state",
            "treatment_prepare",
            "treatment_confirm",
            "treatment_compare",
            "treatment_record",
            "treatment_repair",
            "treatment_recheck",
            "render_stack_defaults",
            "render_stack_preview",
        ] {
            let mut request =
                json!({"op":op,"project":temp.join("ns-treatment"),"expected_version":"v1"});
            assert!(
                w.authorize_automation(
                    "naturalShaping.execute",
                    &request,
                    Some(&temp),
                    Some(&temp)
                )
                .is_ok(),
                "{op}"
            );
            assert_eq!(
                w.authorize_automation("naturalShaping.execute", &request, Some(&temp), None)
                    .is_ok(),
                matches!(op, "treatment_state" | "render_stack_defaults"),
                "{op}"
            );
            request["image"] = json!(temp.join("hidden.png"));
            assert!(
                w.authorize_automation(
                    "naturalShaping.execute",
                    &request,
                    Some(&temp),
                    Some(&temp)
                )
                .is_err(),
                "{op}"
            );
        }
        let mut request = json!({"op":"treatment_prepare","project":temp.join("ns-treatment"),"profile_path":temp.join("aesthetic.json")});
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
        w.settings.aesthetic_profile_enabled = true;
        w.settings.aesthetic_profile_path =
            temp.join("aesthetic.json").to_string_lossy().into_owned();
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_ok()
        );
        request["profile_read_root"] = json!(temp);
        assert!(
            w.authorize_automation("naturalShaping.execute", &request, Some(&temp), Some(&temp))
                .is_err()
        );
    }
    #[test]
    fn focused_treatment_plan_and_review_keep_complete_720_frame_and_clear_bottom() {
        for review in [false, true] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(1.25);
            let mut w = Workbench::default();
            w.visible = true;
            w.tab = "treatment".into();
            w.project = "fixture-project".into();
            w.loaded_project = "fixture-project".into();
            w.status = json!({"current_version":"v1","versions":[{"id":"v1","image":{"width":640,"height":1000}},{"id":"v2","image":{"width":640,"height":1000}},{"id":"v3","image":{"width":640,"height":1000}}]});
            w.treatment.sync("fixture-project", "v1", [640, 1000], None);
            let pixels = |role: &str| {
                vec![(
                    role.into(),
                    PreviewPixels {
                        slot: 0,
                        path: format!("{role}.png"),
                        width: 64,
                        height: 100,
                        pixels: vec![150; 64 * 100 * 4],
                    },
                )]
            };
            w.treatment.completed("treatment_prepare",&json!({"result":{"treatment":{"id":"t1","source_version":"v1","native_size":[640,1000],"style":"highp","objectives":[{"id":"o1","kind":"face","label":"完整脸型与妆容","target":"整体轮廓更精致且保留眼唇妆容","acceptance":"完整头颈连接自然，不压缩表情","rect":[100,100,300,400],"linked":[],"protect":[]}],"guides":[],"confirmed":false}}}),pixels("plan-t1-annotation"),&ctx);
            if review {
                w.treatment.completed("treatment_compare",&json!({"result":{"comparison":{"id":"c1","version_ids":["v2","v3"],"candidates":[{"version_id":"v2","label":"A"},{"version_id":"v3","label":"B"}],"evidence":[{"id":"e1","version_id":"v2","view":"whole","comparison":"baseline","objective_id":null}]}}}),pixels("review-c1-e1-after"),&ctx);
            }
            for _ in 0..4 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(1400.0, 1000.0),
                        )),
                        ..Default::default()
                    },
                    |ui| w.show(ui.ctx(), None),
                );
                out.textures_delta.clear();
            }
            let inspected = w.treatment.inspect();
            let controls = &inspected["controls"];
            let r = controls["comparison_rect"].as_array().unwrap();
            let image = controls["comparison_image_rect"].as_array().unwrap();
            let clip = controls["comparison_clip_rect"].as_array().unwrap();
            assert!(
                (r[3].as_f64().unwrap() - r[1].as_f64().unwrap())
                    * f64::from(ctx.pixels_per_point())
                    >= 719.0,
                "review={review}"
            );
            assert!(
                image[1].as_f64().unwrap() >= clip[1].as_f64().unwrap(),
                "review={review}"
            );
            assert!(
                image[3].as_f64().unwrap() <= clip[3].as_f64().unwrap() - 32.0,
                "review={review}: image={image:?}, clip={clip:?}"
            );
            assert_eq!(controls["comparison_fade_strength"], 0.0);
            assert_eq!(inspected["show_before"], false);
            assert!(
                controls
                    .get(if review {
                        "compare_toggle_button_rect"
                    } else {
                        "confirm_button_rect"
                    })
                    .is_some()
            );
            if review {
                w.treatment.completed(
                    "treatment_repair",
                    &json!({"result":{"repair":{"id":"r1"}}}),
                    pixels("repair-plan"),
                    &ctx,
                );
                let pointer = egui::pos2(500.0, 400.0);
                for frame in 0..30 {
                    let events = if frame == 1 {
                        vec![
                            egui::Event::PointerMoved(pointer),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: vec2(0.0, -800.0),
                                phase: egui::TouchPhase::Move,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ]
                    } else {
                        vec![]
                    };
                    let mut out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                vec2(1400.0, 1000.0),
                            )),
                            time: Some(1.0 + f64::from(frame) / 60.0),
                            events,
                            ..Default::default()
                        },
                        |ui| w.show(ui.ctx(), None),
                    );
                    out.textures_delta.clear();
                }
                let scrolled = w.treatment.inspect();
                assert!(
                    scrolled["controls"]["comparison_image_rect"][1]
                        .as_f64()
                        .unwrap()
                        < scrolled["controls"]["comparison_clip_rect"][1]
                            .as_f64()
                            .unwrap(),
                    "actual wheel must move the old comparison out of view: {}",
                    scrolled["controls"]
                );
                w.treatment.completed("treatment_recheck",&json!({"result":{"comparison":{"id":"c2","version_ids":["v3"],"candidates":[{"version_id":"v3","label":"修复"}],"evidence":[{"id":"e2","version_id":"v3","view":"whole","comparison":"baseline","objective_id":null}]}}}),pixels("review-c2-e2-after"),&ctx);
                for _ in 0..4 {
                    let mut out = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                vec2(1400.0, 1000.0),
                            )),
                            ..Default::default()
                        },
                        |ui| w.show(ui.ctx(), None),
                    );
                    out.textures_delta.clear();
                }
                let reset = w.treatment.inspect();
                let controls = &reset["controls"];
                let r = &controls["comparison_rect"];
                let image = &controls["comparison_image_rect"];
                let clip = &controls["comparison_clip_rect"];
                assert!(
                    image[1].as_f64().unwrap() >= clip[1].as_f64().unwrap(),
                    "new comparison must reset the actual outer scroll"
                );
                assert!(image[3].as_f64().unwrap() <= clip[3].as_f64().unwrap() - 32.0);
                assert!(
                    (r[3].as_f64().unwrap() - r[1].as_f64().unwrap())
                        * f64::from(ctx.pixels_per_point())
                        >= 719.0
                );
                assert_eq!(controls["comparison_fade_strength"], 0.0);
                assert_eq!(reset["show_before"], false);
            }
        }
    }
    #[test]
    fn execution_and_visual_automation_keep_strict_project_write_boundaries() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        let project = temp.join("ns-phase7-project");
        w.project = project.to_string_lossy().into_owned();
        for op in [
            "execution_recipes",
            "execution_prepare",
            "execution_preview",
            "execution_submit",
            "execution_stage",
            "execution_state",
            "visual_review_prepare",
            "visual_review_claim",
            "visual_review_complete",
            "visual_review_state",
            "visual_review_cancel",
            "visual_review_reopen",
        ] {
            let mut q = json!({"op":op,"project":project,"expected_version":"v1"});
            if op == "execution_submit" {
                w.settings.model_root =
                    temp.join("ns-phase7-models").to_string_lossy().into_owned();
                q["model_root"] = json!(w.settings.model_root);
            }
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_ok(),
                "{op}"
            );
            assert_eq!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), None)
                    .is_ok(),
                matches!(
                    op,
                    "execution_recipes" | "execution_state" | "visual_review_state"
                ),
                "{op}"
            );
            q["image"] = json!(temp.join("not-a-task-asset.png"));
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_err(),
                "{op}"
            );
        }
        let q = json!({"op":"execution_state","project":temp.join("different-project")});
        assert!(
            w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                .is_err()
        );
    }
    #[test]
    fn execution_submit_requires_exact_configured_model_scope() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        w.project = temp
            .join("ns-phase7-project")
            .to_string_lossy()
            .into_owned();
        w.settings.model_root = temp.join("ns-phase7-models").to_string_lossy().into_owned();
        let mut q = json!({"op":"execution_submit","project":w.project,"model_root":w.settings.model_root,"provider_ids":["cloud"]});
        assert!(
            w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                .is_ok()
        );
        assert!(
            w.authorize_automation(
                "naturalShaping.execute",
                &q,
                Some(Path::new(&w.project)),
                Some(&temp)
            )
            .is_err()
        );
        q["model_root"] = json!(temp.join("other-models"));
        assert!(
            w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                .is_err()
        );
        q["model_root"] = json!(w.settings.model_root);
        q["profile_path"] = json!(temp.join("private.json"));
        assert!(
            w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                .is_err()
        );
    }
    #[test]
    fn saved_personal_library_root_is_opt_in_and_environment_takes_precedence() {
        use std::ffi::OsString;
        assert_eq!(presets_root_at_start("", None), None);
        assert_eq!(presets_root_at_start("saved", None), Some(OsString::from("saved")));
        assert_eq!(presets_root_at_start("saved", Some(OsString::from("environment"))), Some(OsString::from("environment")));
        // An explicitly empty environment override must fail later, rather
        // than silently selecting the saved or default library.
        let empty = presets_root_at_start("saved", Some(OsString::new()));
        let mut request = json!({"op":"tone_preset_list", "library_root":"old"});
        assert!(bind_explicit_personal_presets_root(&mut request, empty.as_deref()).is_err());
        assert_eq!(request["library_root"], "old");
        let legacy: Settings = serde_json::from_value(json!({})).unwrap();
        assert!(legacy.shared_presets_dir.is_empty());
        let encoded = serde_json::to_value(Settings { shared_presets_dir: "chosen".into(), ..Settings::default() }).unwrap();
        assert_eq!(encoded["shared_presets_dir"], "chosen");
    }
    #[test]
    fn saved_personal_library_root_keeps_version_settings_independent() {
        let root = std::env::temp_dir().join(format!("natural-shaping-library-settings-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let shared = root.join("shared");
        std::fs::create_dir_all(&shared).unwrap();
        let mut first = Workbench::default();
        first.settings_file = root.join("version-a").join("settings.json");
        first.settings.core_executable = "version-a-core".into();
        first.settings.photocraft_cli = "version-a-cli".into();
        first.settings.shared_presets_dir = shared.to_string_lossy().into_owned();
        first.save_settings().unwrap();
        let mut second = Workbench::default();
        second.settings_file = root.join("version-b").join("settings.json");
        second.settings.core_executable = "version-b-core".into();
        second.settings.photocraft_cli = "version-b-cli".into();
        second.settings.shared_presets_dir = shared.to_string_lossy().into_owned();
        second.save_settings().unwrap();
        let a: Settings = serde_json::from_slice(&std::fs::read(&first.settings_file).unwrap()).unwrap();
        let b: Settings = serde_json::from_slice(&std::fs::read(&second.settings_file).unwrap()).unwrap();
        assert_eq!(a.core_executable, "version-a-core");
        assert_eq!(b.core_executable, "version-b-core");
        assert_eq!(a.photocraft_cli, "version-a-cli");
        assert_eq!(b.photocraft_cli, "version-b-cli");
        let mut a_req = json!({"op":"tone_preset_list", "library_root":root.join("version-a/private")});
        let mut b_req = json!({"op":"tone_preset_list", "library_root":root.join("version-b/private")});
        let a_root = presets_root_at_start(&a.shared_presets_dir, None);
        let b_root = presets_root_at_start(&b.shared_presets_dir, None);
        bind_explicit_personal_presets_root(&mut a_req, a_root.as_deref()).unwrap();
        bind_explicit_personal_presets_root(&mut b_req, b_root.as_deref()).unwrap();
        assert_eq!(a_req["library_root"], b_req["library_root"]);
    }
    #[test]
    fn personal_presets_root_override_is_explicit_and_shared() {
        let root = std::env::temp_dir().join(format!("natural-shaping-library-root-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("workspace temp directory");
        let canonical = std::fs::canonicalize(&root).expect("absolute existing root");
        for op in ["personal_preset_list", "personal_preset_save", "personal_preset_apply",
            "tone_preset_list", "tone_preset_save", "tone_preset_update", "tone_preset_delete",
            "workflow_preset_list", "workflow_preset_save", "workflow_preset_load", "workflow_preset_favorite_set", "workflow_preset_favorite_load", "workflow_preset_favorite_save", "workflow_preset_favorite_delete"] {
            let mut a = json!({"op":op,"project":"version-a-project","library_root":"legacy-a"});
            let mut b = json!({"op":op,"project":"version-b-project","library_root":"legacy-b"});
            let legacy = a.clone();
            let legacy_b = b.clone();
            bind_explicit_personal_presets_root(&mut a, None).expect("legacy path");
            bind_explicit_personal_presets_root(&mut b, None).expect("legacy path");
            assert_eq!(a, legacy);
            assert_eq!(b, legacy_b);
            assert_ne!(a["library_root"], b["library_root"]);
            bind_explicit_personal_presets_root(&mut a, Some(root.as_os_str())).expect("shared root");
            bind_explicit_personal_presets_root(&mut b, Some(root.as_os_str())).expect("shared root");
            assert_eq!(a["library_root"], json!(canonical.to_str().unwrap()));
            assert_eq!(a["library_root"], b["library_root"]);
            assert_eq!(a["project"], "version-a-project");
            assert_eq!(b["project"], "version-b-project");
            let request = json!({"request":{"op":op,"project":root,"library_root":canonical}});
            let mut workbench = Workbench::default();
            workbench.settings.project_root = root.to_string_lossy().into_owned();
            let err = workbench.authorize_automation(
                "naturalShaping.execute", &request, Some(&root), Some(&root)
            ).expect_err("personal operation must not enter automation allowlist");
            assert!(err.contains("未在允许列表"), "unexpected rejection for {op}: {err}");
            let mut bad = legacy.clone();
            assert!(bind_explicit_personal_presets_root(&mut bad, Some(std::ffi::OsStr::new(""))).is_err());
            assert_eq!(bad, legacy);
            assert!(bind_explicit_personal_presets_root(&mut bad, Some(std::ffi::OsStr::new("relative/library"))).is_err());
            assert_eq!(bad, legacy);
            assert!(bind_explicit_personal_presets_root(&mut bad, Some(root.join("missing").as_os_str())).is_err());
            assert_eq!(bad, legacy);
        }
        let mut unrelated = json!({"op":"retouch_preview","library_root":"untouched"});
        bind_explicit_personal_presets_root(&mut unrelated, Some(std::ffi::OsStr::new(""))).unwrap();
        assert_eq!(unrelated["library_root"], "untouched");
        let file = root.join("not-a-directory");
        std::fs::write(&file, b"unchanged").unwrap();
        let mut bad_file = json!({"op":"tone_preset_list","library_root":"legacy"});
        assert!(bind_explicit_personal_presets_root(&mut bad_file, Some(file.as_os_str())).is_err());
        assert_eq!(bad_file["library_root"], "legacy");
        assert_eq!(std::fs::read(&file).unwrap(), b"unchanged");
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(root).expect("only the empty test directory");
    }
    /// Explicit opt-in integration test: a real frozen core and fresh synthetic
    /// directory must be supplied by the test caller; it never uses user data.
    #[test]
    #[ignore = "requires a frozen core and fresh synthetic roots"]
    fn personal_shared_root_two_workbenches_with_frozen_core() {
        let root = std::path::PathBuf::from(std::env::var_os("NS_SHARED_TEST_ROOT").expect("NS_SHARED_TEST_ROOT"));
        let shared = root.join("shared");
        let config_a = root.join("config-a");
        let config_b = root.join("config-b");
        let project_a = root.join("project-a");
        let project_b = root.join("project-b");
        for p in [&shared, &config_a, &config_b, &project_a, &project_b] { std::fs::create_dir(p).unwrap(); }
        let setting_a = config_a.join("natural-shaping-settings.json");
        let setting_b = config_b.join("natural-shaping-settings.json");
        std::fs::write(&setting_a, b"synthetic version A settings").unwrap();
        std::fs::write(&setting_b, b"synthetic version B settings").unwrap();
        assert_eq!(std::fs::canonicalize(std::env::var_os("NATURAL_SHAPING_PRESETS_DIR").expect("shared root")).unwrap(), std::fs::canonicalize(&shared).unwrap());
        let core = std::env::var("NS_SHARED_TEST_CORE").expect("NS_SHARED_TEST_CORE");
        let ctx = egui::Context::default();
        let make = |project: &Path, setting: &Path| {
            let mut w = Workbench::default();
            w.settings_file = setting.to_path_buf();
            w.settings.core_executable = core.clone();
            w.settings.core_arguments = vec!["request".into()];
            w.project = project.to_string_lossy().into_owned();
            w.loaded_project = w.project.clone();
            w.status = json!({"current_version":"v1","versions":[{"id":"v1","image":{"width":16,"height":12}}]});
            w.selected_version = "v1".into();
            w.fast.sync(&w.project, "v1", [16,12]);
            w
        };
        let complete = |w: &mut Workbench| {
            for _ in 0..1200 {
                w.tick(&ctx);
                if w.pending.is_none() { return; }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            panic!("frozen core did not complete within test budget");
        };
        let mut a = make(&project_a, &setting_a);
        a.start(json!({"op":"tone_preset_save","project":project_a,"expected_version":"v1",
            "library_root":config_a.join("personal-presets"),"id":"synth","label":"合成设置",
            "subject_kind":"portrait","parameters":{"exposure":0.25}}), &ctx).unwrap();
        complete(&mut a);
        assert!(!a.error, "save failed: {}", a.message);
        assert!(shared.join("tone-presets.json").is_file());
        let mut b = make(&project_b, &setting_b);
        b.start(json!({"op":"tone_preset_list","project":project_b,"expected_version":"v1",
            "library_root":config_b.join("personal-presets"),"subject_kind":"portrait"}), &ctx).unwrap();
        complete(&mut b);
        assert!(!b.error, "load failed: {}", b.message);
        assert_eq!(b.fast.inspect()["message"], "已读取 1 个光色预设。");
        assert!(!config_a.join("personal-presets").exists());
        assert!(!config_b.join("personal-presets").exists());
        assert_eq!(std::fs::read(setting_a).unwrap(), b"synthetic version A settings");
        assert_eq!(std::fs::read(setting_b).unwrap(), b"synthetic version B settings");
    }
    #[test]
    fn personal_library_result_is_not_exposed_as_last_response() {
        let sensitive = json!({"result":{"preset":{"label":"private-label", "recipe":{"prompt":"private-text"}}}});
        for op in ["personal_preset_list", "personal_preset_save", "personal_preset_apply", "tone_preset_list", "tone_preset_save", "tone_preset_update", "tone_preset_delete", "workflow_preset_list", "workflow_preset_save", "workflow_preset_load", "workflow_preset_favorite_set", "workflow_preset_favorite_load", "workflow_preset_favorite_save", "workflow_preset_favorite_delete", "lighting_template_list", "lighting_template_save", "lighting_template_load"] {
            assert!(public_completed_response(op, &sensitive).is_null(), "{op}");
        }
        assert_eq!(public_completed_response("status", &sensitive), sensitive);
    }
    #[test]
    fn tone_preset_management_tick_keeps_photo_preview_on_success_and_error() {
        let ctx = egui::Context::default();
        for op in ["tone_preset_update", "tone_preset_delete"] {
            for success in [true, false] {
                let mut w = Workbench::default();
                w.project = "project".into();
                w.loaded_project = "project".into();
                w.status = json!({"current_version":"v1","versions":[{"id":"v1","image":{"width":4,"height":4}}]});
                w.selected_version = "v1".into();
                w.preview_version = "v1".into();
                w.preview_paths[0] = "existing.png".into();
                w.textures[0] = Some(ctx.load_texture("existing", egui::ColorImage::from_rgba_unmultiplied([1,1], &[1,2,3,255]), egui::TextureOptions::LINEAR));
                w.fast.sync("project", "v1", [4,4]);
                let fast_info = w.fast.inspect();
                let fast_response = json!({"result":{"status":"ready","session_id":fast_info["session_id"],"revision":fast_info["revision"],"current_revision":fast_info["revision"],"source_version":"v1","displayable":true,"preview_path":"fast.png","size":[2,2]}});
                w.fast.completed("fast_preview", &fast_response, vec![("fast-preview".into(), PreviewPixels{slot:0,path:"fast.png".into(),width:2,height:2,pixels:vec![255;16]})], &ctx);
                assert_eq!(w.fast.inspect()["displayable"], true);
                w.busy_label = op.into();
                let (tx,rx) = std::sync::mpsc::channel();
                if success {
                    tx.send(Ok(Completed{project:"project".into(),response:json!({"result":{"preset":{"id":"p","subject_kind":"portrait"},"deleted_id":"p","subject_kind":"portrait"}}),..Default::default()})).unwrap();
                } else {
                    tx.send(Err("模拟预设冲突".into())).unwrap();
                }
                w.pending=Some(rx);
                w.tick(&ctx);
                assert_eq!(w.preview_version, "v1", "{op}/{success}");
                assert_eq!(w.selected_version, "v1");
                assert_eq!(w.preview_paths[0], "existing.png");
                assert!(w.textures[0].is_some());
                assert_eq!(w.fast.inspect()["displayable"], true);
                assert!(w.last_response.is_null());
                assert_eq!(w.error, !success);
            }
        }
    }
    #[test]
    fn guided_source_requires_current_project_version_path_and_dimensions() {
        let ctx=egui::Context::default();
        for scenario in ["valid","project","selection","preview","path","dimensions","oversize"] {
            let mut w=Workbench::default();w.project="project".into();w.loaded_project="project".into();
            w.status=json!({"current_version":"v1","versions":[{"id":"v1","image_path":"current.png","image":{"width":4,"height":4}}]});
            w.selected_version="v1".into();w.preview_version="v1".into();w.preview_paths[1]="current.png".into();
            w.textures[1]=Some(ctx.load_texture(format!("guided-{scenario}"),egui::ColorImage::filled([4,4],egui::Color32::WHITE),egui::TextureOptions::LINEAR));
            match scenario {
                "project"=>w.loaded_project="old".into(), "selection"=>w.selected_version="old".into(),
                "preview"=>w.preview_version="old".into(), "path"=>w.preview_paths[1]="old.png".into(),
                "dimensions"=>w.status["versions"][0]["image"]["width"]=json!(3),
                "oversize"=>{w.status["versions"][0]["image"]["width"]=json!(8000);w.status["versions"][0]["image"]["height"]=json!(5000);}, _=>{}
            }
            let mut output=ctx.run_ui(egui::RawInput::default(),|ui|w.harmony_ui(ui,&ctx));output.textures_delta.clear();
            assert_eq!(w.harmony.test_guided_source_available(),scenario=="valid","{scenario}");
        }
    }
    #[test]
    fn lighting_template_library_tick_preserves_photo_and_other_panels() {
        let ctx=egui::Context::default();
        for op in ["lighting_template_list","lighting_template_save","lighting_template_load"] {
            for success in [true,false] {
                let mut w=Workbench::default();w.project="project".into();w.loaded_project="project".into();
                w.status=json!({"current_version":"v1","versions":[{"id":"v1","image":{"width":128,"height":96}}]});
                w.selected_version="v1".into();w.preview_version="v1".into();w.preview_paths[0]="existing.png".into();
                w.textures[0]=Some(ctx.load_texture("existing-light",egui::ColorImage::from_rgba_unmultiplied([1,1],&[1,2,3,255]),egui::TextureOptions::LINEAR));
                w.fast.sync("project","v1",[128,96]);let fast_before=w.fast.inspect();
                w.harmony.test_lighting_template_pending("project","v1","s");w.busy_label=op.into();
                let (tx,rx)=std::sync::mpsc::channel();
                if success {tx.send(Ok(Completed{project:"project".into(),expected_version:"v1".into(),status:Some(w.status.clone()),response:json!({"result":{"subject_kind":"portrait","presets":[],"preset":{"id":"s","subject_kind":"portrait","template":{"global_parameters":{"exposure":0.5},"zones":[]}}}}),..Default::default()})).unwrap();}
                else {tx.send(Err("private-library-path private-label".into())).unwrap();}
                w.pending=Some(rx);w.tick(&ctx);
                assert_eq!(w.preview_version,"v1","{op}/{success}");assert_eq!(w.selected_version,"v1");assert_eq!(w.preview_paths[0],"existing.png");assert!(w.textures[0].is_some());
                assert_eq!(w.fast.inspect(),fast_before,"{op}/{success}");assert!(w.last_response.is_null());assert_eq!(w.error,!success);assert!(!w.message.contains("private-"));
                assert_eq!(w.harmony.inspect()["global_parameters"]["exposure"],json!(0.0));
            }
        }
    }
    #[test]
    fn lighting_template_load_tick_rejects_unverified_project_or_current_version() {
        let ctx=egui::Context::default();
        for (project,expected,actual) in [("project","v1",Some("v2")),("project","v1",None),("project","",Some("v1")),("other","v1",Some("v1"))] {
            let mut w=Workbench::default();w.project="project".into();w.loaded_project="project".into();w.status=json!({"current_version":"v1"});w.selected_version="v1".into();w.preview_version="v1".into();
            w.harmony.test_lighting_template_pending("project","v1","s");let before=w.harmony.inspect()["global_parameters"].clone();w.busy_label="lighting_template_load".into();
            let status=actual.map(|v|json!({"current_version":v}));let (tx,rx)=std::sync::mpsc::channel();
            tx.send(Ok(Completed{project:project.into(),expected_version:expected.into(),status,response:json!({"result":{"preset":{"id":"s","subject_kind":"portrait","template":{"global_parameters":{"exposure":0.8},"zones":[]}}}}),..Default::default()})).unwrap();
            w.pending=Some(rx);w.tick(&ctx);assert!(w.error);assert_eq!(w.harmony.inspect()["global_parameters"],before);assert_eq!(w.preview_version,"v1");assert!(w.last_response.is_null());
        }
    }
    #[test]
    fn selected_lighting_template_authorized_workbench_tick_and_frame_invalidation() {
        let ctx=egui::Context::default();let root=std::env::current_dir().unwrap();let project=root.to_string_lossy().to_string();
        let mut w=Workbench::default();w.settings.project_root=project.clone();w.project=project.clone();w.loaded_project=project.clone();
        w.status=json!({"project_path":project,"project_id":"project-A","current_version":"v1","versions":[{"id":"v1","image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]});w.selected_version="v1".into();
        w.harmony.sync(&project,"v1",[128,96]);
        let global=json!({"warmth":-0.55});
        let source=json!([{"id":"face","role":"face","rect":[10,12,30,40],"mask_id":"current-mask","parameters":{"shadows":0.0}}]).to_string();
        w.harmony.test_copy_seed(&source,global.clone(),"","portrait");
        let inspect=|| "naturalShaping.inspect";
        assert!(w.authorize_automation(inspect(),&Value::Null,None,None).is_err());
        assert!(w.authorize_automation(inspect(),&Value::Null,Some(&root),None).is_ok());
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null());
        let mut response:Value=serde_json::from_str(include_str!("../tests/fixtures/lighting-template-real-core-load.json")).unwrap();
        response["result"]["preset"]["id"]=json!("private-template-id");response["result"]["preset"]["label"]=json!("private-template-label");
        w.harmony.test_lighting_template_pending(&project,"v1","private-template-id");w.busy_label="lighting_template_load".into();
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response:response.clone(),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        let out=w.invoke(inspect(),Value::Null,&ctx).unwrap();let selected=&out["selected_lighting_template"];
        assert_eq!(selected["zones"][0]["parameters"]["shadows"],0.2);assert_eq!(selected["global_included"],false);assert!(selected["global_parameters"].is_null());
        assert!(selected["zones"][0].get("rect").is_none());assert!(selected["zones"][0].get("id").is_none());
        assert!(!out.to_string().contains("private-template-label"));assert!(!out.to_string().contains("private-template-id"));assert!(!selected.to_string().contains("current-mask"));
        let original_status=w.status.clone();let mut replacement=original_status.clone();replacement["project_id"]=json!("project-B");
        for status in [replacement,original_status] {
            w.busy_label="status".into();let(tx,rx)=std::sync::mpsc::channel();
            tx.send(Ok(Completed{project:project.clone(),status:Some(status),response:json!({"result":{}}),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        }
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null(),"consecutive host ticks with no show or inspect must invalidate A-B-A");
        w.harmony.test_lighting_template_pending(&project,"v1","private-template-id");w.busy_label="lighting_template_load".into();
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response:response.clone(),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        assert!(!w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null());
        let current=json!([{"id":"face","role":"face","rect":[1,2,30,40],"mask_id":"other-current-mask","parameters":{"shadows":0.2},"feather":48.0,"shape":"ellipse","color_preservation":0.9}]).to_string();
        w.harmony.test_copy_seed(&current,global.clone(),"","portrait");w.visible=false;w.show(&ctx,None);
        assert!(!w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null(),"current-photo region change preserves generic starting point");
        w.status["project_id"]=json!("project-B");w.show(&ctx,None);w.status["project_id"]=json!("project-A");w.show(&ctx,None);
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null(),"same path/version with different project identity cannot revive");
        w.harmony.test_lighting_template_pending(&project,"v1","private-template-id");w.busy_label="lighting_template_load".into();
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response:response.clone(),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        assert!(!w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null());
        w.status["versions"][0]["image"]["sha256"]=json!("b".repeat(64));w.show(&ctx,None);w.status["versions"][0]["image"]["sha256"]=json!("a".repeat(64));w.show(&ctx,None);
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null(),"same path/version with changed source pixels cannot revive");
        w.harmony.test_lighting_template_pending(&project,"v1","private-template-id");w.busy_label="lighting_template_load".into();
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response:response.clone(),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        assert!(!w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null());
        let modified=current.replace("0.2","0.4");w.harmony.test_copy_seed(&modified,global.clone(),"","portrait");w.show(&ctx,None);
        w.harmony.test_copy_seed(&current,global,"","portrait");
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null(),"parameter A-B-A without inspect cannot revive");
        let before=w.harmony.inspect()["zones_json"].clone();
        w.harmony.test_lighting_template_pending(&project,"v1","private-template-id");w.busy_label="lighting_template_load".into();
        let mut foreign=w.status.clone();foreign["project_id"]=json!("project-B");response["result"]["preset"]["template"]["zones"][0]["parameters"]["shadows"]=json!(0.8);
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(foreign),response,..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        assert_eq!(w.harmony.inspect()["zones_json"],before,"incoming status from replacement project must not apply");
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null());
        w.clear_project_state();assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_lighting_template"].is_null());
    }
    #[test]
    fn direct_favorite_save_tick_preserves_drafts_and_reports_completed_write_after_project_switch() {
        let ctx=egui::Context::default();
        let preset=json!({"id":"private-id","label":"private-label","subject_kind":"portrait","created_at":"now","recipe":{"mode":"natural","scope":"local","prompt":"局部调整","protect":[],"risks":[],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16.0}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}});
        let request=json!({"op":"workflow_preset_favorite_save","id":"private-id","label":"private-label","subject_kind":"portrait","recipe":preset["recipe"],"parameters":preset["parameters"]});
        for scenario in ["success","subject-changed","error","empty","wrong-id","wrong-subject","wrong-recipe","missing-request"] {
            let mut w=Workbench::default();w.project="current-project".into();w.loaded_project="current-project".into();
            w.fast.sync("current-project","v1",[128,96]);w.fast.test_current_photo_scope([5,6,30,40],"current-mask");
            w.preview_version="v1".into();w.preview_paths[0]="current.png".into();let before=w.fast.inspect();
            w.busy_label="workflow_preset_favorite_save".into();
            if scenario=="subject-changed" {w.workflow.test_subject("figurine");}
            if scenario!="missing-request" {w.pending_direct_management=Some(request.clone());}
            let (tx,rx)=std::sync::mpsc::channel();
            if scenario=="error" {tx.send(Err("private-library-path private-label".into())).unwrap();}
            else {
                let mut response=json!({"result":{"preset":preset}});
                match scenario {"empty"=>response=json!({"result":{}}),"wrong-id"=>response["result"]["preset"]["id"]=json!("other"),"wrong-subject"=>response["result"]["preset"]["subject_kind"]=json!("figurine"),"wrong-recipe"=>response["result"]["preset"]["recipe"]["prompt"]=json!("wrong"),_=>()}
                tx.send(Ok(Completed{project:"previous-project".into(),response,..Default::default()})).unwrap();
            }
            w.pending=Some(rx);w.tick(&ctx);
            assert_eq!(w.fast.inspect(),before);assert_eq!(w.preview_version,"v1");assert_eq!(w.preview_paths[0],"current.png");
            let ok=matches!(scenario,"success"|"subject-changed");
            assert!(w.last_response.is_null());assert_eq!(w.error,!ok);assert!(!w.message.contains("private-"));
            if ok {assert!(w.message.contains("已保存"));} else {assert!(w.message.contains("无法确认"));}
            if scenario=="subject-changed" {assert!(w.workflow.test_message().contains("类别已切换"));}
        }
    }
    #[test]
    fn direct_favorite_delete_tick_validates_response_and_keeps_current_draft() {
        let ctx=egui::Context::default();
        for scenario in ["success","error","wrong-id","wrong-subject","missing-request"] {
            let mut w=Workbench::default();w.project="current-project".into();w.loaded_project="current-project".into();
            w.fast.sync("current-project","v1",[128,96]);w.fast.test_current_photo_scope([5,6,30,40],"current-mask");
            w.preview_version="v1".into();let before=w.fast.inspect();w.busy_label="workflow_preset_favorite_delete".into();
            if scenario!="missing-request" {w.pending_direct_management=Some(json!({"op":"workflow_preset_favorite_delete","id":"private-id","subject_kind":"portrait","expected":{}}));}
            let (tx,rx)=std::sync::mpsc::channel();
            if scenario=="error" {tx.send(Err("private-library-path".into())).unwrap();}
            else {
                let response=json!({"result":{"deleted_id":if scenario=="wrong-id" {"other"} else {"private-id"},"subject_kind":if scenario=="wrong-subject" {"figurine"} else {"portrait"}}});
                tx.send(Ok(Completed{project:"old-project".into(),response,..Default::default()})).unwrap();
            }
            w.pending=Some(rx);w.tick(&ctx);
            assert_eq!(w.fast.inspect(),before);assert_eq!(w.preview_version,"v1");assert!(w.last_response.is_null());
            assert_eq!(w.error,scenario!="success");assert!(!w.message.contains("private-"));
            if scenario=="success" {assert!(w.message.contains("已删除"));} else {assert!(w.message.contains("无法确认"));}
        }
    }
    #[test]
    fn workflow_favorite_load_tick_verifies_base_and_keeps_private_response() {
        let ctx=egui::Context::default();
        let preset=json!({"id":"private-id","label":"private-label","subject_kind":"portrait","recipe":{"mode":"natural","scope":"local","prompt":"局部调整","protect":["妆容"],"risks":[],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}});
        for (project,base,actual,apply) in [("a","a1",Some("a1"),true),("b","b1",Some("other"),false),("b","b1",None,false)] {
            let mut w=Workbench::default();w.project=project.into();w.loaded_project=project.into();
            w.status=json!({"project_path":project,"project_id":"id-a","current_version":base,"versions":[{"id":base,"image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]});
            w.selected_version=base.into();w.preview_version=base.into();w.fast.sync(project,base,[128,96]);
            w.workflow.test_favorite_pending(project,base,"portrait");w.busy_label="workflow_preset_favorite_load".into();
            w.pending_workflow_draft=Some((w.quality.workflow_draft_identity(),w.fast.workflow_identity()));
            w.pending_workflow_source=Some(("id-a".into(),"a".repeat(64)));
            // A current-photo selection changed while the read was pending is
            // not a preset edit and must neither block nor be overwritten.
            w.fast.test_current_photo_scope([5,6,30,40],"current-photo-mask");let before=w.fast.inspect();
            let (tx,rx)=std::sync::mpsc::channel();
            tx.send(Ok(Completed{project:project.into(),expected_version:base.into(),status:actual.map(|v|json!({"project_path":project,"project_id":"id-a","current_version":v,"versions":[{"id":v,"image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]})),response:json!({"result":{"preset":preset}}),..Default::default()})).unwrap();
            w.pending=Some(rx);w.tick(&ctx);
            assert_eq!(w.fast.inspect()["adjustments"]["exposure"],if apply {json!(0.4)} else {before["adjustments"]["exposure"].clone()});
            assert_eq!(w.fast.inspect()["crop_rect"],before["crop_rect"]);assert_eq!(w.fast.inspect()["mask_id"],before["mask_id"]);
            assert_eq!(w.preview_version,base);assert!(w.last_response.is_null());assert_eq!(w.error,!apply);
        }
    }
    #[test]
    fn workflow_load_does_not_overwrite_new_drafts_while_pending() {
        let ctx=egui::Context::default();
        let preset=json!({"id":"p","subject_kind":"portrait","recipe":{"mode":"natural","scope":"local","prompt":"旧文字","protect":[],"risks":[],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}});
        for (op,changed) in [("workflow_preset_load","tone"),("workflow_preset_load","task"),("workflow_preset_favorite_load","tone"),("workflow_preset_favorite_load","task")] {
            let mut w=Workbench::default();w.project="project".into();w.loaded_project="project".into();
            w.status=json!({"project_path":"project","project_id":"id-a","current_version":"v1","versions":[{"id":"v1","image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]});
            w.fast.sync("project","v1",[128,96]);
            if op=="workflow_preset_load" {w.workflow.test_pending("project","v1","portrait","p");} else {w.workflow.test_favorite_pending("project","v1","portrait");}
            w.busy_label=op.into();w.pending_workflow_draft=Some((w.quality.workflow_draft_identity(),w.fast.workflow_identity()));
            w.pending_workflow_source=Some(("id-a".into(),"a".repeat(64)));
            if changed=="tone" {let mut tone=preset["parameters"].clone();tone["exposure"]=json!(0.7);w.fast.apply_workflow_tone(&tone,"portrait");}
            else {let mut recipe=preset["recipe"].clone();recipe["prompt"]=json!("用户新草稿");w.quality.apply_workflow_recipe(&recipe,"portrait");}
            let before=(w.quality.workflow_draft_identity(),w.fast.workflow_identity());
            let (tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:"project".into(),expected_version:"v1".into(),status:Some(w.status.clone()),response:json!({"result":{"preset":preset}}),..Default::default()})).unwrap();
            w.pending=Some(rx);w.tick(&ctx);
            assert!(w.error,"{op}/{changed}");assert!(w.last_response.is_null());
            assert_eq!((w.quality.workflow_draft_identity(),w.fast.workflow_identity()),before,"{op}/{changed}");
        }
    }
    #[test]
    fn workflow_preset_tick_applies_both_only_for_verified_current_source() {
        fn preset() -> Value { json!({"id":"set1","subject_kind":"portrait","recipe":{"mode":"natural","scope":"local","prompt":"局部调整","protect":["妆容"],"risks":[],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}}) }
        fn status(version:&str)->Value {json!({"project_path":"project","project_id":"id-a","current_version":version,"versions":[{"id":"v1","image":{"width":128,"height":96,"sha256":"a".repeat(64)}},{"id":"history","image":{"width":128,"height":96}}]})}
        let ctx=egui::Context::default();
        for (actual, should_apply) in [("v1",true),("v2",false)] {
            let mut w=Workbench::default();w.project="project".into();w.loaded_project="project".into();w.status=status("v1");w.selected_version="history".into();w.preview_version="v1".into();w.fast.sync("project","v1",[128,96]);w.workflow.test_pending("project","v1","portrait","set1");w.busy_label="workflow_preset_load".into();
            w.pending_workflow_draft=Some((w.quality.workflow_draft_identity(),w.fast.workflow_identity()));
            w.pending_workflow_source=Some(("id-a".into(),"a".repeat(64)));
            let (tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:"project".into(),expected_version:"v1".into(),status:Some(status(actual)),response:json!({"result":{"preset":preset()}}),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
            assert_eq!(w.fast.inspect()["adjustments"]["exposure"],if should_apply {json!(0.4)} else {json!(0.0)});
            assert_eq!(w.selected_version,"history");assert!(w.last_response.is_null());
            assert_eq!(w.error,!should_apply);
        }
    }
    #[test]
    fn selected_workflow_inspect_exposes_only_explicit_current_project_selection() {
        let ctx = egui::Context::default();
        let root = std::env::current_dir().unwrap();
        let project = root.to_string_lossy().to_string();
        let mut w = Workbench::default();
        w.settings.project_root = project.clone();
        w.project = project.clone(); w.loaded_project = project.clone();
        w.status = json!({"project_path":project,"project_id":"id-a","current_version":"v1","versions":[{"id":"v1","image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]});
        w.selected_version="v1".into();
        let inspect = || "naturalShaping.inspect";
        assert!(w.authorize_automation(inspect(), &Value::Null, None, None).is_err());
        assert!(w.authorize_automation(inspect(), &Value::Null, Some(&root), None).is_ok());
        assert!(w.invoke(inspect(), Value::Null, &ctx).unwrap()["selected_workflow"].is_null());
        let preset=json!({"id":"private-id","label":"private-name","subject_kind":"portrait","recipe":{"mode":"natural","scope":"local","prompt":"chosen-task","protect":["protect-makeup"],"risks":[],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}});
        w.fast.sync(&project,"v1",[128,96]);
        w.workflow.test_pending(&project,"v1","portrait","private-id");
        w.busy_label="workflow_preset_load".into();
        w.pending_workflow_draft=Some((w.quality.workflow_draft_identity(),w.fast.workflow_identity()));
        w.pending_workflow_source=Some(("id-a".into(),"a".repeat(64)));
        let (tx,rx)=std::sync::mpsc::channel();
        tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response:json!({"result":{"preset":preset.clone()}}),..Default::default()})).unwrap();
        w.pending=Some(rx); w.tick(&ctx);
        let output=w.invoke(inspect(), Value::Null, &ctx).unwrap();
        let selected=&output["selected_workflow"];
        assert_eq!(selected["task"]["prompt"],"chosen-task");
        assert_eq!(selected["task"]["protect"],json!(["protect-makeup"]));
        assert_eq!(selected["tone_parameters"]["exposure"],0.4);
        assert_eq!(selected["base_version"],"v1");
        assert_eq!(selected["protection_is_instruction_only"],true);
        assert!(!output.to_string().contains("private-name"));
        assert!(!output.to_string().contains("private-id"));
        w.fast.test_current_photo_scope([5,6,30,40],"current-photo-mask");
        assert!(!w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_workflow"].is_null(),"current-photo ROI/mask must not revoke the generic task");
        let status_a=w.status.clone();let mut status_b=status_a.clone();status_b["project_id"]=json!("id-b");
        for status in [status_b,status_a.clone()] {
            w.busy_label="status".into();let(tx,rx)=std::sync::mpsc::channel();
            tx.send(Ok(Completed{project:project.clone(),status:Some(status),response:json!({"result":{}}),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        }
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_workflow"].is_null(),"consecutive ticks A-B-A cannot revive a prior image's workflow");
        w.status["project_id"]=Value::Null;w.reconcile_selected_workflow();
        w.workflow.capture_model_snapshot(w.quality.workflow_draft_identity(),&w.fast.workflow_identity());
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_workflow"].is_null(),"missing project identity cannot be shared");
        w.status=status_a;w.reconcile_selected_workflow();
        w.workflow.test_pending(&project,"v1","portrait","private-id");w.busy_label="workflow_preset_load".into();
        w.pending_workflow_draft=Some((w.quality.workflow_draft_identity(),w.fast.workflow_identity()));w.pending_workflow_source=Some(("id-a".into(),"a".repeat(64)));
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response:json!({"result":{"preset":preset.clone()}}),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        assert!(!w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_workflow"].is_null(),"explicit verified reload shares a new starting point");
        let status_a=w.status.clone();let mut status_b=status_a.clone();status_b["versions"][0]["image"]["sha256"]=json!("b".repeat(64));
        for status in [status_b,status_a] {
            w.busy_label="status".into();let(tx,rx)=std::sync::mpsc::channel();
            tx.send(Ok(Completed{project:project.clone(),status:Some(status),response:json!({"result":{}}),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        }
        assert!(w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_workflow"].is_null(),"source SHA A-B-A cannot revive prior workflow");
        w.workflow.test_pending(&project,"v1","portrait","private-id");w.busy_label="workflow_preset_load".into();
        w.pending_workflow_draft=Some((w.quality.workflow_draft_identity(),w.fast.workflow_identity()));w.pending_workflow_source=Some(("id-a".into(),"a".repeat(64)));
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response:json!({"result":{"preset":preset}}),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        assert!(!w.invoke(inspect(),Value::Null,&ctx).unwrap()["selected_workflow"].is_null());
        w.selected_version="other".into();
        w.reconcile_selected_workflow();
        w.selected_version="v1".into();
        assert!(w.invoke(inspect(), Value::Null, &ctx).unwrap()["selected_workflow"].is_null(), "history selection must not revive the prior snapshot");
        w.reconcile_selected_workflow();
        w.workflow.capture_model_snapshot(w.quality.workflow_draft_identity(), &w.fast.workflow_identity());
        w.fast.apply_workflow_tone(&json!({"exposure":0.2,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}), "portrait");
        // The user can change and then restore settings without an intervening automation
        // inspect. A real visible frame still invalidates the shared starting point.
        w.visible=true;
        let mut frame=ctx.run_ui(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1000.0,800.0))),..Default::default()}, |ui| w.show(ui.ctx(), None));
        frame.textures_delta.clear();
        w.fast.apply_workflow_tone(&json!({"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}), "portrait");
        assert!(w.invoke(inspect(), Value::Null, &ctx).unwrap()["selected_workflow"].is_null(), "an invalidated snapshot requires an explicit reload");
        // A hidden window still reconciles when the host ticks it.
        w.workflow.capture_model_snapshot(w.quality.workflow_draft_identity(), &w.fast.workflow_identity());
        w.visible=false;
        w.fast.apply_workflow_tone(&json!({"exposure":0.1,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}), "portrait");
        w.show(&ctx, None);
        w.fast.apply_workflow_tone(&json!({"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}), "portrait");
        assert!(w.invoke(inspect(), Value::Null, &ctx).unwrap()["selected_workflow"].is_null());
        w.clear_project_state();
        assert!(w.invoke(inspect(), Value::Null, &ctx).unwrap()["selected_workflow"].is_null());
    }
    #[test]
    fn model_favorite_read_authorization_redaction_and_scope_races() {
        let ctx=egui::Context::default();let root=std::env::current_dir().unwrap();let project=root.to_string_lossy().to_string();
        let mut w=Workbench::default();w.settings.project_root=project.clone();w.project=project.clone();w.loaded_project=project.clone();
        w.status=json!({"project_path":project,"project_id":"project-A","current_version":"v1","versions":[{"id":"v1","image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]});w.selected_version="v1".into();
        let request=json!({"op":"read_session_favorite","subject_kind":"portrait"});
        assert!(w.authorize_automation("naturalShaping.execute",&request,Some(&root),None).is_err(),"default subject is not explicit");
        w.workflow.test_confirm_model_favorite_subject("portrait");
        assert!(w.authorize_automation("naturalShaping.execute",&request,None,None).is_err());
        assert!(w.authorize_automation("naturalShaping.execute",&request,Some(&root),None).is_ok());
        let mut wrong=request.clone();wrong["subject_kind"]=json!("figurine");assert!(w.authorize_automation("naturalShaping.execute",&wrong,Some(&root),None).is_err());
        for key in ["project","library_root","id","expected_version","path"] {let mut bad=request.clone();bad[key]=json!("injected");assert!(w.authorize_automation("naturalShaping.execute",&bad,Some(&root),None).is_err(),"{key}");}
        let mut wrapped=json!({"request":request});wrapped["library_root"]=json!("injected");assert!(w.authorize_automation("naturalShaping.execute",&wrapped,Some(&root),None).is_err());
        assert!(w.authorize_automation("naturalShaping.execute",&request,Some(&root.join("src")),None).is_err());
        w.last_response=json!({"result":{"existing":"kept"}});w.preview_version="v1".into();w.preview_paths[0]="existing.png".into();
        let fast=w.fast.inspect();let quality=w.quality.inspect();let harmony=w.harmony.inspect();let status=w.status.clone();
        let favorite=json!({"result":{"preset":{"id":"private-id","label":"private-label","subject_kind":"portrait","recipe":{"mode":"natural","scope":"local","prompt":"selected-task","protect":["protect-makeup"],"risks":[{"id":"edge","label":"edge-risk","secret":"private-risk"}],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16,"secret":"private-tone"}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}}}});
        w.model_favorite_pending=Some(w.model_favorite_scope("portrait").unwrap());w.busy_label="read_session_favorite".into();
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(status.clone()),response:favorite.clone(),..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        let out=w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap();let selected=&out["session_favorite_starting_point"];
        assert_eq!(selected["task"]["prompt"],"selected-task");assert_eq!(selected["tone_parameters"]["exposure"],0.4);
        for private in ["private-id","private-label","private-risk","private-tone"] {assert!(!out.to_string().contains(private));}
        assert_eq!(w.fast.inspect(),fast);assert_eq!(w.quality.inspect(),quality);assert_eq!(w.harmony.inspect(),harmony);assert_eq!(w.status,status);
        assert_eq!(w.preview_version,"v1");assert_eq!(w.preview_paths[0],"existing.png");assert_eq!(w.last_response["result"]["existing"],"kept");
        w.workflow.test_confirm_model_favorite_subject("figurine");w.reconcile_model_favorite();w.workflow.test_confirm_model_favorite_subject("portrait");
        assert!(w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap()["session_favorite_starting_point"].is_null(),"category A-B-A does not revive result");
        w.model_favorite_pending=Some(w.model_favorite_scope("portrait").unwrap());w.busy_label="read_session_favorite".into();
        let mut replaced=status.clone();replaced["project_id"]=json!("project-B");
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(replaced),response:favorite,..Default::default()})).unwrap();w.pending=Some(rx);w.tick(&ctx);
        assert!(w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap()["session_favorite_starting_point"].is_null());assert_eq!(w.last_response["result"]["existing"],"kept");
        w.model_favorite_pending=Some(w.model_favorite_scope("portrait").unwrap());w.busy_label="read_session_favorite".into();
        let(tx,rx)=std::sync::mpsc::channel();tx.send(Err("private-library-path private-label".into())).unwrap();w.pending=Some(rx);w.tick(&ctx);
        let out=w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap().to_string();assert!(!out.contains("private-library-path"));assert!(!out.contains("private-label"));
    }
    #[test]
    fn model_favorite_index_mutation_never_revives_cached_or_pending_result() {
        let ctx=egui::Context::default();let root=std::env::current_dir().unwrap();let project=root.to_string_lossy().to_string();
        for (op,subject,id) in [("workflow_preset_favorite_set","portrait",json!("chosen")),("workflow_preset_favorite_set","portrait",Value::Null),
            ("workflow_preset_favorite_save","portrait",json!("new")),("workflow_preset_favorite_delete","portrait",json!("old")),
            ("workflow_preset_favorite_set","figurine",json!("another-category"))] {
            let mut w=Workbench::default();w.settings.project_root=project.clone();w.project=project.clone();w.loaded_project=project.clone();
            w.status=json!({"project_path":project,"project_id":"id-A","current_version":"v1","versions":[{"id":"v1","image":{"width":128,"height":96,"sha256":"a".repeat(64)}}]});w.selected_version="v1".into();
            w.workflow.test_confirm_model_favorite_subject("portrait");let scope=w.model_favorite_scope("portrait").unwrap();
            w.model_favorite_result=Some((scope.clone(),json!({"task":{"prompt":"stale"}})));
            w.settings.core_executable="nonexistent-core-for-model-favorite-test.exe".into();
            let request=json!({"op":op,"project":project,"subject_kind":subject,"id":id});
            assert!(w.start(request.clone(),&ctx).is_err(),"the synthetic unavailable core forces an early failure");
            assert!(w.model_favorite_for_inspect().is_null(),"{op}/{subject} must invalidate before failure");
            w.model_favorite_pending=Some(scope);w.busy_label="read_session_favorite".into();
            let(tx,rx)=std::sync::mpsc::channel();w.pending=Some(rx);
            assert!(w.start(request,&ctx).is_err(),"an in-flight operation refuses a new mutation");
            let response=json!({"result":{"preset":{"id":"private-id","subject_kind":"portrait","recipe":{"mode":"natural","scope":"local","prompt":"stale-task","protect":[],"risks":[],"feather":3.0,"opacity":0.8,"alignment":{"dx":0,"dy":0,"scale":1},"tone":{"enabled":false,"strength":0.5,"max_shift":16}},"parameters":{"exposure":0.4,"shadows":0.0,"highlights":0.0,"contrast":0.0,"warmth":0.0,"tint":0.0,"saturation":0.0}}}});
            tx.send(Ok(Completed{project:project.clone(),expected_version:"v1".into(),status:Some(w.status.clone()),response,..Default::default()})).unwrap();w.tick(&ctx);
            assert!(w.model_favorite_for_inspect().is_null(),"{op}/{subject} cannot revive an in-flight read");
        }
    }
    #[test]
    #[ignore = "requires an isolated fixture and the frozen core; set NATURAL_SHAPING_MODEL_FAVORITE_FIXTURE"]
    fn model_favorite_real_frozen_core_two_synthetic_projects() {
        let path=std::env::var_os("NATURAL_SHAPING_MODEL_FAVORITE_FIXTURE").expect("fixture path");
        let fixture:Value=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let root=std::path::PathBuf::from(fixture["root"].as_str().unwrap());let core=fixture["core"].as_str().unwrap();
        let library=fixture["library"].as_str().unwrap();let ctx=egui::Context::default();let mut w=Workbench::default();
        w.settings.core_executable=core.into();w.settings.core_arguments=vec!["request".into()];w.settings.project_root=root.to_string_lossy().into();
        w.active_presets_root=Some(std::ffi::OsString::from(library));
        for (index,p) in fixture["projects"].as_array().unwrap().iter().enumerate() {
            if index>0 {w.clear_project_state();}
            let subject=if index==0 {"portrait"} else {"figurine"};let other=if index==0 {"figurine"} else {"portrait"};
            let project=p["path"].as_str().unwrap();w.project=project.into();w.loaded_project=project.into();w.status=p["status"].clone();w.selected_version=s(&w.status,"current_version").into();
            w.workflow.test_confirm_model_favorite_subject(subject);
            let request=json!({"op":"read_session_favorite","subject_kind":subject});
            let wrong=json!({"op":"read_session_favorite","subject_kind":other});
            assert!(w.authorize_automation("naturalShaping.execute",&wrong,Some(&root),None).is_err());
            assert!(w.authorize_automation("naturalShaping.execute",&request,Some(&root),None).is_ok());
            let image=std::fs::read(p["source"].as_str().unwrap()).unwrap();let manifest_path=Path::new(project).join("project.json");let manifest=std::fs::read(&manifest_path).unwrap();
            let fast=w.fast.inspect();let quality=w.quality.inspect();let status=w.status.clone();
            w.invoke("naturalShaping.execute",request,&ctx).expect("start isolated favorite read");
            for _ in 0..1500 {w.tick(&ctx);if w.pending.is_none(){break;}std::thread::sleep(std::time::Duration::from_millis(20));}
            assert!(w.pending.is_none(),"frozen core timed out");assert!(!w.error,"{}",w.message);
            let out=w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap();let selected=&out["session_favorite_starting_point"];
            assert_eq!(selected["subject_kind"],subject);assert_eq!(selected["task"]["prompt"],format!("{subject}-selected-task"));
            for secret in ["private-id","private-label",library] {assert!(!out.to_string().contains(secret));}
            assert!(!out.to_string().contains(&format!("{other}-selected-task")));
            assert_eq!(w.fast.inspect(),fast);assert_eq!(w.quality.inspect(),quality);assert_eq!(w.status,status);
            assert_eq!(std::fs::read(p["source"].as_str().unwrap()).unwrap(),image);assert_eq!(std::fs::read(manifest_path).unwrap(),manifest);
        }
        // Exercise an actual same-value update of the other category in the
        // disposable library: any local favorite-index mutation revokes the
        // previously delivered result before the worker returns.
        assert!(!w.model_favorite_for_inspect().is_null());
        let update=json!({"op":"workflow_preset_favorite_set","project":w.project,"subject_kind":"portrait","id":"portrait-private-id","library_root":library});
        w.start(update,&ctx).expect("start isolated favorite update");
        assert!(w.model_favorite_result.is_none());
        for _ in 0..1500 {w.tick(&ctx);if w.pending.is_none(){break;}std::thread::sleep(std::time::Duration::from_millis(20));}
        assert!(w.pending.is_none() && !w.error,"isolated favorite update failed: {}",w.message);
        assert!(w.model_favorite_for_inspect().is_null());
        // An older frozen core without favorites must fail closed, without
        // revealing its raw error or changing the current project's draft.
        w.settings.core_executable=fixture["old_core"].as_str().unwrap().into();
        let request=json!({"op":"read_session_favorite","subject_kind":"figurine"});
        assert!(w.authorize_automation("naturalShaping.execute",&request,Some(&root),None).is_ok());
        let old_status=w.status.clone();let old_fast=w.fast.inspect();
        w.invoke("naturalShaping.execute",request,&ctx).unwrap();
        for _ in 0..1500 {w.tick(&ctx);if w.pending.is_none(){break;}std::thread::sleep(std::time::Duration::from_millis(20));}
        assert!(w.pending.is_none() && w.error);let out=w.invoke("naturalShaping.inspect",Value::Null,&ctx).unwrap();
        assert!(out["session_favorite_starting_point"].is_null());assert!(!out.to_string().contains("unknown_operation"));
        assert_eq!(w.status,old_status);assert_eq!(w.fast.inspect(),old_fast);
    }
    #[test]
    fn inspect_redacts_claims_recursively_and_project_reset_clears_workflow() {
        let mut w = Workbench::default();
        let ctx = egui::Context::default();
        w.last_response = json!({"result":{"claim_token":"top-secret","task":{"nested":[{"claim_token":"nested-secret","safe":true}]}}});
        let inspect = w
            .invoke("naturalShaping.inspect", Value::Null, &ctx)
            .unwrap()
            .to_string();
        assert!(!inspect.contains("top-secret"));
        assert!(!inspect.contains("nested-secret"));
        assert!(!inspect.contains("claim_token"));
        w.execution.sync("p", "v1");
        w.visual_review.sync("p", "v1");
        w.clear_project_state();
        assert_eq!(w.execution.inspect()["project"], "");
        assert_eq!(w.visual_review.inspect()["has_private_claim"], false);
    }
    #[test]
    fn asynchronous_review_response_cannot_land_after_master_changes() {
        let mut w = Workbench::default();
        let ctx = egui::Context::default();
        w.project = "p".into();
        w.loaded_project = "p".into();
        w.status = json!({"current_version":"v1","versions":[]});
        w.busy_label = "visual_review_claim".into();
        let (tx, rx) = mpsc::channel();
        w.pending = Some(rx);
        tx.send(Ok(Completed {
            response: json!({"result":{"claim_token":"stale-secret"}}),
            status: Some(json!({"current_version":"v2","versions":[]})),
            previews: vec![],
            project: "p".into(),
            preview_version: String::new(),
            preview_errors: vec![],
            quality_previews: vec![],
            retouch_previews: vec![],
            geometry_previews: vec![],
            linked_geometry_previews: vec![],
            shaping_previews: vec![],
            finishing_previews: vec![],
            prop_previews: vec![],
            fast_previews: vec![],
            treatment_previews: vec![],
            harmony_previews: vec![],
            assist_previews: vec![],
            execution_previews: vec![],
            visual_ref_previews: vec![],
            expected_version: "v1".into(),
            guarded_refine_core: None,
        }))
        .unwrap();
        w.tick(&ctx);
        assert_eq!(w.current(), "v2");
        assert!(w.last_response.is_null());
        assert!(w.error);
        assert_eq!(w.visual_review.inspect()["has_private_claim"], false);
    }
    #[test]
    fn harmony_automation_requires_exact_project_and_strict_fields() {
        let temp = std::env::temp_dir().join("natural-shaping-harmony-scope");
        std::fs::create_dir_all(&temp).unwrap();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        w.project = temp.join("project").to_string_lossy().into_owned();
        for op in [
            "lighting_defaults",
            "lighting_preview",
            "selective_color_defaults",
            "selective_color_preview",
            "registration_suggest",
            "registration_preview",
            "registration_preflight",
            "registration_state",
            "repair_strategy_options",
            "repair_strategy_prepare",
            "repair_strategy_preview",
            "repair_strategy_stage",
            "repair_strategy_record",
            "repair_strategy_state",
            "repair_strategy_cancel",
        ] {
            let mut q = json!({"op":op,"project":w.project,"expected_version":"v1"});
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_ok(),
                "{op}"
            );
            if !matches!(
                op,
                "lighting_defaults"
                    | "registration_state"
                    | "repair_strategy_options"
                    | "repair_strategy_state"
            ) {
                assert!(
                    w.authorize_automation("naturalShaping.execute", &q, Some(&temp), None)
                        .is_err()
                );
            }
            q["image"] = json!(temp.join("external.png"));
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_err()
            );
            q.as_object_mut().unwrap().remove("image");
            q["project"] = json!(temp.join("different"));
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_err()
            );
        }
    }
    #[test]
    fn asynchronous_workflow_response_cannot_land_after_master_changes() {
        for op in [
            "lighting_preview",
            "selective_color_preview",
            "shaping_assist_import",
            "connection_finish_preview",
        ] {
            let mut w = Workbench::default();
            let ctx = egui::Context::default();
            w.project = "p".into();
            w.loaded_project = "p".into();
            w.status = json!({"current_version":"v1","versions":[]});
            w.busy_label = op.into();
            let (tx, rx) = mpsc::channel();
            w.pending = Some(rx);
            tx.send(Ok(Completed {
                response: json!({"result":{"version":{"id":"stale"}}}),
                status: Some(json!({"current_version":"v2","versions":[]})),
                previews: vec![],
                project: "p".into(),
                preview_version: String::new(),
                preview_errors: vec![],
                quality_previews: vec![],
                retouch_previews: vec![],
                geometry_previews: vec![],
                linked_geometry_previews: vec![],
                shaping_previews: vec![],
                finishing_previews: vec![],
                prop_previews: vec![],
                fast_previews: vec![],
                treatment_previews: vec![],
                harmony_previews: vec![],
                assist_previews: vec![],
                execution_previews: vec![],
                visual_ref_previews: vec![],
                expected_version: "v1".into(),
                guarded_refine_core: None,
            }))
            .unwrap();
            w.tick(&ctx);
            assert!(w.last_response.is_null());
            assert!(w.error);
            if op == "connection_finish_preview" {
                // This deliberately incomplete status has no verified v2
                // record or plan authority. Preserve the cached status while
                // blocking connection actions; it is not proof that v1 is
                // still the actual current master.
                assert_eq!(w.current(), "v1", "operation: {op}");
                assert!(w.connection_authority_blocked);
            } else {
                assert_eq!(w.current(), "v2", "operation: {op}");
            }
            assert_eq!(w.harmony.inspect()["preview_version"], "");
            assert!(w.shaping_assist.inspect()["recipe"].is_null());
        }
    }
    #[test]
    fn automation_staged_comparison_uses_exact_request_base_not_old_review_choice() {
        for op in [
            "lighting_preview",
            "selective_color_preview",
            "connection_finish_preview",
            "registration_preview",
            "repair_strategy_preview",
            "repair_strategy_stage",
        ] {
            assert_eq!(
                staged_comparison_base(
                    &json!({"op":op,"expected_version":"actual-base"}),
                    "old-left"
                ),
                "actual-base"
            );
        }
        assert_eq!(
            staged_comparison_base(&json!({"op":"preview"}), "chosen-review-left"),
            "chosen-review-left"
        );
    }
    #[test]
    fn unrelated_failure_does_not_invalidate_shaping_recipe() {
        let ctx = egui::Context::default();
        let mut w = Workbench::default();
        w.project = "p".into();
        w.status = json!({"current_version":"v1","versions":[{"id":"v1","parent_id":null,"image":{"sha256":"hash","width":100,"height":100}}],
            "plans":[{"id":"plan1","state":"confirmed","base_version":"v1"}],
            "treatments":[{"id":"t1","source_version":"v1","source_sha256":"hash","plan_id":"plan1","content_sha256":"thash"}],
            "treatment_confirmations":[{"id":"tc1","treatment_id":"t1","plan_id":"plan1","treatment_sha256":"thash","source_version":"v1","source_sha256":"hash"}],
            "shaping_confirmations":[{"id":"c1","source_version":"v1","source_sha256":"hash","suggestion_id":"s1","treatment_id":"t1","treatment_confirmation_id":"tc1","mask_id":"m1"}]});
        w.sync_geometry();
        let recipe = json!({"confirmed":true,"source_version":"v1","base_version":"v1","source_sha256":"hash","confirmation_id":"c1","suggestion_id":"s1","treatment_id":"t1","mask_id":"m1"});
        w.shaping_assist.completed(
            "shaping_assist_state",
            &json!({"result":{"linked_recipe":recipe}}),
            vec![],
            &ctx,
        );
        assert_eq!(w.shaping_assist.inspect()["linked_recipe"], recipe);
        for op in ["registration_preview", "treatment_state"] {
            w.busy_label = op.into();
            let (tx, rx) = std::sync::mpsc::channel();
            w.pending = Some(rx);
            tx.send(Err("unrelated failure".into())).unwrap();
            w.tick(&ctx);
            assert_eq!(w.shaping_assist.inspect()["linked_recipe"], recipe, "{op}");
        }
    }
    #[test]
    fn variant_automation_distinguishes_preflight_and_staged_writes() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        w.project = temp.join("variant-project").to_string_lossy().into_owned();
        for op in ["shaping_variants_prepare", "shaping_variants_preview"] {
            let mut q = json!({"op":op,"project":w.project,"expected_version":"v1", "batch_id":"shape-1", "factors":[0.5,1.0]});
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_ok()
            );
            assert_eq!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), None)
                    .is_ok(),
                op == "shaping_variants_prepare"
            );
            q["untrusted"] = json!(true);
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_err()
            );
        }
    }
    #[test]
    fn phase12_automation_preserves_read_write_and_field_boundaries() {
        let temp = std::env::temp_dir();
        let mut w = Workbench::default();
        w.settings.project_root = temp.to_string_lossy().into_owned();
        w.project = temp.join("phase12-project").to_string_lossy().into_owned();
        for op in [
            "shaping_assist_prepare",
            "shaping_assist_import",
            "shaping_assist_confirm",
            "shaping_assist_state",
            "connection_finish_inspect",
            "connection_finish_preview",
            "connection_finish_state",
        ] {
            let q = json!({"op":op,"project":w.project,"expected_version":"v1"});
            assert!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                    .is_ok(),
                "{op}"
            );
            assert_eq!(
                w.authorize_automation("naturalShaping.execute", &q, Some(&temp), None)
                    .is_ok(),
                op.ends_with("_state"),
                "{op}"
            );
            let mut bad = q.clone();
            bad["image"] = json!(temp.join("unbound.png"));
            assert!(
                w.authorize_automation("naturalShaping.execute", &bad, Some(&temp), Some(&temp))
                    .is_err()
            );
            bad = q;
            bad["project"] = json!(temp.join("other-project"));
            assert!(
                w.authorize_automation("naturalShaping.execute", &bad, Some(&temp), Some(&temp))
                    .is_err()
            );
        }
        let q = json!({"op":"region_assist_refine","project":w.project,"expected_version":"v1",
                       "detail_radius":10,"detail_strength":0.85});
        assert!(
            w.authorize_automation("naturalShaping.execute", &q, Some(&temp), Some(&temp))
                .is_ok()
        );
    }
}
