use super::{Aabb, Point2, Vector2, pt};
use serde::{Deserialize, Serialize};

/// 相似变换分解结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Similarity {
    /// 统一缩放因子（> 0）。
    pub scale: f64,
    /// 是否包含镜像（线性部分行列式 < 0）。
    pub reflected: bool,
}

/// 二维仿射变换（f64）。
///
/// 矩阵形式：
/// ```text
/// [ m11 m12 tx ]
/// [ m21 m22 ty ]
/// [  0   0   1 ]
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform2 {
    m11: f64,
    m12: f64,
    m21: f64,
    m22: f64,
    tx: f64,
    ty: f64,
}

impl Default for Transform2 {
    fn default() -> Self {
        Self::identity()
    }
}

impl Transform2 {
    /// 单位变换。
    pub const fn identity() -> Self {
        Self {
            m11: 1.0,
            m12: 0.0,
            m21: 0.0,
            m22: 1.0,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// 平移 `offset`。
    pub fn translation(offset: Vector2) -> Self {
        Self {
            m11: 1.0,
            m12: 0.0,
            m21: 0.0,
            m22: 1.0,
            tx: offset.x,
            ty: offset.y,
        }
    }

    /// 绕原点逆时针旋转 `angle`（弧度）。
    pub fn rotation(angle: f64) -> Self {
        let (s, c) = angle.sin_cos();
        Self {
            m11: c,
            m12: -s,
            m21: s,
            m22: c,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// 绕 `center` 逆时针旋转 `angle`（弧度）。
    pub fn rotation_about(center: Point2, angle: f64) -> Self {
        Self::translation(-center.coords)
            .then(&Self::rotation(angle))
            .then(&Self::translation(center.coords))
    }

    /// 缩放 `(sx, sy)`。
    pub const fn scaling(sx: f64, sy: f64) -> Self {
        Self {
            m11: sx,
            m12: 0.0,
            m21: 0.0,
            m22: sy,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// 统一缩放 `scale`。
    pub const fn uniform_scaling(scale: f64) -> Self {
        Self::scaling(scale, scale)
    }

    /// 以 `center` 为中心缩放 `(sx, sy)`。
    pub fn scaling_about(center: Point2, sx: f64, sy: f64) -> Self {
        Self::translation(-center.coords)
            .then(&Self::scaling(sx, sy))
            .then(&Self::translation(center.coords))
    }

    /// 关于 x 轴镜像：`(x, y) → (x, -y)`。
    pub const fn mirror_x() -> Self {
        Self::scaling(1.0, -1.0)
    }

    /// 关于 y 轴镜像：`(x, y) → (-x, y)`。
    pub const fn mirror_y() -> Self {
        Self::scaling(-1.0, 1.0)
    }

    /// 组合：先应用 `self`，再应用 `next`。
    pub fn then(&self, next: &Self) -> Self {
        Self {
            m11: next.m11 * self.m11 + next.m12 * self.m21,
            m12: next.m11 * self.m12 + next.m12 * self.m22,
            m21: next.m21 * self.m11 + next.m22 * self.m21,
            m22: next.m21 * self.m12 + next.m22 * self.m22,
            tx: next.m11 * self.tx + next.m12 * self.ty + next.tx,
            ty: next.m21 * self.tx + next.m22 * self.ty + next.ty,
        }
    }

    /// 变换点。
    pub fn transform_point(&self, p: Point2) -> Point2 {
        Point2::new(
            self.m11 * p.x + self.m12 * p.y + self.tx,
            self.m21 * p.x + self.m22 * p.y + self.ty,
        )
    }

    /// 变换向量（忽略平移）。
    pub fn transform_vector(&self, v: Vector2) -> Vector2 {
        Vector2::new(
            self.m11 * v.x + self.m12 * v.y,
            self.m21 * v.x + self.m22 * v.y,
        )
    }

    /// 变换包围盒：变换四个角点后重新求包围盒。
    pub fn transform_aabb(&self, b: &Aabb) -> Aabb {
        let corners = [
            pt(b.min.x, b.min.y),
            pt(b.max.x, b.min.y),
            pt(b.max.x, b.max.y),
            pt(b.min.x, b.max.y),
        ]
        .map(|c| self.transform_point(c));
        Aabb::from_points(corners).expect("four corners are never empty")
    }

    /// 线性部分的行列式：正为保向，负为反向（镜像），0 为退化。
    pub fn determinant(&self) -> f64 {
        self.m11 * self.m22 - self.m12 * self.m21
    }

    /// 求逆；退化（行列式为 0、非有限或含 NaN）返回 `None`。
    pub fn try_inverse(&self) -> Option<Self> {
        let det = self.determinant();
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let inv_det = 1.0 / det;
        // 线性部分逆矩阵：1/det * [ m22 -m12; -m21 m11 ]
        let a = self.m22 * inv_det;
        let b = -self.m12 * inv_det;
        let c = -self.m21 * inv_det;
        let d = self.m11 * inv_det;
        Some(Self {
            m11: a,
            m12: b,
            m21: c,
            m22: d,
            tx: -(a * self.tx + b * self.ty),
            ty: -(c * self.tx + d * self.ty),
        })
    }

    /// 若为相似变换（平移 + 旋转/镜像 + 统一缩放），返回其分解；否则返回 `None`。
    ///
    /// 判定在线性部分两列等长且正交的容差（相对 `1e-9`）内成立。
    pub fn similarity(&self) -> Option<Similarity> {
        let finite = [self.m11, self.m12, self.m21, self.m22, self.tx, self.ty]
            .iter()
            .all(|v| v.is_finite());
        if !finite {
            return None;
        }
        let len1_sq = self.m11 * self.m11 + self.m21 * self.m21;
        let len2_sq = self.m12 * self.m12 + self.m22 * self.m22;
        let det = self.determinant();
        let area = det.abs();
        if area == 0.0 || !area.is_finite() {
            return None;
        }
        let dot_cols = self.m11 * self.m12 + self.m21 * self.m22;
        let tol = 1e-9 * area.max(len1_sq).max(len2_sq);
        if dot_cols.abs() > tol || (len1_sq - len2_sq).abs() > tol {
            return None;
        }
        Some(Similarity {
            scale: area.sqrt(),
            reflected: det < 0.0,
        })
    }

    /// 是否为相似变换（见 [`Transform2::similarity`]）。
    pub fn is_similarity(&self) -> bool {
        self.similarity().is_some()
    }
}
