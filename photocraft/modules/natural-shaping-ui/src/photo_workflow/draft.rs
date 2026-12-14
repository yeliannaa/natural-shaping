use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Box4, MAX_TARGETS, unique};

const MAX_DRAFT_BYTES: u64 = 16_384;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    schema: u32,
    pub source: PathBuf,
    pub source_sha256: String,
    pub subject_kind: String,
    pub plan: Geometry,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Geometry {
    pub crop: Option<Box4>,
    pub target: Option<Box4>,
    pub extra_targets: Vec<Box4>,
    pub protect: Vec<Box4>,
    pub review: Option<Box4>,
    pub direction: String,
    #[serde(skip_serializing_if = "ToneRegions::is_empty")]
    pub tone_regions: ToneRegions,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_context: Option<Box4>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gentle_darkening: Vec<usize>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct ToneRegions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_neck: Option<Box4>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arm: Option<Box4>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Box4>,
}

impl ToneRegions {
    pub fn iter(&self) -> impl Iterator<Item = &Box4> {
        [&self.face_neck, &self.arm, &self.background].into_iter().flatten()
    }

    pub fn is_empty(&self) -> bool { self.iter().next().is_none() }
}

impl Draft {
    pub fn new(source: PathBuf, source_sha256: String, subject_kind: String, plan: Geometry) -> Self {
        Self { schema: 1, source, source_sha256, subject_kind, plan }
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let mut bytes = Vec::new();
        File::open(path).and_then(|file| file.take(MAX_DRAFT_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|err| format!("无法读取方案文件。{err}"))?;
        if bytes.len() as u64 > MAX_DRAFT_BYTES {
            return Err("本图方案文件过大。".into());
        }
        let mut draft: Self = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .map_err(|_| "本图方案格式无效。".to_string())?;
        if draft.schema != 1 || draft.source_sha256.len() != 64
            || !draft.source_sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("方案版本或原片指纹无效。".into());
        }
        draft.source_sha256.make_ascii_lowercase();
        draft.source = resolve_photo(path, &draft.source)?;
        Ok(draft)
    }

    pub fn validate(&self, size: [u32; 2]) -> Result<(), String> {
        if !matches!(&*self.subject_kind, "portrait" | "figurine") {
            return Err("本图方案的主体类型无效。".into());
        }
        let plan = &self.plan;
        let has_details = !plan.extra_targets.is_empty() || !plan.protect.is_empty()
            || !plan.direction.trim().is_empty() || !plan.gentle_darkening.is_empty() || plan.image_context.is_some();
        if self.subject_kind == "figurine" && (has_details || plan.target.is_some() || !plan.tone_regions.is_empty()) {
            return Err("手办方案只接受裁切、原片光色和检查区域。".into());
        }
        if (has_details && plan.target.is_none()) || plan.extra_targets.len() >= MAX_TARGETS
            || plan.protect.len() > 12 || plan.direction.chars().count() > 600
        {
            return Err("方案的修复范围、保护框或本图要求无效。".into());
        }
        let count = usize::from(plan.target.is_some()) + plan.extra_targets.len();
        let mut seen = [false; MAX_TARGETS];
        for &index in &plan.gentle_darkening {
            if index == 0 || index > count || seen[index-1] {
                return Err("轻压暗须选择本图已有的修复区。".into());
            }
            seen[index-1] = true;
        }
        let crop = plan.crop.map(|rect| pixel_box(rect, size)).transpose()?
            .unwrap_or([0, 0, size[0], size[1]]);
        for rect in plan.target.iter().chain(&plan.extra_targets).chain(&plan.protect).chain(&plan.review)
            .chain(plan.tone_regions.iter()).chain(&plan.image_context) {
            let [left, top, right, bottom] = pixel_box(*rect, size)?;
            if left < crop[0] || top < crop[1] || right > crop[2] || bottom > crop[3] {
                return Err("方案的修复、保护和对照范围须在最终取景内。".into());
            }
        }
        if let Some(context) = plan.image_context {
            let context = pixel_box(context, size)?;
            for target in plan.target.iter().chain(&plan.extra_targets) {
                let target = pixel_box(*target, size)?;
                if target[0] < context[0] || target[1] < context[1] || target[2] > context[2] || target[3] > context[3] {
                    return Err("Image 参考裁片须包含所有修复框。".into());
                }
            }
        }
        Ok(())
    }

    pub fn write(mut self, path: &Path) -> Result<(), String> {
        if !path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
            return Err("请将本图方案保存为 JSON 文件。".into());
        }
        if self.source.parent() == path.parent() && let Some(name) = self.source.file_name() {
            self.source = PathBuf::from(name);
        }
        resolve_photo(path, &self.source)?;
        let bytes = serde_json::to_vec_pretty(&self).map_err(|err| err.to_string())?;
        let temp = path.with_file_name(format!("photo-plan-{}.tmp", unique()));
        let mut file = OpenOptions::new().create_new(true).write(true).open(&temp).map_err(|err| err.to_string())?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        let result = written.and_then(|_| fs::rename(&temp, path));
        if result.is_err() { let _ = fs::remove_file(&temp); }
        result.map_err(|err| format!("无法保存本图方案。{err}"))
    }
}

fn pixel_box(rect: Box4, size: [u32; 2]) -> Result<[u32; 4], String> {
    if !rect.iter().all(|edge| (0.0..=1.0).contains(edge)) {
        return Err("方案的范围须在原图内。".into());
    }
    let native = std::array::from_fn(|i| (rect[i] * f64::from(size[i % 2])).round_ties_even() as u32);
    if native[2].saturating_sub(native[0]) < 4 || native[3].saturating_sub(native[1]) < 4 {
        return Err("方案中的范围太小或边界顺序有误。".into());
    }
    Ok(native)
}

fn resolve_photo(draft: &Path, photo: &Path) -> Result<PathBuf, String> {
    let mut components = photo.components();
    let resolved = if photo.is_absolute() {
        photo.to_owned()
    } else if matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none() {
        draft.with_file_name(photo)
    } else {
        return Err("请选择本机原片，或将原片和方案放在同一文件夹。".into());
    };
    #[cfg(windows)]
    if !matches!(resolved.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    {
        return Err("方案中的原片须位于本机磁盘。".into());
    }
    if !resolved.extension().and_then(|ext| ext.to_str())
        .is_some_and(|ext| ["png", "jpg", "jpeg"].iter().any(|ok| ext.eq_ignore_ascii_case(ok)))
    {
        return Err("方案须指向 JPEG 或 PNG 原片。".into());
    }
    Ok(resolved)
}
