//! 稳健几何谓词（基于 `robust` crate 的 Shewchuk 自适应精确算法）。

use super::Point2;
use robust::Coord;

fn coord(p: Point2) -> Coord<f64> {
    Coord { x: p.x, y: p.y }
}

/// 自适应精确方向谓词。
///
/// 返回值：`> 0` 表示 `a → b → c` 逆时针（`c` 在有向直线 `ab` 左侧），
/// `< 0` 表示顺时针，`== 0` 表示严格共线。符号永远精确，不受浮点舍入影响。
pub fn orient2d(a: Point2, b: Point2, c: Point2) -> f64 {
    robust::orient2d(coord(a), coord(b), coord(c))
}

/// 自适应精确内圆谓词。
///
/// 当 `a`、`b`、`c` 逆时针时：`d` 在三角形外接圆内返回正值，圆外返回负值，
/// 四点严格共圆返回 `0`。若 `a`、`b`、`c` 顺时针则符号相反。
pub fn incircle(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    robust::incircle(coord(a), coord(b), coord(c), coord(d))
}
