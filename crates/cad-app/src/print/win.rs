//! Windows 原生打印（GDI，无需额外依赖）。
//!
//! 通过系统 `PrintDlgW` 选择打印机（可切换打印机、份数、打印机属性），
//! 然后使用 `StartDocW` / `StartPage` 把当前文档的矢量几何与文字直接提交到
//! 打印机设备上下文；不依赖 PDF 阅读器或外部程序。

use crate::print::{
    PrintFit, PrintOutcome, PrintSetup, collect_geometries, collect_texts, preview_fit,
};
use cad_core::{Document, Geometry, TextStyle, estimate_text_width};
use cad_render::tessellate_geometry;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

type Hdc = *mut c_void;
type Hwnd = *mut c_void;
type HgdiObj = *mut c_void;
type HgdiGlobal = *mut c_void;
type Hfont = *mut c_void;
type Hinstance = *mut c_void;

const PD_NOSELECTION: u32 = 0x0000_0004;
const PD_NOPAGENUMS: u32 = 0x0000_0008;
const PD_RETURNDC: u32 = 0x0000_0100;

const HORZRES: i32 = 8;
const VERTRES: i32 = 10;
const LOGPIXELSX: i32 = 88;

const PS_SOLID: i32 = 0;
const RGB_BLACK: u32 = 0x0000_0000;

const TRANSPARENT: i32 = 1;
const TA_BASELINE: u32 = 24;
const TA_LEFT: u32 = 0;

const FW_NORMAL: i32 = 400;
const DEFAULT_CHARSET: u32 = 1;
const OUT_DEFAULT_PRECIS: u32 = 0;
const CLIP_DEFAULT_PRECIS: u32 = 0;
const DEFAULT_QUALITY: u32 = 0;

const DM_ORIENTATION: u32 = 0x0000_0001;
const DMORIENT_PORTRAIT: i16 = 1;
const DMORIENT_LANDSCAPE: i16 = 2;

/// DEVMODEW 中 `dmFields` / `dmOrientation` 的固定偏移（与 32/64 位一致）。
const DEVMODE_FIELDS_OFFSET: usize = 72;
const DEVMODE_ORIENTATION_OFFSET: usize = 76;

