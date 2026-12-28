use serde::{Deserialize, Serialize};
use slotmap::new_key_type;
use uuid::Uuid;

new_key_type! {
    /// 图层运行时句柄（slotmap 泛型键），在 undo/redo 中保持稳定。
    pub struct LayerId;
}

/// RGB 颜色（各分量 0–255）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const BLACK: Self = Self::rgb(0, 0, 0);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn to_rgb_array(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }

    pub const fn from_rgb_array(rgb: [u8; 3]) -> Self {
        Self {
            r: rgb[0],
            g: rgb[1],
            b: rgb[2],
        }
    }
}

impl Default for Color {
    fn default() -> Self {
        Self::WHITE
    }
}

/// 线型（线型图案在渲染层按屏幕像素长度定义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LineType {
    /// 连续实线。
    #[default]
    Continuous,
    /// 虚线。
    Dashed,
    /// 点划线。
    DashDot,
    /// 点线。
    Dotted,
}

impl LineType {
    /// 全部线型（用于 UI 下拉列表）。
    pub const ALL: [Self; 4] = [Self::Continuous, Self::Dashed, Self::DashDot, Self::Dotted];
}

/// 默认线宽（毫米）。
pub const DEFAULT_LINE_WEIGHT: f32 = 0.5;
/// 线宽上限（毫米）。
pub const MAX_LINE_WEIGHT: f32 = 10.0;
/// 常用线宽预设（毫米）。
pub const LINE_WEIGHT_PRESETS: [f32; 8] = [0.13, 0.25, 0.35, 0.5, 0.7, 1.0, 1.4, 2.0];

/// 线宽是否合法：有限且位于 `[0, MAX_LINE_WEIGHT]`（单位毫米）。
pub fn is_valid_lineweight(lineweight: f32) -> bool {
    lineweight.is_finite() && (0.0..=MAX_LINE_WEIGHT).contains(&lineweight)
}

/// 透明度是否合法：有限且位于 `[0, 1]`（0 = 不透明，1 = 完全透明）。
pub fn is_valid_transparency(transparency: f32) -> bool {
    transparency.is_finite() && (0.0..=1.0).contains(&transparency)
}

/// 图层。
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub(crate) persistent_id: Uuid,
    pub(crate) name: String,
    pub(crate) color: Color,
    pub(crate) linetype: LineType,
    pub(crate) lineweight: f32,
    /// 图层透明度：0 = 不透明，1 = 完全透明。
    pub(crate) transparency: f32,
    pub(crate) visible: bool,
    pub(crate) locked: bool,
}

impl Layer {
    pub(crate) fn new(name: String, color: Color) -> Self {
        Self {
            persistent_id: Uuid::now_v7(),
            name,
            color,
            linetype: LineType::Continuous,
            lineweight: DEFAULT_LINE_WEIGHT,
            transparency: 0.0,
            visible: true,
            locked: false,
        }
    }

    /// 持久化 ID（UUID v7）。
    pub fn persistent_id(&self) -> Uuid {
        self.persistent_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn color(&self) -> Color {
        self.color
    }

    /// 图层默认线型（实体线型为“随层”时生效）。
    pub fn linetype(&self) -> LineType {
        self.linetype
    }

    /// 图层默认线宽（毫米，实体线宽为“随层”时生效）。
    pub fn lineweight(&self) -> f32 {
        self.lineweight
    }

    /// 图层默认透明度（0 = 不透明，1 = 完全透明；实体透明度为“随层”时生效）。
    pub fn transparency(&self) -> f32 {
        self.transparency
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// 锁定图层上的实体不可被事务增删改；默认图层 "0" 可锁但不可删。
    pub fn is_locked(&self) -> bool {
        self.locked
    }
}
