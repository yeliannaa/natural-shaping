//! Display-only color conversion for prop anchor evidence. The saved asset is never changed.
use image::{DynamicImage, ImageDecoder, RgbaImage, codecs::png::PngDecoder};
use moxcms::{ColorProfile, Layout, RenderingIntent, TransformOptions};
use std::io::Cursor;

// PNG's default decoder may skip ancillary chunks with bad CRC. Inspect color
// chunks ourselves before treating a missing decoded ICC as an untagged image.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

fn be32(bytes: &[u8]) -> Result<u32, String> {
    let value: [u8; 4] = bytes.try_into().map_err(|_| "色彩元数据长度无效")?;
    Ok(u32::from_be_bytes(value))
}

fn declared_icc(bytes: &[u8]) -> Result<bool, String> {
    if bytes.get(..8) != Some(b"\x89PNG\r\n\x1a\n") {
        return Err("锚点视图不是有效 PNG".into());
    }
    let (mut pos, mut icc, mut srgb, mut gamma, mut chroma) = (8usize, false, false, None, None);
    let mut end = false;
    while pos < bytes.len() {
        let header = bytes.get(pos..pos.saturating_add(8)).ok_or("PNG 色彩元数据截断")?;
        let len = be32(&header[..4])? as usize;
        let data_start = pos.checked_add(8).ok_or("PNG 色彩元数据越界")?;
        let data_end = data_start.checked_add(len).ok_or("PNG 色彩元数据越界")?;
        let next = data_end.checked_add(4).ok_or("PNG 色彩元数据越界")?;
        let data = bytes.get(data_start..data_end).ok_or("PNG 色彩元数据截断")?;
        let checksum = be32(bytes.get(data_end..next).ok_or("PNG 色彩元数据截断")?)?;
        let tag = &header[4..8];
        if [b"iCCP", b"sRGB", b"gAMA", b"cHRM", b"cICP", b"mDCV", b"cLLI"].iter().any(|value| value.as_slice() == tag) {
            if crc32(bytes.get(pos + 4..data_end).ok_or("PNG 色彩元数据截断")?) != checksum {
                return Err("PNG 色彩元数据校验失败".into());
            }
            match tag {
                b"iCCP" if !icc => icc = true,
                b"sRGB" if !srgb && data.len() == 1 && data[0] <= 3 => srgb = true,
                b"gAMA" if gamma.is_none() && data.len() == 4 => gamma = Some(be32(data)?),
                b"cHRM" if chroma.is_none() && data.len() == 32 => {
                    let mut values = [0u32; 8];
                    for (index, value) in values.iter_mut().enumerate() {
                        *value = be32(&data[index * 4..index * 4 + 4])?;
                    }
                    chroma = Some(values);
                }
                b"cICP" | b"mDCV" | b"cLLI" => return Err("锚点图包含暂不支持的 HDR/色彩标记".into()),
                _ => return Err("PNG 色彩元数据重复或无效".into()),
            }
        }
        if tag == b"IEND" { end = true; break; }
        pos = next;
    }
    if !end || (icc && srgb) { return Err("PNG 色彩元数据冲突或不完整".into()); }
    if !icc {
        let standard_gamma = gamma.is_none_or(|value| value == 45455);
        let standard_chroma = chroma.is_none_or(|value| value == [31270,32900,64000,33000,30000,60000,15000,6000]);
        if !standard_gamma || !standard_chroma || (!srgb && gamma.is_some() != chroma.is_some()) {
            return Err("锚点图色彩标记不足或不是 sRGB，请先转换后再检查".into());
        }
    }
    Ok(icc)
}

