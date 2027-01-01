//! 渲染用场景快照：从 [`Document`] 提取可见图层的实体几何与解析后的有效样式（f64，与文档解耦）。

use cad_core::{
    Aabb, ChangeSet, Color, Document, EntityId, Geometry, LayerChange, Point2, ResolvedStyle,
    Revision,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// 场景中的单个实体：几何（已过滤掉隐藏图层）+ 解析后的样式（颜色 / 线型 / 线宽）。
///
/// 内部使用 `Arc` 保存几何与缓存，增量更新场景时未变化实体可廉价共享。
#[derive(Debug, Clone)]
pub struct SceneEntity {
    inner: Arc<SceneEntityInner>,
}

#[derive(Debug)]
struct SceneEntityInner {
    geometry: Geometry,
    style: ResolvedStyle,
    /// 世界坐标包围盒（用于渲染视口裁剪；`None` 表示无法计算、始终参与渲染）。
    bounds: Option<Aabb>,
    /// 实心填充的三角化缓存（场景生成时计算一次，视口重建/缩放时复用）。
    solid_fill_triangles: Vec<[Point2; 3]>,
}

impl SceneEntity {
    fn new(
        geometry: Geometry,
        style: ResolvedStyle,
        bounds: Option<Aabb>,
        solid_fill_triangles: Vec<[Point2; 3]>,
    ) -> Self {
        Self {
            inner: Arc::new(SceneEntityInner {
                geometry,
                style,
                bounds,
                solid_fill_triangles,
            }),
        }
    }

    pub fn geometry(&self) -> &Geometry {
        &self.inner.geometry
    }

    /// 实体的有效样式（已逐项合并图层默认值与实体覆盖）。
    pub fn style(&self) -> ResolvedStyle {
        self.inner.style
    }

    /// 世界坐标包围盒，用于视口裁剪。
    pub fn bounds(&self) -> Option<Aabb> {
        self.inner.bounds
    }

    /// 实心填充的缓存三角形（非实心填充为空切片）。
    pub fn solid_fill_triangles(&self) -> &[[Point2; 3]] {
        &self.inner.solid_fill_triangles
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

/// 单张光栅图像允许的最大宽/高（像素）与解码内存预算，避免超大图/解压炸弹耗尽内存。
const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_IMAGE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

fn image_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_ALLOC_BYTES);
    limits
}

fn load_raster(path: &str) -> Option<Arc<ImageRaster>> {
    let file_path = PathBuf::from(path);
    let metadata = match std::fs::metadata(&file_path) {
        Ok(metadata) => metadata,
        Err(error) => {
            tracing::warn!(path, %error, "image reference file is missing or unreadable");
            return None;
        }
    };
    let modified = metadata.modified().ok()?;
    if let Some((stamp, raster)) = raster_cache().lock().ok()?.entries.get(path) {
        if *stamp == modified {
            return Some(raster.clone());
        }
    }
    let mut reader = match image::ImageReader::open(&file_path)
        .and_then(|reader| reader.with_guessed_format())
    {
        Ok(reader) => reader,
        Err(error) => {
            tracing::warn!(path, %error, "failed to open image reference");
            return None;
        }
    };
    reader.limits(image_limits());
    let decoded = match reader.decode() {
        Ok(decoded) => decoded,
        Err(error) => {
            tracing::warn!(path, %error, "image reference decode failed or exceeded size limits");
            return None;
        }
    };
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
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

/// PDF 底图异步渲染任务状态：避免在 GUI 主线程同步解析/光栅化大 PDF。
struct PdfRenderState {
    /// 正在后台渲染的缓存键（`pdf:{page}:{path}`）。
    pending: HashSet<String>,
    /// 渲染失败的缓存键与对应文件修改时间（文件未变化时不重复重试）。
    failed: HashMap<String, SystemTime>,
}

fn pdf_render_state() -> &'static Mutex<PdfRenderState> {
    static STATE: OnceLock<Mutex<PdfRenderState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(PdfRenderState {
            pending: HashSet::new(),
            failed: HashMap::new(),
        })
    })
}

static PDF_UNDERLAY_UPDATES: AtomicU64 = AtomicU64::new(0);

fn pdf_cache_key(path: &str, page: u32) -> String {
    format!("pdf:{page}:{path}")
}

