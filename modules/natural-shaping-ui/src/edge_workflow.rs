use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Rect, Ui};
use serde_json::{Value, json};
use super::HostAction;
use super::edge_trial::EdgeTrial;
use super::image_handoff::{HandoffControls, ImageHandoff};
use super::inline_review::{InlineReview, page_path};

pub const PREPARE: &str = "edge_workflow_prepare";
pub const READ: &str = "edge_workflow_read";
pub const RENDER: &str = "edge_workflow_render";
pub const ACCEPT: &str = "edge_workflow_accept_preview";

#[derive(Default)]
pub struct EdgeWorkflow {
    source: String,
    preset: String,
    job: String,
    candidate: String,
    detail: String,
    primary_handoff: ImageHandoff,
    detail_handoff: ImageHandoff,
    prepared: Option<Value>,
    active_job: Option<PathBuf>,
    output: Option<Value>,
    inline_review: InlineReview,
    preview: Option<Value>,
    pending_preview: Option<PathBuf>,
    error: String,
    controls: Value,
    trial: EdgeTrial,
    trial_input_dir: Option<PathBuf>,
}

fn rect(r: Rect) -> Value {
    json!([r.min.x, r.min.y, r.max.x, r.max.y])
}

fn stamp() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |v| v.as_nanos())
}

fn comparison_buttons(ui: &mut Ui, image: &Path, comparisons: &Value) -> Option<HostAction> {
    let mut open = None;
    ui.horizontal_wrapped(|ui| {
        for (key, label) in [("full", "打开全图对照"), ("detail", "打开右缘局部对照")] {
            let Some(path) = page_path(image, key) else { continue; };
            if comparisons[key].as_str().map(Path::new) == Some(path.as_path()) && ui.button(label).clicked() {
                open = Some(HostAction::OpenComparison { path });
            }
        }
    });
    open
}

fn picker(
    ui: &mut Ui, label: &str, value: &mut String, extensions: &[&str],
    (trial, root, role): (&mut EdgeTrial, &Path, &str),
    start_dir: Option<&Path>,
) -> (Rect, Rect) {
    ui.horizontal(|ui| {
        ui.label(label);
        let edit = ui.add(egui::TextEdit::singleline(value).desired_width(420.0));
        if role == "source" && (edit.gained_focus() || edit.changed()) {
            trial.begin(root, "source_path");
        }
        if trial.enabled() && edit.changed() && Path::new(value).is_file() {
            trial.event("file_path_entered", json!({"role":role}));
        }
        let browse = ui.button("选择…");
        if browse.clicked() {
            if role == "source" { trial.begin(root, "source_picker"); }
            trial.event("file_dialog_opened", json!({"role":role}));
            let mut dialog = rfd::FileDialog::new().add_filter(label, extensions);
            if let Some(dir) = start_dir {
                dialog = dialog.set_directory(dir);
            }
            let selected = dialog.pick_file();
            trial.event("file_dialog_closed", json!({"role":role,"selected":selected.is_some()}));
            if let Some(path) = selected {
                *value = path.to_string_lossy().into_owned();
            }
        }
        (edit.rect, browse.rect)
    }).inner
}

fn load_preset(path: &Path) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 16_384 {
        return Err("请选择不超过 16 KiB 的扩图预设。".into());
    }
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}

fn guide_row(ui: &mut Ui, guide: &Value, prompt: &Value, role: &str, trial: &mut EdgeTrial,
    copy_rect: &mut Option<Rect>,
) -> Option<String> {
    let (Some(path), Some(words)) = (guide.as_str(), prompt.as_str()) else { return None; };
    ui.small(path);
    let copy = ui.button("复制 Image 任务");
    *copy_rect = Some(copy.rect);
    if copy.clicked() {
        super::copy_image_task(ui,path,words);
        trial.event("image_task_copied", json!({"role":role}));
    }
    ui.button("打开参考图").clicked().then(|| path.to_owned())
}

