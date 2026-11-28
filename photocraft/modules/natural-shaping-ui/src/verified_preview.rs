//! Hash-bound, size-bounded native PNG decoding shared by evidence panels.
use super::{PreviewPixels, s};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

pub fn load(path: &str, asset: &Value, project: &str, color: bool) -> Result<PreviewPixels, String> {
    let sha = s(asset, "sha256");
    if sha.len() != 64
        || !sha
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err("锚点资产哈希无效".into());
    }
    let (width, height) = (
        asset["width"].as_u64().ok_or("锚点宽度无效")?,
        asset["height"].as_u64().ok_or("锚点高度无效")?,
    );
    if width == 0 || height == 0 || width > 8192 || height > 8192 || width * height > 512 * 512 {
        return Err("锚点视图超出原尺寸显示限制".into());
    }
    let assets =
        std::fs::canonicalize(Path::new(project).join("assets")).map_err(|e| e.to_string())?;
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    if canonical != assets.join(format!("{sha}.png")) {
        return Err("锚点视图不属于当前项目资产".into());
    }
    let file = std::fs::File::open(canonical).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 8 * 1024 * 1024 || format!("{:x}", Sha256::digest(&bytes)) != sha {
        return Err("锚点视图内容过大或哈希不一致".into());
    }
    let decoded = crate::anchor_color::decode(&bytes, color)?;
    if u64::from(decoded.width()) != width || u64::from(decoded.height()) != height {
        return Err("锚点视图尺寸与记录不一致".into());
    }
    Ok(PreviewPixels {
        slot: 0,
        path: path.into(),
        width: width as usize,
        height: height as usize,
        pixels: decoded.into_raw(),
    })
}