/// 取走自上次调用以来完成的 PDF 底图后台渲染任务数量（成功或失败均计数），
/// 调用方应在返回值 > 0 时刷新场景。
pub fn take_pdf_underlay_updates() -> u64 {
    PDF_UNDERLAY_UPDATES.swap(0, Ordering::AcqRel)
}

/// 是否仍有 PDF 底图在后台渲染。
pub fn pdf_underlay_work_pending() -> bool {
    pdf_render_state()
        .lock()
        .map(|state| !state.pending.is_empty())
        .unwrap_or(false)
}

/// 指定 PDF 页面是否正在后台渲染。
pub fn pdf_underlay_pending(path: &str, page: u32) -> bool {
    let key = pdf_cache_key(path, page);
    pdf_render_state()
        .lock()
        .map(|state| state.pending.contains(&key))
        .unwrap_or(false)
}

/// 指定 PDF 页面在当前文件版本下是否渲染失败（损坏、加密或页码无效）。
pub fn pdf_underlay_failed(path: &str, page: u32) -> bool {
    let Some(modified) = std::fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
    else {
        return false;
    };
    let key = pdf_cache_key(path, page);
    pdf_render_state()
        .lock()
        .map(|state| state.failed.get(&key) == Some(&modified))
        .unwrap_or(false)
}

/// PDF 底图后台渲染宽度（像素）。
const PDF_RASTER_WIDTH: u32 = 1600;

/// 查询 PDF 底图缓存；未命中时返回 `None` 并在后台线程渲染，不阻塞当前线程。
fn load_pdf_raster(path: &str, page: u32) -> Option<Arc<ImageRaster>> {
    let file_path = PathBuf::from(path);
    let metadata = match std::fs::metadata(&file_path) {
        Ok(metadata) => metadata,
        Err(error) => {
            tracing::warn!(path, %error, "PDF underlay file is missing or unreadable");
            return None;
        }
    };
    let modified = metadata.modified().ok()?;
    let key = pdf_cache_key(path, page);
    if let Some((stamp, raster)) = raster_cache().lock().ok()?.entries.get(&key) {
        if *stamp == modified {
            return Some(raster.clone());
        }
    }
    {
        let Ok(mut state) = pdf_render_state().lock() else {
            return None;
        };
        if state.failed.get(&key) == Some(&modified) {
            return None;
        }
        if !state.pending.insert(key.clone()) {
            // 已有相同的后台渲染任务，等待完成后由 take_pdf_underlay_updates 通知刷新
            return None;
        }
        state.failed.remove(&key);
    }
    let worker_path = path.to_string();
    let worker_key = key.clone();
    let spawned = std::thread::Builder::new()
        .name("pdf-underlay-render".to_string())
        .spawn(move || {
            let result = crate::pdf_underlay::render_pdf_page(&worker_path, page, PDF_RASTER_WIDTH);
            match result {
                Some(raster) => {
                    if let Ok(mut cache) = raster_cache().lock() {
                        cache.insert(worker_key.clone(), modified, Arc::new(raster));
                    }
                    if let Ok(mut state) = pdf_render_state().lock() {
                        state.failed.remove(&worker_key);
                    }
                }
                None => {
                    tracing::warn!(
                        path = %worker_path,
                        page,
                        "PDF underlay render failed (corrupt, encrypted or page out of range)"
                    );
                    if let Ok(mut state) = pdf_render_state().lock() {
                        state.failed.insert(worker_key.clone(), modified);
                    }
                }
            }
            if let Ok(mut state) = pdf_render_state().lock() {
                state.pending.remove(&worker_key);
            }
            PDF_UNDERLAY_UPDATES.fetch_add(1, Ordering::Release);
        });
    if let Err(error) = spawned {
        tracing::warn!(path, %error, "failed to spawn PDF underlay render thread");
        if let Ok(mut state) = pdf_render_state().lock() {
            state.pending.remove(&key);
        }
        // 仍计入一次更新，避免调用方等待不存在的任务
        PDF_UNDERLAY_UPDATES.fetch_add(1, Ordering::Release);
    }
    None
}

/// 某一时刻文档可见内容的只读快照。
///
/// `id` 全局单调递增，用于渲染器判断快照是否被替换（比修订号可靠，
/// 因为切换文档后修订号可能重复）。
#[derive(Debug, Clone)]
pub struct SceneSnapshot {
    id: u64,
    revision: Revision,
    entities: Vec<SceneEntity>,
    texts: Vec<SceneText>,
    images: Vec<SceneImage>,
    /// 按源实体缓存的场景贡献，用于基于 `ChangeSet` 的增量更新。
    sources: HashMap<EntityId, SceneSourceContribution>,
    /// 源实体在场景中的顺序（新增实体追加到末尾，删除/隐藏时清理）。
    order: Vec<EntityId>,
}