fn record_handoff(trial: &mut EdgeTrial, role: &str, controls: &HandoffControls) {
    if controls.copied {
        trial.event("image_task_copied", json!({"role":role,"mode":"task_file"}));
    }
    if controls.returned {
        trial.event("image_candidate_received", json!({"role":format!("{role}_candidate")}));
    }
}

impl EdgeWorkflow {
    pub(crate) fn at_start() -> Self {
        let trial = EdgeTrial::at_start();
        let mut panel = Self {trial, ..Self::default()};
        if panel.trial.enabled() {
            panel.trial_input_dir = std::env::var_os("NATURAL_SHAPING_EDGE_TRIAL_INPUT_DIR")
                .map(PathBuf::from).filter(|path|path.is_absolute() && path.is_dir());
            if let Some(path) = std::env::var_os("NATURAL_SHAPING_EDGE_TRIAL_PRESET")
                .map(PathBuf::from).filter(|path|path.is_absolute() && path.is_file())
            {
                panel.preset = path.to_string_lossy().into_owned();
            }
        }
        panel
    }

    pub(crate) fn trial_enabled(&self) -> bool {
        self.trial.enabled()
    }

    pub(crate) fn record_request(&mut self, request: &Value) {
        let op = request["op"].as_str().unwrap_or_default();
        self.trial.event("operation_requested", json!({"op":op,"preview_only":request["preview_only"]==true}));
    }

    pub(crate) fn record_result(&mut self, op: &str, response: Option<&Value>) {
        if !matches!(op, PREPARE | READ | RENDER | ACCEPT) { return; }
        let completed = response.filter(|result| result["ok"]==true);
        let artifact = completed.and_then(|value| {
            let result = &value["result"];
            ["destination", "preview", "job"].iter().find_map(|key| result[*key].as_str())
                .and_then(|path| Path::new(path).file_name())
                .and_then(|name| name.to_str())
        });
        let job = self.active_job.as_deref().and_then(Path::file_name).and_then(|name| name.to_str());
        self.trial.event("operation_finished", json!({"op":op,"ok":completed.is_some(),
            "artifact":artifact,"job":job}));
    }

    pub fn inspect(&self) -> Value {
        json!({"controls": self.controls, "inline_review":self.inline_review.inspect()})
    }

    pub(crate) fn has_inline_review(&self) -> bool {
        self.output.as_ref().or(self.preview.as_ref())
            .and_then(|value| value["comparison_sha256"].as_object())
            .is_some_and(|pages| !pages.is_empty())
    }

