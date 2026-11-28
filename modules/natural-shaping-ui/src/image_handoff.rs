use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{Rect, Ui};
use serde_json::json;
use sha2::{Digest, Sha256};

const DIRECTORY: &str = "image-handoff";
const REQUEST: &str = "request.json";
const RESULT: &str = "result.png";

#[derive(Default)]
pub(crate) struct ImageHandoff {
    seen: Option<PathBuf>,
    error: Option<String>,
}

pub(crate) struct HandoffControls {
    pub button: Rect,
    pub copied: bool,
    pub returned: bool,
}

fn latest(job: &Path, role: &str) -> Option<PathBuf> {
    let directory = job.join(DIRECTORY);
    if !fs::symlink_metadata(&directory).ok()?.is_dir() {
        return None;
    }
    let prefix = format!("{role}-");
    fs::read_dir(directory).ok()?.filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())
            && entry.file_name().to_str().is_some_and(|name| name.starts_with(&prefix))
            && fs::symlink_metadata(entry.path().join(REQUEST)).is_ok_and(|meta| meta.is_file()))
        .map(|entry| entry.path()).max()
}

fn create(job: &Path, guide: &Path, prompt: &str, role: &str) -> io::Result<PathBuf> {
    let canonical_job = job.canonicalize()?;
    let guide = guide.canonicalize()?;
    let name = guide.file_name().and_then(|n| n.to_str())
        .filter(|_| guide.parent() == Some(canonical_job.as_path()))
        .ok_or_else(|| io::Error::other("参考图须位于当前任务目录。"))?;
    let mut hash = Sha256::new();
    io::copy(&mut File::open(&guide)?, &mut hash)?;
    let root = job.join(DIRECTORY);
    match fs::create_dir(&root) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    if !fs::symlink_metadata(&root)?.is_dir() || root.canonicalize()?.parent() != Some(canonical_job.as_path()) {
        return Err(io::Error::other("Image 交接目录不在当前任务内。"));
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(io::Error::other)?.as_nanos();
    let id = format!("{role}-{stamp:032x}-{:08x}", std::process::id());
    let attempt = root.join(&id);
    fs::create_dir(&attempt)?;
    let contents = serde_json::to_vec_pretty(&json!({
        "schema": 1, "id": id, "role": role, "guide": name, "prompt": prompt,
        "guide_sha256": format!("{:x}", hash.finalize())
    }))?;
    let request = attempt.join(REQUEST);
    let temporary = attempt.join("request.tmp");
    fs::write(&temporary, contents)?;
    fs::rename(temporary, &request)?;
    Ok(request)
}

fn result_in(attempt: &Path) -> Option<PathBuf> {
    let path = attempt.join(RESULT);
    let meta = fs::symlink_metadata(&path).ok()?;
    (meta.is_file() && meta.len() > 0).then_some(path)
}

fn message(request: &Path) -> String {
    format!("请用内置 Image 处理这个 PhotoCraft 任务。读取清单里的参考图和提示词，用 PhotoCraft 随附的自然美型技能交回候选。PhotoCraft 会自动收到。\n{}",
        request.display())
}

impl ImageHandoff {
    pub(crate) fn ui(
        &mut self, ui: &mut Ui, job: &Path, (guide, prompt): (&str, &str),
        role: &str, candidate: &mut String,
    ) -> HandoffControls {
        let attempt = latest(job, role);
        let result = attempt.as_deref().and_then(result_in);
        let mut returned = false;
        if let Some(path) = &result {
            if candidate.is_empty() && self.seen.as_ref() != Some(path) {
                *candidate = path.to_string_lossy().into_owned();
                self.seen = Some(path.clone());
                returned = true;
            }
            ui.small("已收到 Image 候选。");
            if Path::new(candidate.as_str()) != path.as_path() && ui.button("载入收到的候选").clicked() {
                *candidate = path.to_string_lossy().into_owned();
                self.seen = Some(path.clone());
                returned = true;
            }
        } else if attempt.is_some() {
            ui.small("将已复制的任务发到 Codex。生成后会自动收到候选。");
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let label = if result.is_some() {
            "复制新一版 Image 任务"
        } else if attempt.is_some() {
            "重新复制给 Codex"
        } else {
            "复制给 Codex 的 Image 任务"
        };
        let button = ui.button(label);
        let mut copied = false;
        if button.clicked() {
            let request = match (&attempt, &result) {
                (Some(path), None) => Ok(path.join(REQUEST)),
                _ => create(job, Path::new(guide), prompt, role),
            };
            match request {
                Ok(path) => {
                    ui.ctx().copy_text(message(&path));
                    self.error = None;
                    copied = true;
                    ui.ctx().request_repaint();
                    if result.as_deref() == Some(Path::new(candidate.as_str())) {
                        candidate.clear();
                    }
                }
                Err(error) => self.error = Some(format!("Image 任务准备失败。{error}")),
            }
        }
        if let Some(error) = &self.error {
            ui.label(error);
        }
        HandoffControls { button: button.rect, copied, returned }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_role_and_attempt_receive_the_atomically_published_candidate() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let job = std::env::temp_dir().join(format!("ns-image-handoff-{}-{stamp}", std::process::id()));
        fs::create_dir(&job).unwrap();
        let guide = job.join("image-guide.png");
        fs::write(&guide, b"reference").unwrap();
        let request = create(&job, &guide, "preserve makeup", "primary").unwrap();
        let attempt = request.parent().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&fs::read(&request).unwrap()).unwrap();
        assert_eq!(value["prompt"], "preserve makeup");
        assert_eq!(value["guide"], "image-guide.png");
        assert_eq!(value["guide_sha256"], format!("{:x}", Sha256::digest(b"reference")));
        assert!(message(&request).contains(&request.display().to_string()));
        assert_eq!(latest(&job, "primary").as_deref(), Some(attempt));
        assert!(latest(&job, "detail").is_none());
        assert!(latest(&job, "preset").is_none());

        let temp_result = attempt.join("return.tmp");
        let result = attempt.join(RESULT);
        fs::write(&temp_result, b"candidate").unwrap();
        let ctx = egui::Context::default();
        let mut handoff = ImageHandoff::default();
        let mut candidate = String::new();
        let guide_text = guide.to_str().unwrap();
        let frame = |handoff: &mut ImageHandoff, candidate: &mut String| {
            let mut returned = false;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                returned |= handoff.ui(ui, &job, (guide_text, "preserve makeup"), "primary", candidate).returned;
            });
            output.textures_delta.clear();
            returned
        };
        assert!(!frame(&mut handoff, &mut candidate));
        fs::rename(temp_result, &result).unwrap();
        assert!(frame(&mut handoff, &mut candidate));
        assert_eq!(Path::new(&candidate), result.as_path());
        candidate.clear();
        assert!(!frame(&mut handoff, &mut candidate));

        let retry = create(&job, &guide, "preserve makeup", "primary").unwrap();
        let retry_attempt = retry.parent().unwrap();
        assert_eq!(latest(&job, "primary").as_deref(), Some(retry_attempt));
        assert!(!frame(&mut handoff, &mut candidate));
        let retry_result = retry_attempt.join(RESULT);
        fs::write(&retry_result, b"new candidate").unwrap();
        candidate = "manually selected".into();
        assert!(!frame(&mut handoff, &mut candidate));
        assert_eq!(candidate, "manually selected");
        candidate.clear();
        assert!(frame(&mut handoff, &mut candidate));
        assert_eq!(Path::new(&candidate), retry_result.as_path());

        for file in [&guide, &result, &retry_result, &request, &retry] {
            fs::remove_file(file).unwrap();
        }
        for dir in [attempt.to_owned(), retry_attempt.to_owned(), job.join(DIRECTORY), job] {
            fs::remove_dir(dir).unwrap();
        }
    }
}
