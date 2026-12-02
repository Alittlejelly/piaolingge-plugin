//! 演唱会封面（海报）下发。
//!
//! 与手环端 `store.js handlePoster()` 对齐：插件把用户导入的封面压成目标尺寸的 JPEG，
//! base64 之后按 1500 字符分片逐条发送，手环端拼回 → 写 `internal://files/poster_v6_<id>.jpg`。
//!
//! ```jsonc
//! // 手环 → 插件
//! { "protocol", "type": "poster_request", "id": "7", "w": 432, "h": 692 }
//! // 插件 → 手环（分片）
//! { "protocol", "type": "poster", "id": "7", "ok": true,
//!   "seq": 0, "total": 42, "len": 62134, "data": "<1500 字符 base64>" }
//! // 没有封面
//! { "protocol", "type": "poster", "id": "7", "ok": false }
//! // 手环报缺片 → 只补那几片
//! { "protocol", "type": "poster_ack", "id": "7", "missing": [3, 9] }
//! ```
//!
//! 分片之间用宿主定时器隔开（30ms），不阻塞事件循环、也不至于把 BLE 队列压满。

use std::collections::VecDeque;
use std::sync::Arc;

use astrobox_ng_wit::astrobox::psys_host_v4;
use base64::Engine;
use serde_json::json;

use crate::push::{self, PROTOCOL};
use crate::state::{self, PosterJob};

/// 单片 base64 字符数（与 App 端一致）
pub const POSTER_CHUNK: usize = 1500;
/// 手环没报尺寸时的兜底宽度
pub const POSTER_WIDTH_DEFAULT: u32 = 480;
/// 手环报的宽度上限：再大 BLE 分片太多、手环内存也吃紧
pub const POSTER_WIDTH_MAX: u32 = 600;
pub const POSTER_QUALITY: u8 = 85;
/// 分片间隔
pub const POSTER_CHUNK_GAP_MS: u64 = 30;
/// 定时器 payload 前缀
pub const TICK_PREFIX: &str = "piaolingge_poster_tick:";
/// 手环端 handlePoster 的硬限制
const POSTER_TOTAL_MAX: usize = 512;

/// 手环要封面
pub async fn on_request(addr: Option<String>, id: &str, w: u32, h: u32) {
    let addr = match addr {
        Some(a) => a,
        None => {
            let a = state::lock().selected_addr.clone();
            match a {
                Some(a) => a,
                None => {
                    tracing::warn!("收到封面请求但没有来源地址，忽略");
                    return;
                }
            }
        }
    };
    if id.is_empty() {
        return;
    }

    let source = {
        let st = state::lock();
        st.ticket_index(id)
            .and_then(|i| st.tickets[i].poster.clone())
            .filter(|b| !b.is_empty())
    };

    let Some(bytes) = source else {
        tracing::info!("手环要封面 id={id}，但这张票没有导入封面 → ok:false");
        let _ = push::send_json(
            &addr,
            &json!({"protocol": PROTOCOL, "type": "poster", "id": id, "ok": false}),
        )
        .await;
        let mut st = state::lock();
        st.poster_status = format!(
            "手环要看第 {id} 张票的封面，但那张票还没导入封面（票券详情里可以上传）"
        );
        return;
    };

    // 已经为同一张票在传：不重复开第二路分片
    {
        let st = state::lock();
        if let Some(job) = &st.poster_job {
            if job.id == id {
                tracing::info!("封面 {id} 正在传输中，跳过重复请求");
                return;
            }
        }
    }

    let (tw, th) = target_size(w, h);
    let b64 = match encode_poster(&bytes, tw, th) {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!("封面编码失败 id={id}: {e}");
            let _ = push::send_json(
                &addr,
                &json!({"protocol": PROTOCOL, "type": "poster", "id": id, "ok": false}),
            )
            .await;
            let mut st = state::lock();
            st.poster_status = format!("封面编码失败：{e}");
            return;
        }
    };

    start_transfer(addr, id, b64, None, tw, th).await;
}

/// 手环报缺片：只补缺的那几片（有缓存时）
pub fn on_ack(addr: Option<String>, id: &str, missing: Vec<usize>) {
    if id.is_empty() || missing.is_empty() {
        return;
    }
    let id = id.to_string();
    let (b64, addr) = {
        let st = state::lock();
        (st.get_poster_cache(&id).cloned(), addr.or_else(|| st.selected_addr.clone()))
    };
    let (Some(b64), Some(addr)) = (b64, addr) else {
        // 缓存已被淘汰：整张重发由手环下一次 poster_request 完成
        tracing::info!("封面补片请求 id={id} 但缓存已淘汰，等待手环重新索要");
        return;
    };
    tracing::info!("封面补片 id={id}：缺 {} 片", missing.len());
    // 分片任务放到异步任务里跑，事件回调里不阻塞
    astrobox_ng_wit::spawn(async move {
        start_transfer_with_seqs(addr, &id, b64, missing).await;
    });
}