    pub fn update(&mut self, response: &Value) {
        let result = &response["result"];
        if let Some(job) = result["job"].as_str()
            && self.prepared.as_ref().and_then(|value| value["job"].as_str()) != Some(job)
            && self.active_job.as_deref() == Some(Path::new(job))
        {
            self.job = Path::new(job).join("workflow.json").to_string_lossy().into_owned();
            self.prepared = Some(result.clone());
        }
        if let Some(path) = result["destination"].as_str()
            && self.active_job.as_deref() == Path::new(path).parent()
            && Path::new(path).file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("finish-"))
        {
            self.output = Some(result.clone());
        }
        if let Some(path) = result["preview"].as_str()
            && self.pending_preview.as_deref() == Some(Path::new(path))
            && Path::new(path).file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("review-"))
        {
            self.preview = Some(result.clone());
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, output_root: &Path) -> (Option<Value>, Option<HostAction>) {
        const IMAGES: &[&str] = &["png", "jpg", "jpeg", "webp", "tif", "tiff"];
        let mut action = None;
        let mut open = None;
        self.controls = json!({});
        ui.heading("扩图与局部补全");
        self.trial.status(ui);
        let mut accept_control = None;
        let mut comparison_action = None;
        if let Some(result) = &self.output && let Some(path) = result["destination"].as_str() {
            ui.label("已导出。请查看脸颈、妆造和接缝。");
            comparison_action = self.inline_review.toolbar(ui, &mut self.controls, Path::new(path), result, "右缘局部");
            if ui.button("打开成品").clicked() { open = Some(HostAction::OpenImage { path: path.into() }); }
            if let Some(link) = comparison_buttons(ui, Path::new(path), &result["comparisons"]) {
                open = Some(link);
            }
        } else if let Some(result) = &self.preview
            && let Some(path) = result["preview"].as_str()
            && let Some(job) = &self.active_job
        {
            ui.small("整图候选已回贴预览。核对法杖和右缘后，可直接采用，或继续补局部。");
            comparison_action = self.inline_review.toolbar(ui, &mut self.controls, Path::new(path), result, "右缘局部");
            if let Some(link) = comparison_buttons(ui, Path::new(path), &result["comparisons"]) {
                open = Some(link);
            }
            let accept = ui.add_enabled(result["comparisons"]["detail"].is_string(),
                egui::Button::new("已核对右缘，采用整图候选并导出"));
            accept_control = Some(accept.rect);
            if accept.clicked() {
                let destination = job.join(format!("finish-{}.png", stamp()));
                action = Some(json!({"op":ACCEPT,"job":job,"preview":path,"destination":destination}));
            }
        }
        if let Some((scope, before)) = comparison_action {
            self.trial.event("comparison_toggled", json!({"scope":scope,"before":before}));
        }
        self.inline_review.show(ui, &mut self.controls);
        let (source,source_browse) = picker(ui, "原始照片", &mut self.source, IMAGES,
            (&mut self.trial,output_root,"source"), self.trial_input_dir.as_deref());
        let preset = picker(ui, "扩图预设", &mut self.preset, &["json"],
            (&mut self.trial,output_root,"preset"),None).0;
        let prepare = ui.add_enabled(
            Path::new(&self.source).is_absolute() && Path::new(&self.preset).is_absolute(),
            egui::Button::new("准备 Image 参考图"),
        );
        if prepare.clicked() {
            match load_preset(Path::new(&self.preset)) {
                Ok(preset) => {
                    let path = output_root.join(format!("edge-workflow-{}", stamp()));
                    self.active_job = Some(path.clone());
                    self.prepared = None;
                    self.preview = None;
                    self.pending_preview = None;
                    self.output = None;
                    self.candidate.clear();
                    self.detail.clear();
                    self.primary_handoff = ImageHandoff::default();
                    self.detail_handoff = ImageHandoff::default();
                    self.error.clear();
                    action = Some(json!({"op":PREPARE,"source":self.source,"job":path,"preset":preset}));
                }
                Err(e) => {
                    self.error = format!("预设读取失败。{e}");
                    self.trial.event("preset_invalid", json!({}));
                }
            }
        }
        ui.separator();
        let job = picker(ui, "恢复任务", &mut self.job, &["json"],
            (&mut self.trial,output_root,"restore"),None).0;
        let read = ui.add_enabled(
            Path::new(&self.job).is_absolute() && Path::new(&self.job).file_name().and_then(|n| n.to_str()) == Some("workflow.json"),
            egui::Button::new("打开已有任务"),
        );
        if read.clicked()
            && let Some(dir) = Path::new(&self.job).parent()
        {
            self.active_job = Some(dir.into());
            self.prepared = None;
            self.preview = None;
            self.pending_preview = None;
            self.output = None;
            self.candidate.clear();
            self.detail.clear();
            self.primary_handoff = ImageHandoff::default();
            self.detail_handoff = ImageHandoff::default();
            self.error.clear();
            action = Some(json!({"op":READ,"job":dir}));
        }
        for (key, bounds) in [("source",source),("preset",preset),("prepare",prepare.rect),
                              ("job",job),("read",read.rect),("source_browse",source_browse)] {
            self.controls[key] = rect(bounds);
        }
        if let Some(r) = accept_control {
            self.controls["accept_primary"] = rect(r);
        }
        if !self.error.is_empty() { ui.label(&self.error); }
        if let Some(prepared) = &self.prepared {
            let folder = prepared["job"].as_str().unwrap_or_default();
            ui.label(format!("交付尺寸 {} × {}", prepared["dimensions"][0], prepared["dimensions"][1]));
            let previous_candidate = self.candidate.clone();
            if let (Some(guide), Some(prompt)) = (prepared["guide"].as_str(), prepared["prompts"]["primary"].as_str()) {
                let handoff = self.primary_handoff.ui(ui, Path::new(folder), (guide, prompt), "primary", &mut self.candidate);
                self.controls["handoff_primary"] = rect(handoff.button);
                record_handoff(&mut self.trial, "primary", &handoff);
            }
            let mut copy_primary = None;
            let primary = ui.collapsing("整图参考与提示词", |ui| {
                if let Some(path) = guide_row(ui, &prepared["guide"], &prepared["prompts"]["primary"], "primary", &mut self.trial, &mut copy_primary) {
                    open = Some(HostAction::OpenImage { path });
                }
            });
            self.controls["primary_guide"] = rect(primary.header_response.rect);
            if let Some(copy) = copy_primary {
                self.controls["copy_primary_task"] = rect(copy);
            }
            let reference = picker(ui, "整图候选", &mut self.candidate, IMAGES,
                (&mut self.trial,output_root,"primary_candidate"),None).0;
            if self.candidate != previous_candidate {
                self.preview = None;
                self.pending_preview = None;
            }
            self.controls["candidate"] = rect(reference);
            let has_detail = prepared["detail_guide"].is_string();
            if has_detail {
                ui.collapsing("局部参考与提示词", |ui| {
                    if let (Some(guide), Some(prompt)) = (prepared["detail_guide"].as_str(), prepared["prompts"]["detail"].as_str()) {
                        let handoff = self.detail_handoff.ui(ui, Path::new(folder), (guide, prompt), "detail", &mut self.detail);
                        self.controls["handoff_detail"] = rect(handoff.button);
                        record_handoff(&mut self.trial, "detail", &handoff);
                    }
                    if let Some(path) = guide_row(ui, &prepared["detail_guide"], &prepared["prompts"]["detail"], "detail", &mut self.trial, &mut None) {
                        open = Some(HostAction::OpenImage { path });
                    }
                });
                let detail = picker(ui, "局部候选", &mut self.detail, IMAGES,
                    (&mut self.trial,output_root,"detail_candidate"),None).0;
                self.controls["detail"] = rect(detail);
                let preview = ui.add_enabled(Path::new(&self.candidate).is_absolute(),
                    egui::Button::new("先检查整图候选"));
                self.controls["review_primary"] = rect(preview.rect);
                if preview.clicked() {
                    self.preview = None;
                    self.output = None;
                    let path = Path::new(folder).join(format!("review-{}.png", stamp()));
                    self.pending_preview = Some(path.clone());
                    action = Some(json!({"op":RENDER,"job":folder,"candidate":self.candidate,"destination":path,"preview_only":true}));
                }
            }
            let render = ui.add_enabled(
                Path::new(&self.candidate).is_absolute() && (!has_detail || Path::new(&self.detail).is_absolute()),
                egui::Button::new("自动对位、回贴并导出"),
            );
            self.controls["render"] = rect(render.rect);
            if render.clicked() {
                let path = Path::new(folder).join(format!("finish-{}.png", stamp()));
                let detail = has_detail.then_some(&self.detail);
                self.output = None;
                action = Some(json!({"op":RENDER,"job":folder,"candidate":self.candidate,"detail_candidate":detail,"destination":path}));
            }
        }
        if let Some(HostAction::OpenComparison { path }) = &open {
            self.trial.event("comparison_opened", json!({"artifact":path.file_name().and_then(|name|name.to_str())}));
        }
        if self.preview.is_none() && self.output.is_none() {
            self.inline_review = InlineReview::default();
        }
        (action, open)
    }
}
