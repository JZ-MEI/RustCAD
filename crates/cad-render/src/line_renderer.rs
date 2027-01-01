//! wgpu 2D 线段渲染器（支持逐实体颜色 / 线型 / 线宽）。
//!
//! 关键设计（见 `ARCHITECTURE.md` 第 4.1 / 4.2 节）：
//! - 全程 f64 几何在 CPU 侧按「浮动原点」重定位后再转成 f32 上传；
//!   原点随相机移动（偏移超过阈值时重设），保证任意世界坐标下放大都不抖动。
//! - 线段在顶点着色器里扩展成屏幕空间四边形（不依赖 `LineList`），
//!   片元着色器按横向距离做 1px 抗锯齿，并按沿线像素距离计算线型图案（虚线 / 点划线 / 点线）。
//! - 样式（颜色 RGBA、线宽物理像素、线型代码）作为逐顶点属性上传；
//!   网格每帧按相机生成（细网格 + 主网格两层），实体顶点缓冲仅在场景 / 重定位 /
//!   缩放 / DPI 变化时重建。

use crate::camera::Camera2d;
use crate::grid::{TARGET_GRID_SPACING_PX, grid_segments_tiered};
use crate::scene::SceneSnapshot;
use crate::tessellate::tessellate_geometry;
use bytemuck::{Pod, Zeroable};
use cad_core::{Aabb, Color, LineType, Point2, Segment, estimate_text_width};
use eframe::egui;
use eframe::egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;
use eframe::wgpu::util::DeviceExt;
use glyphon::{
    FontSystem, Shaping, SwashCache, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport,
};
use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// 相机中心相对浮动原点偏移超过该物理像素数时重设原点并重建顶点缓冲。
const REBASE_THRESHOLD_PX: f64 = 4096.0;
/// 缩放相对上次离散时的变化倍率超过该值才重新离散圆/圆弧。
const TESS_ZOOM_HYSTERESIS: f64 = 1.5;
/// 视口裁剪向外扩展的比例（相对视口长边），小幅平移无需重建顶点缓冲。
const VIEW_CULL_MARGIN_RATIO: f64 = 0.25;
/// 顶点 / 索引缓冲合计最多占设备 `max_buffer_size` 的比例，超过时截断线段而不是崩溃。
const BUFFER_BUDGET_RATIO: f64 = 0.6;

const GRID_COLOR: [f32; 4] = [0.160, 0.160, 0.160, 1.0];
const GRID_MAJOR_COLOR: [f32; 4] = [0.210, 0.210, 0.210, 1.0];
const GRID_LINE_WIDTH_PX: f32 = 1.0;

/// 当前相机可见世界范围（未加裁剪边距）。
fn viewport_world_bounds(camera: &Camera2d, canvas_phys: [f64; 2], zoom_phys: f64) -> Option<Aabb> {
    if !(canvas_phys[0] > 0.0
        && canvas_phys[1] > 0.0
        && zoom_phys.is_finite()
        && zoom_phys > 0.0
        && camera.center.x.is_finite()
        && camera.center.y.is_finite())
    {
        return None;
    }
    let half_w = canvas_phys[0] * 0.5 / zoom_phys;
    let half_h = canvas_phys[1] * 0.5 / zoom_phys;
    if !(half_w.is_finite() && half_h.is_finite()) {
        return None;
    }
    Aabb::new(
        Point2::new(camera.center.x - half_w, camera.center.y - half_h),
        Point2::new(camera.center.x + half_w, camera.center.y + half_h),
    )
    .ok()
}

fn aabb_contains(outer: &Aabb, inner: &Aabb) -> bool {
    outer.min.x <= inner.min.x
        && outer.min.y <= inner.min.y
        && outer.max.x >= inner.max.x
        && outer.max.y >= inner.max.y
}

/// 按设备最大缓冲大小计算单次渲染可提交的线段预算（顶点 + 索引合计不超过 60% 上限）。
fn segment_budget(max_buffer_size: u64) -> usize {
    let bytes_per_segment = std::mem::size_of::<LineVertex>() * 4 + 6 * std::mem::size_of::<u32>();
    let usable = (max_buffer_size as f64 * BUFFER_BUDGET_RATIO) as usize;
    let budget = usable / bytes_per_segment.max(1);
    budget.clamp(1, (u32::MAX as usize) / 6)
}

/// 线宽（毫米）→ 屏幕逻辑像素：`clamp(毫米 × 3, 1, 10)`。
pub fn lineweight_to_logical_px(lineweight: f32) -> f32 {
    (lineweight.max(0.0) * 3.0).clamp(1.0, 10.0)
}

/// 线型 → 着色器线型代码。
fn linetype_code(linetype: LineType) -> f32 {
    match linetype {
        LineType::Continuous => 0.0,
        LineType::Dashed => 1.0,
        LineType::DashDot => 2.0,
        LineType::Dotted => 3.0,
    }
}

fn color_to_rgba(color: Color, transparency: f32) -> [f32; 4] {
    [
        color.r as f32 / 255.0,
        color.g as f32 / 255.0,
        color.b as f32 / 255.0,
        (1.0 - transparency).clamp(0.0, 1.0),
    ]
}

const SHADER: &str = r#"
struct Camera {
    canvas_size: vec2<f32>,
    camera_center: vec2<f32>,
    zoom: f32,
    dash_scale: f32,
};