#[derive(Debug, Clone, Default)]
struct SceneSourceContribution {
    entities: Vec<SceneEntity>,
    texts: Vec<SceneText>,
    images: Vec<SceneImage>,
}

#[derive(Debug, Clone)]
struct SceneTextStyle {
    font_family: String,
    width_factor: f32,
    oblique_angle: f32,
}

impl SceneTextStyle {
    fn from_document(doc: &Document) -> Self {
        let current_text_style = doc.current_text_style();
        Self {
            font_family: current_text_style
                .map(|style| style.font_family.clone())
                .unwrap_or_default(),
            width_factor: current_text_style
                .map(|style| style.width_factor as f32)
                .filter(|value| value.is_finite() && *value > 0.0)
                .unwrap_or(1.0),
            oblique_angle: current_text_style
                .map(|style| (style.oblique_angle.to_radians()) as f32)
                .filter(|value| value.is_finite())
                .unwrap_or(0.0),
        }
    }
}

fn build_source_contribution<F: Fn(&str) -> String>(
    doc: &Document,
    id: EntityId,
    entity: &cad_core::Entity,
    text_style: &SceneTextStyle,
    transform: &F,
) -> Option<SceneSourceContribution> {
    let layer = doc.layer(entity.layer())?;
    if !layer.is_visible() {
        return None;
    }
    let style = doc.resolved_style(id)?;
    let mut contribution = SceneSourceContribution::default();
    for (geometry, resolved) in doc.flatten_styled(entity.geometry(), style) {
        if let Geometry::Image(image) = &geometry {
            let raster = if image.is_pdf_underlay() {
                load_pdf_raster(&image.path, image.pdf_page_index())
            } else {
                load_raster(&image.path)
            };
            if let Some(raster) = raster {
                contribution.images.push(SceneImage {
                    corners: image.corners(),
                    raster,
                    opacity: image.opacity,
                });
            }
        }
        match &geometry {
            Geometry::Text(text) => contribution.texts.push(SceneText {
                position: text.position,
                height: text.height,
                content: transform(&text.content),
                color: resolved.color,
                transparency: resolved.transparency,
                font_family: text_style.font_family.clone(),
                width_factor: text_style.width_factor,
                oblique_angle: text_style.oblique_angle,
            }),
            Geometry::Dimension(dimension) => {
                let graphics = dimension.graphics();
                contribution.texts.push(SceneText {
                    position: graphics.text_anchor,
                    height: graphics.text_height,
                    content: transform(&graphics.text),
                    color: resolved.color,
                    transparency: resolved.transparency,
                    font_family: text_style.font_family.clone(),
                    width_factor: text_style.width_factor,
                    oblique_angle: text_style.oblique_angle,
                });
            }
            Geometry::Leader(leader) if !leader.text.trim().is_empty() => {
                contribution.texts.push(SceneText {
                    position: leader.text_anchor(),
                    height: leader.text_height,
                    content: transform(&leader.text),
                    color: resolved.color,
                    transparency: resolved.transparency,
                    font_family: text_style.font_family.clone(),
                    width_factor: text_style.width_factor,
                    oblique_angle: text_style.oblique_angle,
                });
            }
            _ => {}
        }
        let bounds = geometry.bounding_box();
        let solid_fill_triangles = match &geometry {
            Geometry::Hatch(hatch) if hatch.is_solid_fill() => {
                crate::fill::solid_hatch_triangles(hatch)
            }
            _ => Vec::new(),
        };
        contribution.entities.push(SceneEntity::new(
            geometry,
            resolved,
            bounds,
            solid_fill_triangles,
        ));
    }
    if contribution.entities.is_empty()
        && contribution.texts.is_empty()
        && contribution.images.is_empty()
    {
        None
    } else {
        Some(contribution)
    }
}

static NEXT_SCENE_ID: AtomicU64 = AtomicU64::new(1);

impl SceneSnapshot {
    /// 从文档提取所有位于可见图层上的实体及其解析样式。
    pub fn from_document(doc: &Document) -> Self {
        Self::from_document_with(doc, |text| text.to_string())
    }