fn target_size(requested_w: u32, requested_h: u32) -> (u32, u32) {
    let tw = if (200..=POSTER_WIDTH_MAX).contains(&requested_w) {
        requested_w
    } else if requested_w > POSTER_WIDTH_MAX {
        POSTER_WIDTH_MAX
    } else {
        POSTER_WIDTH_DEFAULT
    };
    let th = if (200..=2400).contains(&requested_h) {
        requested_h
    } else {
        (tw as f32 * 1.6).round() as u32
    };
    (tw.max(1), th.max(1))
}

/// 把任意图片压成手环要的 JPEG → base64
pub fn encode_poster(source: &[u8], target_w: u32, target_h: u32) -> Result<String, String> {
    let img = image::load_from_memory(source).map_err(|e| format!("无法识别的图片：{e}"))?;
    let rgb = img.to_rgb8();
    let (sw, sh) = rgb.dimensions();
    if sw == 0 || sh == 0 {
        return Err("图片尺寸为 0".into());
    }

    // cover：先按比例放大到铺满，再居中裁出目标尺寸
    let scale = f32::max(
        target_w as f32 / sw as f32,
        target_h as f32 / sh as f32,
    );
    let scaled_w = ((sw as f32 * scale).round() as u32).max(target_w);
    let scaled_h = ((sh as f32 * scale).round() as u32).max(target_h);
    let scaled = image::imageops::resize(
        &rgb,
        scaled_w,
        scaled_h,
        image::imageops::FilterType::Triangle,
    );
    let ox = (scaled_w - target_w) / 2;
    let oy = (scaled_h - target_h) / 2;
    let mut out = image::imageops::crop_imm(&scaled, ox, oy, target_w, target_h).to_image();

    // 遮罩渐变：上 #3E3E3E(α242) → 27% 处透明 → 63.5% 起纯黑（与 App 端一致）
    apply_mask_gradient(&mut out);

    let mut buf = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, POSTER_QUALITY);
    enc.encode_image(&image::DynamicImage::ImageRgb8(out))
        .map_err(|e| format!("JPEG 编码失败：{e}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(buf))
}

/// 逐行把渐变遮罩压到图上（行内像素相同，按行算一次）
fn apply_mask_gradient(img: &mut image::RgbImage) {
    let (w, h) = img.dimensions();
    if h <= 1 {
        return;
    }
    for y in 0..h {
        let p = y as f32 / (h - 1) as f32;
        let (alpha, shade) = if p <= 0.27 {
            let k = p / 0.27;
            // 起点 (242, 62,62,62) → 终点全透明（Android 的 TRANSPARENT 是 0x00000000）
            (242.0 * (1.0 - k), 62.0 * (1.0 - k))
        } else if p <= 0.635 {
            let k = (p - 0.27) / (0.635 - 0.27);
            (255.0 * k, 0.0)
        } else {
            (255.0, 0.0)
        };
        let a = alpha / 255.0;
        let inv = 1.0 - a;
        let shade = shade.clamp(0.0, 255.0);
        for x in 0..w {
            let px = img.get_pixel_mut(x, y);
            for c in 0..3 {
                let v = shade * a + px[c] as f32 * inv;
                px[c] = v.clamp(0.0, 255.0).round() as u8;
            }
        }
    }
}

async fn start_transfer(
    addr: String,
    id: &str,
    b64: String,
    seqs: Option<Vec<usize>>,
    tw: u32,
    th: u32,
) {
    let total = b64_len_to_total(b64.len());
    let pending: VecDeque<usize> = match seqs {
        Some(s) => s.into_iter().filter(|q| *q < total).collect(),
        None => (0..total).collect(),
    };
    if pending.is_empty() {
        return;
    }
    {
        let mut st = state::lock();
        st.put_poster_cache(id, b64.clone());
        st.poster_job = Some(PosterJob {
            id: id.to_string(),
            addr: addr.clone(),
            b64: Arc::new(b64),
            total,
            pending,
            timer: None,
        });
        st.poster_status = format!(
            "正在下发封面：{tw}×{th}px，{total} 片（{:.0} KB base64）",
            st.get_poster_cache(id).map(|s| s.len()).unwrap_or(0) as f32 / 1024.0
        );
    }
    send_next(id).await;
}

async fn start_transfer_with_seqs(addr: String, id: &str, b64: String, seqs: Vec<usize>) {
    let total = b64_len_to_total(b64.len());
    let pending: VecDeque<usize> = seqs.into_iter().filter(|q| *q < total).collect();
    if pending.is_empty() {
        return;
    }
    let first = pending.len();
    {
        let mut st = state::lock();
        st.poster_job = Some(PosterJob {
            id: id.to_string(),
            addr,
            b64: Arc::new(b64),
            total,
            pending,
            timer: None,
        });
        st.poster_status = format!("补发 {first} 片封面");
    }
    send_next(id).await;
}

fn b64_len_to_total(len: usize) -> usize {
    let total = len.div_ceil(POSTER_CHUNK);
    total.min(POSTER_TOTAL_MAX).max(0)
}

/// 发下一片；还有剩余就挂定时器继续（30ms 一片，不阻塞事件循环）
pub async fn send_next(id: &str) {
    // 取一片（不跨 await 持锁）
    let step = {
        let mut st = state::lock();
        let Some(job) = st.poster_job.as_mut() else {
            return;
        };
        if job.id != id {
            return;
        }
        let Some(seq) = job.pending.pop_front() else {
            st.poster_job = None;
            st.poster_status = "封面下发完成 ✓".into();
            return;
        };
        let total = job.total;
        let addr = job.addr.clone();
        let b64 = job.b64.clone();
        let from = seq * POSTER_CHUNK;
        let to = usize::min(b64.len(), from + POSTER_CHUNK);
        let piece = &b64[from..to];
        let msg = json!({
            "protocol": PROTOCOL,
            "type": "poster",
            "id": id,
            "ok": true,
            "seq": seq,
            "total": total,
            "len": b64.len(),
            "data": piece,
        });
        let remaining = job.pending.len();
        (addr, seq, total, msg, remaining)
    };

    let (addr, seq, total, msg, remaining) = step;
    if let Err(e) = push::send_json(&addr, &msg).await {
        tracing::warn!("封面分片 {seq}/{total} 发送失败：{e}");
        let mut st = state::lock();
        st.poster_job = None;
        st.poster_status = format!("封面下发中断：{e}");
        return;
    }
    if seq + 1 == total || remaining == 0 {
        let mut st = state::lock();
        if st.poster_job.as_ref().map(|j| j.id == id).unwrap_or(false) {
            st.poster_job = None;
            st.poster_status = format!("封面下发完成 ✓（{total} 片）");
        }
        return;
    }

    // 还有剩余：挂定时器推进下一片
    let payload = format!("{TICK_PREFIX}{id}");
    let timer = psys_host_v4::timer::set_timeout(POSTER_CHUNK_GAP_MS, &payload);
    let mut st = state::lock();
    if let Some(job) = st.poster_job.as_mut() {
        if job.id == id {
            job.timer = Some(timer);
            return;
        }
    }
    psys_host_v4::timer::clear_timer(timer);
}

/// 定时器事件入口：payload 形如 `piaolingge_poster_tick:<id>`
pub async fn on_tick(id: &str) {
    send_next(id).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png)
            .expect("encode png");
        buf
    }

    #[test]
    fn encodes_to_jpeg_base64() {
        let src = png_bytes(800, 1200);
        let b64 = encode_poster(&src, 240, 384).expect("encode");
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&b64)
            .expect("b64");
        assert_eq!(&raw[..2], &[0xFF, 0xD8], "should be a JPEG");
        // 解码回来看尺寸
        let back = image::load_from_memory(&raw).expect("decode").to_rgb8();
        assert_eq!(back.dimensions(), (240, 384));
    }

    #[test]
    fn total_chunks_within_band_limit() {
        assert_eq!(b64_len_to_total(0), 0);
        assert_eq!(b64_len_to_total(1), 1);
        assert_eq!(b64_len_to_total(POSTER_CHUNK), 1);
        assert_eq!(b64_len_to_total(POSTER_CHUNK + 1), 2);
    }

    #[test]
    fn target_size_rules() {
        assert_eq!(target_size(0, 0), (POSTER_WIDTH_DEFAULT, 768));
        assert_eq!(target_size(432, 692), (432, 692));
        assert_eq!(target_size(900, 900), (POSTER_WIDTH_MAX, 900));
        assert_eq!(target_size(100, 0), (POSTER_WIDTH_DEFAULT, 768));
    }

    #[test]
    fn gradient_darkens_bottom() {
        let mut img = image::RgbImage::from_pixel(4, 100, image::Rgb([200, 200, 200]));
        apply_mask_gradient(&mut img);
        let top = img.get_pixel(0, 0);
        let bottom = img.get_pixel(0, 99);
        assert!(top[0] > bottom[0], "top {top:?} should be lighter than bottom {bottom:?}");
        assert_eq!(bottom, &image::Rgb([0, 0, 0]));
    }
}
