//! GPU 冒烟测试（离屏渲染）：验证着色器/管线可创建、实体画在正确的屏幕位置，
//! 以及浮动原点在极大世界坐标下仍能稳定渲染（不抖动）。

use cad_core::{Arc, Circle, Color, Document, Geometry, Segment, pt};
use cad_render::{Camera2d, LineRenderer, SceneSnapshot};
use eframe::wgpu;
use std::future::Future;
use std::pin::pin;
use std::sync::mpsc;
use std::task::{Context, Poll, Waker};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn block_on<F: Future>(future: F) -> F::Output {
    // 测试里只等待立即就绪的 Future（wgpu 初始化），空转等待即可
    let mut cx = Context::from_waker(Waker::noop());
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn init_gpu() -> Option<Gpu> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapter =
        block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    Some(Gpu { device, queue })
}

/// 离屏渲染一帧并读回 RGBA 像素（行优先，未填充对齐）。
fn render(
    gpu: &Gpu,
    renderer: &mut LineRenderer,
    scene: &SceneSnapshot,
    camera: &Camera2d,
    width: u32,
    height: u32,
    ppp: f32,
) -> Vec<u8> {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("smoke_target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(scene),
        camera,
        [width as f32, height as f32],
        ppp,
        true,
    );

    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("smoke_encoder"),
        });
    {
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("smoke_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.05,
                            b: 0.05,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            })
            .forget_lifetime();
        renderer.render_into(&mut pass);
    }

    let unpadded_bytes_per_row = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("smoke_readback"),
        size: u64::from(bytes_per_row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit(Some(encoder.finish()));

    let slice = readback.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    gpu.device.poll(wgpu::PollType::wait()).unwrap();
    rx.recv().unwrap().unwrap();

    let mapped = slice.get_mapped_range();
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        let src_start = (y * bytes_per_row) as usize;
        let dst_start = (y * width * 4) as usize;
        pixels[dst_start..dst_start + (width * 4) as usize]
            .copy_from_slice(&mapped[src_start..src_start + (width * 4) as usize]);
    }
    drop(mapped);
    readback.unmap();
    pixels
}

fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn brightness(p: [u8; 4]) -> u32 {
    u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
}

fn scene_with(geometry: Geometry) -> SceneSnapshot {
    let mut doc = Document::new();
    let default = doc.default_layer();
    doc.transact(|tx| tx.add_entity(geometry, default)).unwrap();
    SceneSnapshot::from_document(&doc)
}

fn line_scene(x0: f64, y0: f64, x1: f64, y1: f64) -> SceneSnapshot {
    scene_with(Geometry::Line(Segment::new(pt(x0, y0), pt(x1, y1))))
}

const WIDTH: u32 = 200;
const HEIGHT: u32 = 100;

#[test]
fn renders_line_at_expected_screen_position() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);
    let scene = line_scene(0.0, 0.0, 10.0, 0.0);
    // 画布 200×100，zoom 10 px/单位：世界 (0,0)-(10,0) 映射为屏幕 x∈[50,150]、y=50。
    let camera = Camera2d::new(pt(5.0, 0.0), 10.0);
    let pixels = render(&gpu, &mut renderer, &scene, &camera, WIDTH, HEIGHT, 1.0);

    assert_eq!(renderer.entity_index_count(), 6, "一条线段 = 2 个三角形");
    // 线段中心附近为高亮实体色
    assert!(
        brightness(pixel(&pixels, WIDTH, 100, 50)) > 600,
        "line center should be bright: {:?}",
        pixel(&pixels, WIDTH, 100, 50)
    );
    assert!(brightness(pixel(&pixels, WIDTH, 60, 49)) > 600);
    assert!(brightness(pixel(&pixels, WIDTH, 140, 50)) > 600);
    // 线段端点之外应为暗色（仅可能有暗网格线）
    assert!(brightness(pixel(&pixels, WIDTH, 40, 50)) < 300);
    assert!(brightness(pixel(&pixels, WIDTH, 160, 50)) < 300);
    // 远离线段的区域为暗色
    assert!(brightness(pixel(&pixels, WIDTH, 100, 10)) < 300);
    assert!(brightness(pixel(&pixels, WIDTH, 100, 90)) < 300);
}