@group(0) @binding(0) var<uniform> camera: Camera;

struct VertexIn {
    @location(0) p0: vec2<f32>,
    @location(1) p1: vec2<f32>,
    @location(2) corner: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) style: vec2<f32>,
};

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) side_px: f32,
    @location(1) half_width_px: f32,
    @location(2) along_px: f32,
    @location(3) color: vec4<f32>,
    @location(4) linetype: f32,
};

fn world_to_pixels(p: vec2<f32>) -> vec2<f32> {
    let rel = p - camera.camera_center;
    let half = camera.canvas_size * 0.5;
    return vec2<f32>(half.x + rel.x * camera.zoom, half.y - rel.y * camera.zoom);
}

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    let a = world_to_pixels(in.p0);
    let b = world_to_pixels(in.p1);
    let delta = b - a;
    let len = length(delta);
    var normal = vec2<f32>(0.0, 1.0);
    if (len > 1e-6) {
        normal = vec2<f32>(-delta.y, delta.x) / len;
    }
    let half_core = max(in.style.x, 0.5) * 0.5;
    let half_total = half_core + 1.0;
    let center = mix(a, b, in.corner.x);
    let offset = in.corner.y * half_total;
    let px = center + normal * offset;
    let ndc = vec2<f32>(
        px.x / camera.canvas_size.x * 2.0 - 1.0,
        1.0 - px.y / camera.canvas_size.y * 2.0,
    );
    var out: VertexOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.side_px = offset;
    out.half_width_px = half_total;
    out.along_px = len * in.corner.x;
    out.color = in.color;
    out.linetype = in.style.y;
    return out;
}

// 线型图案按逻辑像素定义，再乘以 dash_scale 换算到物理像素
fn linetype_alpha(code: f32, x: f32) -> f32 {
    let s = camera.dash_scale;
    if (code < 0.5) {
        return 1.0;
    }
    if (code < 1.5) {
        // 虚线：9 实 5 空
        let period = 14.0 * s;
        let m = x - period * floor(x / period);
        return select(0.0, 1.0, m < 9.0 * s);
    }
    if (code < 2.5) {
        // 点划线：12 实 4 空 2 点 4 空
        let period = 22.0 * s;
        let m = x - period * floor(x / period);
        return select(0.0, 1.0, m < 12.0 * s || (m >= 16.0 * s && m < 18.0 * s));
    }
    // 点线：2 实 4 空
    let period = 6.0 * s;
    let m = x - period * floor(x / period);
    return select(0.0, 1.0, m < 2.0 * s);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let aa = clamp(in.half_width_px - abs(in.side_px), 0.0, 1.0);
    let dash = linetype_alpha(in.linetype, in.along_px);
    return vec4<f32>(in.color.rgb, in.color.a * aa * dash);
}
"#;

const IMAGE_SHADER: &str = r#"
struct Camera {
    canvas_size: vec2<f32>,
    camera_center: vec2<f32>,
    zoom: f32,
    dash_scale: f32,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct ImageIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct ImageOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_img(in: ImageIn) -> ImageOut {
    let rel = in.pos - camera.camera_center;
    let half = camera.canvas_size * 0.5;
    let px = vec2<f32>(half.x + rel.x * camera.zoom, half.y - rel.y * camera.zoom);
    let ndc = vec2<f32>(
        px.x / camera.canvas_size.x * 2.0 - 1.0,
        1.0 - px.y / camera.canvas_size.y * 2.0,
    );
    var out: ImageOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs_img(in: ImageOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, in.uv);
    return vec4<f32>(c.rgb * in.color.rgb, c.a * in.color.a);
}
"#;

/// 与 WGSL `Camera` 结构逐字段对齐（32 字节）。
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct CameraUniform {
    canvas_size: [f32; 2],
    camera_center: [f32; 2],
    zoom: f32,
    dash_scale: f32,
    _pad: [f32; 2],
}

/// 顶点：整条线段的两个端点（相对浮动原点的 f32）、角点参数、颜色与样式：
/// - `corner.x` 为端点选择 `t ∈ {0, 1}`，`corner.y` 为侧向 `±1`
/// - `style.x` 为线宽（物理像素），`style.y` 为线型代码
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct LineVertex {
    p0: [f32; 2],
    p1: [f32; 2],
    corner: [f32; 2],
    color: [f32; 4],
    style: [f32; 2],
}

impl LineVertex {
    const ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x2,
        2 => Float32x2,
        3 => Float32x4,
        4 => Float32x2
    ];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRS,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ImageVertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

impl ImageVertex {
    const ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x2,
        2 => Float32x4
    ];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRS,
        }
    }
}

struct ImageDraw {
    bind_group: wgpu::BindGroup,
    vertices: wgpu::Buffer,
}

#[allow(clippy::too_many_arguments)]
fn vertex(
    p0: [f32; 2],
    p1: [f32; 2],
    t: f32,
    side: f32,
    color: [f32; 4],
    width_px: f32,
    linetype: f32,
) -> LineVertex {
    LineVertex {
        p0,
        p1,
        corner: [t, side],
        color,
        style: [width_px, linetype],
    }
}

