//! 渲染用场景快照：从 [`Document`] 提取可见图层的实体几何与解析后的有效样式（f64，与文档解耦）。

use cad_core::{Aabb, Color, Document, Geometry, Point2, ResolvedStyle, Revision};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// 场景中的单个实体：几何（已过滤掉隐藏图层）+ 解析后的样式（颜色 / 线型 / 线宽）。
#[derive(Debug, Clone)]
pub struct SceneEntity {
    geometry: Geometry,
    style: ResolvedStyle,
    /// 世界坐标包围盒（用于渲染视口裁剪；`None` 表示无法计算、始终参与渲染）。
    bounds: Option<Aabb>,
}

impl SceneEntity {
    pub fn geometry(&self) -> &Geometry {
        &self.geometry
    }

    /// 实体的有效样式（已逐项合并图层默认值与实体覆盖）。
    pub fn style(&self) -> ResolvedStyle {
        self.style
    }

    /// 世界坐标包围盒，用于视口裁剪。
    pub fn bounds(&self) -> Option<Aabb> {
        self.bounds
    }
}

/// 场景中的文字（文字实体的内容或标注标签），位置为文字框中心（世界坐标 f64）。
#[derive(Debug, Clone)]
pub struct SceneText {
    pub position: Point2,
    /// 字高（世界单位）。
    pub height: f64,
    pub content: String,
    pub color: Color,
    /// 透明度：0 = 不透明，1 = 完全透明。
    pub transparency: f32,
    /// 字体族（空字符串表示系统默认字体）。
    pub font_family: String,
    /// 宽度因子（1.0 为正常宽度）。
    pub width_factor: f32,
    /// 倾斜角（弧度，0 为不倾斜）。
    pub oblique_angle: f32,
}

/// 解码后的光栅图像像素（RGBA8）。
#[derive(Debug)]
pub struct ImageRaster {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// 场景中的光栅图像参照。
#[derive(Debug, Clone)]
pub struct SceneImage {
    /// 左下、右下、右上、左上角（世界坐标）。
    pub corners: [Point2; 4],
    pub raster: Arc<ImageRaster>,
    pub opacity: f32,
}

/// 解码后的图像缓存：限制条目数与总像素字节数，避免大量/超大图片常驻内存。
const MAX_RASTER_CACHE_ENTRIES: usize = 32;
const MAX_RASTER_CACHE_BYTES: usize = 128 * 1024 * 1024;

struct RasterCache {
    entries: HashMap<String, (SystemTime, Arc<ImageRaster>)>,
    order: VecDeque<String>,
    bytes: usize,
}

impl RasterCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
        }
    }

    fn insert(&mut self, key: String, stamp: SystemTime, raster: Arc<ImageRaster>) {
        let size = raster.pixels.len();
        if let Some((_, old)) = self.entries.insert(key.clone(), (stamp, raster)) {
            self.bytes = self.bytes.saturating_sub(old.pixels.len());
            if let Some(pos) = self.order.iter().position(|k| *k == key) {
                self.order.remove(pos);
            }
        }
        self.bytes = self.bytes.saturating_add(size);
        self.order.push_back(key);
        while self.entries.len() > MAX_RASTER_CACHE_ENTRIES
            || (self.bytes > MAX_RASTER_CACHE_BYTES && self.entries.len() > 1)
        {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some((_, removed)) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(removed.pixels.len());
            }
        }
    }
}

type RasterCacheCell = Mutex<RasterCache>;

fn raster_cache() -> &'static RasterCacheCell {
    static CACHE: OnceLock<RasterCacheCell> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(RasterCache::new()))
}