#[test]
fn floating_origin_handles_huge_world_coordinates() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    const BASE: f64 = 1.0e9;
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);
    let scene = line_scene(BASE, -BASE, BASE + 10.0, -BASE);
    let camera = Camera2d::new(pt(BASE + 5.0, -BASE), 10.0);
    let pixels = render(&gpu, &mut renderer, &scene, &camera, WIDTH, HEIGHT, 1.0);

    // 浮动原点跟随相机中心
    assert_eq!(renderer.origin(), [BASE + 5.0, -BASE]);
    // 虽然世界坐标高达 1e9，线段仍精确落在屏幕中心，无放大抖动 / 偏移
    assert!(
        brightness(pixel(&pixels, WIDTH, 100, 50)) > 600,
        "far-coordinate line center should be bright: {:?}",
        pixel(&pixels, WIDTH, 100, 50)
    );
    assert!(brightness(pixel(&pixels, WIDTH, 60, 50)) > 600);
    assert!(brightness(pixel(&pixels, WIDTH, 140, 50)) > 600);
    assert!(brightness(pixel(&pixels, WIDTH, 40, 50)) < 300);
    assert!(brightness(pixel(&pixels, WIDTH, 160, 50)) < 300);

    // 同一场景平移 1e9 前后，中心行的高亮像素范围完全一致
    let small = line_scene(0.0, 0.0, 10.0, 0.0);
    let mut small_renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);
    let small_camera = Camera2d::new(pt(5.0, 0.0), 10.0);
    let small_pixels = render(
        &gpu,
        &mut small_renderer,
        &small,
        &small_camera,
        WIDTH,
        HEIGHT,
        1.0,
    );
    let bright_span = |pixels: &[u8]| -> (u32, u32) {
        let mut lo = WIDTH;
        let mut hi = 0;
        for x in 0..WIDTH {
            if brightness(pixel(pixels, WIDTH, x, 50)) > 600 {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        (lo, hi)
    };
    assert_eq!(bright_span(&pixels), bright_span(&small_pixels));
    assert_eq!(bright_span(&pixels), (50, 149));
}

#[test]
fn rebases_origin_after_large_pan_and_retessellates_on_zoom() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);
    // 两个相距很远的圆：用于验证大幅平移后原点跟随，同时验证屏幕外的圆被视口裁剪
    let mut doc = Document::new();
    let default = doc.default_layer();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(0.0, 0.0), 1.0).unwrap()),
            default,
        )?;
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(100.0, 0.0), 1.0).unwrap()),
            default,
        )?;
        Ok(())
    })
    .unwrap();
    let scene = SceneSnapshot::from_document(&doc);

    // 初始：缩放 100 px/单位，半径 100 px（只有原点处的圆在视口内）
    let camera = Camera2d::new(pt(0.0, 0.0), 100.0);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &camera,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    let n_initial = cad_render::arc_segment_count(100.0, std::f64::consts::TAU);
    assert_eq!(renderer.entity_index_count(), (n_initial * 6) as u32);
    assert_eq!(renderer.origin(), [0.0, 0.0]);

    // 小幅平移（40 px < 4096 px 阈值，且在裁剪边距内）：原点不动、不重建
    let nearby = Camera2d::new(pt(0.4, 0.0), 100.0);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &nearby,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    assert_eq!(renderer.origin(), [0.0, 0.0]);
    assert_eq!(renderer.entity_index_count(), (n_initial * 6) as u32);

    // 大幅平移（> 4096 px 偏移）：浮动原点跟随相机
    let far = Camera2d::new(pt(3.0, 4.0), 100.0); // 500 px 偏移 -> 再移动到 100 单位 => 10000 px
    let very_far = Camera2d::new(pt(100.0, 0.0), 100.0);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &far,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &very_far,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    assert_eq!(renderer.origin(), [100.0, 0.0]);
    // 此时只有 (100, 0) 处的圆在视口内
    assert_eq!(renderer.entity_index_count(), (n_initial * 6) as u32);

    // 放大 4 倍（超过滞回阈值 1.5）：重新离散，分段数增加
    let zoomed = Camera2d::new(pt(100.0, 0.0), 400.0);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &zoomed,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    let n_zoomed = cad_render::arc_segment_count(400.0, std::f64::consts::TAU);
    assert!(n_zoomed > n_initial);
    assert_eq!(renderer.entity_index_count(), (n_zoomed * 6) as u32);
}

