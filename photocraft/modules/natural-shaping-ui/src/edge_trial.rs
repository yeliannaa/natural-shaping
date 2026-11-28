use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

pub(crate) const MODE: &str = "NATURAL_SHAPING_EDGE_TRIAL";

#[derive(Default)]
pub(crate) struct EdgeTrial {
    mode: Option<&'static str>,
    log: Option<File>,
    path: Option<PathBuf>,
    start: Option<Instant>,
    error: Option<String>,
}

impl EdgeTrial {
    pub(crate) fn at_start() -> Self {
        Self {
            mode: match std::env::var(MODE).as_deref() {
                Ok("manual") => Some("manual"),
                Ok("verify") => Some("automated_verification"),
                _ => None,
            },
            ..Self::default()
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.mode.is_some()
    }

    pub(crate) fn begin(&mut self, root: &Path, entry: &str) {
        if !self.enabled() || self.start.is_some() {
            return;
        }
        self.start = Some(Instant::now());
        let millis = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let path = root.join(format!("edge-trial-{millis}-{}.jsonl", std::process::id()));
        if !root.is_absolute() || !root.is_dir() {
            self.error = Some("验收记录需要已创建的绝对项目目录。".into());
            return;
        }
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                self.log = Some(file);
                self.path = Some(path);
                self.event("trial_started", json!({"entry":entry,"operator":self.mode}));
            }
            Err(_) => self.error = Some("验收记录无法创建。".into()),
        }
    }

    pub(crate) fn event(&mut self, event: &str, details: Value) {
        if let (Some(file), Some(start)) = (&mut self.log, self.start) {
            let elapsed_ms = start.elapsed().as_millis();
            let timestamp_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
            let row = json!({"event":event,"elapsed_ms":elapsed_ms,"timestamp_ms":timestamp_ms,"details":details});
            if writeln!(file, "{row}").and_then(|_| file.flush()).is_err() {
                self.log = None;
                self.error = Some("验收记录写入失败，结果文件仍可继续处理。".into());
            }
        }
    }

    pub(crate) fn status(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color,error);
        } else if let Some(path) = &self.path {
            ui.small(format!("验收记录  {}", path.file_name().unwrap_or_default().to_string_lossy()));
        } else if self.enabled() {
            ui.small("从选择原片开始记录本窗口操作。");
        }
    }
}
