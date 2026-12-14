//! Display the same sRGB pixels as the exported comparison, without opening a browser.
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use egui::{Color32, ColorImage, Rect, TextureHandle, Ui, Vec2};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MAX_PAGE_BYTES: u64 = 32 * 1024 * 1024;
const SCOPES: [&str; 2] = ["full", "detail"];

struct Pair {
    frames: [TextureHandle; 2],
    transparent: bool,
}

#[derive(Default)]
pub(crate) struct InlineReview {
    image: PathBuf,
    scope: usize,
    before: bool,
    pairs: [Option<Result<Pair, String>>; 2],
    page_hashes: [Option<String>; 2],
}

pub(crate) fn page_path(image: &Path, scope: &str) -> Option<PathBuf> {
    let stem = image.file_stem()?.to_str()?;
    Some(image.with_file_name(format!("{stem}-{scope}.html")))
}

fn read_frames(path: &Path, expected: &str) -> Result<[image::RgbaImage; 2], String> {
    let metadata = path.symlink_metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_PAGE_BYTES {
        return Err("对照文件不可读或超过预览大小。".into());
    }
    let mut data = Vec::new();
    File::open(path).map_err(|e| e.to_string())?
        .take(MAX_PAGE_BYTES + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    decode_page(&data, expected)
}

fn decode_page(data: &[u8], expected: &str) -> Result<[image::RgbaImage; 2], String> {
    if data.len() as u64 > MAX_PAGE_BYTES || format!("{:x}", Sha256::digest(data)) != expected {
        return Err("对照文件已变化，请重新生成对照。".into());
    }
    // Only JSON image data from the verified page is read. The native view never runs page code.
    let pngs = std::str::from_utf8(data).ok()
        .and_then(|html| html.split_once("<script>const src=").map(|(_, tail)| tail))
        .and_then(|tail| tail.split_once(";const b=").map(|(values, _)| values))
        .and_then(|values| serde_json::from_str::<[&str; 2]>(values).ok())
        .ok_or("对照缺少成对图像。")?;
    let decode = |src: &str| -> Result<image::RgbaImage, String> {
        let payload = src.strip_prefix("data:image/png;base64,").ok_or("对照预览格式不受支持。")?;
        let bytes = STANDARD.decode(payload).map_err(|e| e.to_string())?;
        let mut reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(2400);
        limits.max_image_height = Some(1080);
        limits.max_alloc = Some(16 * 1024 * 1024);
        reader.limits(limits);
        Ok(reader.decode().map_err(|e| e.to_string())?.into_rgba8())
    };
    let [before, after] = [decode(pngs[0])?, decode(pngs[1])?];
    if before.dimensions() != after.dimensions() {
        return Err("对照的两张图像尺寸不同。".into());
    }
    Ok([before, after])
}

impl InlineReview {
    pub(crate) fn inspect(&self) -> Value {
        json!({"scope":SCOPES[self.scope],"before":self.before,
               "ready":matches!(self.pairs[self.scope],Some(Ok(_))),
               "asset":self.image.file_name().and_then(|name|name.to_str())})
    }

    pub(crate) fn toolbar(&mut self, ui: &mut Ui, controls: &mut Value, image: &Path,
                          result: &Value, detail_label: &str) -> Option<(&'static str, bool)> {
        if self.image != image {
            *self = Self {image: image.into(), ..Self::default()};
        }
        let sources = SCOPES.map(|key| {
            let path = page_path(image, key)?;
            let hash = result["comparison_sha256"][key].as_str()?;
            (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
                && result["comparisons"][key].as_str().map(Path::new) == Some(path.as_path()))
                .then_some((path, hash))
        });
        // A new review may reuse the preview path. Never reuse its old textures
        // after the expected comparison digest changes, disappears or becomes invalid.
        for (index, source) in sources.iter().enumerate() {
            let hash = source.as_ref().map(|(_, hash)| *hash);
            if self.page_hashes[index].as_deref() != hash {
                self.page_hashes[index] = hash.map(str::to_owned);
                self.pairs[index] = None;
                if self.scope == index {
                    self.before = false;
                }
            }
        }
        if sources[self.scope].is_none() {
            self.before = false;
            self.scope = usize::from(sources[0].is_none());
            sources[self.scope].as_ref()?;
        }
        let mut interaction = None;
        ui.horizontal_wrapped(|ui| {
            for (index, label) in ["全图", detail_label].into_iter().enumerate() {
                if sources[index].is_none() { continue; }
                let btn = ui.selectable_label(self.scope == index, label);
                controls[format!("inline_{}", SCOPES[index])] = coordinates(btn.rect);
                if btn.clicked() && self.scope != index {
                    self.scope = index;
                    self.before = false;
                    interaction = Some((SCOPES[index], self.before));
                }
            }
            if self.pairs[self.scope].is_none() {
                let Some((path, hash)) = sources[self.scope].as_ref() else { return; };
                self.pairs[self.scope] = Some(read_frames(path, hash).map(|images| {
                    let transparent = images.iter().any(|im| im.pixels().any(|p| p[3] != 255));
                    let frames = images.map(|im| ui.ctx().load_texture(
                        "photo-comparison", ColorImage::from_rgba_unmultiplied(
                            [im.width() as usize, im.height() as usize], im.as_raw()),
                        egui::TextureOptions::LINEAR,
                    ));
                    Pair { frames, transparent }
                }));
            }
            if matches!(self.pairs[self.scope], Some(Ok(_))) {
                let btn = ui.button("对照看图");
                controls["inline_toggle"] = coordinates(btn.rect);
                if btn.clicked() {
                    self.before = !self.before;
                    interaction = Some((SCOPES[self.scope], self.before));
                }
                ui.label(if self.before { "当前显示 修前" } else { "当前显示 修后" });
            }
        });
        interaction
    }

    pub(crate) fn show(&self, ui: &mut Ui, controls: &mut Value) {
        match &self.pairs[self.scope] {
            Some(Ok(pair)) if controls.get("inline_toggle").is_some() => {
                let current = &pair.frames[usize::from(!self.before)];
                let size = egui::vec2(ui.available_width().clamp(1.0, 1000.0), 720.0 / ui.ctx().pixels_per_point());
                let (frame, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                controls["inline_frame"] = coordinates(frame);
                controls["inline_visible_frame"] = coordinates(frame.intersect(ui.clip_rect()));
                let native = current.size_vec2();
                let scale = (size.x / native.x).min(size.y / native.y);
                let image = Rect::from_center_size(frame.center(), native * scale);
                ui.painter().rect_filled(frame, 0.0, Color32::from_gray(26));
                if pair.transparent {
                    let painter = ui.painter().with_clip_rect(image);
                    painter.rect_filled(image, 0.0, Color32::from_gray(80));
                    for row in 0..(image.height() / 12.0).ceil() as u32 {
                        for col in (row % 2..(image.width() / 12.0).ceil() as u32).step_by(2) {
                            let pos = image.min + Vec2::new(col as f32 * 12.0, row as f32 * 12.0);
                            painter.rect_filled(Rect::from_min_size(pos, Vec2::splat(12.0)), 0.0, Color32::from_gray(104));
                        }
                    }
                }
                ui.painter().image(current.id(), image,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            Some(Err(error)) if controls.get(format!("inline_{}",SCOPES[self.scope])).is_some() => {
                ui.small(format!("无法在工作台打开对照。{error}"));
            }
            _ => {}
        }
    }
}

fn coordinates(rect: Rect) -> Value {
    json!([rect.min.x, rect.min.y, rect.max.x, rect.max.y])
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

    fn png(width: u32, red: u8) -> String {
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes).write_image(&vec![red; width as usize * 3], width, 1,
                                               ExtendedColorType::Rgb8).unwrap();
        format!("data:image/png;base64,{}", STANDARD.encode(bytes))
    }

    #[test]
    fn review_decodes_only_the_verified_page_with_shared_frame_dimensions() {
        let page = |right| format!("<script>const src={};const b=", json!([png(2,13),png(right,46)]));
        let html = page(2);
        let hash = format!("{:x}", Sha256::digest(html.as_bytes()));
        let [before, after] = decode_page(html.as_bytes(), &hash).unwrap();
        assert_eq!(before.get_pixel(0,0).0, [13,13,13,255]);
        assert_eq!(after.get_pixel(0,0).0, [46,46,46,255]);
        assert!(decode_page(page(2).replace("const b=", "const c=").as_bytes(), &hash).is_err());
        let changed = page(3);
        let changed_hash = format!("{:x}", Sha256::digest(changed.as_bytes()));
        assert!(decode_page(changed.as_bytes(), &changed_hash).is_err());
    }

    #[test]
    fn comparison_reused_path_drops_old_textures_on_digest_change_or_removal() {
        let folder = std::env::temp_dir().join(format!("ns-review-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&folder).unwrap();
        let image = folder.join("review.png");
        let html = format!("<script>const src={};const b=", json!([png(2,13),png(2,46)]));
        let page = page_path(&image, "full").unwrap();
        std::fs::write(&page, &html).unwrap();
        let digest = format!("{:x}", Sha256::digest(html.as_bytes()));
        let valid = json!({"comparisons":{"full":page}, "comparison_sha256":{"full":digest}});
        let ctx = egui::Context::default();
        let mut state = InlineReview::default();
        let mut show = |result: &Value| {
            let mut controls = json!({});
            let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
                state.toolbar(ui, &mut controls, &image, result, "details");
            });
            frame.textures_delta.clear();
            (state.inspect()["ready"] == true, controls.get("inline_toggle").is_some())
        };
        assert_eq!(show(&valid), (true, true));
        let mut changed = valid.clone();
        changed["comparison_sha256"]["full"] = json!("0".repeat(64));
        assert_eq!(show(&changed), (false, false));
        assert_eq!(show(&valid), (true, true));
        assert_eq!(show(&json!({})), (false, false));
        std::fs::remove_file(&page).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }
}