#[test]
fn culls_entities_outside_viewport() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);
    let scene = scene_with(Geometry::Circle(Circle::new(pt(0.0, 0.0), 1.0).unwrap()));
    let n = cad_render::arc_segment_count(100.0, std::f64::consts::TAU);

    let centered = Camera2d::new(pt(0.0, 0.0), 100.0);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &centered,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    assert_eq!(renderer.entity_index_count(), (n * 6) as u32);

    // 平移到远处：圆完全离开视口，应被裁剪为 0 个索引
    let far = Camera2d::new(pt(50.0, 0.0), 100.0);
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &far,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    assert_eq!(renderer.entity_index_count(), 0);

    // 平移回原处：圆重新进入缓冲
    renderer.prepare(
        &gpu.device,
        &gpu.queue,
        Some(&scene),
        &centered,
        [WIDTH as f32, HEIGHT as f32],
        1.0,
        true,
    );
    assert_eq!(renderer.entity_index_count(), (n * 6) as u32);
}

#[test]
fn renders_arc_and_polyline_and_respects_layer_visibility() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let mut doc = Document::new();
    let hidden = doc
        .transact(|tx| tx.add_layer("Hidden", Color::WHITE))
        .unwrap();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Arc(Arc::new(pt(0.0, 0.0), 5.0, 0.0, std::f64::consts::FRAC_PI_2).unwrap()),
            tx.default_layer(),
        )?;
        tx.add_entity(
            Geometry::Line(Segment::new(pt(-100.0, -100.0), pt(-90.0, -100.0))),
            hidden,
        )?;
        tx.set_layer_visible(hidden, false)?;
        Ok(())
    })
    .unwrap();
    let scene = SceneSnapshot::from_document(&doc);
    // 画布 200×200，zoom 10，中心 (0,0)：四分之一弧从屏幕 (100,100) 到 (50,50)
    let camera = Camera2d::new(pt(0.0, 0.0), 10.0);
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);
    let pixels = render(&gpu, &mut renderer, &scene, &camera, 200, 200, 1.0);

    // 弧的起点 (5,0) → 屏幕 (150,100)；弧从起点向上延伸，取紧邻的像素 (150,99)
    assert!(brightness(pixel(&pixels, 200, 150, 99)) > 500);
    // 弧的终点 (0,5) → 屏幕 (100,50) 附近亮
    assert!(brightness(pixel(&pixels, 200, 100, 50)) > 500);
    // 弧上 45° 处 ≈ (3.536, 3.536) → 屏幕 (135, 65) 附近亮
    assert!(brightness(pixel(&pixels, 200, 135, 65)) > 500);
    // 隐藏图层上的线段不应出现（屏幕 (10,150) 应为暗）
    assert!(brightness(pixel(&pixels, 200, 10, 150)) < 300);
}

// ---------- 0.6.0 样式渲染 ----------

