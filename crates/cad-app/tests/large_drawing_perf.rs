//! 大图纸性能基准与渲染视口裁剪回归测试。
//!
//! 常规测试 `viewport_culling_reduces_tessellation` 在每次 `cargo test` 时运行；
//! 完整基准默认忽略，可手动运行：
//! `cargo test --release -p cad-app --test large_drawing_perf -- --ignored --nocapture`

use cad_core::{Aabb, Circle, Document, Geometry, Polyline, Segment, Text, pt};
use cad_render::{SceneSnapshot, tessellate_geometry};
use std::time::Instant;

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
