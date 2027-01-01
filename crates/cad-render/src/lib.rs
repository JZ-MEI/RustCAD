//! cad-render：wgpu 渲染管线、文字图集、细分缓存（通过 `eframe::wgpu` 重导出使用 wgpu）。
//! 约束见根目录 `ARCHITECTURE.md`：
//! - 几何全程 f64，上传前按浮动原点转为 f32 相机相对坐标；
//! - 线段在顶点着色器扩展为屏幕空间四边形，自绘 1px 抗锯齿；
//! - 通过 `egui_wgpu` 回调插入 eframe 渲染通道，egui 只负责 UI 与叠加层。

pub mod camera;
pub mod fill;
pub mod grid;
pub mod line_renderer;
pub mod pdf_underlay;
pub mod scene;
pub mod tessellate;

pub use camera::Camera2d;
pub use fill::{solid_hatch_loops, solid_hatch_triangles};
pub use line_renderer::{CadPaintCallback, LineRenderer, lineweight_to_logical_px};
pub use pdf_underlay::{MAX_PDF_BYTES, PdfPageInfo, pdf_page_info, render_pdf_page};
pub use scene::{
    ImageRaster, SceneEntity, SceneImage, SceneSnapshot, SceneText, pdf_underlay_failed,
    pdf_underlay_pending, pdf_underlay_work_pending, take_pdf_underlay_updates,
};
pub use tessellate::{arc_segment_count, tessellate_geometry};