    /// 同 [`Self::from_document`]，但对文字内容应用 `transform`（如展开字段）。
    pub fn from_document_with(doc: &Document, transform: impl Fn(&str) -> String) -> Self {
        let text_style = SceneTextStyle::from_document(doc);
        let mut sources = HashMap::new();
        let mut order = Vec::new();
        for (id, entity) in doc.entities() {
            if let Some(contribution) =
                build_source_contribution(doc, id, entity, &text_style, &transform)
            {
                sources.insert(id, contribution);
                order.push(id);
            }
        }
        Self::from_sources(doc.revision(), order, sources)
    }

    fn from_sources(
        revision: Revision,
        order: Vec<EntityId>,
        sources: HashMap<EntityId, SceneSourceContribution>,
    ) -> Self {
        let mut snapshot = Self {
            id: NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed),
            revision,
            entities: Vec::new(),
            texts: Vec::new(),
            images: Vec::new(),
            sources,
            order,
        };
        snapshot.rebuild_flattened();
        snapshot
    }

    fn rebuild_flattened(&mut self) {
        self.entities.clear();
        self.texts.clear();
        self.images.clear();
        let sources = &self.sources;
        let order = &self.order;
        for id in order {
            if let Some(source) = sources.get(id) {
                self.entities.extend(source.entities.iter().cloned());
                self.texts.extend(source.texts.iter().cloned());
                self.images.extend(source.images.iter().cloned());
            }
        }
    }

    /// 基于 `ChangeSet` 增量更新快照。
    ///
    /// 仅当 `changes` 恰好覆盖从当前快照修订号到文档当前修订号的连续变更时生效；
    /// 遇到元数据/样式变化（影响所有文字字段展开或字体）或图层删除等情况返回 `false`，
    /// 由调用方回退到全量重建。普通实体增删改、图层样式/显隐、块定义变化只重算受影响实体。
    pub fn apply_incremental(
        &mut self,
        doc: &Document,
        changes: &[ChangeSet],
        transform: impl Fn(&str) -> String,
    ) -> bool {
        let current_revision = doc.revision();
        if self.revision == current_revision {
            return true;
        }
        let Some(first) = changes.first() else {
            return false;
        };
        if first.revision.value() != self.revision.value().saturating_add(1) {
            return false;
        }
        let mut expected = first.revision.value();
        for change in changes {
            if change.revision.value() != expected {
                return false;
            }
            expected += 1;
        }
        if expected != current_revision.value().saturating_add(1) {
            return false;
        }

        let mut dirty_entities: HashSet<EntityId> = HashSet::new();
        let mut changed_layers = HashSet::new();
        let mut removed_layer = false;
        let mut meta_changed = false;
        let mut affected_blocks: HashSet<_> = HashSet::new();
        for change in changes {
            if change.meta_changed {
                meta_changed = true;
            }
            for entity_change in &change.entities {
                dirty_entities.insert(entity_change.entity_id());
            }
            for layer_change in &change.layers {
                match layer_change {
                    LayerChange::Added(id) | LayerChange::Updated(id) => {
                        changed_layers.insert(*id);
                    }
                    LayerChange::Removed(_) => removed_layer = true,
                }
            }
            for block in &change.blocks {
                affected_blocks.insert(*block);
            }
        }
        if meta_changed || removed_layer {
            return false;
        }

        if !changed_layers.is_empty() {
            for (id, entity) in doc.entities() {
                if changed_layers.contains(&entity.layer())
                    || matches!(entity.geometry(), Geometry::Block(_))
                {
                    dirty_entities.insert(id);
                }
            }
        }
        if !affected_blocks.is_empty() {
            // 块定义变化会沿嵌套块引用向上传播
            loop {
                let mut grew = false;
                for definition in doc.blocks() {
                    if affected_blocks.contains(&definition.persistent_id()) {
                        continue;
                    }
                    let references =
                        definition
                            .components()
                            .iter()
                            .any(|component| match &component.geometry {
                                Geometry::Block(block_ref) => {
                                    affected_blocks.contains(&block_ref.block)
                                }
                                _ => false,
                            });
                    if references {
                        affected_blocks.insert(definition.persistent_id());
                        grew = true;
                    }
                }
                if !grew {
                    break;
                }
            }
            for (id, entity) in doc.entities() {
                if let Geometry::Block(block_ref) = entity.geometry() {
                    if affected_blocks.contains(&block_ref.block) {
                        dirty_entities.insert(id);
                    }
                }
            }
        }

        let text_style = SceneTextStyle::from_document(doc);
        for id in dirty_entities {
            let contribution = doc.entity(id).and_then(|entity| {
                build_source_contribution(doc, id, entity, &text_style, &transform)
            });
            match contribution {
                Some(contribution) => {
                    if !self.sources.contains_key(&id) {
                        self.order.push(id);
                    }
                    self.sources.insert(id, contribution);
                }
                None => {
                    self.sources.remove(&id);
                }
            }
        }
        self.order.retain(|id| self.sources.contains_key(id));
        self.rebuild_flattened();
        self.revision = current_revision;
        self.id = NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// 空场景。
    pub fn empty() -> Self {
        Self {
            id: NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed),
            revision: Revision::INITIAL,
            entities: Vec::new(),
            texts: Vec::new(),
            images: Vec::new(),
            sources: HashMap::new(),
            order: Vec::new(),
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

#[cfg(test)]
mod raster_cache_tests {
    use super::*;

    fn tiny_raster() -> Arc<ImageRaster> {
        Arc::new(ImageRaster {
            width: 1,
            height: 1,
            pixels: vec![255, 255, 255, 255],
        })
    }

    #[test]
    fn raster_cache_bounds_entries_and_evicts_oldest() {
        let mut cache = RasterCache::new();
        let stamp = SystemTime::UNIX_EPOCH;
        for index in 0..(MAX_RASTER_CACHE_ENTRIES + 8) {
            cache.insert(format!("img-{index}"), stamp, tiny_raster());
        }
        assert_eq!(cache.entries.len(), MAX_RASTER_CACHE_ENTRIES);
        assert_eq!(cache.order.len(), MAX_RASTER_CACHE_ENTRIES);
        assert!(!cache.entries.contains_key("img-0"));
        assert!(
            cache
                .entries
                .contains_key(&format!("img-{}", MAX_RASTER_CACHE_ENTRIES + 7))
        );
        assert!(cache.bytes <= MAX_RASTER_CACHE_BYTES);
        // 更新已有条目不会造成重复计数/重复队列项
        cache.insert("img-8".to_string(), stamp, tiny_raster());
        assert_eq!(cache.entries.len(), MAX_RASTER_CACHE_ENTRIES);
        assert_eq!(cache.order.len(), MAX_RASTER_CACHE_ENTRIES);
        assert_eq!(cache.bytes, MAX_RASTER_CACHE_ENTRIES * 4);
    }
}

#[cfg(test)]
mod incremental_cache_tests {
    use super::*;
    use cad_core::{Document, Geometry, Segment, pt};

    #[test]
    fn unchanged_scene_entity_reuses_cached_inner_arc() {
        let mut doc = Document::new();
        let layer = doc.default_layer();
        let moved = doc
            .transact(|tx| {
                tx.add_entity(
                    Geometry::Line(Segment::new(pt(0.0, 0.0), pt(1.0, 0.0))),
                    layer,
                )
            })
            .unwrap();
        let untouched = doc
            .transact(|tx| {
                tx.add_entity(
                    Geometry::Line(Segment::new(pt(0.0, 5.0), pt(1.0, 5.0))),
                    layer,
                )
            })
            .unwrap();
        let mut scene = SceneSnapshot::from_document(&doc);
        doc.take_changes();
        let shared_inner = scene
            .entities()
            .iter()
            .find(|entity| match entity.geometry() {
                Geometry::Line(segment) => (segment.start.y - 5.0).abs() < 1e-9,
                _ => false,
            })
            .expect("untouched line")
            .inner
            .clone();
        doc.transact(|tx| {
            tx.update_geometry(
                moved,
                Geometry::Line(Segment::new(pt(2.0, 0.0), pt(3.0, 0.0))),
            )
        })
        .unwrap();
        let changes = doc.take_changes();
        assert!(scene.apply_incremental(&doc, &changes, |text| text.to_string()));
        let after = scene
            .entities()
            .iter()
            .find(|entity| match entity.geometry() {
                Geometry::Line(segment) => (segment.start.y - 5.0).abs() < 1e-9,
                _ => false,
            })
            .expect("untouched line after update");
        assert!(Arc::ptr_eq(&shared_inner, &after.inner));
        let _ = untouched;
    }
}
