//! 应用图标：程序化生成带抗锯齿的 RGBA 图标，用于任务栏与窗口标题栏。
//!
//! 图形为深色圆角底板上的几何化字母「R」，右下斜笔画使用强调蓝色，
//! 右上角橙色圆点象征 CAD 中的捕捉点。

use eframe::egui::IconData;

const SIZE: u32 = 128;

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// 圆角矩形有符号距离（内部为负）。
fn rounded_rect_sdf(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let dx = (px - cx).abs() - (hx - r);
    let dy = (py - cy).abs() - (hy - r);
    let ax = dx.max(0.0);
    let ay = dy.max(0.0);
    ax.hypot(ay) + dx.max(dy).min(0.0) - r
}

/// 点到线段的距离。
fn seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 1e-9 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    (px - (ax + dx * t)).hypot(py - (ay + dy * t))
}

/// 胶囊描边的覆盖率（带 1px 抗锯齿）。
fn stroke_alpha(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, half: f32) -> f32 {
    (half + 0.5 - seg_dist(px, py, ax, ay, bx, by)).clamp(0.0, 1.0)
}

fn polyline_alpha(px: f32, py: f32, points: &[(f32, f32)], half: f32) -> f32 {
    let mut cov = 0.0_f32;
    for pair in points.windows(2) {
        let a = pair[0];
        let b = pair[1];
        cov = cov.max(stroke_alpha(px, py, a.0, a.1, b.0, b.1, half));
    }
    cov
}

/// 生成 128×128 应用图标（直通 alpha 的 RGBA，符合 egui `IconData` 要求）。
pub(crate) fn app_icon() -> IconData {
    const BOWL: [(f32, f32); 8] = [
        (40.0, 34.0),
        (68.0, 34.0),
        (79.0, 38.5),
        (84.0, 48.0),
        (84.0, 56.0),
        (79.0, 65.5),
        (68.0, 70.0),
        (40.0, 70.0),
    ];
    const STEM: [(f32, f32); 2] = [(40.0, 34.0), (40.0, 94.0)];
    const LEG: [(f32, f32); 2] = [(58.0, 70.0), (94.0, 97.0)];

    let mut rgba = vec![0_u8; (SIZE * SIZE * 4) as usize];
    let bg_top = [44.0, 55.0, 70.0];
    let bg_bottom = [21.0, 26.0, 33.0];
    let border_color = [63.0, 95.0, 128.0];
    let white = [232.0, 239.0, 247.0];
    let blue = [111.0, 159.0, 212.0];
    let amber = [224.0, 164.0, 74.0];

    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            // 圆角底板
            let sd = rounded_rect_sdf(px, py, 64.0, 64.0, 56.0, 56.0, 24.0);
            let base_alpha = (0.5 - sd).clamp(0.0, 1.0);
            if base_alpha <= 0.0 {
                continue;
            }

            let ty = ((y as f32) / (SIZE - 1) as f32).clamp(0.0, 1.0);
            let mut bg = mix(bg_top, bg_bottom, ty);
            // 靠近边缘的细微描边
            let edge_t = ((sd + 2.5) / 2.5).clamp(0.0, 1.0);
            bg = mix(bg, border_color, edge_t * 0.85);
            // 顶部高光，提升小尺寸下的立体感
            let highlight = (1.0 - (py - 10.0).abs() / 70.0).clamp(0.0, 1.0) * 0.08;
            bg = mix(bg, [255.0, 255.0, 255.0], highlight);

            // 字母 R 的白色笔画
            let mut white_cov = polyline_alpha(px, py, &STEM, 5.5);
            white_cov = white_cov.max(polyline_alpha(px, py, &BOWL, 5.5));
            // 蓝色斜腿
            let blue_cov = polyline_alpha(px, py, &LEG, 5.5);
            // 右上角橙色捕捉点
            let dot_dist = (px - 94.0).hypot(py - 32.0);
            let amber_cov = (6.5 + 0.5 - dot_dist).clamp(0.0, 1.0);

            let mut color = mix(bg, white, white_cov);
            color = mix(color, blue, blue_cov);
            color = mix(color, amber, amber_cov);

            // 合成到透明画布（直通 alpha 输出）
            let idx = ((y * SIZE + x) * 4) as usize;
            let straight = |c: f32| (c.clamp(0.0, 255.0)).round() as u8;
            rgba[idx] = straight(color[0]);
            rgba[idx + 1] = straight(color[1]);
            rgba[idx + 2] = straight(color[2]);
            rgba[idx + 3] = (base_alpha * 255.0).round() as u8;
        }
    }

    IconData {
        rgba,
        width: SIZE,
        height: SIZE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_expected_size_and_transparent_corners() {
        let icon = app_icon();
        assert_eq!(icon.width, 128);
        assert_eq!(icon.height, 128);
        assert_eq!(icon.rgba.len(), 128 * 128 * 4);
        // 四角在圆角底板之外，应保持透明
        assert_eq!(icon.rgba[3], 0);
        let last = (128 * 128 * 4) - 1;
        assert_eq!(icon.rgba[last], 0);
        // 中心区域应不透明
        let center = ((64 * 128 + 64) * 4) as usize;
        assert_eq!(icon.rgba[center + 3], 255);
    }
}
