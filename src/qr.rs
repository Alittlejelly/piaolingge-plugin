//! 从图片里取二维码内容。
//!
//! 移植 App 端 `QrPayloadDecoder` 的做法（原来是 ZXing）：整图先试一遍，
//! 不行再把图按「上/中/下横带」和「左/中/右竖带」切成 6 块重试 —— 截图里二维码
//! 往往只占一小块，整图检测容易失败；每一块都正相、反相各试一次（深色底截图）。

use image::GrayImage;

/// 超过这个边长就先缩小：手环二维码内容一般不长，超大图只会拖慢检测
const MAX_SIDE: u32 = 2400;

/// 从图片字节（PNG / JPEG）里解出二维码内容
pub fn decode_qr_bytes(bytes: &[u8]) -> Result<String, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("无法识别的图片：{e}"))?;
    let luma = img.to_luma8();
    let luma = shrink_if_huge(&luma);
    decode_qr_image(&luma).ok_or_else(|| "这张图里没找到二维码".to_string())
}

/// 在灰度图上找二维码，返回第一个解出来的内容
pub fn decode_qr_image(luma: &GrayImage) -> Option<String> {
    if let Some(text) = try_decode(luma) {
        return Some(text);
    }
    for (x, y, w, h) in candidate_regions(luma.width(), luma.height()) {
        let crop = image::imageops::crop_imm(luma, x, y, w, h).to_image();
        if let Some(text) = try_decode(&crop) {
            return Some(text);
        }
    }
    None
}

/// 单个区域：正相 + 反相
fn try_decode(luma: &GrayImage) -> Option<String> {
    let (w, h) = (luma.width() as usize, luma.height() as usize);
    if w < 16 || h < 16 {
        return None;
    }
    for inverted in [false, true] {
        let mut prepared =
            rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
                let v = luma.get_pixel(x as u32, y as u32).0[0];
                if inverted {
                    255u8.saturating_sub(v)
                } else {
                    v
                }
            });
        for grid in prepared.detect_grids() {
            if let Ok((_meta, content)) = grid.decode() {
                let text = content.trim().to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

/// 与 App 端一致的六块候选：三条横带 + 三条竖带
fn candidate_regions(w: u32, h: u32) -> Vec<(u32, u32, u32, u32)> {
    if w < 32 || h < 32 {
        return Vec::new();
    }
    let wide = ((w as f32 * 0.70) as u32).max(8).min(w);
    let tall = ((h as f32 * 0.55) as u32).max(8).min(h);
    let regions = [
        (0, 0, w, tall),
        (0, (h - tall) / 2, w, tall),
        (0, h - tall, w, tall),
        (0, 0, wide, h),
        ((w - wide) / 2, 0, wide, h),
        (w - wide, 0, wide, h),
    ];
    let mut out = Vec::new();
    for (x, y, rw, rh) in regions {
        if rw < 16 || rh < 16 {
            continue;
        }
        // 与整图相同或重复的块没必要再跑
        if rw == w && rh == h {
            continue;
        }
        if !out.contains(&(x, y, rw, rh)) {
            out.push((x, y, rw, rh));
        }
    }
    out
}

/// 图太大的话等比缩到 MAX_SIDE 以内（最近邻足够，二维码检测看的是黑白对比）
fn shrink_if_huge(luma: &GrayImage) -> GrayImage {
    let (w, h) = luma.dimensions();
    if w <= MAX_SIDE && h <= MAX_SIDE {
        return luma.clone();
    }
    let scale = MAX_SIDE as f32 / w.max(h) as f32;
    let nw = ((w as f32 * scale) as u32).max(16);
    let nh = ((h as f32 * scale) as u32).max(16);
    image::imageops::resize(luma, nw, nh, image::imageops::FilterType::Nearest)
}

/// 把二维码内容截断成给人看的一小段（状态栏用）
pub fn preview(text: &str) -> String {
    const MAX: usize = 42;
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    let head: String = text.chars().take(MAX).collect();
    format!("{head}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbImage;

    /// 用 qrcode crate 生成一张二维码图（含白边），返回 RGB 图
    fn qr_image(text: &str, scale: u32, quiet: u32) -> RgbImage {
        let code = qrcode::QrCode::new(text.as_bytes()).expect("encode qr");
        let colors = code.to_colors();
        let modules = code.width() as u32;
        let size = (modules + quiet * 2) * scale;
        let mut img = RgbImage::from_pixel(size, size, image::Rgb([255, 255, 255]));
        for y in 0..modules {
            for x in 0..modules {
                if colors[(y * modules + x) as usize] == qrcode::Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let px = (quiet + x) * scale + dx;
                            let py = (quiet + y) * scale + dy;
                            img.put_pixel(px, py, image::Rgb([0, 0, 0]));
                        }
                    }
                }
            }
        }
        img
    }

    fn png_bytes(img: &RgbImage) -> Vec<u8> {
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgb8(img.clone())
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .expect("encode png");
        buf
    }

    #[test]
    fn decodes_plain_qr() {
        let img = qr_image("https://m.damai.cn/t?code=XYZ", 4, 4);
        let text = decode_qr_bytes(&png_bytes(&img)).expect("decode");
        assert_eq!(text, "https://m.damai.cn/t?code=XYZ");
    }

    /// 截图场景：二维码只占画面下方一小条，靠候选区域才解得出来
    #[test]
    fn decodes_qr_inside_screenshot() {
        let qr = qr_image("A128-DEMO-1234", 3, 2);
        let mut canvas = RgbImage::from_pixel(600, 900, image::Rgb([250, 250, 250]));
        // 把二维码贴在底部中间
        let (qw, qh) = qr.dimensions();
        let ox = (600 - qw) / 2;
        let oy = 900 - qh - 20;
        image::imageops::overlay(&mut canvas, &qr, ox as i64, oy as i64);
        let text = decode_qr_bytes(&png_bytes(&canvas)).expect("decode from screenshot");
        assert_eq!(text, "A128-DEMO-1234");
    }

    /// 深色模式的截图：二维码是浅色底上的深色块，反相后才认得出
    #[test]
    fn decodes_inverted_qr() {
        let img = qr_image("dark-mode-qr", 4, 4);
        // 深色模式截图：整张图反相后再解
        let mut inverted = img.clone();
        image::imageops::colorops::invert(&mut inverted);
        let text = decode_qr_bytes(&png_bytes(&inverted)).expect("decode inverted");
        assert_eq!(text, "dark-mode-qr");
    }

    #[test]
    fn candidate_regions_are_sane() {
        let regions = candidate_regions(600, 900);
        assert!(!regions.is_empty());
        for (x, y, w, h) in regions {
            assert!(x + w <= 600 && y + h <= 900, "越界: {x},{y},{w},{h}");
            assert!(w >= 16 && h >= 16);
        }
    }

    #[test]
    fn blank_image_returns_error() {
        let img = RgbImage::from_pixel(200, 200, image::Rgb([255, 255, 255]));
        assert!(decode_qr_bytes(&png_bytes(&img)).is_err());
    }

    #[test]
    fn preview_truncates() {
        assert_eq!(preview("short"), "short");
        let long = "x".repeat(100);
        assert!(preview(&long).chars().count() <= 43);
    }
}
