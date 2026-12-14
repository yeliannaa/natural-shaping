use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use egui::{Color32, Pos2, Rect, Ui, Vec2};
use image::ImageDecoder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use super::image_handoff::ImageHandoff;
use super::inline_review::{InlineReview, page_path};

mod draft;
use draft::{Draft, Geometry, ToneRegions};

pub const PREPARE: &str = "photo_workflow_prepare";
pub const READ: &str = "photo_workflow_read";
pub const RENDER: &str = "photo_workflow_render";
pub const ACCEPT: &str = "photo_workflow_accept_preview";

type Box4 = [f64; 4];
const MAX_TARGETS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool { Crop, Target, ExtraTarget, Protect, Review, FaceNeckLight, ArmLight, BackgroundLight, ImageContext }

struct Preview {
    source: String,
    sha256: String,
    size: [u32; 2],
    texture: egui::TextureHandle,
}

pub struct PhotoWorkflow {
    source: String,
    subject: String,
    preview: Option<Preview>,
    tool: Tool,
    anchor: Option<Pos2>,
    first_corner: Option<[f32; 2]>,
    crop: Option<Box4>,
    target: Option<Box4>,
    extra_targets: Vec<Box4>,
    direction: String,
    tone_regions: ToneRegions,
    image_context: Option<Box4>,
    gentle_darkening: Vec<usize>,
    review: Option<Box4>,
    protect: Vec<Box4>,
    reviewed: bool,
    job: String,
    candidate: String,
    image_handoff: ImageHandoff,
    region_strengths: Vec<u8>,
    manual_strengths: bool,
    waiting_job: Option<PathBuf>,
    plan: Option<Value>,
    waiting_preview: Option<String>,
    alignment_preview: Option<String>,
    staged: Option<Value>,
    finished: Option<Value>,
    inline_review: InlineReview,
    error: String,
    draft_status: String,
    controls: Value,
}

impl Default for PhotoWorkflow {
    fn default() -> Self {
        Self {
            source: String::new(), subject: "portrait".into(), preview: None, tool: Tool::Crop, anchor: None, first_corner: None,
            crop: None, target: None, extra_targets: Vec::new(), direction: String::new(), gentle_darkening: Vec::new(),
            tone_regions: ToneRegions::default(), image_context: None,
            review: None, protect: vec![], reviewed: false,
            job: String::new(), candidate: String::new(), image_handoff: ImageHandoff::default(),
            region_strengths: Vec::new(), manual_strengths: false, waiting_job: None, plan: None,
            waiting_preview: None, alignment_preview: None, staged: None, finished: None,
            inline_review: InlineReview::default(), error: String::new(),
            draft_status: String::new(), controls: Value::Null,
        }
    }
}

fn input(ui: &mut Ui, label: &str, field: &mut String, ext: &[&str]) -> (Rect, Rect, bool) {
    ui.horizontal(|ui| {
        ui.label(label);
        let response = ui.add(egui::TextEdit::singleline(field).desired_width(405.0));
        let browse = ui.button("选取…");
        let mut selected = false;
        if browse.clicked()
            && let Some(path) = rfd::FileDialog::new().add_filter(label, ext).pick_file()
        {
            *field = path.display().to_string();
            selected = true;
        }
        (response.rect, browse.rect, selected)
    }).inner
}

fn coords(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y])
}

fn comparison_buttons(ui: &mut Ui, controls: &mut Value, result: &Value, image: &Path, prefix: &str)
    -> Option<super::HostAction>
{
    let mut open = None;
    for (key, label) in [("full", "浏览器看全图"), ("detail", "浏览器看局部")] {
        let Some(path) = page_path(image, key) else { continue; };
        if result["comparisons"][key].as_str().map(Path::new) == Some(path.as_path()) {
            let button = ui.button(label);
            controls[format!("{prefix}{key}")] = coords(button.rect);
            if button.clicked() { open = Some(super::HostAction::OpenComparison { path }); }
        }
    }
    open
}

