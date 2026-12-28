//! 离散（圆/圆弧/多段线）、场景快照过滤与网格生成的测试。

use cad_core::{Arc, Circle, Color, Document, Geometry, Polyline, Segment, pt};
use cad_render::grid::{
    MAJOR_GRID_EVERY, TARGET_GRID_SPACING_PX, grid_segments, grid_segments_tiered, nice_grid_step,
};
use cad_render::tessellate::{CHORD_TOLERANCE_PX, MAX_ARC_SEGMENTS, arc_segment_count};
use cad_render::{SceneSnapshot, tessellate_geometry};
use proptest::prelude::*;
use std::f64::consts::TAU;

#[test]
fn segment_count_monotonic_and_bounded() {
    assert_eq!(arc_segment_count(0.0, TAU), 1);
    assert_eq!(arc_segment_count(100.0, 0.0), 1);
    assert_eq!(arc_segment_count(f64::NAN, TAU), 1);
    assert_eq!(arc_segment_count(100.0, 1e-9), 1);
    assert!(arc_segment_count(1.0, TAU) >= 4);
    assert_eq!(arc_segment_count(1e12, TAU), MAX_ARC_SEGMENTS);
    // 半径越大、扫描角越大 → 分段数不减
    let a = arc_segment_count(100.0, 1.0);
    let b = arc_segment_count(400.0, 1.0);
    let c = arc_segment_count(100.0, 2.0);
    assert!(b >= a);
    assert!(c >= a);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn chord_error_stays_within_tolerance(radius_px in 1.0f64..5.0e4, sweep in 0.01f64..TAU) {
        let n = arc_segment_count(radius_px, sweep);
        let step = sweep / n as f64;
        // 弦高 s = r·(1 - cos(Δθ/2)) ≤ tol
        let sagitta = radius_px * (1.0 - (step * 0.5).cos());
        prop_assert!(sagitta <= CHORD_TOLERANCE_PX + 1e-12, "sagitta {sagitta} > tol (r_px={radius_px}, n={n})");
    }

    #[test]
    fn nice_grid_step_is_smooth_and_in_target_band(zoom in 1e-4f64..1e5) {
        let step = nice_grid_step(TARGET_GRID_SPACING_PX, zoom);
        // 间距落在 [目标, 2×目标) 物理像素之间，且有效数字为 1 / 2 / 2.5 / 5
        let px = step * zoom;
        prop_assert!(px >= TARGET_GRID_SPACING_PX * (1.0 - 1e-9));
        prop_assert!(px < TARGET_GRID_SPACING_PX * 2.0 * (1.0 + 1e-9));
        let mantissa = step / 10f64.powf(step.log10().floor());
        prop_assert!(close_to_one_of(mantissa, &[1.0, 2.0, 2.5, 5.0]));
    }

    #[test]
    fn grid_segments_cover_visible_area(
        cx in -1.0e6f64..1.0e6,
        cy in -1.0e6f64..1.0e6,
        zoom in 1e-3f64..1e4,
    ) {
        let canvas = [800.0, 600.0];
        let segs = grid_segments(pt(cx, cy), canvas, zoom, TARGET_GRID_SPACING_PX);
        prop_assert!(!segs.is_empty());
        let step = nice_grid_step(TARGET_GRID_SPACING_PX, zoom);
        let half_w = canvas[0] * 0.5 / zoom;
        let half_h = canvas[1] * 0.5 / zoom;
        // 所有端点都在可视范围外扩一个网格间距的区间内（线段跨越整个视野）
        let tol = step * (1.0 + 1e-9);
        for s in &segs {
            for p in [s.start, s.end] {
                prop_assert!(p.x >= cx - half_w - tol && p.x <= cx + half_w + tol);
                prop_assert!(p.y >= cy - half_h - tol && p.y <= cy + half_h + tol);
            }
        }
        // 竖线（x 为 step 的整数倍）能覆盖视野左右边界附近
        let mut xs: Vec<f64> = segs
            .iter()
            .filter(|s| (s.start.x - s.end.x).abs() < 1e-12)
            .map(|s| s.start.x)
            .collect();
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        prop_assert!(!xs.is_empty());
        prop_assert!(xs[0] <= cx - half_w + tol);
        prop_assert!(*xs.last().unwrap() >= cx + half_w - tol);
        // 对齐到 step 整数倍
        for x in &xs {
            let k = (x / step).round();
            prop_assert!((x - k * step).abs() <= step * 1e-9 + 1e-12);
        }
    }
}

fn close_to_one_of(value: f64, candidates: &[f64]) -> bool {
    candidates.iter().any(|c| (value - c).abs() < 1e-9)
}