pub(crate) fn decode(bytes: &[u8], color: bool) -> Result<RgbaImage, String> {
    let has_icc = if color { declared_icc(bytes)? } else { false };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(16 * 1024 * 1024);
    let mut decoder = PngDecoder::with_limits(Cursor::new(bytes), limits).map_err(|e| e.to_string())?;
    let profile = if color { decoder.icc_profile().map_err(|e| format!("读取 ICC 失败：{e}"))? } else { None };
    if has_icc != profile.is_some() { return Err("PNG 声明的 ICC 无法读取".into()); }
    let mut rgba = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?.into_rgba8();
    if let Some(profile) = profile {
        if profile.len() > 1024 * 1024 { return Err("ICC 文件过大".into()); }
        let source = ColorProfile::new_from_slice(&profile).map_err(|e| format!("ICC 无效：{e}"))?;
        if source.red_trc.is_none() || source.green_trc.is_none() || source.blue_trc.is_none() {
            return Err("ICC 缺少 RGB 曲线，无法可靠显示此锚点图".into());
        }
        let transform = source.create_transform_8bit(Layout::Rgb, &ColorProfile::new_srgb(), Layout::Rgb,
            TransformOptions { rendering_intent: RenderingIntent::Perceptual, allow_use_cicp_transfer: false, ..Default::default() })
            .map_err(|e| format!("不支持此 ICC：{e}"))?;
        let mut rgb = Vec::with_capacity(rgba.as_raw().len() / 4 * 3);
        for pixel in rgba.as_raw().chunks_exact(4) { rgb.extend_from_slice(&pixel[..3]); }
        let mut converted = vec![0; rgb.len()];
        transform.transform(&rgb, &mut converted).map_err(|e| format!("ICC 转换失败：{e}"))?;
        for (pixel, value) in rgba.as_mut().chunks_exact_mut(4).zip(converted.chunks_exact(3)) {
            pixel[..3].copy_from_slice(value);
        }
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

    fn png(icc: Option<Vec<u8>>) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = PngEncoder::new(&mut bytes);
        if let Some(profile) = icc { encoder.set_icc_profile(profile).unwrap(); }
        encoder.write_image(&[220, 100, 10, 0, 220, 100, 10, 64, 64, 120, 210, 255], 3, 1, ExtendedColorType::Rgba8).unwrap();
        bytes
    }

    fn insert_chunk(bytes: &[u8], kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut chunk = Vec::new();
        chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
        chunk.extend_from_slice(kind);
        chunk.extend_from_slice(data);
        chunk.extend_from_slice(&crc32(&chunk[4..]).to_be_bytes());
        let mut result = bytes[..33].to_vec(); // after IHDR, before IDAT
        result.extend(chunk);
        result.extend_from_slice(&bytes[33..]);
        result
    }

    #[test]
    fn anchor_color_p3_changes_rgb_but_preserves_alpha_and_untagged_is_unchanged() {
        let untagged = png(None);
        let raw = decode(&untagged, true).unwrap().into_raw();
        assert_eq!(raw, [220, 100, 10, 0, 220, 100, 10, 64, 64, 120, 210, 255]);
        let profile = ColorProfile::new_display_p3().encode().unwrap();
        let encoded = png(Some(profile));
        let data = decode(&encoded, false).unwrap().into_raw();
        let display = decode(&encoded, true).unwrap().into_raw();
        assert_eq!(data, raw);
        assert_ne!(display[..3], raw[..3]);
        assert_eq!([display[3], display[7], display[11]], [0, 64, 255]);
        assert_eq!(&display[..3], &display[4..7]);
    }

    #[test]
    fn anchor_color_rejects_corrupt_icc_and_bad_crc_but_keeps_numeric_masks() {
        let bad_profile = png(Some(vec![1, 2, 3, 4]));
        assert!(decode(&bad_profile, true).is_err());
        assert_eq!(decode(&bad_profile, false).unwrap().as_raw(), &[220,100,10,0,220,100,10,64,64,120,210,255]);
        let mut bad_crc = png(Some(ColorProfile::new_display_p3().encode().unwrap()));
        let offset = bad_crc.windows(4).position(|part| part == b"iCCP").unwrap();
        let len = be32(&bad_crc[offset - 4..offset]).unwrap() as usize;
        bad_crc[offset + 4 + len] ^= 1;
        assert!(decode(&bad_crc, true).is_err());
    }

    #[test]
    fn anchor_color_numeric_l_and_la_preserve_gray_and_alpha() {
        for (kind, values, expected) in [
            (ExtendedColorType::L8, vec![0, 127, 255], vec![0,0,0,255,127,127,127,255,255,255,255,255]),
            (ExtendedColorType::La8, vec![0,0,127,128,255,255], vec![0,0,0,0,127,127,127,128,255,255,255,255]),
        ] {
            let mut encoded = Vec::new();
            let mut encoder = PngEncoder::new(&mut encoded);
            // Numeric masks must not attempt to parse or apply this profile.
            encoder.set_icc_profile(vec![1, 2, 3]).unwrap();
            encoder.write_image(&values, 3, 1, kind).unwrap();
            assert_eq!(decode(&encoded, false).unwrap().into_raw(), expected);
            assert!(decode(&encoded, true).is_err());
        }
    }

    #[test]
    fn anchor_color_rejects_conflicting_or_unsupported_metadata() {
        let plain = png(None);
        let srgb = insert_chunk(&plain, b"sRGB", &[0]);
        assert!(decode(&srgb, true).is_ok());
        let wrong_gamma = insert_chunk(&srgb, b"gAMA", &100000u32.to_be_bytes());
        assert!(decode(&wrong_gamma, true).is_err());
        let lone_gamma = insert_chunk(&plain, b"gAMA", &45455u32.to_be_bytes());
        assert!(decode(&lone_gamma, true).is_err());
        let cicp = insert_chunk(&plain, b"cICP", &[1, 13, 0, 1]);
        assert!(decode(&cicp, true).is_err());
        let both = insert_chunk(&png(Some(ColorProfile::new_display_p3().encode().unwrap())), b"sRGB", &[0]);
        assert!(decode(&both, true).is_err());
    }

    #[test]
    fn anchor_color_uses_trc_when_icc_cicp_conflicts_and_rejects_missing_curve() {
        let p3 = ColorProfile::new_display_p3();
        let expected = decode(&png(Some(p3.encode().unwrap())), true).unwrap().into_raw();
        let mut conflict = p3.clone();
        conflict.cicp.as_mut().unwrap().transfer_characteristics = moxcms::TransferCharacteristics::Linear;
        let conflict_bytes = conflict.encode().unwrap();
        let parsed = ColorProfile::new_from_slice(&conflict_bytes).unwrap();
        assert_eq!(parsed.cicp.unwrap().transfer_characteristics, moxcms::TransferCharacteristics::Linear);
        let actual = decode(&png(Some(conflict_bytes)), true).unwrap().into_raw();
        assert_eq!(actual, expected, "ICC TRC must control conversion, not conflicting CICP");
        let mut no_curve = p3;
        no_curve.red_trc = None;
        assert!(decode(&png(Some(no_curve.encode().unwrap())), true).is_err());
    }

    #[test]
    #[ignore = "requires an independently generated ImageCms fixture"]
    fn anchor_color_matches_independent_lcms_fixture() {
        let dir = std::env::var_os("NS_ANCHOR_COLOR_FIXTURE").unwrap();
        let png = std::fs::read(std::path::Path::new(&dir).join("synthetic-p3.png")).unwrap();
        let expected = std::fs::read(std::path::Path::new(&dir).join("expected-rgba.bin")).unwrap();
        let actual = decode(&png, true).unwrap().into_raw();
        assert_eq!(actual.len(), expected.len());
        for (index, (a, b)) in actual.iter().zip(&expected).enumerate() {
            if index % 4 == 3 { assert_eq!(a, b); }
            else { assert!(a.abs_diff(*b) <= 2, "channel {index}: actual {a}, lcms {b}"); }
        }
    }
}
