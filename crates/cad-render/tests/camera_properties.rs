//! 相机数学属性测试：坐标往返、缩放锚点不变、平移、适配与可视范围。

use cad_core::{Aabb, Point2, pt};
use cad_render::Camera2d;
use proptest::prelude::*;

fn coord() -> impl Strategy<Value = f64> {
    -1.0e9f64..1.0e9
}

fn point() -> impl Strategy<Value = Point2> {
    (coord(), coord()).prop_map(|(x, y)| pt(x, y))
}

fn zoom() -> impl Strategy<Value = f64> {
    1e-3f64..1e6
}

fn canvas() -> impl Strategy<Value = [f64; 2]> {
    (100.0f64..4000.0, 100.0f64..4000.0).prop_map(|(w, h)| [w, h])
}

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol * (1.0 + a.abs().max(b.abs()))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn world_screen_roundtrip(center in point(), z in zoom(), size in canvas(), p in point()) {
        let camera = Camera2d::new(center, z);
        let screen = camera.world_to_screen(p, size);
        let back = camera.screen_to_world(screen, size);
        let tol = 1e-9 * (1.0 + center.x.abs().max(center.y.abs()));
        prop_assert!(close(back.x, p.x, tol));
        prop_assert!(close(back.y, p.y, tol));
    }

    #[test]
    fn zoom_at_screen_keeps_anchor_world_fixed(
        center in point(),
        z in zoom(),
        size in canvas(),
        anchor in (0.0f64..4000.0, 0.0f64..4000.0),
        factor in 0.1f64..10.0,
    ) {
        let mut camera = Camera2d::new(center, z);
        let anchor = [anchor.0, anchor.1];
        let before = camera.screen_to_world(anchor, size);
        camera.zoom_at_screen(factor, anchor, size);
        let after = camera.screen_to_world(anchor, size);
        let tol = 1e-9 * (1.0 + before.x.abs().max(before.y.abs())) / camera.zoom.min(1.0);
        prop_assert!(close(before.x, after.x, tol));
        prop_assert!(close(before.y, after.y, tol));
        prop_assert!(camera.zoom >= Camera2d::MIN_ZOOM && camera.zoom <= Camera2d::MAX_ZOOM);
    }

    #[test]
    fn pan_moves_content_by_screen_delta(
        center in point(),
        z in zoom(),
        size in canvas(),
        p in point(),
        delta in (-500.0f64..500.0, -500.0f64..500.0),
    ) {
        let mut camera = Camera2d::new(center, z);
        let before = camera.world_to_screen(p, size);
        camera.pan_by_screen([delta.0, delta.1]);
        let after = camera.world_to_screen(p, size);
        let tol = 1e-6 * (1.0 + before[0].abs().max(before[1].abs()));
        prop_assert!(close(after[0] - before[0], delta.0, tol));
        prop_assert!(close(after[1] - before[1], delta.1, tol));
    }

    #[test]
    fn fit_bounds_puts_box_inside_canvas(
        min_x in -1.0e6f64..1.0e6,
        min_y in -1.0e6f64..1.0e6,
        w in 0.0f64..1.0e5,
        h in 0.0f64..1.0e5,
        size in canvas(),
    ) {
        let bounds = Aabb::new(pt(min_x, min_y), pt(min_x + w, min_y + h)).unwrap();
        let mut camera = Camera2d::default();
        camera.fit_bounds(&bounds, size);
        for corner in [bounds.min, bounds.max, pt(bounds.min.x, bounds.max.y), pt(bounds.max.x, bounds.min.y)] {
            let s = camera.world_to_screen(corner, size);
            prop_assert!(s[0] >= -1e-6 && s[0] <= size[0] + 1e-6, "x={} out of canvas {}", s[0], size[0]);
            prop_assert!(s[1] >= -1e-6 && s[1] <= size[1] + 1e-6, "y={} out of canvas {}", s[1], size[1]);
        }
    }

    #[test]
    fn visible_rect_matches_screen_corners(center in point(), z in zoom(), size in canvas()) {
        let camera = Camera2d::new(center, z);
        let rect = camera.visible_world_rect(size);
        prop_assert!(rect.width() > 0.0 && rect.height() > 0.0);
        let cx = size[0] * 0.5 / camera.zoom;
        let cy = size[1] * 0.5 / camera.zoom;
        let tol = 1e-9 * (1.0 + center.x.abs().max(center.y.abs()));
        prop_assert!(close(rect.min.x, center.x - cx, tol));
        prop_assert!(close(rect.max.x, center.x + cx, tol));
        prop_assert!(close(rect.min.y, center.y - cy, tol));
        prop_assert!(close(rect.max.y, center.y + cy, tol));
        // 屏幕四角的世界坐标都落在可视矩形内（含边界容差）
        let padded = rect.expanded(1e-9 * (1.0 + cx.max(cy)));
        for screen in [[0.0, 0.0], [size[0], 0.0], [0.0, size[1]], [size[0], size[1]]] {
            prop_assert!(padded.contains_point(camera.screen_to_world(screen, size)));
        }
    }
}
