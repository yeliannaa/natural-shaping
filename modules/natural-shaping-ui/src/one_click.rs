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
        self.restore_recent = true;
        json!({"op":RECENT,"project_root":project_root})
    }

    pub(crate) fn update(&mut self, completed: &Value, ctx: &egui::Context, settings: &Settings) {
        let result = &completed["result"];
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

    pub(crate) fn ui(&mut self, ui: &mut Ui, projects: &Path) -> Option<Action> {
        self.controls = json!({});
        ui.heading("一键试修");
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
                    action = Some(Action::Request(json!({"op":EXPORT,"job":result["job"],
                        "expected_sha256":result["sha256"],"destination":path.with_extension("png")})));
                }
                edit = ui.button("调整要求再试").clicked();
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

fn coordinates(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y])
}
