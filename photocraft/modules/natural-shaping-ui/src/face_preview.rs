//! Native controls for the source-bound face preview. No project adoption.
use egui::{Slider, Ui};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const OP: &str = "face_liquify_preview";

#[derive(Default)]
struct Eye {
    size: f64,
    visibility: usize,
}

impl Eye {
    fn ui(&mut self, ui: &mut Ui, label: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.add(Slider::new(&mut self.size, -1.0..=1.0).text(label));
            for (i, name) in ["自动判断", "可见", "遮挡"].iter().enumerate() {
                ui.selectable_value(&mut self.visibility, i, *name);
            }
        });
    }

    fn mode(&self) -> &'static str {
        ["auto", "visible", "hidden"][self.visibility]
    }
}

#[derive(Default)]
pub struct FacePreview {
    source: String,
    guides: String,
    mask: String,
    folder: String,
    left: Eye,
    right: Eye,
    smile: f64,
    jaw: f64,
    chin: f64,
    upper_lip: f64,
    lower_lip: f64,
    link: f64,
    protection: Option<f64>,
    teeth_protection: Option<f64>,
    no_balance: bool,
    submitted: Option<Value>,
}

fn field(ui: &mut Ui, label: &str, value: &mut String, extensions: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(egui::TextEdit::singleline(value).desired_width(310.));
        if ui.button("选择…").clicked() {
            let dialog = rfd::FileDialog::new();
            let path = if extensions.is_empty() {
                dialog.pick_folder()
            } else {
                dialog.add_filter(label, extensions).pick_file()
            };
            if let Some(path) = path {
                *value = path.to_string_lossy().into_owned();
            }
        }
    });
}

fn eye_status(info: &Value) -> &'static str {
    match info["reason"].as_str() {
        Some("manual_hidden") => "手动遮挡",
        Some("masked") => "蒙版保护",
        Some("possible_occlusion") => "疑似遮挡，已保护",
        Some("manual_visible") => "手动可见",
        Some("normal") => "未发现遮挡",
        _ => "请核对",
    }
}

impl FacePreview {
    fn request(&self, job: &Path) -> Value {
        let mut parameters = json!({
            "left_eye_size": self.left.size, "right_eye_size": self.right.size,
            "left_eye_visibility": self.left.mode(), "right_eye_visibility": self.right.mode(),
            "smile": self.smile, "chin_lift": self.chin, "jaw_width": self.jaw,
            "upper_lip": self.upper_lip, "lower_lip": self.lower_lip,
            "expression_link": self.link, "pose_balance": if self.no_balance {0.} else {1.}
        });
        if let Some(amount) = self.protection {
            parameters["lip_protection"] = json!(amount);
        }
        if let Some(amount) = self.teeth_protection {
            parameters["teeth_protection"] = json!(amount);
        }
        let mask = self.mask.trim();
        json!({"op":OP, "source":self.source.trim(), "guides":self.guides.trim(),
            "mask":(!mask.is_empty()).then_some(mask), "job":job, "parameters":parameters})
    }

    fn ready(&self) -> bool {
        let required = [&self.source, &self.guides, &self.folder];
        required.iter().all(|p| Path::new(p.trim()).is_absolute())
            && (self.mask.trim().is_empty() || Path::new(self.mask.trim()).is_absolute())
    }