/// 以 6 个顶点（两个三角形）追加一条非索引线段四边形。
fn push_quad(
    vertices: &mut Vec<LineVertex>,
    p0: [f32; 2],
    p1: [f32; 2],
    color: [f32; 4],
    width_px: f32,
    linetype: f32,
) {
    vertices.push(vertex(p0, p1, 0.0, -1.0, color, width_px, linetype));
    vertices.push(vertex(p0, p1, 1.0, -1.0, color, width_px, linetype));
    vertices.push(vertex(p0, p1, 0.0, 1.0, color, width_px, linetype));
    vertices.push(vertex(p0, p1, 0.0, 1.0, color, width_px, linetype));
    vertices.push(vertex(p0, p1, 1.0, -1.0, color, width_px, linetype));
    vertices.push(vertex(p0, p1, 1.0, 1.0, color, width_px, linetype));
}

/// 把网格顶点写入容量可复用的动态缓冲，并更新绘制顶点计数。
fn write_grid_vertices(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slot: &mut Option<wgpu::Buffer>,
    vertices: &[LineVertex],
    label: &str,
    count: &AtomicU32,
) {
    if vertices.is_empty() {
        count.store(0, Ordering::Relaxed);
        return;
    }
    let bytes: &[u8] = bytemuck::cast_slice(vertices);
    let needed = bytes.len() as u64;
    if slot.as_ref().is_none_or(|buffer| buffer.size() < needed) {
        let capacity = needed.next_multiple_of(4096).max(64 * 1024);
        *slot = Some(device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    if let Some(buffer) = slot.as_ref() {
        queue.write_buffer(buffer, 0, bytes);
    }
    count.store(vertices.len() as u32, Ordering::Relaxed);
}

/// 文字渲染资源（cosmic-text 字形排版 + glyphon wgpu 图集渲染）。
struct TextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    _cache: glyphon::Cache,
    atlas: TextAtlas,
    viewport: Viewport,
    renderer: TextRenderer,
}

impl TextEngine {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let font_system = FontSystem::new();
        let swash_cache = SwashCache::new();
        let cache = glyphon::Cache::new(device);
        let mut atlas = TextAtlas::new(device, queue, &cache, target_format);
        let viewport = Viewport::new(device, &cache);
        let renderer = TextRenderer::new(
            &mut atlas,
            device,
            wgpu::MultisampleState {
                count: sample_count.max(1),
                ..Default::default()
            },
            None,
        );
        Self {
            font_system,
            swash_cache,
            _cache: cache,
            atlas,
            viewport,
            renderer,
        }
    }
}

/// GPU 侧线段渲染资源。应用启动时创建一次并放入 egui_wgpu 的 `callback_resources`。
/// 文字排版缓存键：内容、像素字号（f32 位模式）与 RGBA 颜色。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TextCacheKey {
    content: String,
    size_bits: u32,
    color: [u8; 4],
    font_family: String,
    italic: bool,
}

/// 文字排版缓存容量上限（不同内容/字号/颜色的组合数），避免无限占用内存。
const TEXT_CACHE_LIMIT: usize = 8192;

pub struct LineRenderer {
    pipeline: wgpu::RenderPipeline,
    camera_uniform: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    entity_vertices: Option<wgpu::Buffer>,
    entity_indices: Option<wgpu::Buffer>,
    grid_vertices: Option<wgpu::Buffer>,
    grid_major_vertices: Option<wgpu::Buffer>,
    /// prepare → paint 之间传递的每帧绘制计数。
    entity_index_count: AtomicU32,
    grid_vertex_count: AtomicU32,
    grid_major_vertex_count: AtomicU32,
    /// 浮动原点（世界坐标 f64）。
    origin: [f64; 2],
    has_origin: bool,
    scene_id: Option<u64>,
    last_zoom_phys: f64,
    last_ppp: f32,
    /// 上次重建实体缓冲时覆盖的世界范围（已含视口裁剪边距）。
    last_view_bounds: Option<Aabb>,
    /// 上次重建是否因线段预算超限而截断显示。
    last_truncated: bool,
    /// 文字排版缓存（避免视口内文字每帧重新 Shaping）。
    text_cache: HashMap<TextCacheKey, glyphon::Buffer>,
    text_cache_order: VecDeque<TextCacheKey>,
    text_engine: TextEngine,
    image_pipeline: wgpu::RenderPipeline,
    image_bind_group_layout: wgpu::BindGroupLayout,
    image_sampler: wgpu::Sampler,
    image_draws: Vec<ImageDraw>,
    fill_bind_group: wgpu::BindGroup,
    fill_vertices: Option<wgpu::Buffer>,
    fill_vertex_count: AtomicU32,
    grid_color: [f32; 4],
    grid_major_color: [f32; 4],
}

