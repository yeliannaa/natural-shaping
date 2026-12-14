use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Rect, Ui};
use serde_json::{Value, json};

use crate::inline_review::InlineReview;
use crate::{HostAction, Settings, run_core};

pub(crate) const PREVIEW: &str = "one_click_preview";
pub(crate) const REFINE: &str = "one_click_refine";
pub(crate) const RECENT: &str = "one_click_recent";
pub(crate) const EXPORT: &str = "one_click_export";
pub(crate) const HIGH_PREPARE: &str = "highp_prepare";
pub(crate) const HIGH_PREVIEW: &str = "highp_preview";
pub(crate) const HIGH_EXPORT: &str = "highp_export";

struct BackgroundRepair {
    response: mpsc::Receiver<Result<Value, String>>,
    cancel: Arc<AtomicBool>,
}

pub(crate) enum Action {
    Request(Value),
    OpenImage(HostAction),
    Manual,
}

#[derive(Default)]
pub(crate) struct OneClick {
    highp: bool,
    sketch: String,
    plan: String,
    pending_plan: Option<PathBuf>,
    prepared: Option<Value>,
    candidate: String,
    mask: String,
    feather: u32,
    source: String,
    instruction: String,
    job: Option<PathBuf>,
    result: Option<Value>,
    refined: Option<Value>,
    show_refined: bool,
    background: Option<BackgroundRepair>,
    repair_failed: bool,
    restore_recent: bool,
    saved: Option<String>,
    review: InlineReview,
    controls: Value,
}

impl OneClick {
    pub(crate) fn inspect(&self) -> Value {
        json!({"controls":self.controls, "inline_review":self.review.inspect(),
               "preview_ready":self.result.is_some(), "repair_pending":self.background.is_some(),
               "repair_ready":self.refined.is_some(), "saved":self.saved})
    }

    pub(crate) fn ready(&self) -> bool {
        self.result.is_some()
    }

    pub(crate) fn stop_repair(&mut self) {
        if let Some(work) = self.background.take() {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn recent_request(&mut self, project_root: &str) -> Value {
        self.highp = false;
        self.reset_plan();
        self.restore_recent = true;
        json!({"op":RECENT,"project_root":project_root})
    }

    pub(crate) fn update(&mut self, completed: &Value, ctx: &egui::Context, settings: &Settings) {
        let result = &completed["result"];
        if self.highp && result["stage"] == "highp_prepared"
            && let Some(job) = self.pending_plan.as_ref()
            && result["job"].as_str().map(Path::new) == Some(job.as_path())
            && result["input"].as_str().map(Path::new) == Some(job.join("before.png").as_path())
            && result["plan_digest"].as_str().is_some_and(|s| s.len() == 64)
        {
            self.prepared = Some(result.clone());
            self.pending_plan = None;
        }
        let restoring = self.restore_recent;
        if let Some(job) = result["job"].as_str().map(PathBuf::from)
            && (self.job.as_ref() == Some(&job) || restoring && job.parent() == Some(Path::new(&settings.project_root)))
            && result["preview"].as_str().map(Path::new) == Some(job.join("preview.png").as_path())
            && result["sha256"].as_str().is_some_and(|sha| sha.len() == 64)
            && (self.result.is_none() || restoring)
        {
            self.restore_recent = false;
            self.job = Some(job);
            self.result = Some(result.clone());
            if !restoring && result["image_status"] == "pending" {
                let request = json!({"op":REFINE, "job":result["job"],
                                    "expected_sha256":result["sha256"],"authorize_ai":true});
                let config = settings.clone();
                let repaint = ctx.clone();
                let cancel = Arc::new(AtomicBool::new(false));
                let worker_cancel = Arc::clone(&cancel);
                let (tx, response) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(run_core(&config, &request, &worker_cancel));
                    repaint.request_repaint();
                });
                self.background = Some(BackgroundRepair { response, cancel });
            }
        }
        let repair_result = self.background.as_ref().and_then(|work| match work.response.try_recv() {
            Ok(result) => Some(result.ok()),
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
            Err(mpsc::TryRecvError::Empty) => None,
        });
        if let Some(completed) = repair_result {
            self.background = None;
            if let Some(job) = &self.job
                && let Some(done) = completed
                && done["result"]["image_status"] == "used"
                && done["result"]["job"].as_str().map(Path::new) == Some(job.as_path())
                && done["result"]["preview"].as_str().map(Path::new) == Some(job.join("preview-local.png").as_path())
                && done["result"]["sha256"].as_str().is_some_and(|sha| sha.len() == 64)
            {
                self.refined = Some(done["result"].clone());
            } else {
                self.repair_failed = true;
            }
        }
        if let Some(path) = result["destination"].as_str()
            && result["sha256"].is_string()
            && [&self.result, &self.refined].iter().any(|shown|
                shown.as_ref().is_some_and(|shown| shown["sha256"] == result["sha256"]))
        {
            self.saved = Some(path.into());
        }
    }

