use std::path::Path;
use egui::{Rect, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const OP: &str = "edge_return_export";

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Recipe {
    edge_width: u32,
    feather: u32,
    context: Option<[u32; 4]>,
    vertical: Option<[u32; 2]>,
    vertical_feather: u32,
    inset: u32,
}

impl Default for Recipe {
    fn default() -> Self {
        Self { edge_width: 128, feather: 32, context: None, vertical: None, vertical_feather: 0, inset: 0 }
    }
}

#[derive(Default)]
pub struct EdgeReturn {
    recipe: Recipe,
    base: String,
    candidate: String,
    destination: String,
    note: String,
    controls: Value,
    submitted: Option<Value>,
}

fn coordinates(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y])
}

fn file_field(ui: &mut Ui, label: &str, path: &mut String, save: bool) -> Rect {
    ui.horizontal(|ui| {
        ui.label(label);
        let field = ui.add(egui::TextEdit::singleline(path).desired_width(420.0));
        if ui.button("选择…").clicked() {
            let dialog = if save {
                rfd::FileDialog::new().add_filter("PNG", &["png"])
            } else {
                rfd::FileDialog::new().add_filter("图像", &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"])
            };
            let picked = if save { dialog.save_file() } else { dialog.pick_file() };
            if let Some(picked) = picked {
                *path = picked.to_string_lossy().into_owned();
            }
        }
        field.rect
    }).inner
}

fn numeric(ui: &mut Ui, label: &str, value: &mut u32, range: std::ops::RangeInclusive<u32>) -> Rect {
    ui.label(label);
    ui.add(egui::DragValue::new(value).range(range)).rect
}

impl EdgeReturn {
    pub fn inspect(&self) -> Value {
        json!({"controls":self.controls})
    }

    pub fn ui(&mut self, ui: &mut Ui, last: &Value) -> (Option<Value>, Option<String>) {
        ui.heading("边缘回贴");
        ui.label("用已保存的母版和同构图候选，自动对齐保留区、羽化右缘、匹配接缝亮度并导出样张。");
        let base = file_field(ui, "母版", &mut self.base, false);
        let candidate = file_field(ui, "候选", &mut self.candidate, false);
        let destination = file_field(ui, "样张", &mut self.destination, true);
        let width = ui.horizontal_wrapped(|ui| {
            let field = numeric(ui, "右侧宽度（px）", &mut self.recipe.edge_width, 1..=16384);
            numeric(ui, "向左羽化（px）", &mut self.recipe.feather, 0..=256);
            field
        }).inner;
        ui.collapsing("局部候选范围", |ui| {
            let mut local = self.recipe.context.is_some();
            if ui.checkbox(&mut local, "候选来自临时裁片").changed() {
                self.recipe.context = local.then_some([0, 0, 640, 640]);
                self.recipe.vertical = local.then_some([0, 640]);
                self.recipe.vertical_feather = 0;
                self.recipe.inset = 0;
            }
            if let Some(values) = &mut self.recipe.context {
                ui.horizontal_wrapped(|ui| {
                    for (name, value) in ["参考 X", "参考 Y", "参考宽", "参考高"].into_iter().zip(values) {
                        numeric(ui, name, value, 0..=32768);
                    }
                });
                let rows = self.recipe.vertical.get_or_insert([0, 640]);
                ui.horizontal_wrapped(|ui| {
                    numeric(ui, "起始行", &mut rows[0], 0..=32768);
                    numeric(ui, "结束行（不含）", &mut rows[1], 1..=32768);
                    numeric(ui, "上下羽化", &mut self.recipe.vertical_feather, 0..=256);
                    numeric(ui, "弧尖内收", &mut self.recipe.inset, 0..=256);
                });
            }
        });
        ui.horizontal(|ui| {
            if ui.button("载入预设…").clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file()
            {
                let loaded = std::fs::metadata(&path)
                    .and_then(|meta| if meta.len() <= 8192 { std::fs::read(&path) } else { Err(std::io::Error::other("预设超过 8 KiB")) })
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| serde_json::from_slice::<Recipe>(&bytes).map_err(|e| e.to_string()));
                match loaded {
                    Ok(recipe) => { self.recipe = recipe; self.note = "已载入参数预设。".into(); }
                    Err(err) => self.note = format!("无法载入预设。{err}"),
                }
            }
            if ui.button("保存参数预设…").clicked()
                && let Some(path) = rfd::FileDialog::new().set_file_name("edge-return.json").add_filter("JSON", &["json"]).save_file()
            {
                let result = serde_json::to_vec_pretty(&self.recipe).map_err(std::io::Error::other)
                    .and_then(|bytes| {
                        use std::io::Write;
                        std::fs::OpenOptions::new().write(true).create_new(true).open(path)?.write_all(&bytes)
                    });
                self.note = match result {
                    Ok(()) => "已保存参数，可在下一张照片载入。".into(),
                    Err(err) => format!("无法保存预设，请选择新文件名。{err}"),
                };
            }
        });
        if !self.note.is_empty() { ui.small(&self.note); }
        let request = json!({"op":OP,"base":self.base.trim(),"candidate":self.candidate.trim(),
            "destination":self.destination.trim(),"preset":self.recipe});
        let ready = ["base", "candidate", "destination"].iter().all(|field| {
            request[field].as_str().is_some_and(|value| !value.is_empty() && Path::new(value).is_absolute())
        });
        let button = ui.add_enabled(ready, egui::Button::new("对齐、回贴并导出样张"));
        self.controls = json!({"base":coordinates(base),"candidate":coordinates(candidate),"destination":coordinates(destination),
            "width":coordinates(width),"run":coordinates(button.rect)});
        let mut output = None;
        if self.submitted.as_ref() == Some(&request)
            && last.pointer("/result/destination").and_then(Value::as_str).is_some()
        {
            let result = &last["result"];
            let path = result["destination"].as_str().unwrap_or_default();
            ui.label(format!("已导出 {} × {}。对齐通过 {}/{} 个采样区。",
                result["dimensions"][0], result["dimensions"][1], result["alignment"]["inliers"], result["alignment"]["tiles"]));
            if ui.button("在 PhotoCraft 打开样张").clicked() { output = Some(path.into()); }
        }
        let submit = button.clicked().then_some(request);
        if let Some(request) = &submit { self.submitted = Some(request.clone()); }
        (submit, output)
    }
}