#[repr(C)]
struct PrintDlgData {
    l_struct_size: u32,
    hwnd_owner: Hwnd,
    h_dev_mode: HgdiGlobal,
    h_dev_names: HgdiGlobal,
    h_dc: Hdc,
    flags: u32,
    n_from_page: u16,
    n_to_page: u16,
    n_min_page: u16,
    n_max_page: u16,
    n_copies: u16,
    h_instance: Hinstance,
    l_cust_data: isize,
    lpfn_print_hook: *mut c_void,
    lpfn_setup_hook: *mut c_void,
    lp_print_template_name: *const u16,
    lp_setup_template_name: *const u16,
    h_print_template: HgdiGlobal,
    h_setup_template: HgdiGlobal,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PointGdi {
    x: i32,
    y: i32,
}

#[repr(C)]
struct DocInfoW {
    cb_size: i32,
    lpsz_doc_name: *const u16,
    lpsz_output: *const u16,
    lpsz_datatype: *const u16,
    fw_type: u32,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn PrintDlgW(dlg: *mut PrintDlgData) -> i32;
    fn CommDlgExtendedError() -> u32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn StartDocW(hdc: Hdc, doc: *const DocInfoW) -> i32;
    fn StartPage(hdc: Hdc) -> i32;
    fn EndPage(hdc: Hdc) -> i32;
    fn EndDoc(hdc: Hdc) -> i32;
    fn AbortDoc(hdc: Hdc) -> i32;
    fn DeleteDC(hdc: Hdc) -> i32;
    fn ResetDCW(hdc: Hdc, dev_mode: *const c_void) -> Hdc;
    fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
    fn CreatePen(style: i32, width: i32, color: u32) -> HgdiObj;
    fn CreateSolidBrush(color: u32) -> HgdiObj;
    fn SelectObject(hdc: Hdc, object: HgdiObj) -> HgdiObj;
    fn DeleteObject(object: HgdiObj) -> i32;
    fn Polygon(hdc: Hdc, points: *const PointGdi, count: i32) -> i32;
    fn MoveToEx(hdc: Hdc, x: i32, y: i32, previous: *mut c_void) -> i32;
    fn LineTo(hdc: Hdc, x: i32, y: i32) -> i32;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        char_set: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face_name: *const u16,
    ) -> Hfont;
    fn SetTextAlign(hdc: Hdc, align: u32) -> u32;
    fn SetBkMode(hdc: Hdc, mode: i32) -> i32;
    fn TextOutW(hdc: Hdc, x: i32, y: i32, text: *const u16, count: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(handle: HgdiGlobal) -> *mut c_void;
    fn GlobalUnlock(handle: HgdiGlobal) -> i32;
    fn GlobalFree(handle: HgdiGlobal) -> HgdiGlobal;
    fn GetLastError() -> u32;
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 把页面 pt 坐标（原点左下、y 向上）映射到打印机设备像素（原点左上、y 向下）。
#[derive(Debug, Clone, Copy)]
struct PrinterMapping {
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    page_height: f64,
}

impl PrinterMapping {
    fn new(h_pp: f64, v_pp: f64, page: (f64, f64)) -> Self {
        let kx = h_pp / page.0;
        let ky = v_pp / page.1;
        let scale = kx.min(ky).max(1e-6);
        Self {
            scale,
            offset_x: (h_pp - page.0 * scale) * 0.5,
            offset_y: (v_pp - page.1 * scale) * 0.5,
            page_height: page.1,
        }
    }

    /// 页面 pt → 设备像素。
    fn map_pt(&self, x_pt: f64, y_pt: f64) -> (i32, i32) {
        let x = self.offset_x + x_pt * self.scale;
        let y = self.offset_y + (self.page_height - y_pt) * self.scale;
        (x.round() as i32, y.round() as i32)
    }
}

fn commdlg_error_message(code: u32) -> String {
    match code {
        0x1007 | 0x1008 | 0x100B => {
            "系统未安装打印机或默认打印机不可用，请先在 Windows 设置中添加打印机".to_string()
        }
        0x1001 | 0x1004 | 0x1005 => "打印机驱动初始化失败，请检查打印机连接与驱动状态".to_string(),
        other => format!("无法打开打印对话框（错误码 0x{other:X}）"),
    }
}

/// 弹出系统打印对话框并打印当前图纸。
pub(crate) fn print_document(doc: &Document, setup: &PrintSetup) -> Result<PrintOutcome, String> {
    let geometries = collect_geometries(doc);
    let Some(fit) = preview_fit(&geometries, setup) else {
        return Err("当前没有可见图形可打印".to_string());
    };
    unsafe {
        let mut dialog = PrintDlgData {
            l_struct_size: std::mem::size_of::<PrintDlgData>() as u32,
            hwnd_owner: null_mut(),
            h_dev_mode: null_mut(),
            h_dev_names: null_mut(),
            h_dc: null_mut(),
            flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION,
            n_from_page: 1,
            n_to_page: 1,
            n_min_page: 1,
            n_max_page: 1,
            n_copies: 1,
            h_instance: null_mut(),
            l_cust_data: 0,
            lpfn_print_hook: null_mut(),
            lpfn_setup_hook: null_mut(),
            lp_print_template_name: null(),
            lp_setup_template_name: null(),
            h_print_template: null_mut(),
            h_setup_template: null_mut(),
        };
        let accepted = PrintDlgW(&mut dialog);
        if accepted == 0 {
            let code = CommDlgExtendedError();
            free_dialog_handles(&mut dialog);
            if code == 0 {
                return Ok(PrintOutcome::Cancelled);
            }
            return Err(commdlg_error_message(code));
        }
        let mut hdc = dialog.h_dc;
        if hdc.is_null() {
            free_dialog_handles(&mut dialog);
            return Err("打印机未返回可用的设备上下文".to_string());
        }
        // 按当前页面设置强制设置纸张方向，保证与预览一致
        if !dialog.h_dev_mode.is_null() {
            match apply_orientation(hdc, dialog.h_dev_mode, setup.landscape) {
                Ok(updated) if !updated.is_null() => hdc = updated,
                Ok(_) => {}
                Err(error) => {
                    let _ = DeleteDC(hdc);
                    free_dialog_handles(&mut dialog);
                    return Err(error);
                }
            }
        }
        let copies = dialog.n_copies.clamp(1, 99) as usize;
        let text_style = doc
            .current_text_style()
            .cloned()
            .unwrap_or_else(TextStyle::standard);
        let result = print_to_dc(hdc, &geometries, &fit, setup, copies, &text_style);
        let _ = DeleteDC(hdc);
        free_dialog_handles(&mut dialog);
        result?;
        Ok(PrintOutcome::Printed)
    }
}

unsafe fn free_dialog_handles(dialog: &mut PrintDlgData) {
    if !dialog.h_dev_mode.is_null() {
        unsafe {
            GlobalFree(dialog.h_dev_mode);
        }
        dialog.h_dev_mode = null_mut();
    }
    if !dialog.h_dev_names.is_null() {
        unsafe {
            GlobalFree(dialog.h_dev_names);
        }
        dialog.h_dev_names = null_mut();
    }
}

/// 通过 DEVMODEW 设置打印方向并应用回设备上下文。
unsafe fn apply_orientation(
    hdc: Hdc,
    h_dev_mode: HgdiGlobal,
    landscape: bool,
) -> Result<Hdc, String> {
    unsafe {
        let raw = GlobalLock(h_dev_mode) as *mut u8;
        if raw.is_null() {
            return Ok(hdc);
        }
        let fields = raw.add(DEVMODE_FIELDS_OFFSET) as *mut u32;
        *fields |= DM_ORIENTATION;
        let orientation = raw.add(DEVMODE_ORIENTATION_OFFSET) as *mut i16;
        *orientation = if landscape {
            DMORIENT_LANDSCAPE
        } else {
            DMORIENT_PORTRAIT
        };
        let updated = ResetDCW(hdc, raw as *const c_void);
        GlobalUnlock(h_dev_mode);
        if updated.is_null() {
            Err(format!("设置打印方向失败（错误码 {}）", GetLastError()))
        } else {
            Ok(updated)
        }
    }
}

unsafe fn print_to_dc(
    hdc: Hdc,
    geometries: &[Geometry],
    fit: &PrintFit,
    setup: &PrintSetup,
    copies: usize,
    text_style: &TextStyle,
) -> Result<(), String> {
    unsafe {
        let h_pp = GetDeviceCaps(hdc, HORZRES);
        let v_pp = GetDeviceCaps(hdc, VERTRES);
        if h_pp <= 0 || v_pp <= 0 {
            return Err("打印机返回了无效的页面尺寸".to_string());
        }
        let page = setup.page_size();
        let mapping = PrinterMapping::new(h_pp as f64, v_pp as f64, page);

        let doc_name = to_wide("RustCAD 图纸");
        let doc_info = DocInfoW {
            cb_size: std::mem::size_of::<DocInfoW>() as i32,
            lpsz_doc_name: doc_name.as_ptr(),
            lpsz_output: null(),
            lpsz_datatype: null(),
            fw_type: 0,
        };
        if StartDocW(hdc, &doc_info) <= 0 {
            return Err(format!("启动打印任务失败（错误码 {}）", GetLastError()));
        }
        for copy_index in 0..copies.max(1) {
            if StartPage(hdc) <= 0 {
                let error = GetLastError();
                AbortDoc(hdc);
                return Err(format!("开始打印页面失败（错误码 {error}）"));
            }
            if let Err(error) = draw_page(hdc, geometries, fit, &mapping, text_style) {
                AbortDoc(hdc);
                return Err(error);
            }
            if EndPage(hdc) <= 0 {
                let error = GetLastError();
                AbortDoc(hdc);
                return Err(format!(
                    "结束打印页面失败（第 {} 份，错误码 {error}）",
                    copy_index + 1
                ));
            }
        }
        if EndDoc(hdc) <= 0 {
            return Err(format!("提交打印任务失败（错误码 {}）", GetLastError()));
        }
        Ok(())
    }
}

unsafe fn draw_page(
    hdc: Hdc,
    geometries: &[Geometry],
    fit: &PrintFit,
    mapping: &PrinterMapping,
    text_style: &TextStyle,
) -> Result<(), String> {
    unsafe {
        let dpi_x = GetDeviceCaps(hdc, LOGPIXELSX).max(72);
        let pen_width = ((dpi_x as f64) * 0.6 / 72.0).round().max(1.0) as i32;
        let pen = CreatePen(PS_SOLID, pen_width, RGB_BLACK);
        if pen.is_null() {
            return Err("创建打印画笔失败".to_string());
        }
        let old_pen = SelectObject(hdc, pen);
        SetBkMode(hdc, TRANSPARENT);

        // 0. 实心填充（三角化后按多边形填充，支持孤岛）
        let brush = CreateSolidBrush(RGB_BLACK);
        if !brush.is_null() {
            let old_brush = SelectObject(hdc, brush);
            for geometry in geometries {
                if let Geometry::Hatch(hatch) = geometry {
                    if !hatch.is_solid_fill() {
                        continue;
                    }
                    for triangle in cad_render::solid_hatch_triangles(hatch) {
                        let points = triangle.map(|p| {
                            let (px, py) = fit.map(p);
                            let (x, y) = mapping.map_pt(px, py);
                            PointGdi { x, y }
                        });
                        Polygon(hdc, points.as_ptr(), 3);
                    }
                }
            }
            SelectObject(hdc, old_brush);
            DeleteObject(brush);
        }

        // 1. 矢量线段（与预览/PDF 相同的几何来源）
        let density = (fit.scale * 4.0).max(1.0);
        let mut segments = Vec::new();
        for geometry in geometries {
            segments.clear();
            tessellate_geometry(geometry, density, &mut segments);
            for segment in &segments {
                let (px1, py1) = fit.map(segment.start);
                let (px2, py2) = fit.map(segment.end);
                let (x1, y1) = mapping.map_pt(px1, py1);
                let (x2, y2) = mapping.map_pt(px2, py2);
                MoveToEx(hdc, x1, y1, null_mut());
                LineTo(hdc, x2, y2);
            }
        }

        // 2. 文字（使用系统字体，支持中文；应用字体族与倾斜样式）
        SetTextAlign(hdc, TA_BASELINE | TA_LEFT);
        let width_factor = if text_style.width_factor.is_finite() && text_style.width_factor > 0.0 {
            text_style.width_factor
        } else {
            1.0
        };
        let italic = u32::from(
            text_style.oblique_angle.is_finite() && text_style.oblique_angle.abs() > 1e-4,
        );
        let face_name = if text_style.font_family.trim().is_empty() {
            "Microsoft YaHei".to_string()
        } else {
            text_style.font_family.trim().to_string()
        };
        let face = to_wide(&face_name);
        let mut fonts: HashMap<(i32, u32), Hfont> = HashMap::new();
        let mut old_font: Option<HgdiObj> = None;
        let mut selected_font: Option<Hfont> = None;
        for (position, height, content) in collect_texts(geometries) {
            let font_pt = height * fit.scale;
            if !(font_pt.is_finite() && font_pt >= 1.0) || content.is_empty() {
                continue;
            }
            let font_px = font_pt * mapping.scale;
            if font_px < 1.0 {
                continue;
            }
            let (px, py) = fit.map(position);
            let width_pt = estimate_text_width(&content, font_pt) * width_factor;
            let baseline_pt = py - font_pt * 0.35;
            let (x, y) = mapping.map_pt(px - width_pt * 0.5, baseline_pt);
            let font_height = -(font_px.round().max(1.0) as i32);
            let font_key = (font_height, italic);
            let font = match fonts.get(&font_key) {
                Some(font) => *font,
                None => {
                    let created = CreateFontW(
                        font_height,
                        0,
                        0,
                        0,
                        FW_NORMAL,
                        italic,
                        0,
                        0,
                        DEFAULT_CHARSET,
                        OUT_DEFAULT_PRECIS,
                        CLIP_DEFAULT_PRECIS,
                        DEFAULT_QUALITY,
                        0,
                        face.as_ptr(),
                    );
                    if created.is_null() {
                        continue;
                    }
                    fonts.insert(font_key, created);
                    created
                }
            };
            if selected_font != Some(font) {
                let previous = SelectObject(hdc, font);
                if old_font.is_none() {
                    old_font = Some(previous);
                }
                selected_font = Some(font);
            }
            let wide: Vec<u16> = content.encode_utf16().collect();
            TextOutW(hdc, x, y, wide.as_ptr(), wide.len() as i32);
        }
        if let Some(previous) = old_font {
            SelectObject(hdc, previous);
        }
        for (_, font) in fonts {
            DeleteObject(font);
        }
        SelectObject(hdc, old_pen);
        DeleteObject(pen);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printer_mapping_is_uniform_and_centered() {
        // 横向 A4 页面在 2000×3000 像素的可打印区域内按宽度适配并垂直居中
        let page = (841.8898, 595.2756);
        let mapping = PrinterMapping::new(2000.0, 3000.0, page);
        let expected_scale = 2000.0 / page.0;
        assert!((mapping.scale - expected_scale).abs() < 1e-9);
        assert!(mapping.offset_x.abs() < 1e-6);
        let used_height = page.1 * mapping.scale;
        assert!((mapping.offset_y - (3000.0 - used_height) * 0.5).abs() < 1e-6);
        // 页面左下角 → 设备左下（y 向下翻转）
        let (x, y) = mapping.map_pt(0.0, 0.0);
        assert_eq!(x, 0);
        assert_eq!(y, (mapping.offset_y + used_height).round() as i32);
        // 页面右上角 → 设备右上
        let (x, y) = mapping.map_pt(page.0, page.1);
        assert_eq!(x, 2000);
        assert_eq!(y, mapping.offset_y.round() as i32);
    }

    #[test]
    fn wide_string_is_null_terminated() {
        let wide = to_wide("图纸A");
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(wide.len(), 4);
    }

    #[test]
    fn commdlg_errors_are_human_readable() {
        assert!(commdlg_error_message(0x1008).contains("未安装打印机"));
        assert!(commdlg_error_message(0x1234).contains("0x1234"));
    }
}