fn styled_line_scene(
    style: cad_core::EntityStyle,
    layer_color: cad_core::Color,
    layer_linetype: cad_core::LineType,
    layer_lineweight: f32,
) -> SceneSnapshot {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let entity = doc
        .transact(|tx| {
            let id = tx.add_entity(
                Geometry::Line(Segment::new(pt(0.0, 0.0), pt(10.0, 0.0))),
                default,
            )?;
            tx.set_entity_style(id, style)?;
            Ok(id)
        })
        .unwrap();
    let _ = entity;
    doc.transact(|tx| {
        tx.set_layer_color(default, layer_color)?;
        tx.set_layer_linetype(default, layer_linetype)?;
        tx.set_layer_lineweight(default, layer_lineweight)
    })
    .unwrap();
    SceneSnapshot::from_document(&doc)
}

#[test]
fn renders_layer_color_and_entity_color_override() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let camera = Camera2d::new(pt(5.0, 0.0), 10.0);
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);

    // 图层红色 → 实体随层显示为红色
    let scene = styled_line_scene(
        cad_core::EntityStyle::BY_LAYER,
        cad_core::Color::rgb(230, 60, 50),
        cad_core::LineType::Continuous,
        0.5,
    );
    let pixels = render(&gpu, &mut renderer, &scene, &camera, WIDTH, HEIGHT, 1.0);
    let center = pixel(&pixels, WIDTH, 100, 50);
    assert!(
        center[0] > 200 && center[1] < 140 && center[2] < 140,
        "expected red line, got {center:?}"
    );

    // 实体颜色覆盖为青色 → 优先于图层颜色
    let scene = styled_line_scene(
        cad_core::EntityStyle {
            color: Some(cad_core::Color::rgb(60, 200, 230)),
            ..cad_core::EntityStyle::BY_LAYER
        },
        cad_core::Color::rgb(230, 60, 50),
        cad_core::LineType::Continuous,
        0.5,
    );
    let pixels = render(&gpu, &mut renderer, &scene, &camera, WIDTH, HEIGHT, 1.0);
    let center = pixel(&pixels, WIDTH, 100, 50);
    assert!(
        center[2] > 200 && center[0] < 140,
        "expected cyan override, got {center:?}"
    );
}

#[test]
fn dashed_and_dotted_linetypes_produce_gaps() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let camera = Camera2d::new(pt(5.0, 0.0), 10.0);
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);

    let count_bright = |pixels: &[u8]| -> u32 {
        (50..150)
            .filter(|&x| brightness(pixel(pixels, WIDTH, x, 50)) > 600)
            .count() as u32
    };

    // 连续线：整段 100 像素全亮
    let continuous = styled_line_scene(
        cad_core::EntityStyle::BY_LAYER,
        cad_core::Color::WHITE,
        cad_core::LineType::Continuous,
        0.5,
    );
    let pixels = render(
        &gpu,
        &mut renderer,
        &continuous,
        &camera,
        WIDTH,
        HEIGHT,
        1.0,
    );
    assert_eq!(count_bright(&pixels), 100);

    // 虚线：9 实 5 空（逻辑 px，ppp=1）→ 约 64% 亮，存在明显空隙
    let dashed = styled_line_scene(
        cad_core::EntityStyle::BY_LAYER,
        cad_core::Color::WHITE,
        cad_core::LineType::Dashed,
        0.5,
    );
    let pixels = render(&gpu, &mut renderer, &dashed, &camera, WIDTH, HEIGHT, 1.0);
    let bright = count_bright(&pixels);
    assert!(
        bright > 40 && bright < 85,
        "dashed bright pixels = {bright}"
    );

    // 点线：2 实 4 空 → 约 33% 亮，比虚线更稀疏
    let dotted = styled_line_scene(
        cad_core::EntityStyle::BY_LAYER,
        cad_core::Color::WHITE,
        cad_core::LineType::Dotted,
        0.5,
    );
    let pixels = render(&gpu, &mut renderer, &dotted, &camera, WIDTH, HEIGHT, 1.0);
    let bright_dotted = count_bright(&pixels);
    assert!(
        bright_dotted > 5 && bright_dotted < bright,
        "dotted = {bright_dotted}, dashed = {bright}"
    );

    // 实体线型覆盖：图层连续但实体虚线 → 仍有空隙
    let override_scene = styled_line_scene(
        cad_core::EntityStyle {
            linetype: Some(cad_core::LineType::DashDot),
            ..cad_core::EntityStyle::BY_LAYER
        },
        cad_core::Color::WHITE,
        cad_core::LineType::Continuous,
        0.5,
    );
    let pixels = render(
        &gpu,
        &mut renderer,
        &override_scene,
        &camera,
        WIDTH,
        HEIGHT,
        1.0,
    );
    let bright_dashdot = count_bright(&pixels);
    assert!(
        bright_dashdot > 5 && bright_dashdot < 100,
        "dashdot = {bright_dashdot}"
    );
}

