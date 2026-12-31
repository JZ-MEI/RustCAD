//! 大图纸性能基准与渲染视口裁剪回归测试。
//!
//! 常规测试 `viewport_culling_reduces_tessellation` 在每次 `cargo test` 时运行；
//! 完整基准默认忽略，可手动运行：
//! `cargo test --release -p cad-app --test large_drawing_perf -- --ignored --nocapture`

use cad_core::{
    Aabb, AttributeDefinition, BlockAttributeValue, BlockComponent, BlockRef, Circle, Dimension,
    DimensionKind, DimensionLink, DimensionLinkRole, DimensionStyle, Document, EntityStyle,
    Geometry, Hatch, Image, IslandMode, Polyline, Segment, Text, Transform2, Vector2, pt,
};
use cad_render::{SceneSnapshot, tessellate_geometry};
use std::time::Duration;
use std::time::Instant;

/// 串行执行被忽略的性能/稳定性基准，避免并行测试互相污染 RSS 观测。
static BENCH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 读取当前进程工作集/常驻内存字节数（用于长时运行内存观察；不支持的平台返回 None）。
#[cfg(windows)]
fn rss_bytes() -> Option<u64> {
    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
    }
    let mut counters: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<ProcessMemoryCounters>() as u32,
        )
    };
    (ok != 0).then_some(counters.working_set_size as u64)
}

#[cfg(target_os = "linux")]
fn rss_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/statm").ok()?;
    let resident_pages: u64 = text.split_whitespace().nth(1)?.parse().ok()?;
    Some(resident_pages * 4096)
}