fn unique() -> String {
    format!("{:x}-{:x}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |epoch| epoch.as_nanos()))
}

fn read_preview(ui: &Ui, path: &str, expected_sha256: Option<&str>) -> Result<Preview, String> {
    let metadata = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > 96_000_000 {
        return Err("请选择不超过 96 MB 的 JPEG 或 PNG 原片。".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    if expected_sha256.is_some_and(|expected| expected != sha256) {
        return Err("方案与原片不匹配。请确认原片文件没有被替换。".into());
    }
    let image_reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = image_reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let (w,h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > 24_000_000 {
        return Err("预设修图暂支持不超过 2400 万像素。".into());
    }
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    let size = [image.width(), image.height()];
    let sample = image.thumbnail(820, 820).to_rgba8();
    let (w,h) = sample.dimensions();
    let color = egui::ColorImage::from_rgba_unmultiplied([w as usize,h as usize],sample.as_raw());
    Ok(Preview {
        source: path.into(), sha256, size,
        texture: ui.ctx().load_texture("photo-workflow-locator", color, egui::TextureOptions::LINEAR),
    })
}

impl PhotoWorkflow {
    fn geometry(&self) -> Geometry {
        Geometry {
            crop: self.crop, target: self.target, extra_targets: self.extra_targets.clone(),
            protect: self.protect.clone(), review: self.review, direction: self.direction.clone(),
            tone_regions: self.tone_regions.clone(), image_context: self.image_context,
            gentle_darkening: self.gentle_darkening.clone(),
        }
    }

    fn load_draft(&mut self, ui: &Ui, path: &Path) -> Result<(), String> {
        let draft = Draft::read(path)?;
        let source = draft.source.to_str().ok_or("无法读取方案中的原片路径。")?;
        let preview = read_preview(ui, source, Some(&draft.source_sha256))?;
        draft.validate(preview.size)?;

        self.clear_geometry();
        self.source = preview.source.clone();
        self.preview = Some(preview);
        self.subject = draft.subject_kind;
        self.crop = draft.plan.crop;
        self.target = draft.plan.target;
        self.extra_targets = draft.plan.extra_targets;
        self.protect = draft.plan.protect;
        self.review = draft.plan.review;
        self.direction = draft.plan.direction;
        self.tone_regions = draft.plan.tone_regions;
        self.image_context = draft.plan.image_context;
        self.gentle_darkening = draft.plan.gentle_darkening;
        self.tool = Tool::Crop;
        self.job.clear();
        Ok(())
    }

    fn save_draft(&self, preview: &Preview, path: &Path) -> Result<(), String> {
        let draft = Draft::new(PathBuf::from(&preview.source), preview.sha256.clone(),
            self.subject.clone(), self.geometry());
        draft.validate(preview.size)?;
        draft.write(path)
    }

    pub fn inspect(&self) -> Value {
        json!({"controls":self.controls,"subject_kind":self.subject, "confirmed":self.reviewed,"return_preview_ready":self.staged.is_some(),
               "inline_review":self.inline_review.inspect(),
               "region_strengths":self.region_strengths, "manual_strengths":self.manual_strengths,
               "gentle_darkening":self.gentle_darkening,
               "tone_regions":self.tone_regions,"image_context":self.image_context,
               "geometry":{"crop":self.crop,"target":self.target,"extra_targets":self.extra_targets,
                           "protect":self.protect,"review":self.review}})
    }

    pub(crate) fn has_inline_review(&self) -> bool {
        self.staged.as_ref().or(self.finished.as_ref())
            .and_then(|value| value["comparison_sha256"].as_object())
            .is_some_and(|pages| !pages.is_empty())
    }

    fn clear_geometry(&mut self) {
        if matches!(self.tool, Tool::ExtraTarget|Tool::Protect|Tool::ImageContext) {
            self.tool=Tool::Target;
        }
        self.anchor = None;
        self.first_corner = None;
        self.crop = None;
        self.target = None;
        self.extra_targets.clear();
        self.direction.clear();
        self.tone_regions = ToneRegions::default();
        self.image_context = None;
        self.gentle_darkening.clear();
        self.protect.clear();
        self.review = None;
        self.reviewed = false;
        self.draft_status.clear();
        self.clear_prepared();
    }

    fn clear_prepared(&mut self) {
        self.waiting_job = None;
        self.plan = None;
        self.finished = None;
        self.candidate.clear();
        self.image_handoff = ImageHandoff::default();
        self.region_strengths.clear();
        self.manual_strengths = false;
        self.alignment_preview = None;
        self.clear_return_preview();
    }

    fn clear_return_preview(&mut self) {
        self.waiting_preview = None;
        self.staged = None;
    }

    pub fn update(&mut self, response: &Value) {
        let result = &response["result"];
        if result["job"].as_str().map(Path::new) != self.waiting_job.as_deref() { return; }
        if result["job"].is_string() && result["geometry"].is_object() {
            let job = Path::new(result["job"].as_str().unwrap());
            self.job = job.join("photo-workflow.json").display().to_string();
            self.plan = Some(result.clone());
            let count = result["geometry"]["targets"].as_array().map_or(0, Vec::len);
            if self.region_strengths.len() != count {
                self.region_strengths = vec![100;count];
                self.manual_strengths = false;
            }
            if let Some(expected) = self.waiting_preview.as_deref()
                && result["preview_id"].as_str() == Some(expected)
                && result["sha256"].as_str().is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                && let Some(path) = result["preview"].as_str().map(Path::new)
                && path.parent() == Some(job)
                && path.file_stem().and_then(|stem| stem.to_str()).and_then(|stem| stem.strip_prefix("review-")) == Some(expected)
            {
                if !self.manual_strengths
                    && let Some(strengths) = result["checks"]["color"]["region_strengths"].as_array()
                    && strengths.len() == count
                {
                    for (current, value) in self.region_strengths.iter_mut().zip(strengths) {
                        if let Some(fraction) = value.as_f64().filter(|n| (0.0..=1.0).contains(n)) {
                            *current = (fraction*100.0).round() as u8;
                        }
                    }
                }
                self.staged = Some(result.clone());
                self.alignment_preview = result["checks"]["registration_reused"].is_boolean().then(|| expected.to_owned());
                self.waiting_preview = None;
            }
            if let Some(path) = result["destination"].as_str()
                && Path::new(path).parent() == Some(job)
                && Path::new(path).file_name().and_then(|name|name.to_str()).is_some_and(|name|name.starts_with("finish-"))
            {
                self.finished = Some(result.clone());
                self.clear_return_preview();
            }
        }
    }

    fn mark(&mut self, bounds: Box4) {
        match self.tool {
            Tool::Crop => self.crop=Some(bounds),
            Tool::Target => self.target=Some(bounds),
            Tool::ExtraTarget if self.target.is_some() && self.extra_targets.len() < MAX_TARGETS-1 => self.extra_targets.push(bounds),
            Tool::Protect if self.protect.len() < 12 => self.protect.push(bounds),
            Tool::Review => self.review=Some(bounds),
            Tool::FaceNeckLight => self.tone_regions.face_neck = Some(bounds),
            Tool::ArmLight => self.tone_regions.arm = Some(bounds),
            Tool::BackgroundLight => self.tone_regions.background = Some(bounds),
            Tool::ImageContext if self.target.is_some() => self.image_context = Some(bounds),
            _=>return,
        }
        self.reviewed = false;
        self.clear_prepared();
    }

    fn image_box(&mut self, ui: &mut Ui) {
        let Some(preview) = &self.preview else { return; };
        let natural = preview.texture.size_vec2();
        let visible_height = ui.clip_rect().bottom()-ui.cursor().min.y-ui.spacing().item_spacing.y;
        let max_height = visible_height.clamp(180.0,370.0);
        let scale = (ui.available_width().min(660.0)/natural.x).min(max_height/natural.y).min(1.0);
        let size = natural*scale;
        let widget = egui::Image::new((preview.texture.id(),size)).sense(egui::Sense::click_and_drag());
        let response = ui.add(widget);
        let canvas = response.rect;
        self.controls["canvas"] = coords(canvas);
        if response.drag_started() {
            self.anchor = ui.input(|state| state.pointer.press_origin());
            self.first_corner = None;
        }
        let point = |f:[f32;2]| canvas.left_top()+Vec2::new(f[0]*canvas.width(),f[1]*canvas.height());
        let relative = |p:Pos2| [(p.x-canvas.min.x)/canvas.width(),(p.y-canvas.min.y)/canvas.height()];
        let corners = |bounds:Box4| {
            let [left, top, right, bottom] = bounds.map(|edge| edge as f32);
            Rect::from_min_max(point([left, top]), point([right, bottom]))
        };
        let draw = |bounds:Box4,color:Color32| {
            ui.painter().rect_stroke(corners(bounds),0.0,egui::Stroke::new(2.0,color),egui::StrokeKind::Inside);
        };
        if let Some(b) = self.crop { draw(b,Color32::LIGHT_BLUE); }
        if let Some(b) = self.image_context { draw(b,Color32::from_rgb(194, 142, 255)); }
        for &bounds in self.tone_regions.iter() { draw(bounds,Color32::from_rgb(79, 211, 238)); }
        for (index,bounds) in self.target.iter().chain(&self.extra_targets).enumerate() {
            draw(*bounds,Color32::LIGHT_GREEN);
            if !self.extra_targets.is_empty() {
                ui.painter().text(corners(*bounds).min+Vec2::splat(3.0), egui::Align2::LEFT_TOP,
                    (index+1).to_string(), egui::FontId::proportional(12.0), Color32::LIGHT_GREEN);
            }
        }
        if let Some(b) = self.review { draw(b,Color32::YELLOW); }
        for bounds in &self.protect { draw(*bounds,Color32::LIGHT_RED); }
        if let Some(anchor) = self.first_corner {
            ui.painter().circle_filled(point(anchor), 3.0, Color32::WHITE);
        }
        if let Some(cursor) = response.interact_pointer_pos() {
            let (start, commit) = if response.clicked() {
                match self.first_corner.take() {
                    Some(anchor) => (Some(point(anchor)), true),
                    None => {
                        self.first_corner = Some(relative(cursor));
                        (None, false)
                    }
                }
            } else {
                (self.anchor, response.drag_stopped())
            };
            let clamp = |p:Pos2| Pos2::new(p.x.clamp(canvas.min.x,canvas.max.x),p.y.clamp(canvas.min.y,canvas.max.y));
            if let Some(anchor) = start {
                let region = Rect::from_two_pos(clamp(anchor),clamp(cursor));
                let [x0,y0] = relative(region.min);
                let [x1,y1] = relative(region.max);
                let bounds = [x0,y0,x1,y1].map(f64::from);
                draw(bounds,Color32::WHITE);
                if commit && region.width() >= 4.0 && region.height() >= 4.0 {
                    self.mark(bounds);
                }
            }
        }
        if response.drag_stopped() { self.anchor=None; }
    }

    fn prepare_ui(&mut self, ui: &mut Ui, project_root: &Path, library_root: &Path) -> Option<Value> {
        const IMAGES: &[&str] = &["png","jpg","jpeg"];
        let mut req = None;
        ui.horizontal(|ui| {
            for (kind,label) in [("portrait","真人／Cos"),("figurine","手办")] {
                let btn = ui.selectable_label(self.subject == kind, label);
                self.controls[kind] = coords(btn.rect);
                if btn.clicked() && self.subject != kind {
                    self.subject = kind.into();
                    self.clear_geometry();
                    self.tool = Tool::Crop;
                }
            }
        });
        ui.small(if self.subject=="figurine" {"载入常用手办预设，处理裁切与原片光色。"} else {"载入常用真人预设，按本图划定需要处理和保护的位置。"});
        let old_source = self.source.clone();
        let (source_rect, browse, selected) = input(ui,"原片",&mut self.source,IMAGES);
        self.controls["source"] = coords(source_rect);
        self.controls["source_browse"] = coords(browse);
        if old_source != self.source {
            self.preview = None;
            self.clear_geometry();
            self.error.clear();
        }
        let (inspect, import, save) = ui.horizontal_wrapped(|ui| {
            let inspect = ui.add_enabled(Path::new(&self.source).is_absolute(), egui::Button::new("读取原片"));
            let import = ui.button("导入本图方案…");
            let save = ui.add_enabled(self.preview.is_some(), egui::Button::new("保存本图方案…"));
            (inspect, import, save)
        }).inner;
        self.controls["inspect"] = coords(inspect.rect);
        self.controls["import_draft"] = coords(import.rect);
        self.controls["save_draft"] = coords(save.rect);
        if inspect.clicked() || (selected && self.preview.is_none()) {
            match read_preview(ui,&self.source,None) {
                Ok(preview) => {
                    self.preview = Some(preview);
                    self.clear_geometry();
                    self.error.clear();
                }
                Err(err) => {
                    self.preview=None;
                    self.error=err;
                }
            }
        }
        if import.clicked() && let Some(path) = rfd::FileDialog::new().add_filter("本图方案", &["json"]).pick_file() {
            self.draft_status = match self.load_draft(ui,&path) {
                Ok(()) => {
                    self.error.clear();
                    "已载入本图方案，请核对画面。".into()
                }
                Err(error) => error,
            };
        }
        if save.clicked() && let Some(preview) = &self.preview {
            let source = Path::new(&preview.source);
            let name = source.file_stem().and_then(|name| name.to_str()).unwrap_or("照片");
            let mut dialog = rfd::FileDialog::new().add_filter("本图方案", &["json"])
                .set_file_name(format!("{name}-方案.json"));
            if let Some(folder) = source.parent() { dialog = dialog.set_directory(folder); }
            if let Some(path) = dialog.save_file() {
                self.draft_status = self.save_draft(preview, &path)
                    .err().unwrap_or_else(|| "本图方案已保存。".into());
            }
        }
        if !self.draft_status.is_empty() { ui.small(&self.draft_status); }
        if self.preview.as_ref().is_some_and(|p|p.source==self.source) {
            ui.horizontal_wrapped(|ui| {
                for (tool, key, label) in [(Tool::Crop,"crop","裁切"),(Tool::Target,"target","模型修复范围"),
                    (Tool::ExtraTarget,"extra_target","追加修复范围"),
                    (Tool::Protect,"protect","保护范围"),(Tool::Review,"review","局部对照")] {
                    if self.subject=="figurine" && matches!(tool,Tool::Target|Tool::ExtraTarget|Tool::Protect) { continue; }
                    if self.target.is_none() && matches!(tool,Tool::ExtraTarget|Tool::Protect) { continue; }
                    let btn = ui.selectable_value(&mut self.tool,tool,label);
                    self.controls[key] = coords(btn.rect);
                    if btn.clicked() { self.first_corner = None; }
                }
                if self.target.is_some() {
                    let context = ui.selectable_value(&mut self.tool,Tool::ImageContext,"Image 参考裁片")
                        .on_hover_text("手动画框后，只把框内像素交给 Image。留出桌沿等对位参照。");
                    self.controls["image_context_tool"] = coords(context.rect);
                    if context.clicked() { self.first_corner = None; }
                    if self.image_context.is_some() && ui.button("撤回参考裁片").clicked() {
                        self.image_context = None;
                        self.first_corner = None;
                        self.reviewed = false;
                        self.clear_prepared();
                    }
                }
                if self.target.is_some() && ui.button("撤回修复框").clicked() {
                    if self.extra_targets.pop().is_none() {
                        self.target=None;
                        self.protect.clear();
                        self.direction.clear();
                        self.image_context = None;
                        self.tool=Tool::Target;
                    }
                    let count = usize::from(self.target.is_some()) + self.extra_targets.len();
                    self.gentle_darkening.retain(|index| *index <= count);
                    self.first_corner=None;
                    self.reviewed=false;
                    self.clear_prepared();
                }
                if ui.button("清除标记").clicked() { self.clear_geometry(); }
            });
            if self.subject == "portrait" {
                ui.horizontal_wrapped(|ui| {
                    for (tool,key,label,marked) in [
                        (Tool::FaceNeckLight,"face_neck_light","脸颈补光",self.tone_regions.face_neck.is_some()),
                        (Tool::ArmLight,"arm_light","手臂匀色",self.tone_regions.arm.is_some()),
                        (Tool::BackgroundLight,"background_light","背景退后",self.tone_regions.background.is_some()),
                    ] {
                        let label = if marked { format!("✓ {label}") } else { label.into() };
                        let button = ui.selectable_value(&mut self.tool,tool,label);
                        self.controls[key] = coords(button.rect);
                        if button.clicked() { self.first_corner = None; }
                    }
                    if !self.tone_regions.is_empty() && ui.button("清除分区光色").clicked() {
                        self.tone_regions = ToneRegions::default();
                        self.first_corner = None;
                        self.reviewed = false;
                        self.clear_prepared();
                    }
                });
            }
            if self.target.is_some() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("本图要求");
                    let direction = ui.add(egui::TextEdit::singleline(&mut self.direction)
                        .hint_text("可按序号填写各修复区域的要求")
                        .char_limit(600).desired_width(530.0));
                    self.controls["direction"] = coords(direction.rect);
                    if direction.changed() {
                        self.reviewed=false;
                        self.clear_prepared();
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("轻压暗");
                    for index in 1..=1+self.extra_targets.len() {
                        let mut enabled = self.gentle_darkening.contains(&index);
                        let control = ui.checkbox(&mut enabled, format!("{index} 号区"))
                            .on_hover_text("限制此区的平均压暗幅度，其他区域沿用原回贴。");
                        self.controls[format!("gentle_darkening_{index}")] = coords(control.rect);
                        if control.changed() {
                            if enabled {
                                self.gentle_darkening.push(index);
                                self.gentle_darkening.sort_unstable();
                            } else {
                                self.gentle_darkening.retain(|saved| *saved!=index);
                            }
                            self.reviewed=false;
                            self.clear_prepared();
                        }
                    }
                });
            }
            let prep = ui.horizontal_wrapped(|ui| {
                let approved = ui.checkbox(&mut self.reviewed,"已核对本张照片的构图和处理范围");
                self.controls["confirm"] = coords(approved.rect);
                ui.add_enabled(self.reviewed,egui::Button::new(if self.target.is_some() {
                    "载入常用预设并准备模型输入"
                } else {
                    "载入常用预设并准备光色"
                }))
            }).inner;
            self.controls["prepare"] = coords(prep.rect);
            if prep.clicked() && let Some(preview) = &self.preview {
                if let Err(err) = std::fs::create_dir_all(project_root) {
                    self.error = format!("无法创建项目目录。{err}");
                } else {
                    self.error.clear();
                    let folder = project_root.join(format!("photo-{}",unique()));
                    self.waiting_job=Some(folder.clone());
                    self.plan=None;
                    self.finished=None;
                    self.candidate.clear();
                    self.region_strengths.clear();
                    self.manual_strengths = false;
                    self.alignment_preview = None;
                    req=Some(json!({"op":PREPARE,"job":folder,"source":self.source,"source_sha256":preview.sha256,
                        "subject_kind":self.subject,"library_root":library_root,"plan":self.geometry()}));
                    self.clear_return_preview();
                }
            }
            ui.small("拖动或点击两个对角来标记。");
            self.image_box(ui);
        }
        if !self.error.is_empty() { ui.label(&self.error); }
        ui.separator();
        self.controls["job"] = coords(input(ui,"恢复已有任务",&mut self.job,&["json"]).0);
        let read = ui.add_enabled(Path::new(&self.job).is_absolute() &&
            Path::new(&self.job).file_name().and_then(|n|n.to_str())==Some("photo-workflow.json"),
            egui::Button::new("恢复任务"));
        self.controls["read"] = coords(read.rect);
        if read.clicked() && let Some(folder) = Path::new(&self.job).parent() {
            self.waiting_job = Some(folder.into());
            self.plan = None;
            self.finished = None;
            self.candidate.clear();
            self.image_handoff = ImageHandoff::default();
            self.region_strengths.clear();
            self.manual_strengths = false;
            self.alignment_preview = None;
            req=Some(json!({"op":READ,"job":folder}));
            self.clear_return_preview();
        }
        req
    }

    pub fn ui(&mut self, ui: &mut Ui, project_root: &Path, library_root: &Path) -> (Option<Value>,Option<super::HostAction>) {
        self.controls = json!({});
        ui.heading("预设修图");
        if self.plan.is_none() { return (self.prepare_ui(ui,project_root,library_root), None); }
        let mut req = None;
        let mut open = None;
        let (new, edit) = ui.horizontal(|ui| {
            let fresh = ui.button("处理另一张");
            self.controls["new_photo"] = coords(fresh.rect);
            let edit = self.preview.is_some() && ui.button("修改范围").clicked();
            (fresh.clicked(), edit)
        }).inner;
        if new {
            self.source.clear();
            self.job.clear();
            self.preview = None;
            self.clear_geometry();
        } else if edit {
            self.reviewed = false;
            self.clear_prepared();
        }
        if let Some(plan) = &self.plan {
            let job = plan["job"].clone();
            let subject = if plan["subject_kind"]=="figurine" {"手办"} else {"真人／Cos"};
            ui.label(format!("{}  ·  {}  ·  {}",subject,
                plan["preset"].as_str().unwrap_or_default(),plan["delivery"]["format"].as_str().unwrap_or_default()));
            let needed = plan["needs_candidate"]==true;
            let preview_first = needed || plan["geometry"]["tone_regions"].is_object();
            let gentle = plan["gentle_darkening"].as_array().is_some_and(|zones| !zones.is_empty());
            let adjustable = self.region_strengths.len() > 1 || gentle;
            if needed {
                let previous = self.candidate.clone();
                if let (Some(folder), Some(guide), Some(prompt)) = (
                    job.as_str(), plan["guide"].as_str(), plan["prompt"].as_str(),
                ) {
                    let handoff = self.image_handoff.ui(ui, Path::new(folder), (guide, prompt), "preset", &mut self.candidate);
                    self.controls["image_handoff"] = coords(handoff.button);
                }
                ui.horizontal(|ui| {
                    if let (Some(guide),Some(prompt)) = (plan["guide"].as_str(),plan["prompt"].as_str()) {
                        let copy = ui.button("复制 Image 任务");
                        self.controls["copy_image_task"] = coords(copy.rect);
                        if copy.clicked() {
                            super::copy_image_task(ui,guide,prompt);
                        }
                    }
                    if ui.button("打开模型参考图").clicked() {
                        open=plan["guide"].as_str().map(|path| super::HostAction::OpenImage { path: path.into() });
                    }
                });
                let (field, picker, _) = input(ui,"候选结果",&mut self.candidate,&["png","jpg","jpeg"]);
                self.controls["candidate"] = coords(field);
                self.controls["candidate_browse"] = coords(picker);
                if self.candidate != previous {
                    self.clear_return_preview();
                    self.alignment_preview = None;
                    self.finished = None;
                    if !self.manual_strengths { self.region_strengths.fill(100); }
                }
                if adjustable {
                    let panel = egui::CollapsingHeader::new("各区回贴强度").id_salt("photo-region-strengths").show(ui, |ui| {
                        let mut changed = false;
                        for (index, strength) in self.region_strengths.iter_mut().enumerate() {
                            let slider = ui.add(egui::Slider::new(strength, 0..=100).suffix("%").text(format!("{} 号修复区",index+1)));
                            self.controls[format!("region_strength_{}",index+1)] = coords(slider.rect);
                            changed |= slider.changed();
                        }
                        if self.region_strengths.iter().all(|strength| *strength == 0) {
                            ui.small("至少保留一个修复区的回贴强度。");
                        }
                        changed
                    });
                    self.controls["region_strengths_panel"] = coords(panel.header_response.rect);
                    if panel.body_returned == Some(true) {
                        self.manual_strengths = true;
                        self.clear_return_preview();
                        self.finished = None;
                    }
                }
            }
            let active_region = self.region_strengths.is_empty() || self.region_strengths.iter().any(|strength| *strength > 0);
            let (render, automatic) = ui.horizontal_wrapped(|ui| {
                let valid = Path::new(&self.candidate).is_absolute();
                let render = ui.add_enabled(!needed || (valid && active_region),egui::Button::new(
                    if needed {"自动回贴并预览"} else if preview_first {"预览分区光色"} else {"确认导出"}
                ));
                let mut automatic = false;
                if gentle && valid && self.manual_strengths {
                    let btn = ui.button("重新按轻压暗预览");
                    self.controls["return_to_gentle"] = coords(btn.rect);
                    automatic = btn.clicked();
                }
                (render, automatic)
            }).inner;
            self.controls["render"] = coords(render.rect);
            let mut render_requested = render.clicked() || automatic;
            if automatic {
                self.region_strengths.fill(100);
                self.manual_strengths = false;
            }
            if needed && self.staged.is_some() && adjustable {
                ui.horizontal_wrapped(|ui| {
                    for (index, strength) in self.region_strengths.iter_mut().enumerate() {
                        let next = if *strength > 60 { 60 } else { 100 };
                        let action = ui.button(format!("{} 号区 {strength}% → {next}% 并预览", index+1));
                        self.controls[format!("region_quick_{}", index+1)] = coords(action.rect);
                        if action.clicked() {
                            *strength = next;
                            self.manual_strengths = true;
                            render_requested = true;
                        }
                    }
                });
            }
            if render_requested {
                self.finished=None;
                self.clear_return_preview();
                let id = unique();
                if preview_first { self.waiting_preview = Some(id.clone()); }
                let mut render_req = json!({"op":RENDER,"job":job,"export_id":id,"candidate":needed.then_some(&self.candidate),"preview_only":preview_first});
                if needed && let Some(previous) = &self.alignment_preview {
                    render_req["reuse_preview_id"] = json!(previous);
                }
                if needed && self.manual_strengths {
                    render_req["region_strengths"] = json!(self.region_strengths.iter().map(|strength| f64::from(*strength) / 100.0).collect::<Vec<_>>());
                }
                req=Some(render_req);
            }
        }
        if let Some(staged) = &self.staged {
            let preview = Path::new(staged["preview"].as_str().unwrap_or_default());
            self.inline_review.toolbar(ui, &mut self.controls, preview, staged, "局部");
            let accept = ui.horizontal_wrapped(|ui| {
                let accept = ui.button("确认本版并导出");
                open = comparison_buttons(ui, &mut self.controls, staged, preview, "preview_").or(open.take());
                accept
            }).inner;
            self.controls["accept"] = coords(accept.rect);
            if accept.clicked() {
                req=Some(json!({"op":ACCEPT,"job":staged["job"],"preview_id":staged["preview_id"],"preview_sha256":staged["sha256"]}));
            }
            if staged["comparison_errors"].as_object().is_some_and(|errors| !errors.is_empty())
                && ui.button("打开预览图").clicked()
            {
                open = Some(super::HostAction::OpenImage { path: preview.to_string_lossy().into_owned() });
            }
            self.inline_review.show(ui, &mut self.controls);
        }
        if let Some(finished)=&self.finished {
            let destination = finished["destination"].as_str().unwrap_or_default();
            self.inline_review.toolbar(ui, &mut self.controls, Path::new(destination), finished, "局部");
            ui.horizontal_wrapped(|ui| {
                if ui.button("打开成品").clicked() {
                    open=Some(super::HostAction::OpenImage { path: destination.into() });
                }
                open = comparison_buttons(ui, &mut self.controls, finished, Path::new(destination), "").or(open.take());
            });
            if finished["comparison_errors"].as_object().is_some_and(|errors| !errors.is_empty()) {
                ui.label("成品已保存，有对照页面生成失败。");
            }
            self.inline_review.show(ui, &mut self.controls);
        }
        if self.staged.is_none() && self.finished.is_none() {
            self.inline_review = InlineReview::default();
        }
        (req,open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_draft_round_trips_and_keeps_review_local_to_the_workbench() {
        let folder = std::env::temp_dir().join(format!("photo-draft-test-{}", unique()));
        std::fs::create_dir(&folder).unwrap();
        let source = folder.join("portrait.png");
        image::RgbImage::from_pixel(100, 80, image::Rgb([24, 56, 80])).save(&source).unwrap();
        let sha = format!("{:x}", Sha256::digest(std::fs::read(&source).unwrap()));
        let plan = folder.join("plan.json");
        let saved = folder.join("saved.json");
        let wrong = folder.join("wrong.json");
        let figurine = folder.join("figurine.json");
        let recipe = || Geometry {
            target: Some([0.12, 0.12, 0.40, 0.46]), extra_targets: vec![[0.50, 0.50, 0.95, 0.95]],
            protect: vec![[0.20, 0.20, 0.24, 0.35]], review: Some([0.1, 0.1, 0.45, 0.47]),
            direction: "保留妆发".into(), ..Default::default()
        };
        Draft::new(source.clone(), sha.clone(), "portrait".into(), recipe()).write(&plan).unwrap();
        Draft::new(source.clone(), "0".repeat(64), "portrait".into(), recipe()).write(&wrong).unwrap();
        Draft::new(source.clone(), sha, "figurine".into(), recipe()).write(&figurine).unwrap();

        let ctx = egui::Context::default();
        let mut ui_state = PhotoWorkflow { reviewed: true, ..Default::default() };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui_state.load_draft(ui, &plan).unwrap();
            assert!(!ui_state.reviewed);
            let expected = json!(recipe());
            assert_eq!(json!(ui_state.geometry()), expected);
            assert!(ui_state.load_draft(ui, &wrong).is_err());
            assert!(ui_state.load_draft(ui, &figurine).is_err());
            assert_eq!(json!(ui_state.geometry()), expected);
            ui_state.save_draft(ui_state.preview.as_ref().unwrap(), &saved).unwrap();
            ui_state.load_draft(ui, &saved).unwrap();
            assert_eq!(json!(ui_state.geometry()), expected);
            assert!(!ui_state.reviewed);
        });
        output.textures_delta.clear();
        for file in [source, plan, saved, wrong, figurine] { std::fs::remove_file(file).unwrap(); }
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn landscape_preview_keeps_its_bottom_edge_inside_the_visible_workbench() {
        let ctx = egui::Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 560.0));
        let preview = Preview {
            source: String::new(),
            sha256: String::new(),
            size: [820, 617],
            texture: ctx.load_texture(
                "landscape-preview", egui::ColorImage::filled([820, 617], Color32::WHITE),
                egui::TextureOptions::LINEAR,
            ),
        };
        let mut workbench = PhotoWorkflow { preview: Some(preview), ..Default::default() };
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(viewport), ..Default::default() }, |ui| {
            ui.set_clip_rect(viewport);
            ui.add_space(245.0);
            workbench.image_box(ui);
            let canvas = &workbench.controls["canvas"];
            let bottom = canvas[3].as_f64().unwrap() as f32;
            assert!(bottom <= viewport.bottom() && bottom > viewport.bottom() - 12.0);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn quick_region_retry_only_changes_its_region_and_requires_a_fresh_review() {
        let ctx = egui::Context::default();
        let root = std::env::temp_dir();
        let mut workflow = PhotoWorkflow {
            candidate: root.join("candidate.png").display().to_string(),
            region_strengths: vec![100, 100],
            plan: Some(json!({"job":root,"needs_candidate":true})),
            alignment_preview: Some("initial".into()),
            staged: Some(json!({"job":root,"preview_id":"initial","sha256":"initial"})),
            ..Default::default()
        };
        let mut draw = |events| {
            let mut request = None;
            let mut output = ctx.run_ui(egui::RawInput {
                events, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 560.0))),
                ..Default::default()
            }, |ui| {
                request = workflow.ui(ui, &root, &root).0;
            });
            output.textures_delta.clear();
            (request, workflow.inspect())
        };
        let (_, initial) = draw(vec![]);
        let rect = initial["controls"]["region_quick_2"].as_array().unwrap();
        let at = |i:usize| rect[i].as_f64().unwrap() as f32;
        let pos = Pos2::new((at(0)+at(2))/2.0, (at(1)+at(3))/2.0);
        let pointer = |pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        let _ = draw(vec![egui::Event::PointerMoved(pos), pointer(true)]);
        let (request, current) = draw(vec![pointer(false)]);
        let request = request.unwrap();
        assert_eq!(request["op"], RENDER);
        assert_eq!(request["preview_only"], true);
        assert_eq!(request["reuse_preview_id"], "initial");
        assert_eq!(request["region_strengths"], json!([1.0, 0.6]));
        assert_eq!(current["return_preview_ready"], false);
        assert!(current["controls"].get("accept").is_none());
    }
}
