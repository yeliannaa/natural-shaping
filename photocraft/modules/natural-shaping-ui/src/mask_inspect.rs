//! Read-only, identity-bound inspection of a saved target/protection mask crop.
use super::{PreviewPixels, s};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use egui::{Color32, TextureHandle, vec2};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Cursor;

const MAX_INLINE: usize = 15 * 1024 * 1024;
const MAX_PNG: usize = 6 * 1024 * 1024;
const ROLES: [(&str, &str); 4] = [
    ("source", "原图"),
    ("target", "已保存修改灰度"),
    ("protection", "已保存保护灰度"),
    ("saved_overlay", "已保存范围叠图"),
];
pub type RefineSnapshot<'a> = (&'a Value, &'a Value, &'a [u8], &'a [u8], &'a [u8]);

fn locator_crop(transform: super::quality::CanvasTransform, point: egui::Pos2, native: [u32;2], crop: [u32;4]) -> Option<[u32;4]> {
    let image=transform.image_rect();
    if !transform.viewport.contains(point) || !image.contains(point) || !point.x.is_finite() || !point.y.is_finite()
        || !image.width().is_finite() || !image.height().is_finite() || image.width() <= 0.0 || image.height() <= 0.0
        || native[0] == 0 || native[1] == 0 || crop[2] == 0 || crop[3] == 0
        || crop[2] > 1024 || crop[3] > 1024 || crop[2] > native[0] || crop[3] > native[1] { return None; }
    let coordinate=|value:f32, min:f32, extent:f32, length:u32| -> u32 {
        let fraction=(f64::from(value)-f64::from(min))/f64::from(extent);
        ((fraction*f64::from(length)).floor().max(0.0) as u64).min(u64::from(length-1)) as u32
    };
    let x=coordinate(point.x,image.min.x,image.width(),native[0]);
    let y=coordinate(point.y,image.min.y,image.height(),native[1]);
    Some([x.saturating_sub(crop[2]/2).min(native[0]-crop[2]),y.saturating_sub(crop[3]/2).min(native[1]-crop[3]),crop[2],crop[3]])
}

/// Decode only bounded, independently hashed, strictly typed PNG crops.
pub fn decode_outputs(response: &mut Value) -> Result<Vec<(String, PreviewPixels)>, String> {
    let r = response.get_mut("result").ok_or("蒙版检查缺少结果")?;
    let rect = r["rect"]
        .as_array()
        .filter(|v| v.len() == 4)
        .ok_or("裁框无效")?;
    let width = rect[2]
        .as_u64()
        .filter(|v| (1..=1024).contains(v))
        .ok_or("裁框宽度无效")? as usize;
    let height = rect[3]
        .as_u64()
        .filter(|v| (1..=1024).contains(v))
        .ok_or("裁框高度无效")? as usize;
    let outputs = r["outputs"].as_object_mut().ok_or("蒙版检查缺少图像")?;
    if outputs.len() != ROLES.len() {
        return Err("蒙版检查图像数量不正确".into());
    }
    let mut total = 0usize;
    for (role, _) in ROLES {
        let image = outputs.get(role).ok_or("缺少检查图像")?;
        let b64 = image["png_base64"].as_str().ok_or("缺少内嵌 PNG")?;
        total = total.checked_add(b64.len()).ok_or("检查图像过大")?;
        if total > MAX_INLINE || b64.len() > MAX_PNG.div_ceil(3) * 4 {
            return Err("检查图像内容过大".into());
        }
    }
    let mut decoded = Vec::new();
    for (role, _) in ROLES {
        let item = outputs.get_mut(role).ok_or("缺少检查图像")?;
        let text = item["png_base64"].as_str().ok_or("缺少内嵌 PNG")?;
        let bytes = STANDARD.decode(text).map_err(|_| "内嵌 PNG 编码无效")?;
        if bytes.len() > MAX_PNG || bytes.len() < 33 {
            return Err("PNG 内容大小无效".into());
        }
        let hash = s(item, "sha256");
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            || format!("{:x}", Sha256::digest(&bytes)) != hash
        {
            return Err("检查图像哈希不一致".into());
        }
        let mode = if role == "source" || role == "saved_overlay" {
            "RGBA"
        } else {
            "L"
        };
        let color_type = if mode == "RGBA" { 6 } else { 0 };
        if item["width"].as_u64() != Some(width as u64)
            || item["height"].as_u64() != Some(height as u64)
            || s(item, "mode") != mode
            || &bytes[..8] != b"\x89PNG\r\n\x1a\n"
            || &bytes[12..16] != b"IHDR"
            || u32::from_be_bytes(bytes[16..20].try_into().map_err(|_| "PNG 头无效")?)
                != width as u32
            || u32::from_be_bytes(bytes[20..24].try_into().map_err(|_| "PNG 头无效")?)
                != height as u32
            || bytes[24] != 8
            || bytes[25] != color_type
        {
            return Err("PNG 尺寸或灰度/色彩模式不符".into());
        }
        let mut reader =
            image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(32 * 1024 * 1024);
        reader.limits(limits);
        let raster = reader
            .decode()
            .map_err(|e| format!("检查图像解码失败：{e}"))?;
        if raster.width() != width as u32 || raster.height() != height as u32 {
            return Err("解码尺寸不符".into());
        }
        let path = format!("inline-sha256:{hash}");
        let pixels = raster.to_rgba8().into_raw();
        item.as_object_mut()
            .ok_or("图像记录无效")?
            .remove("png_base64");
        decoded.push((
            format!("mask-inspect-{role}"),
            PreviewPixels {
                slot: 0,
                path,
                width,
                height,
                pixels,
            },
        ));
    }
    Ok(decoded)
}

// Keep the full scope explicit at the boundary where snapshot authority is checked.
// Restore uses f32 coordinates while older records may encode the same coordinates
// as JSON integers. Compare those numeric values exactly without rounding the
// integer to f32/f64; every other property and structural detail remains strict.
fn exact_shape_value(a: &Value, b: &Value) -> bool {
    fn integer(n: &serde_json::Number) -> Option<i128> {
        n.as_i64().map(i128::from).or_else(|| n.as_u64().map(i128::from))
    }
    fn float_equals_integer(n: &serde_json::Number, integer: i128) -> bool {
        n.as_f64().is_some_and(|f| f.is_finite() && f.fract() == 0.0
            && f.abs() <= 18_446_744_073_709_551_616.0 && f as i128 == integer)
    }
    match (a,b) {
        (Value::Number(a),Value::Number(b)) => match (integer(a),integer(b)) {
            (Some(a),Some(b)) => a == b,
            (Some(a),None) => float_equals_integer(b,a),
            (None,Some(b)) => float_equals_integer(a,b),
            (None,None) => a == b,
        },
        (Value::Array(a),Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a,b)|exact_shape_value(a,b)),
        (Value::Object(a),Value::Object(b)) => a.len() == b.len() && a.iter().all(|(key,a)|b.get(key).is_some_and(|b|exact_shape_value(a,b))),
        _ => a == b,
    }
}