    fn reset_plan(&mut self) {
        self.pending_plan = None;
        self.prepared = None;
        self.candidate.clear();
        self.mask.clear();
        self.feather = 0;
        self.job = None;
    }

    fn highp_ui(&mut self, ui: &mut Ui, projects: &Path) -> Option<Action> {
        let new_path = |prefix: &str| {
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |x| x.as_nanos());
            projects.join(format!("{prefix}-{stamp}-{}", std::process::id()))
        };
        if let Some(plan) = &self.prepared {
            ui.label(format!("已按草图裁切 {} × {}，原图裁框 {}",
                plan["dimensions"][0], plan["dimensions"][1], plan["crop"]));
            ui.label("将裁片与提示词交给当前会话的 Image。请先核对候选与原片对位。");
            ui.monospace(plan["input"].as_str().unwrap_or_default());
            if ui.button("复制修图提示词").clicked() {
                ui.ctx().copy_text(plan["prompt"].as_str().unwrap_or_default().to_owned());
            }
            let photos = ["jpg", "jpeg", "png", "webp"];
            let mut changed = pick_file(ui, "整图候选", &mut self.candidate, &photos);
            changed |= pick_file(ui, "可选灰度蒙版", &mut self.mask, &["png"]);
            ui.small("白色采用候选，黑色还原原片。留空时采用整幅候选，方案的硬保护始终生效。");
            changed |= ui.add(egui::Slider::new(&mut self.feather, 0..=256).text("向内羽化 px")).changed();
            if changed {
                self.job = None;
            }
            let valid = Path::new(self.candidate.trim()).is_absolute()
                && (self.mask.trim().is_empty() || Path::new(self.mask.trim()).is_absolute());
            if ui.add_enabled(valid, egui::Button::new("按保护区回贴并检查差异")).clicked() {
                let job = new_path("highp-review");
                self.job = Some(job.clone());
                return Some(Action::Request(json!({"op":HIGH_PREVIEW, "prepared":plan["job"],
                    "plan_digest":plan["plan_digest"], "candidate":self.candidate.trim(), "job":job,
                    "mask":(!self.mask.trim().is_empty()).then_some(self.mask.trim()), "feather":self.feather})));
            }
            if ui.button("换方案").clicked() {
                self.reset_plan();
            }
        } else {
            ui.label("使用已经确认的草图和方案。这里按原图像素裁切，不会自动上传或调用模型。");
            let photos = ["jpg", "jpeg", "png", "webp"];
            let mut changed = pick_file(ui, "原片", &mut self.source, &photos);
            changed |= pick_file(ui, "草图", &mut self.sketch, &photos);
            changed |= pick_file(ui, "已确认方案", &mut self.plan, &["json"]);
            if changed {
                self.reset_plan();
            }
            let valid = [&self.source, &self.sketch, &self.plan].iter().all(|s| Path::new(s.trim()).is_absolute());
            if ui.add_enabled(valid, egui::Button::new("准备整图高 P")).clicked() {
                let job = new_path("highp-input");
                self.pending_plan = Some(job.clone());
                self.restore_recent = false;
                return Some(Action::Request(json!({"op":HIGH_PREPARE, "source":self.source.trim(),
                    "sketch":self.sketch.trim(), "plan":self.plan.trim(), "job":job})));
            }
        }
        None
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, projects: &Path) -> Option<Action> {
        self.controls = json!({});
        if self.result.is_none() {
            let old = self.highp;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.highp, false, "一键试修");
                ui.selectable_value(&mut self.highp, true, "整图高 P");
            });
            if old != self.highp {
                self.reset_plan();
                self.restore_recent = false;
            }
            if self.highp {
                return self.highp_ui(ui, projects);
            }
        }
        ui.heading(if self.highp { "高 P 候选复核" } else { "一键试修" });
        let mut action = None;

        if self.refined.is_some() {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.show_refined, false, "首版光色");
                ui.selectable_value(&mut self.show_refined, true, "局部候选");
            });
        }
        if let Some(result) = if self.show_refined { &self.refined } else { &self.result } {
            let note = result["note"].as_str().unwrap_or_default();
            if !note.is_empty() {
                ui.label(note);
            }
            if self.background.is_some() {
                ui.small("光色预览已就绪，正在后台检查局部候选。");
            } else if self.repair_failed {
                ui.small("局部候选未通过校验，首版光色仍可使用。");
            }
            if let Some(path) = &self.saved {
                ui.small(format!("已另存到 {path}"));
            }
            let mut edit = false;
            let image = Path::new(result["preview"].as_str().unwrap_or_default());
            ui.horizontal_wrapped(|ui| {
                let save = ui.button("另存成片…");
                self.controls["save"] = coordinates(save.rect);
                if save.clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("PNG", &["png"])
                        .set_file_name("一键试修.png").save_file()
                {
                    let save_op = if result["stage"] == "highp_preview" { HIGH_EXPORT } else { EXPORT };
                    action = Some(Action::Request(json!({"op":save_op,"job":result["job"],
                        "expected_sha256":result["sha256"],"destination":path.with_extension("png")})));
                }
                edit = ui.button(if self.highp { "返回候选选择" } else { "调整要求再试" }).clicked();
                if result["comparison_sha256"].as_object().is_none_or(|pages| pages.len() < 2)
                    && ui.button("打开预览图").clicked()
                {
                    action = Some(Action::OpenImage(HostAction::OpenImage {
                        path: image.to_string_lossy().into_owned(),
                    }));
                }
            });
            if edit {
                self.stop_repair();
                self.result = None;
                self.refined = None;
                self.show_refined = false;
                self.repair_failed = false;
                self.saved = None;
                self.job = None;
                self.review = InlineReview::default();
                return None;
            }
            if result["comparison_sha256"].as_object().is_none_or(|pages| pages.len() < 2) {
                ui.small("部分对照未生成，预览仍可打开和另存。");
            }
            self.review.toolbar(ui, &mut self.controls, image, result, "局部");
            self.review.show(ui, &mut self.controls);
            return action;
        }

        ui.horizontal_wrapped(|ui| {
            ui.label("照片");
            let field = ui.add(egui::TextEdit::singleline(&mut self.source)
                .hint_text("选择一张 JPEG 或 PNG").desired_width(480.0));
            let browse = ui.button("选择照片…");
            self.controls["source"] = coordinates(field.rect);
            self.controls["source_browse"] = coordinates(browse.rect);
            if browse.clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("照片", &["jpg","jpeg","png"]).pick_file()
            {
                self.source = path.to_string_lossy().into_owned();
            }
        });
        let instruction = ui.add(egui::TextEdit::singleline(&mut self.instruction)
            .hint_text("选填，例如「冷一点，脸提亮，妆发别动」").char_limit(300).desired_width(530.0));
        self.controls["instruction"] = coordinates(instruction.rect);
        ui.small("Codex 分析本图的缩略图。需要局部修复时，Image 只接收对应裁片。");
        ui.horizontal_wrapped(|ui| {
            let run = ui.add_enabled(Path::new(self.source.trim()).is_absolute(), egui::Button::new("生成预览"));
            self.controls["generate"] = coordinates(run.rect);
            if run.clicked() {
                let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |x| x.as_nanos());
                let job = projects.join(format!("one-click-{stamp}-{}", std::process::id()));
                action = Some(Action::Request(json!({"op":PREVIEW,"source":self.source.trim(),"job":job,
                    "instruction":self.instruction.trim(),"authorize_ai":true})));
                self.job = Some(job);
                self.restore_recent = false;
            }
            if ui.link("手动预设修图").clicked() {
                action = Some(Action::Manual);
            }
        });
        action
    }
}

fn pick_file(ui: &mut Ui, label: &str, value: &mut String, extensions: &[&str]) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        let changed = ui.text_edit_singleline(value).changed();
        if ui.button(format!("选择{label}…")).clicked()
            && let Some(file) = rfd::FileDialog::new().add_filter(label, extensions).pick_file()
        {
            *value = file.to_string_lossy().into_owned();
            true
        } else {
            changed
        }
    }).inner
}

fn coordinates(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y])
}

#[cfg(test)]
#[path = "one_click_frozen_tests.rs"]
mod frozen_review_tests;