    fn result<'a>(&self, last: &'a Value) -> Option<&'a Value> {
        let sent = self.submitted.as_ref()?;
        let job = Path::new(sent["job"].as_str()?);
        let out = last.get("result")?;
        let preview = Path::new(out["preview"].as_str()?);
        (out["algorithm"] == "face_warp_v6"
            && preview == job.join("preview.png")
            && job.parent() == Some(Path::new(self.folder.trim()))
            && self.request(job) == *sent)
            .then_some(out)
    }

    pub fn ui(&mut self, ui: &mut Ui, last: &Value) -> (Option<Value>, Option<String>) {
        ui.heading("人脸液化");
        ui.label(
            "使用同一张母图和已复核的 478 点 JSON。按画面区分左右，黑色蒙版冻结。预览单独保存。",
        );
        field(
            ui,
            "母图",
            &mut self.source,
            &["png", "jpg", "jpeg", "tif", "tiff", "webp"],
        );
        field(ui, "人脸标记", &mut self.guides, &["json"]);
        field(
            ui,
            "保护蒙版（可选）",
            &mut self.mask,
            &["png", "tif", "tiff"],
        );
        if !self.mask.is_empty() && ui.small_button("移除保护蒙版").clicked() {
            self.mask.clear();
        }
        field(ui, "保存到", &mut self.folder, &[]);
        ui.separator();
        self.left.ui(ui, "左眼大小");
        self.right.ui(ui, "右眼大小");
        ui.horizontal_wrapped(|ui| {
            ui.add(Slider::new(&mut self.smile, -1.0..=1.0).text("微笑"));
            ui.add(Slider::new(&mut self.link, 0.0..=1.0).text("微笑带动眼睑与面颊"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(Slider::new(&mut self.jaw, -1.0..=1.0).text("下颌宽度"));
            ui.add(Slider::new(&mut self.chin, -1.0..=1.0).text("下巴上提"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(Slider::new(&mut self.upper_lip, -1.0..=1.0).text("上唇外缘"));
            ui.add(Slider::new(&mut self.lower_lip, -1.0..=1.0).text("下唇外缘"));
        });
        ui.small("唇缘正值上移，负值下移。牙齿保形按唇内缘估算张口区域，闭嘴时自动停用。");
        ui.horizontal_wrapped(|ui| {
            let mut auto = self.teeth_protection.is_none();
            if ui.checkbox(&mut auto, "自动牙齿保形").changed() {
                self.teeth_protection = if auto { None } else { Some(0.65) };
            }
            if let Some(amount) = &mut self.teeth_protection {
                ui.add(Slider::new(amount, 0.0..=1.0).text("牙齿保形"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let mut auto = self.protection.is_none();
            if ui.checkbox(&mut auto, "自动保护唇周").changed() {
                self.protection = if auto { None } else { Some(0.65) };
            }
            if let Some(amount) = &mut self.protection {
                ui.add(Slider::new(amount, 0.0..=1.0).text("唇周保护"));
            }
            let mut balance = !self.no_balance;
            if ui.checkbox(&mut balance, "根据脸部偏转平衡两侧").changed() {
                self.no_balance = !balance;
            }
        });
        ui.small(
            "正向微笑才带动眼颊。小脸会自动限制力度。遮挡为估测，刘海贴眼时建议另加保护蒙版。",
        );
        let mut submit = None;
        if ui
            .add_enabled(self.ready(), egui::Button::new("生成独立预览"))
            .clicked()
        {
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let job = PathBuf::from(self.folder.trim()).join(format!("face-{time}"));
            let request = self.request(&job);
            self.submitted = Some(request.clone());
            submit = Some(request);
        }
        let mut open = None;
        if let Some(out) = self.result(last) {
            let policy = &out["policy"];
            let eyes = &policy["eyes"];
            ui.label(format!(
                "左眼 {}　右眼 {}　眼距 {:.1} px　最大位移 {:.2} px",
                eye_status(&eyes["left"]),
                eye_status(&eyes["right"]),
                out["eye_spacing_px"].as_f64().unwrap_or_default(),
                out["peak_px"].as_f64().unwrap_or_default()
            ));
            ui.small(format!(
                "唇内缘间距 {:.2} px · 侧脸补偿权重 {:.0}%",
                policy["inner_lip_gap_px"].as_f64().unwrap_or_default(),
                100. * policy["effective"]["perspective"].as_f64().unwrap_or_default()
            ));
            let orientation = &policy["orientation"];
            let pose = match orientation["source"].as_str() {
                Some("matrix") => format!(
                    "偏航 {:.1}°　俯仰 {:.1}°",
                    orientation["yaw_deg"].as_f64().unwrap_or_default(),
                    orientation["pitch_deg"].as_f64().unwrap_or_default()
                ),
                Some("inconsistent") => "姿态与标记不一致，已使用二维估计".into(),
                _ => "旧标记，使用二维估计".into(),
            };
            ui.small(format!(
                "{}　牙齿保形权重 {:.0}%",
                pose,
                100. * policy["oral_region"]["weight"].as_f64().unwrap_or_default()
            ));
            if policy["limited"].as_array().is_some_and(|x| !x.is_empty())
                || policy["field_scale"].as_f64().is_some_and(|v| v < 1.)
            {
                ui.label("已按原生尺寸或形变梯度限幅，具体数值见预览目录的 face-preview.json。");
            }
            if let Some(path) = out["preview"].as_str() {
                ui.small(path);
                if ui.button("在 PhotoCraft 打开预览").clicked() {
                    open = Some(path.to_owned());
                }
            }
        }
        (submit, open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_request_and_result_scope() {
        let root = std::env::temp_dir();
        let job = root.join("test-face");
        let mut panel = FacePreview::default();
        assert!(!panel.ready());
        panel.source = root.join("a.png").to_string_lossy().into();
        panel.guides = root.join("g.json").to_string_lossy().into();
        panel.folder = root.to_string_lossy().into();
        panel.left.size = 0.55;
        panel.upper_lip = -0.4;
        panel.lower_lip = 0.8;
        panel.right.visibility = 2;
        assert!(panel.ready());
        let req = panel.request(&job);
        assert_eq!(req["parameters"]["right_eye_visibility"], "hidden");
        assert_eq!(req["parameters"]["left_eye_size"], 0.55);
        assert_eq!(req["parameters"]["upper_lip"], -0.4);
        assert_eq!(req["parameters"]["lower_lip"], 0.8);
        assert!(req["parameters"].get("lip_protection").is_none());
        assert!(req["parameters"].get("teeth_protection").is_none());
        assert!(req["mask"].is_null());
        panel.submitted = Some(req);
        let response =
            json!({"result":{"algorithm":"face_warp_v6","preview":job.join("preview.png")}});
        assert!(panel.result(&response).is_some());
        panel.teeth_protection = Some(0.);
        assert_eq!(panel.request(&job)["parameters"]["teeth_protection"], 0.);
        assert!(panel.result(&response).is_none());
        panel.teeth_protection = None;
        panel.lower_lip = 0.;
        assert!(panel.result(&response).is_none());
        panel.lower_lip = 0.8;
        panel.link = 0.5;
        assert!(panel.result(&response).is_none());
        panel.protection = Some(0.8);
        assert_eq!(panel.request(&job)["parameters"]["lip_protection"], 0.8);
    }

    #[test]
    #[ignore = "requires an explicit face fixture, Python core and fresh preview directory"]
    fn local_core_roundtrip() {
        use crate::{Settings, run_task};
        use std::sync::{Arc, atomic::AtomicBool};
        let input = PathBuf::from(std::env::var_os("NS_FACE_FIXTURE").unwrap());
        let job = PathBuf::from(std::env::var_os("NS_FACE_JOB").unwrap());
        assert!(!job.exists());
        let cfg = Settings {
            core_executable: std::env::var("NS_FACE_PYTHON").unwrap(),
            core_arguments: ["-B", "-X", "utf8", "-m", "natural_shaping", "request"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            ..Settings::default()
        };
        let mut panel = FacePreview {
            source: input.join("source.png").to_string_lossy().into(),
            guides: input.join("guides.json").to_string_lossy().into(),
            folder: job.parent().unwrap().to_string_lossy().into(),
            smile: 0.65,
            jaw: -0.42,
            chin: 0.18,
            upper_lip: -0.3,
            lower_lip: 0.45,
            teeth_protection: Some(0.9),
            ..Default::default()
        };
        panel.left.size = 0.60;
        panel.right.size = 0.60;
        assert!(panel.ready());
        let req = panel.request(&job);
        panel.submitted = Some(req.clone());
        let done = run_task(&cfg, &req, &Arc::new(AtomicBool::new(false)), "", "", None).unwrap();
        let result = panel.result(&done.response).expect("matching preview");
        assert!(Path::new(result["preview"].as_str().unwrap()).is_file());
        assert!(done.status.is_none());
        assert_eq!(result["automatic_adoption"], false);
        assert_eq!(result["parameters"]["upper_lip"], -0.3);
        assert_eq!(result["parameters"]["lower_lip"], 0.45);
        assert_eq!(result["parameters"]["teeth_protection"], 0.9);
        assert!(result["policy"]["oral_region"]["weight"].is_number());
        assert_eq!(result["color_sampling_passes"], 1);
        assert!(result["gradient_bound"].as_f64().unwrap() <= 0.35);
    }
}