#[cfg(target_os = "macos")]
fn rss_bytes() -> Option<u64> {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    let kb: u64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()?;
    Some(kb.saturating_mul(1024))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn rss_bytes() -> Option<u64> {
    None
}

fn mib(bytes: Option<u64>) -> String {
    bytes
        .map(|value| format!("{:.1} MiB", value as f64 / (1024.0 * 1024.0)))
        .unwrap_or_else(|| "n/a".to_string())
}

/// 生成 rows×cols 个“房间块”的网格图纸，每块 10 个实体（多段线/直线/圆/圆弧/文字）。
fn build_grid_document(cols: usize, rows: usize) -> Document {
    let mut doc = Document::new();
    doc.transact(|tx| {
        for iy in 0..rows {
            for ix in 0..cols {
                let x0 = ix as f64 * 1000.0 + 120.0;
                let y0 = iy as f64 * 800.0 + 120.0;
                let w = 760.0;
                let h = 560.0;
                tx.add_entity(
                    Geometry::Polyline(Polyline::new(
                        vec![
                            pt(x0, y0),
                            pt(x0 + w, y0),
                            pt(x0 + w, y0 + h),
                            pt(x0, y0 + h),
                        ],
                        true,
                    )),
                    tx.default_layer(),
                )?;
                tx.add_entity(
                    Geometry::Polyline(Polyline::new(
                        vec![
                            pt(x0 + 20.0, y0 + 20.0),
                            pt(x0 + w * 0.35, y0 + 20.0),
                            pt(x0 + w * 0.35, y0 + h * 0.4),
                            pt(x0 + 20.0, y0 + h * 0.4),
                        ],
                        true,
                    )),
                    tx.default_layer(),
                )?;
                for (k, (x1, y1, x2, y2)) in [
                    (x0 + w * 0.35, y0, x0 + w * 0.35, y0 + h),
                    (x0 + w * 0.68, y0, x0 + w * 0.68, y0 + h),
                    (x0, y0 + h * 0.48, x0 + w * 0.35, y0 + h * 0.48),
                    (x0 + w * 0.68, y0 + h * 0.72, x0 + w, y0 + h * 0.72),
                ]
                .into_iter()
                .enumerate()
                {
                    let _ = k;
                    tx.add_entity(
                        Geometry::Line(Segment::new(pt(x1, y1), pt(x2, y2))),
                        tx.default_layer(),
                    )?;
                }
                tx.add_entity(
                    Geometry::Circle(Circle::new(pt(x0 + w * 0.5, y0 + h * 0.25), 18.0).unwrap()),
                    tx.default_layer(),
                )?;
                tx.add_entity(
                    Geometry::Circle(Circle::new(pt(x0 + w * 0.85, y0 + h * 0.25), 12.0).unwrap()),
                    tx.default_layer(),
                )?;
                tx.add_entity(
                    Geometry::Arc(
                        cad_core::Arc::new(
                            pt(x0 + w * 0.35, y0 + 40.0),
                            42.0,
                            0.0,
                            std::f64::consts::FRAC_PI_2,
                        )
                        .unwrap(),
                    ),
                    tx.default_layer(),
                )?;
                tx.add_entity(
                    Geometry::Text(Text::new(
                        pt(x0 + 18.0, y0 + h * 0.58),
                        28.0,
                        format!("R{iy:03}-{ix:03}"),
                    )),
                    tx.default_layer(),
                )?;
            }
        }
        Ok(())
    })
    .unwrap();
    doc
}

fn tessellate_count(scene: &SceneSnapshot, zoom_phys: f64, cull: Option<&Aabb>) -> (usize, usize) {
    let mut segments = Vec::new();
    let mut total = 0usize;
    let mut kept = 0usize;
    for entity in scene.entities() {
        segments.clear();
        tessellate_geometry(entity.geometry(), zoom_phys, &mut segments);
        total += segments.len();
        if let Some(bounds) = cull {
            if entity.bounds().is_some_and(|bbox| !bbox.intersects(bounds)) {
                continue;
            }
        }
        kept += segments.len();
    }
    (total, kept)
}

#[test]
fn viewport_culling_reduces_tessellation() {
    let doc = build_grid_document(24, 20);
    let scene = SceneSnapshot::from_document(&doc);
    assert_eq!(scene.len(), 24 * 20 * 10);
    // 视口 1280×800、缩放 2 px/单位，中心落在其中一个地块内部
    let center = pt(3.0 * 1000.0 + 500.0, 5.0 * 800.0 + 400.0);
    let half_w = 1280.0 / (2.0 * 2.0);
    let half_h = 800.0 / (2.0 * 2.0);
    let view = Aabb::new(
        pt(center.x - half_w, center.y - half_h),
        pt(center.x + half_w, center.y + half_h),
    )
    .unwrap();
    let (total, kept) = tessellate_count(&scene, 2.0, Some(&view));
    assert!(total > 0 && kept > 0);
    assert!(
        kept * 10 < total,
        "viewport culling should drop >90% segments: total={total}, kept={kept}"
    );
}

#[test]
#[ignore = "性能基准，请使用 cargo test --release -- --ignored --nocapture 运行"]
fn large_drawing_pipeline_benchmark() {
    let _bench_guard = BENCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let started = Instant::now();
    let doc = build_grid_document(100, 100);
    let build_doc = started.elapsed();
    assert_eq!(doc.entity_count(), 100 * 100 * 10);

    let started = Instant::now();
    let scene = SceneSnapshot::from_document(&doc);
    let build_scene = started.elapsed();

    let started = Instant::now();
    let (full_segments, _) = tessellate_count(&scene, 0.01, None);
    let full_tess = started.elapsed();

    let center = pt(50.0 * 1000.0 + 500.0, 50.0 * 800.0 + 400.0);
    let half_w = 1280.0 / (2.0 * 5.0);
    let half_h = 800.0 / (2.0 * 5.0);
    let view = Aabb::new(
        pt(center.x - half_w, center.y - half_h),
        pt(center.x + half_w, center.y + half_h),
    )
    .unwrap();
    let started = Instant::now();
    let (_, culled_segments) = tessellate_count(&scene, 5.0, Some(&view));
    let culled_tess = started.elapsed();
    assert!(culled_segments * 100 < full_segments);

    let dir = std::env::temp_dir().join(format!(
        "rustcad-perf-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let rcad_path = dir.join("large.rcad");
    let started = Instant::now();
    cad_io::save_to_file(&doc, &rcad_path).unwrap();
    let save_rcad = started.elapsed();
    let rcad_size = std::fs::metadata(&rcad_path).map(|m| m.len()).unwrap_or(0);
    let started = Instant::now();
    let loaded = cad_io::load_from_file(&rcad_path).unwrap();
    let load_rcad = started.elapsed();
    assert_eq!(loaded.entity_count(), doc.entity_count());

    let started = Instant::now();
    let dxf = cad_io::export_dxf_string(&doc);
    let export_dxf = started.elapsed();

    eprintln!("=== RustCAD large drawing benchmark ===");
    eprintln!(
        "entities={} blocks=100x100 rcad={:.2}MB",
        doc.entity_count(),
        rcad_size as f64 / (1024.0 * 1024.0)
    );
    eprintln!("build document : {build_doc:?}");
    eprintln!("build scene    : {build_scene:?}");
    eprintln!("full tessellate: {full_tess:?} ({full_segments} segments @ zoom 0.01)");
    eprintln!(
        "culled viewport: {culled_tess:?} ({culled_segments} segments @ zoom 5, center block)"
    );
    eprintln!("save rcad      : {save_rcad:?}");
    eprintln!("load rcad      : {load_rcad:?}");
    eprintln!("export dxf     : {export_dxf:?} ({} bytes)", dxf.text.len());
    let _ = std::fs::remove_dir_all(&dir);
}

fn tiny_pdf() -> Vec<u8> {
    let stream = "0 0 0 RG 2 w 10 10 m 190 90 l S\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << >> /Contents 4 0 R >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[test]
#[ignore = "0.9 新功能性能基准，请使用 cargo test --release -p cad-app --test large_drawing_perf -- --ignored --nocapture"]
fn large_drawing_v090_features_benchmark() {
    let _bench_guard = BENCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!(
        "rustcad-perf-v090-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf_path = dir.join("underlay.pdf");
    std::fs::write(&pdf_path, tiny_pdf()).unwrap();
    let pdf_string = pdf_path.to_string_lossy().to_string();

    // 116×100 房间网格（116,000 实体）+ 块属性 + 关联标注 + HATCH 孤岛 + PDF 底图 = 120,201 实体
    let mut doc = build_grid_document(116, 100);
    let layer = doc.default_layer();
    let started = Instant::now();
    let block_uuid = doc
        .transact(|tx| {
            tx.add_block_definition_with_attributes(
                "PERF_TITLE",
                pt(0.0, 0.0),
                vec![BlockComponent {
                    layer_name: "0".to_string(),
                    style: EntityStyle::BY_LAYER,
                    geometry: Geometry::Line(Segment::new(pt(0.0, 0.0), pt(40.0, 0.0))),
                }],
                vec![AttributeDefinition {
                    tag: "TITLE".to_string(),
                    prompt: "标题".to_string(),
                    default_value: "图纸".to_string(),
                    position: pt(0.0, 5.0),
                    height: 3.0,
                    visible: true,
                }],
            )
        })
        .unwrap();
    doc.transact(|tx| {
        for i in 0..2_000 {
            let x = (i % 50) as f64 * 300.0;
            let y = (i / 50) as f64 * 250.0;
            tx.add_entity(
                Geometry::Block(BlockRef {
                    block: block_uuid,
                    transform: Transform2::translation(Vector2::new(x, y)),
                    attributes: vec![BlockAttributeValue {
                        tag: "TITLE".to_string(),
                        value: format!("B-{i}"),
                    }],
                }),
                layer,
            )?;
        }
        Ok(())
    })
    .unwrap();
    let lines: Vec<(cad_core::EntityId, f64, f64)> = doc
        .transact(|tx| {
            let mut out = Vec::new();
            for i in 0..1_000 {
                let x = (i % 25) as f64 * 500.0;
                let y = (i / 25) as f64 * 400.0;
                let line_id = tx.add_entity(
                    Geometry::Line(Segment::new(pt(x, y), pt(x + 100.0, y))),
                    layer,
                )?;
                out.push((line_id, x, y));
            }
            Ok(out)
        })
        .unwrap();
    let line_uuids: Vec<(uuid::Uuid, f64, f64)> = lines
        .iter()
        .map(|(id, x, y)| (doc.entity(*id).unwrap().persistent_id(), *x, *y))
        .collect();
    doc.transact(|tx| {
        for (line_uuid, x, y) in line_uuids {
            tx.add_entity(
                Geometry::Dimension(Dimension {
                    kind: DimensionKind::Linear {
                        p1: pt(x, y),
                        p2: pt(x + 100.0, y),
                        line_point: pt(x + 50.0, y + 20.0),
                        axis: cad_core::LinearAxis::Horizontal,
                    },
                    style: DimensionStyle::default(),
                    associations: vec![
                        DimensionLink {
                            entity: line_uuid,
                            role: DimensionLinkRole::Point1,
                            snap: Some(cad_core::SnapType::Endpoint),
                            point: pt(x, y),
                        },
                        DimensionLink {
                            entity: line_uuid,
                            role: DimensionLinkRole::Point2,
                            snap: Some(cad_core::SnapType::Endpoint),
                            point: pt(x + 100.0, y),
                        },
                    ],
                }),
                layer,
            )?;
        }
        Ok(())
    })
    .unwrap();
    doc.transact(|tx| {
        for i in 0..200 {
            let x = (i % 20) as f64 * 600.0;
            let y = (i / 20) as f64 * 500.0;
            let boundary = vec![
                pt(x, y),
                pt(x + 200.0, y),
                pt(x + 200.0, y + 150.0),
                pt(x, y + 150.0),
            ];
            let island = vec![
                pt(x + 50.0, y + 40.0),
                pt(x + 150.0, y + 40.0),
                pt(x + 150.0, y + 110.0),
                pt(x + 50.0, y + 110.0),
            ];
            tx.add_entity(
                Geometry::Hatch(Hatch {
                    boundary,
                    angle: 0.0,
                    spacing: 4.0,
                    double: false,
                    pattern: "ANSI37".to_string(),
                    islands: vec![island],
                    island_mode: IslandMode::Normal,
                }),
                layer,
            )?;
        }
        Ok(())
    })
    .unwrap();
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Image(Image {
                path: pdf_string.clone(),
                insertion: pt(-500.0, -400.0),
                width: 400.0,
                height: 200.0,
                rotation: 0.0,
                opacity: 0.6,
                pdf_page: Some(0),
            }),
            layer,
        )
    })
    .unwrap();
    let add_features = started.elapsed();
    assert_eq!(doc.entity_count(), 116 * 100 * 10 + 2_000 + 2_000 + 200 + 1);
    let rss_after_build = rss_bytes();

    // 场景构建（PDF 底图应异步渲染，不阻塞）
    let started = Instant::now();
    let scene = SceneSnapshot::from_document(&doc);
    let scene_async = started.elapsed();
    assert!(scene.images().is_empty());

    let started = Instant::now();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if cad_render::take_pdf_underlay_updates() > 0 {
            break;
        }
        if Instant::now() > deadline {
            panic!("PDF underlay background render timed out");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let pdf_background = started.elapsed();
    let started = Instant::now();
    let scene_ready = SceneSnapshot::from_document(&doc);
    let scene_ready_elapsed = started.elapsed();
    assert_eq!(scene_ready.images().len(), 1);

    // HATCH 图案 + 孤岛线段生成
    let started = Instant::now();
    let mut hatch_segments = 0usize;
    for (_, entity) in doc.entities() {
        if let Geometry::Hatch(hatch) = entity.geometry() {
            hatch_segments += hatch.segments().len();
        }
    }
    let hatch_expand = started.elapsed();
    assert!(hatch_segments > 0);

    let rcad_path = dir.join("large-v090.rcad");
    let started = Instant::now();
    cad_io::save_to_file(&doc, &rcad_path).unwrap();
    let save_rcad = started.elapsed();
    let rcad_size = std::fs::metadata(&rcad_path).map(|m| m.len()).unwrap_or(0);
    let started = Instant::now();
    let loaded = cad_io::load_from_file(&rcad_path).unwrap();
    let load_rcad = started.elapsed();
    assert_eq!(loaded.entity_count(), doc.entity_count());
    let rss_after_load = rss_bytes();

    // 明确阈值（Release 手动基准，宽松到在普通开发机上保持稳定）
    assert!(
        scene_async < Duration::from_secs(2),
        "12 万实体场景构建超过 2s: {scene_async:?}"
    );
    assert!(
        pdf_background < Duration::from_secs(10),
        "PDF 底图后台渲染超过 10s: {pdf_background:?}"
    );
    assert!(
        hatch_expand < Duration::from_secs(5),
        "HATCH 孤岛展开超过 5s: {hatch_expand:?}"
    );
    assert!(
        save_rcad < Duration::from_secs(10),
        "保存 .rcad 超过 10s: {save_rcad:?}"
    );
    assert!(
        load_rcad < Duration::from_secs(10),
        "加载 .rcad 超过 10s: {load_rcad:?}"
    );

    eprintln!("=== RustCAD 1.0 12万实体 + new features benchmark ===");
    eprintln!(
        "entities={} rcad={:.2}MB hatch_segments={}",
        doc.entity_count(),
        rcad_size as f64 / (1024.0 * 1024.0),
        hatch_segments
    );
    eprintln!("add features   : {add_features:?}");
    eprintln!("scene (async)  : {scene_async:?}");
    eprintln!("pdf background : {pdf_background:?}");
    eprintln!("scene (ready)  : {scene_ready_elapsed:?}");
    eprintln!("hatch expand   : {hatch_expand:?} ({hatch_segments} segments)");
    eprintln!("save rcad      : {save_rcad:?}");
    eprintln!("load rcad      : {load_rcad:?}");
    eprintln!(
        "rss            : after_build={} after_load={}",
        mib(rss_after_build),
        mib(rss_after_load)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "长时间稳定性/多文档压力基准，请使用 cargo test --release -p cad-app --test large_drawing_perf -- --ignored --nocapture"]
fn long_running_stability_benchmark() {
    let _bench_guard = BENCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let started = Instant::now();
    let rss_start = rss_bytes();
    let mut peak_rss = rss_start.unwrap_or(0);
    let mut doc = build_grid_document(30, 20); // 6,000 实体
    doc.transact(|tx| {
        let layer = tx.default_layer();
        tx.add_entity(
            Geometry::Hatch(Hatch {
                boundary: vec![
                    pt(0.0, 0.0),
                    pt(200.0, 0.0),
                    pt(200.0, 150.0),
                    pt(0.0, 150.0),
                ],
                angle: 0.0,
                spacing: 4.0,
                double: false,
                pattern: "ANSI37".to_string(),
                islands: vec![vec![
                    pt(50.0, 40.0),
                    pt(150.0, 40.0),
                    pt(150.0, 110.0),
                    pt(50.0, 110.0),
                ]],
                island_mode: IslandMode::Normal,
            }),
            layer,
        )
    })
    .unwrap();

    for cycle in 0..20 {
        let layer = doc.default_layer();
        let line_id = doc
            .transact(|tx| {
                tx.add_entity(
                    Geometry::Line(Segment::new(
                        pt(cycle as f64, 0.0),
                        pt(cycle as f64 + 10.0, 5.0),
                    )),
                    layer,
                )
            })
            .unwrap();
        // 编辑 + 撤销/重做
        doc.transact(|tx| tx.translate_entity(line_id, Vector2::new(3.0, 4.0)))
            .unwrap();
        doc.undo().unwrap();
        doc.redo().unwrap();
        // 场景快照、HATCH 展开、保存/加载往返
        let scene = SceneSnapshot::from_document(&doc);
        assert!(!scene.entities().is_empty());
        let hatch_segments: usize = doc
            .entities()
            .filter_map(|(_, entity)| match entity.geometry() {
                Geometry::Hatch(hatch) => Some(hatch.segments().len()),
                _ => None,
            })
            .sum();
        assert!(hatch_segments > 0);
        let bytes = cad_io::save_to_bytes(&doc).unwrap();
        let loaded = cad_io::load_from_bytes(&bytes).unwrap();
        assert_eq!(loaded.entity_count(), doc.entity_count());
        assert!(doc.undo_depth() <= 200);
        if let Some(rss) = rss_bytes() {
            peak_rss = peak_rss.max(rss);
        }
    }
    let rss_end = rss_bytes();
    let elapsed = started.elapsed();
    eprintln!("=== RustCAD long-running stability benchmark ===");
    eprintln!(
        "cycles=20 entities={} undo_depth={} elapsed={elapsed:?}",
        doc.entity_count(),
        doc.undo_depth()
    );
    eprintln!(
        "rss: start={} peak={} end={}",
        mib(rss_start),
        mib(Some(peak_rss)),
        mib(rss_end)
    );
    if let (Some(start), Some(end)) = (rss_start, rss_end) {
        // 20 轮循环后允许缓存/分配器驻留少量增长，但不应出现数百 MB 级别泄漏
        assert!(
            end <= start + 256 * 1024 * 1024,
            "long-running memory growth too high: start={start} end={end}"
        );
    }
}