impl LineRenderer {
    /// 创建管线与 GPU 缓冲。`target_format` 必须与 eframe 的 `RenderState::target_format` 一致，
    /// `sample_count` 必须与 eframe 渲染通道一致（默认 `multisampling = 0` → 1）。
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cad_line_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cad_camera_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cad_line_pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cad_line_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[LineVertex::layout()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: sample_count.max(1),
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        let image_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cad_image_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(IMAGE_SHADER)),
        });
        let image_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("cad_image_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let image_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("cad_image_pipeline_layout"),
                bind_group_layouts: &[&bind_group_layout, &image_bind_group_layout],
                push_constant_ranges: &[],
            });
        let image_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cad_image_pipeline"),
            layout: Some(&image_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &image_shader,
                entry_point: Some("vs_img"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[ImageVertex::layout()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &image_shader,
                entry_point: Some("fs_img"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: sample_count.max(1),
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });
        let image_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cad_image_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        // 实心填充复用图像管线：1×1 白色纹理 + 逐顶点颜色（fs_img 中相乘）
        let white_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cad_white_texture"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &white_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let white_view = white_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let fill_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cad_fill_bind_group"),
            layout: &image_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&image_sampler),
                },
            ],
        });

        let camera_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cad_camera_uniform"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cad_camera_bind_group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_uniform.as_entire_binding(),
            }],
        });

        let text_engine = TextEngine::new(device, queue, target_format, sample_count);
        Self {
            pipeline,
            camera_uniform,
            camera_bind_group,
            entity_vertices: None,
            entity_indices: None,
            grid_vertices: None,
            grid_major_vertices: None,
            entity_index_count: AtomicU32::new(0),
            grid_vertex_count: AtomicU32::new(0),
            grid_major_vertex_count: AtomicU32::new(0),
            origin: [0.0, 0.0],
            has_origin: false,
            scene_id: None,
            last_zoom_phys: 1.0,
            last_ppp: 0.0,
            last_view_bounds: None,
            last_truncated: false,
            text_cache: HashMap::new(),
            text_cache_order: VecDeque::new(),
            text_engine,
            image_pipeline,
            image_bind_group_layout,
            image_sampler,
            image_draws: Vec::new(),
            fill_bind_group,
            fill_vertices: None,
            fill_vertex_count: AtomicU32::new(0),
            grid_color: GRID_COLOR,
            grid_major_color: GRID_MAJOR_COLOR,
        }
    }

    /// 设置网格细线 / 主线颜色（由画布背景主题决定）。
    pub fn set_grid_colors(&mut self, minor: [f32; 4], major: [f32; 4]) {
        self.grid_color = minor;
        self.grid_major_color = major;
    }

    /// 当前浮动原点（世界坐标 f64）。
    pub fn origin(&self) -> [f64; 2] {
        self.origin
    }

    /// 当前帧实体索引数（测试 / 调试用）。
    pub fn entity_index_count(&self) -> u32 {
        self.entity_index_count.load(Ordering::Relaxed)
    }

    /// 最近一次实体缓冲重建是否因线段预算超限被截断。
    pub fn last_truncated(&self) -> bool {
        self.last_truncated
    }

    /// 当前帧细网格顶点数（测试 / 调试用）。
    pub fn grid_vertex_count(&self) -> u32 {
        self.grid_vertex_count.load(Ordering::Relaxed)
    }

    /// 当前帧主网格顶点数（测试 / 调试用）。
    pub fn grid_major_vertex_count(&self) -> u32 {
        self.grid_major_vertex_count.load(Ordering::Relaxed)
    }

    /// 每帧调用：更新相机 uniform、按需重建实体顶点缓冲与网格。
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: Option<&SceneSnapshot>,
        camera: &Camera2d,
        canvas_size_phys: [f32; 2],
        pixels_per_point: f32,
        show_grid: bool,
    ) {
        let canvas = [canvas_size_phys[0] as f64, canvas_size_phys[1] as f64];
        let zoom_phys = camera.zoom * pixels_per_point as f64;
        if !(canvas[0] > 0.0
            && canvas[1] > 0.0
            && zoom_phys.is_finite()
            && zoom_phys > 0.0
            && pixels_per_point.is_finite()
            && pixels_per_point > 0.0)
        {
            self.entity_index_count.store(0, Ordering::Relaxed);
            self.grid_vertex_count.store(0, Ordering::Relaxed);
            self.grid_major_vertex_count.store(0, Ordering::Relaxed);
            self.fill_vertex_count.store(0, Ordering::Relaxed);
            return;
        }
        let cam_center = [camera.center.x, camera.center.y];

        let mut rebuild = false;
        if !self.has_origin {
            self.origin = cam_center;
            self.has_origin = true;
            self.last_zoom_phys = zoom_phys;
            self.last_ppp = pixels_per_point;
            rebuild = true;
        }
        let offset_px =
            (cam_center[0] - self.origin[0]).hypot(cam_center[1] - self.origin[1]) * zoom_phys;
        if offset_px > REBASE_THRESHOLD_PX {
            // 浮动原点跟随相机，避免远离原点后 f32 精度不足
            self.origin = cam_center;
            rebuild = true;
        }
        let scene_id = scene.map(SceneSnapshot::id);
        if scene_id != self.scene_id {
            self.scene_id = scene_id;
            self.text_cache.clear();
            self.text_cache_order.clear();
            rebuild = true;
        }
        if zoom_phys > self.last_zoom_phys * TESS_ZOOM_HYSTERESIS
            || zoom_phys < self.last_zoom_phys / TESS_ZOOM_HYSTERESIS
        {
            self.last_zoom_phys = zoom_phys;
            rebuild = true;
        }
        if (pixels_per_point - self.last_ppp).abs() > 1e-3 {
            // DPI 变化会改变线宽的物理像素值，需要重算顶点样式
            self.last_ppp = pixels_per_point;
            rebuild = true;
        }
        let view_bounds = viewport_world_bounds(camera, canvas, zoom_phys);
        if let Some(view) = view_bounds {
            // 平移到已构建范围之外（或缩小后视口变大）时需要重建可见实体
            let covered = self
                .last_view_bounds
                .is_some_and(|built| aabb_contains(&built, &view));
            if !covered {
                rebuild = true;
            }
        }
        if rebuild {
            let build_bounds = view_bounds.map(|view| {
                view.expanded(view.width().max(view.height()) * VIEW_CULL_MARGIN_RATIO)
            });
            self.last_view_bounds = build_bounds;
            self.rebuild_entities(
                device,
                scene,
                zoom_phys,
                pixels_per_point,
                build_bounds.as_ref(),
            );
            self.rebuild_images(device, queue, scene);
            self.rebuild_fills(device, scene, build_bounds.as_ref());
        }

        let camera_center_rel = [
            (cam_center[0] - self.origin[0]) as f32,
            (cam_center[1] - self.origin[1]) as f32,
        ];
        let camera_data = CameraUniform {
            canvas_size: canvas_size_phys,
            camera_center: camera_center_rel,
            zoom: zoom_phys as f32,
            dash_scale: pixels_per_point,
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.camera_uniform, 0, bytemuck::bytes_of(&camera_data));

        // 网格：每帧按当前相机重新生成（细网格 + 主网格两层）
        let target_px = TARGET_GRID_SPACING_PX * pixels_per_point as f64;
        let (minor_segments, major_segments) = if show_grid {
            grid_segments_tiered(camera.center, canvas, zoom_phys, target_px)
        } else {
            (Vec::new(), Vec::new())
        };

        let mut minor_verts: Vec<LineVertex> = Vec::new();
        for segment in &minor_segments {
            if let Some((p0, p1)) = self.relative_f32(segment) {
                push_quad(
                    &mut minor_verts,
                    p0,
                    p1,
                    self.grid_color,
                    GRID_LINE_WIDTH_PX,
                    0.0,
                );
            }
        }
        write_grid_vertices(
            device,
            queue,
            &mut self.grid_vertices,
            &minor_verts,
            "cad_grid_minor_vertices",
            &self.grid_vertex_count,
        );

        let mut major_verts: Vec<LineVertex> = Vec::new();
        for segment in &major_segments {
            if let Some((p0, p1)) = self.relative_f32(segment) {
                push_quad(
                    &mut major_verts,
                    p0,
                    p1,
                    self.grid_major_color,
                    GRID_LINE_WIDTH_PX,
                    0.0,
                );
            }
        }
        write_grid_vertices(
            device,
            queue,
            &mut self.grid_major_vertices,
            &major_verts,
            "cad_grid_major_vertices",
            &self.grid_major_vertex_count,
        );

        self.prepare_text(
            device,
            queue,
            scene,
            camera,
            canvas_size_phys,
            pixels_per_point,
        );
    }

    /// 准备本帧文字：世界坐标 → 画布内物理像素，按当前缩放设置字号，交给 glyphon 排版与图集。
    ///
    /// 只对视口内文字做处理，并按（内容、字号、颜色）缓存排版结果，平移/静止时无需重复 Shaping。
    fn prepare_text(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: Option<&SceneSnapshot>,
        camera: &Camera2d,
        canvas_phys: [f32; 2],
        pixels_per_point: f32,
    ) {
        let zoom_phys = camera.zoom * pixels_per_point as f64;
        let mut keys: Vec<TextCacheKey> = Vec::new();
        let mut colors: Vec<glyphon::Color> = Vec::new();
        let mut positions: Vec<(f32, f32)> = Vec::new();
        if let Some(scene) = scene {
            for text in scene.texts() {
                let size_px = (text.height * zoom_phys) as f32;
                if !(1.0..=4000.0).contains(&size_px) {
                    continue;
                }
                // 世界坐标 → 画布内物理像素（y 向下）
                let sx =
                    canvas_phys[0] as f64 * 0.5 + (text.position.x - camera.center.x) * zoom_phys;
                let sy =
                    canvas_phys[1] as f64 * 0.5 - (text.position.y - camera.center.y) * zoom_phys;
                if !(sx.is_finite() && sy.is_finite()) {
                    continue;
                }
                let width =
                    estimate_text_width(&text.content, size_px as f64) as f32 * text.width_factor;
                let height = size_px * 1.25;
                let left = sx as f32 - width * 0.5;
                let top = sy as f32 - height * 0.5;
                // 视口裁剪：屏幕外的文字不做排版
                let cull_margin = size_px.max(4.0);
                if left > canvas_phys[0] + cull_margin
                    || top > canvas_phys[1] + cull_margin
                    || left + width < -cull_margin
                    || top + height < -cull_margin
                {
                    continue;
                }
                let alpha = ((1.0 - text.transparency).clamp(0.0, 1.0) * 255.0).round() as u8;
                let color = glyphon::Color::rgba(text.color.r, text.color.g, text.color.b, alpha);
                keys.push(TextCacheKey {
                    content: text.content.clone(),
                    size_bits: size_px.to_bits(),
                    color: [text.color.r, text.color.g, text.color.b, alpha],
                    font_family: text.font_family.clone(),
                    italic: text.oblique_angle.abs() > 1.0e-4,
                });
                colors.push(color);
                positions.push((left, top));
            }
        }

        let LineRenderer {
            text_engine,
            text_cache,
            text_cache_order,
            ..
        } = self;
        text_engine.viewport.update(
            queue,
            glyphon::Resolution {
                width: canvas_phys[0].max(1.0) as u32,
                height: canvas_phys[1].max(1.0) as u32,
            },
        );
        for key in &keys {
            if text_cache.contains_key(key) {
                continue;
            }
            let size_px = f32::from_bits(key.size_bits);
            let metrics = glyphon::Metrics::new(size_px, size_px * 1.25);
            let mut buffer = glyphon::Buffer::new(&mut text_engine.font_system, metrics);
            buffer.set_size(&mut text_engine.font_system, None, None);
            let color =
                glyphon::Color::rgba(key.color[0], key.color[1], key.color[2], key.color[3]);
            let mut attrs = glyphon::Attrs::new().color(color);
            if !key.font_family.is_empty() {
                attrs = attrs.family(glyphon::Family::Name(&key.font_family));
            }
            if key.italic {
                attrs = attrs.style(glyphon::Style::Italic);
            }
            buffer.set_text(
                &mut text_engine.font_system,
                &key.content,
                &attrs,
                Shaping::Advanced,
            );
            text_cache.insert(key.clone(), buffer);
            text_cache_order.push_back(key.clone());
            while text_cache.len() > TEXT_CACHE_LIMIT {
                let Some(oldest) = text_cache_order.pop_front() else {
                    break;
                };
                text_cache.remove(&oldest);
            }
        }
        let bounds = TextBounds {
            left: 0,
            top: 0,
            right: canvas_phys[0].max(1.0) as i32,
            bottom: canvas_phys[1].max(1.0) as i32,
        };
        let areas = keys.iter().enumerate().filter_map(|(index, key)| {
            let buffer = text_cache.get(key)?;
            Some(TextArea {
                buffer,
                left: positions[index].0,
                top: positions[index].1,
                scale: 1.0,
                bounds,
                default_color: colors[index],
                custom_glyphs: &[],
            })
        });
        if let Err(error) = text_engine.renderer.prepare(
            device,
            queue,
            &mut text_engine.font_system,
            &mut text_engine.atlas,
            &text_engine.viewport,
            areas,
            &mut text_engine.swash_cache,
        ) {
            tracing::debug!(?error, "text renderer prepare failed");
        }
        text_engine.atlas.trim();
    }

    /// 在给定渲染通道中绘制细网格 → 主网格 → 实体（由底到顶）。
    pub fn render_into(&self, render_pass: &mut wgpu::RenderPass<'static>) {
        let grid_count = self.grid_vertex_count.load(Ordering::Relaxed);
        let grid_major_count = self.grid_major_vertex_count.load(Ordering::Relaxed);
        let index_count = self.entity_index_count.load(Ordering::Relaxed);
        let fill_count = self.fill_vertex_count.load(Ordering::Relaxed);
        if !self.image_draws.is_empty() {
            render_pass.set_pipeline(&self.image_pipeline);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            for draw in &self.image_draws {
                render_pass.set_bind_group(1, &draw.bind_group, &[]);
                render_pass.set_vertex_buffer(0, draw.vertices.slice(..));
                render_pass.draw(0..6, 0..1);
            }
        }
        if fill_count > 0 {
            if let Some(vertices) = &self.fill_vertices {
                render_pass.set_pipeline(&self.image_pipeline);
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                render_pass.set_bind_group(1, &self.fill_bind_group, &[]);
                render_pass.set_vertex_buffer(0, vertices.slice(..));
                render_pass.draw(0..fill_count, 0..1);
            }
        }
        if grid_count == 0 && grid_major_count == 0 && index_count == 0 {
            let _ = self.text_engine.renderer.render(
                &self.text_engine.atlas,
                &self.text_engine.viewport,
                render_pass,
            );
            return;
        }
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        if grid_count > 0 {
            if let Some(vertices) = &self.grid_vertices {
                render_pass.set_vertex_buffer(0, vertices.slice(..));
                render_pass.draw(0..grid_count, 0..1);
            }
        }
        if grid_major_count > 0 {
            if let Some(vertices) = &self.grid_major_vertices {
                render_pass.set_vertex_buffer(0, vertices.slice(..));
                render_pass.draw(0..grid_major_count, 0..1);
            }
        }
        if index_count > 0 {
            if let (Some(vertices), Some(indices)) = (&self.entity_vertices, &self.entity_indices) {
                render_pass.set_vertex_buffer(0, vertices.slice(..));
                render_pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..index_count, 0, 0..1);
            }
        }
        let _ = self.text_engine.renderer.render(
            &self.text_engine.atlas,
            &self.text_engine.viewport,
            render_pass,
        );
    }

    fn relative_f32(&self, segment: &Segment) -> Option<([f32; 2], [f32; 2])> {
        let p0 = [
            (segment.start.x - self.origin[0]) as f32,
            (segment.start.y - self.origin[1]) as f32,
        ];
        let p1 = [
            (segment.end.x - self.origin[0]) as f32,
            (segment.end.y - self.origin[1]) as f32,
        ];
        let finite = |p: [f32; 2]| p[0].is_finite() && p[1].is_finite();
        (finite(p0) && finite(p1)).then_some((p0, p1))
    }

    fn rebuild_images(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: Option<&SceneSnapshot>,
    ) {
        self.image_draws.clear();
        let Some(scene) = scene else {
            return;
        };
        for image in scene.images() {
            let raster = &image.raster;
            if raster.width == 0
                || raster.height == 0
                || raster.pixels.len() != (raster.width as usize * raster.height as usize * 4)
            {
                continue;
            }
            let size = wgpu::Extent3d {
                width: raster.width,
                height: raster.height,
                depth_or_array_layers: 1,
            };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cad_image_texture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &raster.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(raster.width * 4),
                    rows_per_image: Some(raster.height),
                },
                size,
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cad_image_bind_group"),
                layout: &self.image_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.image_sampler),
                    },
                ],
            });
            let alpha = image.opacity.clamp(0.0, 1.0);
            let origin = self.origin;
            let rel =
                |p: Point2| -> [f32; 2] { [(p.x - origin[0]) as f32, (p.y - origin[1]) as f32] };
            let vertex = |pos: [f32; 2], uv: [f32; 2]| ImageVertex {
                pos,
                uv,
                color: [1.0, 1.0, 1.0, alpha],
            };
            let corners = image.corners;
            let vertices = [
                vertex(rel(corners[0]), [0.0, 1.0]),
                vertex(rel(corners[1]), [1.0, 1.0]),
                vertex(rel(corners[2]), [1.0, 0.0]),
                vertex(rel(corners[0]), [0.0, 1.0]),
                vertex(rel(corners[2]), [1.0, 0.0]),
                vertex(rel(corners[3]), [0.0, 0.0]),
            ];
            let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cad_image_vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            self.image_draws.push(ImageDraw {
                bind_group,
                vertices,
            });
        }
    }

    fn rebuild_fills(
        &mut self,
        device: &wgpu::Device,
        scene: Option<&SceneSnapshot>,
        build_bounds: Option<&Aabb>,
    ) {
        self.fill_vertex_count.store(0, Ordering::Relaxed);
        self.fill_vertices = None;
        let Some(scene) = scene else {
            return;
        };
        let mut vertices: Vec<ImageVertex> = Vec::new();
        for entity in scene.entities() {
            if let Some(bounds) = build_bounds {
                if entity.bounds().is_some_and(|eb| !eb.intersects(bounds)) {
                    continue;
                }
            }
            let triangles = entity.solid_fill_triangles();
            if triangles.is_empty() {
                continue;
            }
            let style = entity.style();
            let color = color_to_rgba(style.color, style.transparency);
            for triangle in triangles {
                for point in *triangle {
                    let pos = [
                        (point.x - self.origin[0]) as f32,
                        (point.y - self.origin[1]) as f32,
                    ];
                    if !pos[0].is_finite() || !pos[1].is_finite() {
                        continue;
                    }
                    vertices.push(ImageVertex {
                        pos,
                        uv: [0.0, 0.0],
                        color,
                    });
                }
            }
        }
        if vertices.is_empty() {
            return;
        }
        let count = vertices.len() as u32;
        self.fill_vertices = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cad_fill_vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
        self.fill_vertex_count.store(count, Ordering::Relaxed);
    }

    fn rebuild_entities(
        &mut self,
        device: &wgpu::Device,
        scene: Option<&SceneSnapshot>,
        zoom_phys: f64,
        pixels_per_point: f32,
        build_bounds: Option<&Aabb>,
    ) {
        let _span = tracing::debug_span!("render_rebuild_entities").entered();
        let mut vertices: Vec<LineVertex> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        let max_segments = segment_budget(device.limits().max_buffer_size);
        let mut emitted_segments = 0usize;
        let mut truncated = false;
        if let Some(scene) = scene {
            'entities: for entity in scene.entities() {
                // 视口裁剪：只离散与当前可见范围（含边距）相交的实体
                if let Some(bounds) = build_bounds {
                    if entity.bounds().is_some_and(|eb| !eb.intersects(bounds)) {
                        continue;
                    }
                }
                let style = entity.style();
                let color = color_to_rgba(style.color, style.transparency);
                let width_phys = lineweight_to_logical_px(style.lineweight) * pixels_per_point;
                let linetype = linetype_code(style.linetype);
                let mut segments: Vec<Segment> = Vec::new();
                tessellate_geometry(entity.geometry(), zoom_phys, &mut segments);
                for segment in &segments {
                    if emitted_segments >= max_segments {
                        truncated = true;
                        break 'entities;
                    }
                    // 零长度线段直接跳过，避免退化四边形
                    if segment.start == segment.end {
                        continue;
                    }
                    let Some((p0, p1)) = self.relative_f32(segment) else {
                        continue;
                    };
                    let base = vertices.len() as u32;
                    vertices.push(vertex(p0, p1, 0.0, -1.0, color, width_phys, linetype));
                    vertices.push(vertex(p0, p1, 0.0, 1.0, color, width_phys, linetype));
                    vertices.push(vertex(p0, p1, 1.0, -1.0, color, width_phys, linetype));
                    vertices.push(vertex(p0, p1, 1.0, 1.0, color, width_phys, linetype));
                    indices.extend_from_slice(&[
                        base,
                        base + 2,
                        base + 1,
                        base + 1,
                        base + 2,
                        base + 3,
                    ]);
                    emitted_segments += 1;
                }
            }
        }
        self.last_truncated = truncated;
        if truncated {
            tracing::warn!(
                segments = emitted_segments,
                budget = max_segments,
                "当前视口内线段数量超过渲染缓冲预算，已截断显示（放大地图可减少可见线段）"
            );
        }

        // 先释放旧 GPU 缓冲，降低重建期间的峰值显存/内存占用
        self.entity_vertices = None;
        self.entity_indices = None;
        if vertices.is_empty() {
            self.entity_index_count.store(0, Ordering::Relaxed);
            return;
        }
        self.entity_vertices = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cad_entity_vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
        self.entity_indices = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cad_entity_indices"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
        );
        self.entity_index_count
            .store(indices.len() as u32, Ordering::Relaxed);
        tracing::debug!(
            vertices = vertices.len(),
            segments = emitted_segments,
            culled = build_bounds.is_some(),
            "entity buffers rebuilt"
        );
    }
}