fn load_raster(path: &str) -> Option<Arc<ImageRaster>> {
    let file_path = PathBuf::from(path);
    let modified = std::fs::metadata(&file_path).ok()?.modified().ok()?;
    if let Some((stamp, raster)) = raster_cache().lock().ok()?.entries.get(path) {
        if *stamp == modified {
            return Some(raster.clone());
        }
    }
    let reader = image::ImageReader::open(&file_path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let decoded = reader.decode().ok()?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    let raster = Arc::new(ImageRaster {
        width,
        height,
        pixels: rgba.into_raw(),
    });
    if let Ok(mut cache) = raster_cache().lock() {
        cache.insert(path.to_string(), modified, raster.clone());
    }
    Some(raster)
}

/// PDF 底图缓存渲染宽度（像素）。
const PDF_RASTER_WIDTH: u32 = 1600;

fn load_pdf_raster(path: &str, page: u32) -> Option<Arc<ImageRaster>> {
    let file_path = PathBuf::from(path);
    let modified = std::fs::metadata(&file_path).ok()?.modified().ok()?;
    let key = format!("pdf:{page}:{path}");
    if let Some((stamp, raster)) = raster_cache().lock().ok()?.entries.get(&key) {
        if *stamp == modified {
            return Some(raster.clone());
        }
    }
    let raster = Arc::new(crate::pdf_underlay::render_pdf_page(
        path,
        page,
        PDF_RASTER_WIDTH,
    )?);
    if let Ok(mut cache) = raster_cache().lock() {
        cache.insert(key, modified, raster.clone());
    }
    Some(raster)
}

/// 某一时刻文档可见内容的只读快照。
///
/// `id` 全局单调递增，用于渲染器判断快照是否被替换（比修订号可靠，
/// 因为切换文档后修订号可能重复）。
#[derive(Debug)]
pub struct SceneSnapshot {
    id: u64,
    revision: Revision,
    entities: Vec<SceneEntity>,
    texts: Vec<SceneText>,
    images: Vec<SceneImage>,
}

static NEXT_SCENE_ID: AtomicU64 = AtomicU64::new(1);

impl SceneSnapshot {
    /// 从文档提取所有位于可见图层上的实体及其解析样式。
    pub fn from_document(doc: &Document) -> Self {
        Self::from_document_with(doc, |text| text.to_string())
    }

    /// 同 [`Self::from_document`]，但对文字内容应用 `transform`（如展开字段）。
    pub fn from_document_with(doc: &Document, transform: impl Fn(&str) -> String) -> Self {
        let current_text_style = doc.current_text_style();
        let font_family = current_text_style
            .map(|style| style.font_family.clone())
            .unwrap_or_default();
        let width_factor = current_text_style
            .map(|style| style.width_factor as f32)
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(1.0);
        let oblique_angle = current_text_style
            .map(|style| (style.oblique_angle.to_radians()) as f32)
            .filter(|value| value.is_finite())
            .unwrap_or(0.0);
        let mut texts = Vec::new();
        let mut entities = Vec::new();
        let mut images = Vec::new();
        for (id, entity) in doc.entities() {
            let Some(layer) = doc.layer(entity.layer()) else {
                continue;
            };
            if !layer.is_visible() {
                continue;
            }
            let Some(style) = doc.resolved_style(id) else {
                continue;
            };
            for (geometry, resolved) in doc.flatten_styled(entity.geometry(), style) {
                if let Geometry::Image(image) = &geometry {
                    let raster = if image.is_pdf_underlay() {
                        load_pdf_raster(&image.path, image.pdf_page_index())
                    } else {
                        load_raster(&image.path)
                    };
                    if let Some(raster) = raster {
                        images.push(SceneImage {
                            corners: image.corners(),
                            raster,
                            opacity: image.opacity,
                        });
                    }
                }
                match &geometry {
                    Geometry::Text(text) => texts.push(SceneText {
                        position: text.position,
                        height: text.height,
                        content: transform(&text.content),
                        color: resolved.color,
                        transparency: resolved.transparency,
                        font_family: font_family.clone(),
                        width_factor,
                        oblique_angle,
                    }),
                    Geometry::Dimension(dimension) => {
                        let graphics = dimension.graphics();
                        texts.push(SceneText {
                            position: graphics.text_anchor,
                            height: graphics.text_height,
                            content: transform(&graphics.text),
                            color: resolved.color,
                            transparency: resolved.transparency,
                            font_family: font_family.clone(),
                            width_factor,
                            oblique_angle,
                        });
                    }
                    Geometry::Leader(leader) => {
                        texts.push(SceneText {
                            position: leader.text_anchor(),
                            height: leader.text_height,
                            content: transform(&leader.text),
                            color: resolved.color,
                            transparency: resolved.transparency,
                            font_family: font_family.clone(),
                            width_factor,
                            oblique_angle,
                        });
                    }
                    _ => {}
                }
                let bounds = geometry.bounding_box();
                entities.push(SceneEntity {
                    geometry,
                    style: resolved,
                    bounds,
                });
            }
        }
        Self {
            id: NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed),
            revision: doc.revision(),
            entities,
            texts,
            images,
        }
    }

    /// 空场景。
    pub fn empty() -> Self {
        Self {
            id: NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed),
            revision: Revision::INITIAL,
            entities: Vec::new(),
            texts: Vec::new(),
            images: Vec::new(),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn entities(&self) -> &[SceneEntity] {
        &self.entities
    }

    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// 场景中的文字列表（文字实体 + 标注标签）。
    pub fn texts(&self) -> &[SceneText] {
        &self.texts
    }

    /// 场景中的光栅图像列表。
    pub fn images(&self) -> &[SceneImage] {
        &self.images
    }
}
