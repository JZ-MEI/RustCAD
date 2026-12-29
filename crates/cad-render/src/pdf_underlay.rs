//! PDF 底图页面光栅化（基于纯 Rust 的 hayro PDF 渲染器）。
//!
//! 仅负责把指定 PDF 页面渲染为 RGBA8 像素，缓存与坐标变换由场景/应用层处理。

use crate::scene::ImageRaster;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{RenderCache, RenderSettings, render};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

/// PDF 页面元信息：总页数、页面尺寸（pt，未旋转的渲染尺寸）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdfPageInfo {
    pub page_count: usize,
    pub width_pt: f32,
    pub height_pt: f32,
}

type PageInfoCache = Mutex<HashMap<(String, u32, u128), Option<PdfPageInfo>>>;

fn page_info_cache() -> &'static PageInfoCache {
    static CACHE: OnceLock<PageInfoCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 读取 PDF 页数与指定页的页面尺寸（带文件修改时间缓存，可每帧安全调用）。
pub fn pdf_page_info(path: &str, page_index: u32) -> Option<PdfPageInfo> {
    let modified = std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let key = (path.to_string(), page_index, modified);
    if let Ok(cache) = page_info_cache().lock() {
        if let Some(cached) = cache.get(&key) {
            return *cached;
        }
    }
    let info = (|| {
        let data = std::fs::read(path).ok()?;
        let pdf = Pdf::new(data).ok()?;
        let pages = pdf.pages();
        let page = pages.get(page_index as usize)?;
        let (width_pt, height_pt) = page.render_dimensions();
        if !(width_pt.is_finite() && height_pt.is_finite() && width_pt > 0.0 && height_pt > 0.0) {
            return None;
        }
        Some(PdfPageInfo {
            page_count: pages.len(),
            width_pt,
            height_pt,
        })
    })();
    if let Ok(mut cache) = page_info_cache().lock() {
        if cache.len() > 128 {
            cache.clear();
        }
        cache.insert(key, info);
    }
    info
}

/// 把指定 PDF 页面渲染为 RGBA8 像素；`target_width` 为目标像素宽度（会限制最大边长）。
pub fn render_pdf_page(path: &str, page_index: u32, target_width: u32) -> Option<ImageRaster> {
    let data = std::fs::read(path).ok()?;
    let pdf = Pdf::new(data).ok()?;
    let pages = pdf.pages();
    let page = pages.get(page_index as usize)?;
    let (width_pt, height_pt) = page.render_dimensions();
    if !(width_pt.is_finite() && height_pt.is_finite() && width_pt > 0.0 && height_pt > 0.0) {
        return None;
    }
    let target_width = target_width.clamp(64, 4096);
    let mut scale = target_width as f32 / width_pt;
    let max_height = 4096.0_f32;
    if height_pt * scale > max_height {
        scale = max_height / height_pt;
    }
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let render_settings = RenderSettings {
        x_scale: scale,
        y_scale: scale,
        width: None,
        height: None,
        bg_color: WHITE,
    };
    let cache = RenderCache::new();
    let interpreter_settings = InterpreterSettings::default();
    let pixmap = render(page, &cache, &interpreter_settings, &render_settings);
    let width = pixmap.width() as u32;
    let height = pixmap.height() as u32;
    if width == 0 || height == 0 {
        return None;
    }
    let raw = pixmap.data_as_u8_slice();
    let expected = width as usize * height as usize * 4;
    if raw.len() < expected {
        return None;
    }
    // vello 输出预乘 RGBA8；由于背景为不透明白色，alpha 通常为 255，仍做一次反预乘兜底。
    let mut pixels = Vec::with_capacity(expected);
    for chunk in raw[..expected].chunks_exact(4) {
        let a = chunk[3];
        if a == 255 || a == 0 {
            pixels.extend_from_slice(&[chunk[0], chunk[1], chunk[2], a]);
        } else {
            let inv = 255.0 / a as f32;
            pixels.push((chunk[0] as f32 * inv).min(255.0) as u8);
            pixels.push((chunk[1] as f32 * inv).min(255.0) as u8);
            pixels.push((chunk[2] as f32 * inv).min(255.0) as u8);
            pixels.push(a);
        }
    }
    Some(ImageRaster {
        width,
        height,
        pixels,
    })
}