#[allow(clippy::too_many_arguments)]
fn binding(
    status: &Value,
    project: &str,
    base: &str,
    source_sha: &str,
    size: [u32; 2],
    job_id: &str,
    mask_id: &str,
    dirty: bool,
    draft: &Value,
    gesture_active: bool,
) -> Option<Value> {
    if project.is_empty()
        || base.is_empty()
        || source_sha.is_empty()
        || job_id.is_empty()
        || mask_id.is_empty()
        || dirty
        || gesture_active
    {
        return None;
    }
    let versions = status["versions"].as_array()?;
    let current = versions.iter().find(|v| s(v, "id") == base)?;
    if s(&current["image"], "sha256") != source_sha
        || current["image"]["width"].as_u64() != Some(size[0] as u64)
        || current["image"]["height"].as_u64() != Some(size[1] as u64)
    {
        return None;
    }
    let mut lineage = Vec::new();
    let mut id = base;
    while !id.is_empty() {
        if lineage.contains(&id) {
            return None;
        }
        lineage.push(id);
        let v = versions.iter().find(|v| s(v, "id") == id)?;
        id = s(v, "parent_id");
    }
    let plan = status["plans"]
        .as_array()?
        .iter()
        .rev()
        .find(|p| s(p, "state") == "confirmed" && lineage.contains(&s(p, "base_version")))?;
    let treatments = status["treatments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let confirmations = status["treatment_confirmations"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let applicable: Vec<&Value> = treatments
        .iter()
        .filter(|t| lineage.contains(&s(t, "source_version")))
        .collect();
    let confirmed = |t: &&Value| {
        confirmations.iter().any(|c| {
            !s(t, "content_sha256").is_empty()
                && s(c, "treatment_id") == s(t, "id")
                && s(c, "plan_id") == s(t, "plan_id")
                && s(c, "treatment_sha256") == s(t, "content_sha256")
                && s(c, "source_version") == s(t, "source_version")
                && !s(t, "source_sha256").is_empty()
                && s(c, "source_sha256") == s(t, "source_sha256")
        })
    };
    if applicable.last().is_some_and(|t| !confirmed(t)) {
        return None;
    }
    let treatment = applicable
        .iter()
        .rev()
        .find(|t| s(t, "plan_id") == s(plan, "id"));
    if treatment.is_some_and(|t| !confirmed(t)) {
        return None;
    }
    let job = status["jobs"]
        .as_array()?
        .iter()
        .find(|j| s(j, "id") == job_id)?;
    let mask = status["quality_masks"]
        .as_array()?
        .iter()
        .find(|m| s(m, "id") == mask_id)?;
    let protection = job.get("treatment_protection")?.as_object()?;
    let treatment_id = treatment.map_or(Value::Null, |t| json!(s(t, "id")));
    let treatment_sha = treatment.map_or(Value::Null, |t| json!(s(t, "content_sha256")));
    let treatment_source = treatment.map_or(Value::Null, |t| json!(s(t, "source_version")));
    let treatment_source_sha = treatment.map_or(Value::Null, |t| json!(s(t, "source_sha256")));
    if s(job, "base_version") != base
        || s(job, "base_sha256") != source_sha
        || s(job, "plan_id") != s(plan, "id")
        || protection.get("policy_version") != Some(&json!(1))
        || protection.get("plan_id") != Some(&plan["id"])
        || protection.get("treatment_id") != Some(&treatment_id)
        || protection.get("treatment_sha256") != Some(&treatment_sha)
        || protection.get("treatment_source_version") != Some(&treatment_source)
        || protection.get("treatment_source_sha256") != Some(&treatment_source_sha)
        || protection.get("native_size") != Some(&json!(size))
        || s(mask, "job_id") != job_id
        || s(mask, "base_version") != base
        || s(mask, "base_sha256") != source_sha
        || mask["width"].as_u64() != Some(size[0] as u64)
        || mask["height"].as_u64() != Some(size[1] as u64)
        || s(&mask["mask"], "sha256").is_empty()
        || s(&mask["protection"], "sha256").is_empty()
        || !exact_shape_value(&draft["regions"], &mask["regions"])
        || !exact_shape_value(&draft["strokes"], &mask["strokes"])
    {
        return None;
    }
    Some(
        json!({"project":project,"source_version":base,"source_sha256":source_sha,"native_size":size,"job_id":job_id,"mask_id":mask_id,
        "plan_id":plan["id"],"treatment_id":treatment_id,"mask_sha256":mask["mask"]["sha256"],"protection_sha256":mask["protection"]["sha256"],"draft":draft}),
    )
}

fn native_dest(origin: egui::Pos2, size: egui::Vec2, ppp: f32) -> egui::Rect {
    let min = egui::pos2((origin.x * ppp).ceil() / ppp, (origin.y * ppp).ceil() / ppp);
    egui::Rect::from_min_size(min, size)
}

pub struct MaskInspectPanel {
    rect: [u32; 4],
    binding: Option<Value>,
    epoch: u64,
    pending: Option<(u64, Value)>,
    result: Value,
    textures: BTreeMap<String, TextureHandle>,
    raw_gray: BTreeMap<String, Vec<u8>>,
    overlay_rgba: Vec<u8>,
    message: String,
    error: bool,
    locator_zoom: f32,
    locator_pan: egui::Vec2,
    recovery_crop_requested: bool,
    compare_original: bool,
}
impl Default for MaskInspectPanel {
    fn default() -> Self {
        Self {
            rect: [0, 0, 256, 256],
            binding: None,
            epoch: 0,
            pending: None,
            result: Value::Null,
            textures: BTreeMap::new(),
            raw_gray: BTreeMap::new(),
            overlay_rgba: Vec::new(),
            message: String::new(),
            error: false,
            locator_zoom: 1.0,
            locator_pan: egui::Vec2::ZERO,
            recovery_crop_requested: false,
            compare_original: false,
        }
    }
}
impl MaskInspectPanel {
    fn clear(&mut self) {
        self.result = Value::Null;
        self.textures.clear();
        self.raw_gray.clear();
        self.overlay_rgba.clear();
        self.compare_original = false;
    }
    #[allow(clippy::too_many_arguments)]
    pub fn bind(
        &mut self,
        status: &Value,
        project: &str,
        base: &str,
        source_sha: &str,
        size: [u32; 2],
        job: &str,
        mask: &str,
        dirty: bool,
        draft: &Value,
        active: bool,
    ) {
        let next = binding(
            status, project, base, source_sha, size, job, mask, dirty, draft, active,
        );
        if self.binding != next {
            self.epoch = self.epoch.wrapping_add(1);
            self.clear();
            self.binding = next;
            self.locator_zoom = 1.0;
            self.locator_pan = egui::Vec2::ZERO;
        }
    }
    pub fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.clear();
    }
    pub fn invalidate_binding(&mut self) {
        self.invalidate();
        self.binding = None;
    }
    pub fn aborted(&mut self, message: &str) {
        self.pending = None;
        self.invalidate();
        self.error = true;
        self.message = message.into();
    }
    fn valid_rect(&self) -> bool {
        self.binding.as_ref().is_some_and(|b| {
            let w = b["native_size"][0].as_u64().unwrap_or(0);
            let h = b["native_size"][1].as_u64().unwrap_or(0);
            let [x, y, rw, rh] = self.rect;
            (1..=1024).contains(&rw)
                && (1..=1024).contains(&rh)
                && u64::from(x) + u64::from(rw) <= w
                && u64::from(y) + u64::from(rh) <= h
        })
    }
    fn request(&mut self) -> Option<Value> {
        if !self.valid_rect() {
            return None;
        }
        let b = self.binding.as_ref()?.clone();
        self.clear();
        self.pending = Some((self.epoch, b.clone()));
        Some(
            json!({"op":"quality_mask_inspect","project":b["project"],"expected_version":b["source_version"],"job_id":b["job_id"],"mask_id":b["mask_id"],"rect":self.rect}),
        )
    }
    pub fn complete(
        &mut self,
        response: &Value,
        assets: Vec<(String, PreviewPixels)>,
        ctx: &egui::Context,
    ) {
        let Some((epoch, b)) = self.pending.take() else {
            self.invalidate();
            self.message = "未找到当前检查请求，已丢弃结果。".into();
            self.error = true;
            return;
        };
        let r = &response["result"];
        let same = self.epoch == epoch
            && self.binding.as_ref() == Some(&b)
            && self.valid_rect()
            && [
                "source_version",
                "source_sha256",
                "native_size",
                "job_id",
                "mask_id",
                "plan_id",
                "treatment_id",
                "mask_sha256",
                "protection_sha256",
            ]
            .iter()
            .all(|k| r.get(*k) == b.get(*k))
            && r["rect"] == json!(self.rect)
            && r["snapshot"] == "saved_target_and_protection_only"
            && r["final_effective_mask"] == false
            && r["protection_wins_in_overlay"] == true
            && r["source_pixels_modified"] == false
            && r["project_records_modified"] == false
            && matches!(
                s(r, "color_policy"),
                "embedded_icc_to_srgb" | "untagged_assumed_srgb"
            )
            && assets.len() == ROLES.len()
            && ROLES.iter().all(|(role, _)| {
                assets.iter().any(|(name, p)| {
                    name == &format!("mask-inspect-{role}")
                        && p.path == format!("inline-sha256:{}", s(&r["outputs"][*role], "sha256"))
                        && p.width == self.rect[2] as usize
                        && p.height == self.rect[3] as usize
                        && p.pixels.len() == p.width * p.height * 4
                })
            });
        if !same {
            self.invalidate();
            self.error = true;
            self.message = "检查返回与当前源图、已保存蒙版或裁框不一致，已丢弃。".into();
            return;
        }
        self.clear();
        for (role, p) in assets {
            if role == "mask-inspect-saved_overlay" { self.overlay_rgba = p.pixels.clone(); }
            if role == "mask-inspect-target" || role == "mask-inspect-protection" {
                self.raw_gray.insert(
                    role.clone(),
                    p.pixels.chunks_exact(4).map(|px| px[0]).collect(),
                );
            }
            let tex = ctx.load_texture(
                format!("{role}-{}", p.path),
                egui::ColorImage::from_rgba_unmultiplied([p.width, p.height], &p.pixels),
                egui::TextureOptions::NEAREST,
            );
            self.textures.insert(role, tex);
        }
        self.result = r.clone();
        self.error = false;
        self.message = "已加载保存快照；请滚动查看全部原尺寸图。".into();
    }
    fn sample(&self, x: usize, y: usize) -> Option<(u8, u8)> {
        if x >= self.rect[2] as usize || y >= self.rect[3] as usize {
            return None;
        }
        let index = y.checked_mul(self.rect[2] as usize)?.checked_add(x)?;
        Some((
            *self.raw_gray.get("mask-inspect-target")?.get(index)?,
            *self.raw_gray.get("mask-inspect-protection")?.get(index)?,
        ))
    }
    pub fn refinement_snapshot(&self) -> Option<RefineSnapshot<'_>> {
        if self.result.is_null() || self.overlay_rgba.is_empty() { return None; }
        Some((self.binding.as_ref()?, &self.result, &self.overlay_rgba,
            self.raw_gray.get("mask-inspect-target")?, self.raw_gray.get("mask-inspect-protection")?))
    }
    pub fn request_inspect(&mut self) -> Option<Value> { self.request() }
    pub(crate) fn current_binding(&self) -> Option<&Value> { self.binding.as_ref() }
    pub(crate) fn take_recovery_crop_request(&mut self) -> bool { std::mem::take(&mut self.recovery_crop_requested) }
    pub(crate) fn apply_recovery_crop(&mut self, crop: Option<[u32;4]>) {
        if let Some(rect)=crop {
            if rect!=self.rect {self.rect=rect;self.invalidate();}
            self.message="已返回待恢复裁框；请读取已保存蒙版后核对并原样重试。".into();self.error=false;
        } else {
            self.message="待恢复记录与当前源、蒙版或方案不匹配，记录已保留。".into();self.error=true;
        }
    }
    pub fn inspect(&self) -> Value {
        json!({"rect":self.rect,"available":self.binding.is_some(),"result":self.result,"roles":self.textures.keys().collect::<Vec<_>>(),"compare_original":self.compare_original,"message":self.message,"error":self.error})
    }
    fn locator_ui(&mut self, ui: &mut egui::Ui, controls: &mut Value, locator: Option<&TextureHandle>, may_change_crop: bool) -> Option<Value> {
        let mut request=None;
        if let Some(tex)=locator.filter(|_|self.binding.is_some()) {
            ui.small("点击缩略图定位裁框；滚轮缩放，中键拖动平移。缩略图用于定位，细节请读取原尺寸裁片。");
            let native=self.binding.as_ref().and_then(|b|b["native_size"].as_array()).and_then(|a|Some([u32::try_from(a.first()?.as_u64()?).ok()?,u32::try_from(a.get(1)?.as_u64()?).ok()?]));
            if let Some(native)=native.filter(|n|n[0]>0&&n[1]>0) {
                if ui.button("定位图适合窗口").clicked() {self.locator_zoom=1.0;self.locator_pan=egui::Vec2::ZERO;}
                if self.rect[2]==0 || self.rect[3]==0 || self.rect[2]>1024 || self.rect[3]>1024 || self.rect[2]>native[0] || self.rect[3]>native[1] {
                    ui.colored_label(Color32::YELLOW,"请先将裁片宽高调整到原图范围内，且每边不超过 1024 像素。");
                }
                let (viewport,response)=ui.allocate_exact_size(vec2(ui.available_width().max(120.0),220.0),egui::Sense::click_and_drag());
                controls["mask_locator_canvas"]=json!([viewport.min.x,viewport.min.y,viewport.max.x,viewport.max.y]);
                let mut transform=super::quality::CanvasTransform {image:[native[0] as f32,native[1] as f32],viewport,zoom:self.locator_zoom,pan:self.locator_pan};
                if response.hovered() && !ui.input(|i|i.pointer.primary_down()) {
                    // This wheel movement is used for locator zoom. Consume
                    // its vertical delta so the surrounding ScrollArea does
                    // not move the viewport during the same gesture.
                    let delta=ui.input_mut(|i| {let delta=i.smooth_scroll_delta.y;i.smooth_scroll_delta.y=0.0;delta});
                    if delta.abs()>0.0 {let next=(self.locator_zoom*(delta*0.003).exp()).clamp(0.5,12.0);
                        if let Some(p)=response.hover_pos(){let v=p-viewport.center()-self.locator_pan;self.locator_pan+=v*(1.0-next/self.locator_zoom);}
                        self.locator_zoom=next;transform.zoom=next;transform.pan=self.locator_pan;}
                }
                if response.dragged_by(egui::PointerButton::Middle) {self.locator_pan+=ui.input(|i|i.pointer.delta());transform.pan=self.locator_pan;}
                if may_change_crop && response.clicked_by(egui::PointerButton::Primary)
                    && let Some(rect)=response.interact_pointer_pos().and_then(|p|locator_crop(transform,p,native,self.rect))
                    && rect!=self.rect {self.rect=rect;self.invalidate();}
                let painter=ui.painter().with_clip_rect(viewport);
                painter.rect_filled(viewport,0.0,Color32::from_gray(24));
                let image=transform.image_rect();painter.image(tex.id(),image,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),Color32::WHITE);
                if self.valid_rect() {
                    let a=egui::pos2(image.min.x+image.width()*(self.rect[0] as f32/native[0] as f32),image.min.y+image.height()*(self.rect[1] as f32/native[1] as f32));
                    let size=vec2(image.width()*(self.rect[2] as f32/native[0] as f32),image.height()*(self.rect[3] as f32/native[1] as f32));
                    painter.rect_stroke(egui::Rect::from_min_size(a,size),0.0,egui::Stroke::new(2.0,Color32::YELLOW),egui::StrokeKind::Inside);
                }
            }
        } else if self.binding.is_some() {
            let button=ui.add_enabled(may_change_crop,egui::Button::new("加载母版缩略定位图"));
            controls["mask_locator_load"]=json!([button.rect.min.x,button.rect.min.y,button.rect.max.x,button.rect.max.y]);
            if button.clicked() && let Some(b)=self.binding.as_ref() {request=Some(json!({"op":"quality_source_preview","project":b["project"],"expected_version":b["source_version"],"max_side":2048}));}
        }
        request
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, controls: &mut Value, locator: Option<&TextureHandle>, may_change_crop: bool, may_read_crop: bool) -> Option<Value> {
        let mut request = None;
        let header=egui::CollapsingHeader::new("已保存蒙版 · 原尺寸检查").id_salt("saved-mask-inspection").show(ui,|ui|{
            ui.label("仅检查已保存的修改与保护灰度快照；不代表后续操作的最终有效范围。");
            ui.small("先载入当前源图对应的已保存任务与蒙版，草稿变更后须先保存。裁框使用原图像素，每边不超过 1024。");
            if self.binding.is_none(){ui.colored_label(Color32::YELLOW,"请选择当前已保存蒙版；未完成的绘制或未保存的草稿不可检查。");}
            let old=self.rect;
            ui.add_enabled_ui(may_change_crop, |ui| ui.horizontal_wrapped(|ui|{ for (i,label) in ["X ","Y ","宽 ","高 "].iter().enumerate(){ui.add(egui::DragValue::new(&mut self.rect[i]).range(if i<2 {0..=u32::MAX}else{1..=1024}).prefix(*label));} }));
            if self.rect!=old {self.invalidate();}
            if !may_change_crop {ui.colored_label(Color32::YELLOW,"当前笔画或待恢复请求尚未处理，裁框暂不能改变。");}
            if !may_change_crop && may_read_crop {
                let button=ui.button("返回待恢复裁框");
                controls["mask_inspect_recover_crop"]=json!([button.rect.min.x,button.rect.min.y,button.rect.max.x,button.rect.max.y]);
                if button.clicked() {self.recovery_crop_requested=true;}
            }
            if let Some(q)=self.locator_ui(ui,controls,locator,may_change_crop){request=Some(q);}
            let button=ui.add_enabled(self.valid_rect() && may_read_crop,egui::Button::new("读取已保存蒙版裁片"));
            controls["mask_inspect_request"]=json!([button.rect.min.x,button.rect.min.y,button.rect.max.x,button.rect.max.y]);
            if button.clicked(){request=self.request();}
            if !self.message.is_empty(){ui.colored_label(if self.error{Color32::LIGHT_RED}else{ui.visuals().text_color()},&self.message);}
            if !self.result.is_null() {
                ui.small(format!("源版本 {} · 任务 {} · 蒙版 {} · 裁框 {:?}",s(&self.result,"source_version"),s(&self.result,"job_id"),s(&self.result,"mask_id"),self.rect));
                if s(&self.result,"color_policy")=="untagged_assumed_srgb" {ui.colored_label(Color32::YELLOW,"原图未标注 ICC，原图裁片按 sRGB 假定；原始色彩无法确认。");}
                if self.textures.contains_key("mask-inspect-source") && self.textures.contains_key("mask-inspect-saved_overlay") {
                    ui.horizontal_wrapped(|ui| {
                        let compare=ui.button(if self.compare_original {"返回保存范围叠图"} else {"对照看原图"});
                        controls["mask_inspect_compare"]=json!([compare.rect.min.x,compare.rect.min.y,compare.rect.max.x,compare.rect.max.y]);
                        if compare.clicked() {self.compare_original = !self.compare_original;}
                        ui.label(if self.compare_original {"当前：原图裁片"} else {"当前：已保存范围叠图"});
                    });
                    let role=if self.compare_original {"mask-inspect-source"} else {"mask-inspect-saved_overlay"};
                    if let Some(tex)=self.textures.get(role) {
                        ui.small("此对照只切换同一原尺寸裁片的显示，不修改或确认蒙版。");
                        egui::ScrollArea::both().id_salt("mask-inspect-compare-scroll").max_height(360.0).show(ui,|ui| {
                            let ppp=ui.ctx().pixels_per_point().max(f32::MIN_POSITIVE);
                            let size=vec2(self.rect[2] as f32/ppp,self.rect[3] as f32/ppp);
                            let (allocated,_)=ui.allocate_exact_size(size+vec2(1.0/ppp,1.0/ppp),egui::Sense::hover());
                            let dest=native_dest(allocated.min,size,ppp);
                            controls["mask_inspect_compare_image"]=json!([dest.min.x,dest.min.y,dest.max.x,dest.max.y]);
                            ui.painter().image(tex.id(),dest,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),Color32::WHITE);
                        });
                    }
                }
                ui.small("1 个图像像素 = 1 个物理屏幕像素；系统缩放会改变逻辑尺寸。画面不足时滚动，不缩小。蓝色为保存的修改灰度，橙色突出所有非零保护；透明处请看独立灰度图。将指针放在任一图片上可读取原始灰度值。");
                let mut hovered=None;
                egui::ScrollArea::both().id_salt("mask-inspect-scroll").max_height(360.0).show(ui,|ui|{
                    ui.horizontal_top(|ui|{for (role,label) in ROLES {if let Some(tex)=self.textures.get(&format!("mask-inspect-{role}")){ui.vertical(|ui|{
                        ui.label(label);let ppp=ui.ctx().pixels_per_point().max(f32::MIN_POSITIVE);let size=vec2(self.rect[2] as f32/ppp,self.rect[3] as f32/ppp);
                        let (allocated,response)=ui.allocate_exact_size(size+vec2(1.0/ppp,1.0/ppp),egui::Sense::hover());
                        let dest=native_dest(allocated.min,size,ppp);
                        if let Some(pos)=response.hover_pos().filter(|p|dest.contains(*p)) {
                            let x=((pos.x-dest.min.x)*ppp).floor() as usize;let y=((pos.y-dest.min.y)*ppp).floor() as usize;
                            if let Some((target,protection))=self.sample(x,y){hovered=Some((x,y,target,protection));}
                        }
                        ui.painter().image(tex.id(),dest,egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.0,1.0)),Color32::WHITE);
                    });}}});
                });
                if let Some((x,y,target,protection))=hovered {ui.label(format!("原图像素 ({}, {})：修改灰度 {} / 保护灰度 {}（0–255）",self.rect[0]+x as u32,self.rect[1]+y as u32,target,protection));}
            }
        });
        controls["mask_inspect_header"]=json!([header.header_response.rect.min.x,header.header_response.rect.min.y,header.header_response.rect.max.x,header.header_response.rect.max.y]);
        request
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn status() -> Value {
        json!({"current_version":"v1", "versions":[{"id":"v1","parent_id":null,"image":{"sha256":"sourcehash","width":16,"height":16}}],
            "plans":[{"id":"plan1","base_version":"v1","state":"confirmed"}],
            "treatments":[{"id":"t1","plan_id":"plan1","source_version":"v1","source_sha256":"sourcehash","content_sha256":"t-hash"}],
            "treatment_confirmations":[{"id":"tc1","plan_id":"plan1","treatment_id":"t1","treatment_sha256":"t-hash","source_version":"v1","source_sha256":"sourcehash"}],
            "jobs":[{"id":"job1","base_version":"v1","base_sha256":"sourcehash","plan_id":"plan1","treatment_protection":{"policy_version":1,"plan_id":"plan1","treatment_id":"t1","treatment_sha256":"t-hash","treatment_source_version":"v1","treatment_source_sha256":"sourcehash","native_size":[16,16]}}],
            "quality_masks":[{"id":"mask1","job_id":"job1","base_version":"v1","base_sha256":"sourcehash","width":16,"height":16,"regions":[],"strokes":[],"mask":{"sha256":"targethash"},"protection":{"sha256":"protecthash"}}]})
    }
    fn draft() -> Value {
        json!({"regions":[],"strokes":[],"polygon":[]})
    }
    #[test]
    fn locator_preserves_native_coordinates_at_edges_under_zoom_pan_and_dpi() {
        let viewport=egui::Rect::from_min_size(egui::pos2(10.0,20.0),vec2(400.0,300.0));
        for ppp in [1.0,1.25,2.0] {
            let tf=super::super::quality::CanvasTransform {image:[1000.0,1000.0],viewport,zoom:1.0,pan:egui::Vec2::ZERO};
            let image=tf.image_rect();let crop=[0,0,256,256];
            assert_eq!(locator_crop(tf,image.min,[1000,1000],crop),Some([0,0,256,256]));
            assert_eq!(locator_crop(tf,image.max,[1000,1000],crop),Some([744,744,256,256]));
            let p=egui::pos2((image.center().x*ppp).round()/ppp,(image.center().y*ppp).round()/ppp);
            let centered=locator_crop(tf,p,[1000,1000],crop).unwrap();
            assert!((centered[0] as i32-372).abs()<=2 && (centered[1] as i32-372).abs()<=2);
            assert!(locator_crop(tf,viewport.left_center(),[1000,1000],crop).is_none(),"letterbox");
            let zoomed=super::super::quality::CanvasTransform {zoom:2.0,pan:vec2(35.0,-20.0),..tf};
            let z=zoomed.image_rect();let q=z.min+z.size()*0.5;
            assert_eq!(locator_crop(zoomed,q,[1000,1000],crop),Some([372,372,256,256]));
            assert!(locator_crop(zoomed,viewport.max+vec2(1.0,1.0),[1000,1000],crop).is_none());
        }
        let tf=super::super::quality::CanvasTransform {image:[16.0,16.0],viewport,zoom:1.0,pan:egui::Vec2::ZERO};
        assert!(locator_crop(tf,tf.image_rect().center(),[16,16],[0,0,256,16]).is_none());
        assert_eq!(locator_crop(tf,tf.image_rect().max,[16,16],[0,0,16,16]),Some([0,0,16,16]));
    }
    #[test]
    fn real_egui_locator_click_changes_only_crop_and_invalidates_old_async_result() {
        for ppp in [1.0,1.25] {
            let ctx=egui::Context::default();ctx.set_pixels_per_point(ppp);
            let tex=ctx.load_texture("locator-fixture",egui::ColorImage::filled([16,16],Color32::GRAY),egui::TextureOptions::NEAREST);
            let mut p=panel();let old=p.rect;let old_binding=p.binding.clone();
            p.request().unwrap();let mut stale=response();let assets=decode_outputs(&mut stale).unwrap();
            let mut controls=json!({});
            let frame=|p:&mut MaskInspectPanel, controls:&mut Value, tex:Option<&TextureHandle>, allowed:bool, events:Vec<egui::Event>| {
                *controls=json!({});let mut request=None;
                let mut out=ctx.run_ui(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1000.0,900.0))),events,..Default::default()},|ui|{
                    request=p.locator_ui(ui,controls,tex,allowed);
                });out.textures_delta.clear();request
            };
            assert!(frame(&mut p,&mut controls,None,true,vec![]).is_none());assert!(controls.get("mask_locator_canvas").is_none());assert!(controls.get("mask_locator_load").is_some());assert_eq!(p.rect,old);
            frame(&mut p,&mut controls,Some(&tex),true,vec![]);
            let a=controls["mask_locator_canvas"].as_array().unwrap_or_else(||panic!("locator controls missing: {controls}"));let viewport=egui::Rect::from_min_max(egui::pos2(a[0].as_f64().unwrap() as f32,a[1].as_f64().unwrap() as f32),egui::pos2(a[2].as_f64().unwrap() as f32,a[3].as_f64().unwrap() as f32));
            let tf=super::super::quality::CanvasTransform {image:[16.0,16.0],viewport,zoom:1.0,pan:egui::Vec2::ZERO};
            let pos=tf.image_rect().min+tf.image_rect().size()*0.75;let expected=locator_crop(tf,pos,[16,16],old).unwrap();assert_ne!(expected,old);
            let mouse=|pressed|egui::Event::PointerButton {pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
            frame(&mut p,&mut controls,Some(&tex),false,vec![egui::Event::PointerMoved(pos),mouse(true)]);
            frame(&mut p,&mut controls,Some(&tex),false,vec![mouse(false)]);assert_eq!(p.rect,old);
            frame(&mut p,&mut controls,Some(&tex),true,vec![egui::Event::PointerMoved(pos),mouse(true)]);
            assert!(frame(&mut p,&mut controls,Some(&tex),true,vec![mouse(false)]).is_none(),"locating must not issue a read or mutation");
            assert_eq!(p.rect,expected);assert_eq!(p.binding,old_binding);
            p.complete(&stale,assets,&ctx);assert!(p.result.is_null() && p.error);
        }
    }
    #[test]
    fn shape_numbers_are_exact_without_rounding_and_structure_stays_strict() {
        assert!(exact_shape_value(&json!({"points":[[2651,1677]],"weight":1}), &json!({"points":[[2651.0,1677.0]],"weight":1.0})));
        assert!(exact_shape_value(&json!(9007199254740992_u64),&json!(9007199254740992.0)));
        assert!(!exact_shape_value(&json!(9007199254740993_u64),&json!(9007199254740992.0)));
        assert!(!exact_shape_value(&json!(16777217),&json!(16777217_u32 as f32)));
        assert!(!exact_shape_value(&json!(1),&json!(1.000000000001)));
        assert!(!exact_shape_value(&json!({"point":[1,2],"mode":"target"}),&json!({"point":[1.0,2.0]})));
        assert!(!exact_shape_value(&json!([1,2]),&json!([2.0,1.0])));
        assert!(!exact_shape_value(&json!([1]),&json!([1.0,2.0])));
        assert!(!exact_shape_value(&json!(18446744073709551615_u64),&json!(18446744073709551616.0)));
    }
    #[test]
    fn saved_polygon_and_stroke_binding_accepts_only_exact_equal_values_and_current_scope() {
        let mut st=status();
        st["quality_masks"][0]["regions"]=json!([{"shape":"polygon","points":[[2651,1677],[2766,1473]],"mode":"target"}]);
        st["quality_masks"][0]["strokes"]=json!([{"points":[[3,4]],"radius":2,"mode":"target"}]);
        let d=json!({"regions":[{"shape":"polygon","points":[[2651.0,1677.0],[2766.0,1473.0]],"mode":"target"}],"strokes":[{"points":[[3.0,4.0]],"radius":2.0,"mode":"target"}],"polygon":[]});
        let check=|s:&Value,d:&Value| binding(s,"p","v1","sourcehash",[16,16],"job1","mask1",false,d,false);
        assert!(check(&st,&d).is_some());
        let mut altered=d.clone();altered["regions"][0]["points"][0][0]=json!(2651.00001);assert!(check(&st,&altered).is_none());
        altered=d.clone();altered["strokes"][0].as_object_mut().unwrap().remove("mode");assert!(check(&st,&altered).is_none());
        altered=d.clone();altered["regions"][0]["points"][0][0]=json!(16777217_u32 as f32);
        let mut lost=st.clone();lost["quality_masks"][0]["regions"][0]["points"][0][0]=json!(16777217_u32);assert!(check(&lost,&altered).is_none());
        let mut stale=st.clone();stale["versions"][0]["image"]["sha256"]=json!("changed");assert!(check(&stale,&d).is_none());
        stale=st.clone();stale["jobs"][0]["plan_id"]=json!("old-plan");assert!(check(&stale,&d).is_none());
    }
    #[test]
    fn locator_wheel_zoom_does_not_scroll_parent_but_outside_wheel_does() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture("wheel-fixture", egui::ColorImage::filled([16,16], Color32::WHITE), egui::TextureOptions::LINEAR);
        let mut p = panel();
        let mut controls = json!({});
        let frame = |p: &mut MaskInspectPanel, controls: &mut Value, events: Vec<egui::Event>, time: f64| {
            *controls = json!({});
            let mut offset = 0.0;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0,500.0))), events, time: Some(time), ..Default::default() }, |ui| {
                let result = egui::ScrollArea::vertical().id_salt("locator-wheel-parent").max_height(400.0).show(ui, |ui| {
                    ui.add_space(25.0);
                    p.locator_ui(ui, controls, Some(&texture), true);
                    ui.add_space(1000.0);
                });
                offset = result.state.offset.y;
            });
            out.textures_delta.clear();
            offset
        };
        frame(&mut p, &mut controls, vec![], 0.0);
        let rect = controls["mask_locator_canvas"].as_array().unwrap();
        let pos = egui::pos2((rect[0].as_f64().unwrap() + rect[2].as_f64().unwrap()) as f32/2.0, (rect[1].as_f64().unwrap() + rect[3].as_f64().unwrap()) as f32/2.0);
        let old_offset = frame(&mut p, &mut controls, vec![egui::Event::PointerMoved(pos)], 0.1);
        let old_zoom = p.locator_zoom;
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0,-80.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE };
        let inside_offset = frame(&mut p, &mut controls, vec![wheel.clone()], 0.2);
        assert_ne!(p.locator_zoom, old_zoom, "wheel over locator must zoom");
        assert!((inside_offset-old_offset).abs()<0.01, "wheel used for locator zoom must not scroll parent: {old_offset} -> {inside_offset}");
        let outside = egui::pos2(pos.x, 385.0);
        frame(&mut p, &mut controls, vec![egui::Event::PointerMoved(outside)], 0.3);
        let previous = p.locator_zoom;
        let outside_offset = frame(&mut p, &mut controls, vec![wheel], 0.4);
        assert!(outside_offset > inside_offset, "wheel outside locator must still scroll parent");
        assert_eq!(p.locator_zoom, previous);
    }
    fn panel() -> MaskInspectPanel {
        let mut p = MaskInspectPanel {
            rect: [1, 2, 4, 3],
            ..Default::default()
        };
        p.bind(
            &status(),
            "p",
            "v1",
            "sourcehash",
            [16, 16],
            "job1",
            "mask1",
            false,
            &draft(),
            false,
        );
        p
    }
    fn response() -> Value {
        let rgba = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([17, 20, 30, 255]),
        ));
        let gray =
            image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 3, image::Luma([77])));
        let inline = |im: &image::DynamicImage, mode: &str| {
            let mut out = Cursor::new(Vec::new());
            im.write_to(&mut out, image::ImageFormat::Png).unwrap();
            let bytes = out.into_inner();
            json!({"png_base64":STANDARD.encode(&bytes),"sha256":format!("{:x}",Sha256::digest(&bytes)),"width":4,"height":3,"mode":mode})
        };
        json!({"result":{"source_version":"v1","source_sha256":"sourcehash","native_size":[16,16],"job_id":"job1","mask_id":"mask1","plan_id":"plan1","treatment_id":"t1","mask_sha256":"targethash","protection_sha256":"protecthash","rect":[1,2,4,3],"color_policy":"untagged_assumed_srgb","snapshot":"saved_target_and_protection_only","final_effective_mask":false,"protection_wins_in_overlay":true,"source_pixels_modified":false,"project_records_modified":false,
            "outputs":{"source":inline(&rgba,"RGBA"),"target":inline(&gray,"L"),"protection":inline(&gray,"L"),"saved_overlay":inline(&rgba,"RGBA")}}})
    }
    #[test]
    fn saved_mask_compare_button_switches_same_frame_without_request_and_clears_on_invalidation() {
        let ctx=egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time=0.0);
        let mut p=panel();p.request().unwrap();
        let mut r=response();
        let overlay=image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(4,3,image::Rgba([220,80,10,255])));
        let mut encoded_overlay=Cursor::new(Vec::new());overlay.write_to(&mut encoded_overlay,image::ImageFormat::Png).unwrap();
        let bytes=encoded_overlay.into_inner();
        r["result"]["outputs"]["saved_overlay"]=json!({"png_base64":STANDARD.encode(&bytes),"sha256":format!("{:x}",Sha256::digest(&bytes)),"width":4,"height":3,"mode":"RGBA"});
        let assets=decode_outputs(&mut r).unwrap();p.complete(&r,assets,&ctx);
        let source_texture=p.textures["mask-inspect-source"].id();
        let overlay_texture=p.textures["mask-inspect-saved_overlay"].id();
        assert_ne!(source_texture,overlay_texture);
        let before_result=p.result.clone();let before_binding=p.binding.clone();
        let mut controls=json!({});
        let frame=|p:&mut MaskInspectPanel, controls:&mut Value, events:Vec<egui::Event>| {
            *controls=json!({});let mut request=None;
            let mut out=ctx.run_ui(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1000.0,900.0))),events,..Default::default()},|ui| {
                request=p.ui(ui,controls,None,true,true);
            });out.textures_delta.clear();(request,out.shapes)
        };
        let center=|value:&Value| {let a=value.as_array().expect("control rect");egui::pos2((a[0].as_f64().unwrap()+a[2].as_f64().unwrap()) as f32/2.0,(a[1].as_f64().unwrap()+a[3].as_f64().unwrap()) as f32/2.0)};
        let mouse=|pos,pressed|egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE};
        let texture_at=|shapes:&[egui::epaint::ClippedShape],rect:&Value| {
            let a=rect.as_array().unwrap();let x=a[0].as_f64().unwrap() as f32;let y=a[1].as_f64().unwrap() as f32;
            shapes.iter().find_map(|clipped|match &clipped.shape {egui::Shape::Mesh(mesh) if mesh.vertices.iter().any(|v|(v.pos.x-x).abs()<0.01&&(v.pos.y-y).abs()<0.01)=>Some(mesh.texture_id),_=>None})
        };
        assert!(frame(&mut p,&mut controls,vec![]).0.is_none());
        let header=center(&controls["mask_inspect_header"]);
        frame(&mut p,&mut controls,vec![egui::Event::PointerMoved(header),mouse(header,true)]);
        assert!(frame(&mut p,&mut controls,vec![mouse(header,false)]).0.is_none());
        let (_,overlay_shapes)=frame(&mut p,&mut controls,vec![]);
        let button=center(&controls["mask_inspect_compare"]);
        let image_rect=controls["mask_inspect_compare_image"].clone();
        assert!(!p.compare_original);
        assert_eq!(texture_at(&overlay_shapes,&image_rect),Some(overlay_texture));
        frame(&mut p,&mut controls,vec![egui::Event::PointerMoved(button),mouse(button,true)]);
        let (request,original_shapes)=frame(&mut p,&mut controls,vec![mouse(button,false)]);
        assert!(request.is_none());
        assert!(p.compare_original);assert_eq!(controls["mask_inspect_compare_image"],image_rect);
        assert_eq!(texture_at(&original_shapes,&image_rect),Some(source_texture));
        assert_eq!(p.result,before_result);assert_eq!(p.binding,before_binding);
        frame(&mut p,&mut controls,vec![egui::Event::PointerMoved(button),mouse(button,true)]);
        let (request,return_shapes)=frame(&mut p,&mut controls,vec![mouse(button,false)]);
        assert!(request.is_none());
        assert!(!p.compare_original);assert_eq!(controls["mask_inspect_compare_image"],image_rect);
        assert_eq!(texture_at(&return_shapes,&image_rect),Some(overlay_texture));
        p.compare_original=true;p.invalidate();assert!(!p.compare_original && p.textures.is_empty());
    }
    pub(crate) fn populated_for_callback_test() -> MaskInspectPanel {
        let mut p = panel();
        p.request().unwrap();
        let mut r = response();
        let assets = decode_outputs(&mut r).unwrap();
        p.complete(&r, assets, &egui::Context::default());
        p
    }
    pub(crate) fn pending_callback_fixture(project: &str) -> (MaskInspectPanel, Value, Vec<(String, PreviewPixels)>, Value) {
        let mut p=panel();p.binding.as_mut().unwrap()["project"]=json!(project);
        let binding=p.binding.clone().unwrap();p.request().unwrap();
        let mut response=response();let assets=decode_outputs(&mut response).unwrap();
        (p,response,assets,binding)
    }
    #[test]
    fn valid_pngs_are_bounded_hashed_decoded_and_scrubbed() {
        let mut p = panel();
        assert!(p.request().is_some());
        let mut r = response();
        let assets = decode_outputs(&mut r).unwrap();
        assert!(!r.to_string().contains("png_base64"));
        assert_eq!(assets.len(), 4);
        p.complete(&r, assets, &egui::Context::default());
        assert_eq!(p.textures.len(), 4);
        assert!(!p.error);
    }
    #[test]
    fn malformed_and_oversize_inline_images_fail_closed() {
        let mut r = response();
        r["result"]["outputs"]["source"]["sha256"] = json!("0".repeat(64));
        assert!(decode_outputs(&mut r).is_err());
        let mut r = response();
        r["result"]["outputs"]["target"]["mode"] = json!("RGBA");
        assert!(decode_outputs(&mut r).is_err());
        let mut r = response();
        r["result"]["outputs"]["target"]["width"] = json!(4000);
        assert!(decode_outputs(&mut r).is_err());
        let mut r = response();
        r["result"]["outputs"]["source"]["png_base64"] = json!("*invalid*");
        assert!(decode_outputs(&mut r).is_err());
        let mut r = response();
        r["result"]["outputs"]["source"]["png_base64"] = json!("A".repeat(MAX_INLINE + 4));
        assert!(decode_outputs(&mut r).is_err());
        let mut r = response();
        let original = STANDARD
            .decode(
                r["result"]["outputs"]["source"]["png_base64"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
        let truncated = &original[..40];
        r["result"]["outputs"]["source"]["png_base64"] = json!(STANDARD.encode(truncated));
        r["result"]["outputs"]["source"]["sha256"] =
            json!(format!("{:x}", Sha256::digest(truncated)));
        assert!(decode_outputs(&mut r).is_err());
        let mut r = response();
        let fake = b"not-png";
        r["result"]["outputs"]["source"]["png_base64"] = json!(STANDARD.encode(fake));
        r["result"]["outputs"]["source"]["sha256"] = json!(format!("{:x}", Sha256::digest(fake)));
        assert!(decode_outputs(&mut r).is_err());
    }
    #[test]
    fn authority_and_draft_changes_discard_async_results() {
        for key in [
            "job_id",
            "mask_id",
            "source_version",
            "source_sha256",
            "plan_id",
            "treatment_id",
            "mask_sha256",
            "protection_sha256",
            "rect",
        ] {
            let mut p = panel();
            p.request().unwrap();
            let mut r = response();
            let assets = decode_outputs(&mut r).unwrap();
            r["result"][key] = json!("wrong");
            p.complete(&r, assets, &egui::Context::default());
            assert!(p.error, "{key}");
            assert!(p.textures.is_empty());
        }
        let mut p = panel();
        p.request().unwrap();
        let mut changed = status();
        changed["plans"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"new","state":"confirmed","base_version":"v1"}));
        p.bind(
            &changed,
            "p",
            "v1",
            "sourcehash",
            [16, 16],
            "job1",
            "mask1",
            false,
            &draft(),
            false,
        );
        let mut r = response();
        let assets = decode_outputs(&mut r).unwrap();
        p.complete(&r, assets, &egui::Context::default());
        assert!(p.textures.is_empty());
        for (dirty, active, d) in [
            (true, false, draft()),
            (false, true, draft()),
            (
                false,
                false,
                json!({"regions":[],"strokes":[],"polygon":[[1,1]]}),
            ),
            (
                false,
                false,
                json!({"regions":[{"shape":"rect"}],"strokes":[],"polygon":[]}),
            ),
        ] {
            let mut p = panel();
            p.request().unwrap();
            p.bind(
                &status(),
                "p",
                "v1",
                "sourcehash",
                [16, 16],
                "job1",
                "mask1",
                dirty,
                &d,
                active,
            );
            let mut r = response();
            let assets = decode_outputs(&mut r).unwrap();
            p.complete(&r, assets, &egui::Context::default());
            assert!(p.textures.is_empty());
        }
    }
    #[test]
    fn changed_crop_or_binding_cannot_reuse_old_result() {
        let mut p = panel();
        p.request().unwrap();
        p.rect = [2, 2, 4, 3];
        p.invalidate();
        let mut r = response();
        let assets = decode_outputs(&mut r).unwrap();
        p.complete(&r, assets, &egui::Context::default());
        assert!(p.error);
        let mut p = panel();
        p.request().unwrap();
        p.bind(
            &status(),
            "p",
            "v1",
            "sourcehash",
            [16, 16],
            "other",
            "mask1",
            false,
            &draft(),
            false,
        );
        let mut r = response();
        let assets = decode_outputs(&mut r).unwrap();
        p.complete(&r, assets, &egui::Context::default());
        assert!(p.error);
    }
    #[test]
    fn missing_structured_treatment_can_still_bind_legacy_confirmed_plan() {
        let mut s = status();
        s["treatments"] = json!([]);
        s["treatment_confirmations"] = json!([]);
        s["jobs"][0]["treatment_protection"]["treatment_id"] = Value::Null;
        s["jobs"][0]["treatment_protection"]["treatment_sha256"] = Value::Null;
        s["jobs"][0]["treatment_protection"]["treatment_source_version"] = Value::Null;
        s["jobs"][0]["treatment_protection"]["treatment_source_sha256"] = Value::Null;
        assert!(
            binding(
                &s,
                "p",
                "v1",
                "sourcehash",
                [16, 16],
                "job1",
                "mask1",
                false,
                &draft(),
                false
            )
            .is_some()
        );
    }
    #[test]
    fn native_size_aligns_to_physical_pixels_and_reports_raw_gray() {
        for ppp in [1.0, 1.25, 2.0] {
            let size = vec2(4.0 / ppp, 3.0 / ppp);
            let r = native_dest(egui::pos2(5.13, 7.27), size, ppp);
            assert!((r.width() * ppp - 4.0).abs() < 0.001);
            assert!((r.height() * ppp - 3.0).abs() < 0.001);
            assert!(((r.min.x * ppp).round() - r.min.x * ppp).abs() < 0.001);
            assert!(((r.min.y * ppp).round() - r.min.y * ppp).abs() < 0.001);
        }
        let mut p = panel();
        p.request().unwrap();
        let mut r = response();
        let assets = decode_outputs(&mut r).unwrap();
        p.complete(&r, assets, &egui::Context::default());
        assert_eq!(p.sample(0, 0), Some((77, 77)));
        assert_eq!(p.sample(4, 0), None);
        p.invalidate();
        assert_eq!(p.sample(0, 0), None);
    }
    #[test]
    fn zero_alpha_source_does_not_hide_raw_nonzero_protection() {
        let mut r = response();
        let inline = |im: &image::DynamicImage, mode: &str| {
            let mut out = Cursor::new(Vec::new());
            im.write_to(&mut out, image::ImageFormat::Png).unwrap();
            let bytes = out.into_inner();
            json!({"png_base64":STANDARD.encode(&bytes),"sha256":format!("{:x}",Sha256::digest(&bytes)),"width":4,"height":3,"mode":mode})
        };
        let source = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([17, 20, 30, 0]),
        ));
        let zero =
            image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 3, image::Luma([0])));
        let one =
            image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(4, 3, image::Luma([1])));
        r["result"]["outputs"]["source"] = inline(&source, "RGBA");
        r["result"]["outputs"]["target"] = inline(&zero, "L");
        r["result"]["outputs"]["protection"] = inline(&one, "L");
        let mut p = panel();
        p.request().unwrap();
        let assets = decode_outputs(&mut r).unwrap();
        p.complete(&r, assets, &egui::Context::default());
        assert_eq!(p.sample(0, 0), Some((0, 1)));
    }
}