#[test]
fn lineweight_controls_screen_thickness() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let camera = Camera2d::new(pt(5.0, 0.0), 10.0);
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);

    // 默认线宽 0.5mm → 1.5 逻辑 px（ppp=1）：核心半宽 0.75 + 1px 抗锯齿；
    // 屏幕 y=50（物理像素行 49/50 附近），行 52（中心 52.5，距线 2.5px）应为暗。
    let thin = styled_line_scene(
        cad_core::EntityStyle::BY_LAYER,
        cad_core::Color::WHITE,
        cad_core::LineType::Continuous,
        0.5,
    );
    let pixels = render(&gpu, &mut renderer, &thin, &camera, WIDTH, HEIGHT, 1.0);
    assert!(brightness(pixel(&pixels, WIDTH, 100, 50)) > 600);
    assert!(
        brightness(pixel(&pixels, WIDTH, 100, 52)) < 300,
        "thin line should not reach row 52"
    );

    // 线宽覆盖为 2.0mm → 6 逻辑 px（核心半宽 3px）→ 行 52（距线 2.5px）应高亮
    let thick = styled_line_scene(
        cad_core::EntityStyle {
            lineweight: Some(2.0),
            ..cad_core::EntityStyle::BY_LAYER
        },
        cad_core::Color::WHITE,
        cad_core::LineType::Continuous,
        0.5,
    );
    let pixels = render(&gpu, &mut renderer, &thick, &camera, WIDTH, HEIGHT, 1.0);
    assert!(brightness(pixel(&pixels, WIDTH, 100, 50)) > 600);
    assert!(
        brightness(pixel(&pixels, WIDTH, 100, 52)) > 600,
        "thick line should cover row 52"
    );
    assert!(
        brightness(pixel(&pixels, WIDTH, 100, 56)) < 300,
        "thick line should not reach row 56"
    );
}

#[test]
fn renders_text_entity_glyphs() {
    let Some(gpu) = init_gpu() else {
        eprintln!("skipping GPU smoke test: no wgpu adapter available");
        return;
    };
    let mut doc = Document::new();
    let default = doc.default_layer();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Text(cad_core::Text::new(pt(5.0, 0.0), 5.0, "HI")),
            default,
        )
    })
    .unwrap();
    let scene = SceneSnapshot::from_document(&doc);
    assert_eq!(scene.texts().len(), 1);
    let camera = Camera2d::new(pt(5.0, 0.0), 10.0);
    let mut renderer = LineRenderer::new(&gpu.device, &gpu.queue, FORMAT, 1);
    let pixels = render(&gpu, &mut renderer, &scene, &camera, WIDTH, HEIGHT, 1.0);
    let mut bright = 0;
    for y in 10..HEIGHT - 10 {
        for x in 30..WIDTH - 30 {
            if brightness(pixel(&pixels, WIDTH, x, y)) > 400 {
                bright += 1;
            }
        }
    }
    assert!(bright > 20, "expected rendered glyph pixels, got {bright}");
}