/// 每帧提交给 egui 的自定义绘制回调：携带相机、场景快照与画布逻辑尺寸（可跨线程）。
#[derive(Clone)]
pub struct CadPaintCallback {
    pub camera: Camera2d,
    pub scene: Option<Arc<SceneSnapshot>>,
    /// 画布逻辑尺寸（points）。
    pub canvas_size_logical: [f32; 2],
    /// 是否绘制背景网格（F7 栅格开关）。
    pub show_grid: bool,
    /// 细网格颜色（RGBA）。
    pub grid_color: [f32; 4],
    /// 主网格颜色（RGBA）。
    pub grid_major_color: [f32; 4],
    /// 是否因渲染线段超过缓冲预算而截断显示（供界面提示）。
    pub truncated: Arc<AtomicBool>,
}

impl CallbackTrait for CadPaintCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let ppp = screen_descriptor.pixels_per_point;
        if let Some(renderer) = callback_resources.get_mut::<LineRenderer>() {
            renderer.set_grid_colors(self.grid_color, self.grid_major_color);
            let canvas_phys = [
                self.canvas_size_logical[0] * ppp,
                self.canvas_size_logical[1] * ppp,
            ];
            renderer.prepare(
                device,
                queue,
                self.scene.as_deref(),
                &self.camera,
                canvas_phys,
                ppp,
                self.show_grid,
            );
            self.truncated
                .store(renderer.last_truncated(), Ordering::Relaxed);
        }
        Vec::new()
    }

    fn paint(
        &self,
        info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let Some(renderer) = callback_resources.get::<LineRenderer>() else {
            return;
        };
        let viewport = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        if viewport.width_px <= 0
            || viewport.height_px <= 0
            || clip.width_px <= 0
            || clip.height_px <= 0
        {
            return;
        }
        render_pass.set_viewport(
            viewport.left_px as f32,
            viewport.top_px as f32,
            viewport.width_px as f32,
            viewport.height_px as f32,
            0.0,
            1.0,
        );
        render_pass.set_scissor_rect(
            clip.left_px.max(0) as u32,
            clip.top_px.max(0) as u32,
            clip.width_px as u32,
            clip.height_px as u32,
        );
        renderer.render_into(render_pass);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_bounds_map_camera_center_and_zoom() {
        let camera = Camera2d::new(Point2::new(1000.0, 500.0), 2.0);
        let bounds = viewport_world_bounds(&camera, [800.0, 400.0], 2.0).expect("bounds");
        assert!((bounds.min.x - 800.0).abs() < 1e-9);
        assert!((bounds.max.x - 1200.0).abs() < 1e-9);
        assert!((bounds.min.y - 400.0).abs() < 1e-9);
        assert!((bounds.max.y - 600.0).abs() < 1e-9);
        let expanded =
            bounds.expanded(bounds.width().max(bounds.height()) * VIEW_CULL_MARGIN_RATIO);
        assert!(aabb_contains(&expanded, &bounds));
        assert!(!aabb_contains(&bounds, &expanded));
    }

    #[test]
    fn viewport_bounds_reject_invalid_inputs() {
        let camera = Camera2d::default();
        assert!(viewport_world_bounds(&camera, [0.0, 400.0], 1.0).is_none());
        assert!(viewport_world_bounds(&camera, [800.0, 400.0], 0.0).is_none());
        assert!(viewport_world_bounds(&camera, [800.0, 400.0], f64::NAN).is_none());
    }

    #[test]
    fn segment_budget_respects_device_buffer_limit() {
        let limit_256mb = 256 * 1024 * 1024u64;
        let budget = segment_budget(limit_256mb);
        let bytes_per_segment =
            std::mem::size_of::<LineVertex>() * 4 + 6 * std::mem::size_of::<u32>();
        assert!(budget * bytes_per_segment <= (limit_256mb as f64 * BUFFER_BUDGET_RATIO) as usize);
        // 256MB 设备上限下预算约 78 万线段；配合视口裁剪，屏幕内内容远低于该上限
        assert!(budget > 500_000 && budget < 1_500_000, "budget={budget}");
        // 即使设备上限无穷大也不会超过 u32 索引上限
        assert!(segment_budget(u64::MAX) <= (u32::MAX as usize) / 6);
        assert!(segment_budget(1) >= 1);
    }
}