#[test]
fn tessellate_line_circle_arc_polyline() {
    // 线段原样输出
    let line = Segment::new(pt(0.0, 0.0), pt(3.0, 4.0));
    let mut out = Vec::new();
    tessellate_geometry(&Geometry::Line(line), 10.0, &mut out);
    assert_eq!(out, vec![line]);

    // 圆：分段数符合公式，顶点都在圆上且首尾闭合
    let circle = Circle::new(pt(5.0, 5.0), 2.5).unwrap();
    let zoom_phys = 10.0;
    let n = arc_segment_count(2.5 * zoom_phys, TAU);
    let mut out = Vec::new();
    tessellate_geometry(&Geometry::Circle(circle), zoom_phys, &mut out);
    assert_eq!(out.len(), n);
    for seg in &out {
        assert!((seg.start.x - 5.0).hypot(seg.start.y - 5.0) - 2.5 < 1e-9);
    }
    for pair in out.windows(2) {
        assert_eq!(pair[0].end, pair[1].start);
    }
    assert_eq!(out[0].start, circle.point_at_angle(0.0));
    assert!((out[n - 1].end.x - out[0].start.x).abs() < 1e-9);
    assert!((out[n - 1].end.y - out[0].start.y).abs() < 1e-9);

    // 圆弧：起止点保持，分段数符合公式
    let arc = Arc::new(pt(-3.0, 2.0), 4.0, 0.25, -1.5).unwrap();
    let n = arc_segment_count(4.0 * zoom_phys, 1.5);
    let mut out = Vec::new();
    tessellate_geometry(&Geometry::Arc(arc), zoom_phys, &mut out);
    assert_eq!(out.len(), n);
    assert_eq!(out[0].start, arc.start_point());
    let last = out.last().unwrap();
    assert!((last.end.x - arc.end_point().x).abs() < 1e-12);
    assert!((last.end.y - arc.end_point().y).abs() < 1e-12);

    // 多段线：闭合多段线包含收尾段
    let pl = Polyline::new(vec![pt(0.0, 0.0), pt(3.0, 0.0), pt(0.0, 4.0)], true);
    let mut out = Vec::new();
    tessellate_geometry(&Geometry::Polyline(pl.clone()), zoom_phys, &mut out);
    assert_eq!(out.len(), 3);
    assert_eq!(out[2].end, pt(0.0, 0.0));
}

#[test]
fn zoom_increases_curve_tessellation_density() {
    let circle = Geometry::Circle(Circle::new(pt(0.0, 0.0), 1.0).unwrap());
    let mut coarse = Vec::new();
    tessellate_geometry(&circle, 5.0, &mut coarse);
    let mut fine = Vec::new();
    tessellate_geometry(&circle, 500.0, &mut fine);
    assert!(fine.len() > coarse.len());
}

#[test]
fn scene_snapshot_filters_hidden_layers() {
    let mut doc = Document::new();
    doc.transact(|tx| {
        let hidden = tx.add_layer("Hidden", Color::WHITE)?;
        tx.set_layer_visible(hidden, false)?;
        tx.add_entity(
            Geometry::Line(Segment::new(pt(0.0, 0.0), pt(1.0, 0.0))),
            tx.default_layer(),
        )?;
        tx.add_entity(
            Geometry::Line(Segment::new(pt(0.0, 1.0), pt(1.0, 1.0))),
            hidden,
        )?;
        Ok(())
    })
    .unwrap();

    let scene = SceneSnapshot::from_document(&doc);
    assert_eq!(scene.revision(), doc.revision());
    assert_eq!(scene.len(), 1);
    assert_eq!(
        scene.entities()[0].geometry(),
        &Geometry::Line(Segment::new(pt(0.0, 0.0), pt(1.0, 0.0)))
    );

    // 快照可在文档继续变化后保持旧内容（只读副本）
    doc.transact(|tx| {
        tx.add_entity(
            Geometry::Line(Segment::new(pt(2.0, 2.0), pt(3.0, 3.0))),
            tx.default_layer(),
        )
    })
    .unwrap();
    assert_eq!(scene.len(), 1);

    // 新快照获得新 id
    let next = SceneSnapshot::from_document(&doc);
    assert_ne!(scene.id(), next.id());
    assert_eq!(next.len(), 2);

    let empty = SceneSnapshot::from_document(&Document::new());
    assert!(empty.is_empty());
}

#[test]
fn tiered_grid_splits_minor_and_major() {
    let canvas = [800.0, 600.0];
    let center = pt(0.0, 0.0);
    let combined = grid_segments(center, canvas, 2.0, TARGET_GRID_SPACING_PX);
    let (minor, major) = grid_segments_tiered(center, canvas, 2.0, TARGET_GRID_SPACING_PX);
    assert!(!minor.is_empty());
    assert!(!major.is_empty());
    assert_eq!(minor.len() + major.len(), combined.len());
    // 世界坐标 0 轴（x = 0 竖线、y = 0 横线）必须属于主网格
    assert!(major.iter().any(|s| s.start.x == 0.0 && s.end.x == 0.0));
    assert!(major.iter().any(|s| s.start.y == 0.0 && s.end.y == 0.0));
    // 主网格相邻竖线间距 = MAJOR_GRID_EVERY 倍的细网格间距
    let step = nice_grid_step(TARGET_GRID_SPACING_PX, 2.0);
    let mut xs: Vec<f64> = major
        .iter()
        .filter(|s| (s.start.x - s.end.x).abs() < 1e-12)
        .map(|s| s.start.x)
        .collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    for pair in xs.windows(2) {
        assert!((pair[1] - pair[0] - MAJOR_GRID_EVERY as f64 * step).abs() < 1e-6);
    }
}
