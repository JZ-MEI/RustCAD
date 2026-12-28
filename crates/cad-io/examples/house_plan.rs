//! 生成一份演示用的住宅平面图 `.rcad` 工程文件：
//! `cargo run -p cad-io --example house_plan -- <输出路径>`
//!
//! 单位毫米：外墙 12000 × 9000，墙厚 240；内隔墙厚 120。
//! 房间：客厅（左）、卧室（右上）、厨房（右下）。

use cad_core::{
    Arc, Circle, Color, Document, DocumentError, Geometry, LayerId, Polyline, Segment, Transaction,
    pt,
};
use cad_io::save_to_file;
use std::f64::consts::{FRAC_PI_2, PI};

fn line(
    tx: &mut Transaction<'_>,
    layer: LayerId,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Result<(), DocumentError> {
    tx.add_entity(Geometry::Line(Segment::new(pt(x0, y0), pt(x1, y1))), layer)?;
    Ok(())
}

fn poly(
    tx: &mut Transaction<'_>,
    layer: LayerId,
    pts: &[(f64, f64)],
    closed: bool,
) -> Result<(), DocumentError> {
    let points = pts.iter().map(|&(x, y)| pt(x, y)).collect();
    tx.add_entity(Geometry::Polyline(Polyline::new(points, closed)), layer)?;
    Ok(())
}

fn rect(
    tx: &mut Transaction<'_>,
    layer: LayerId,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Result<(), DocumentError> {
    poly(tx, layer, &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)], true)
}

fn arc(
    tx: &mut Transaction<'_>,
    layer: LayerId,
    cx: f64,
    cy: f64,
    radius: f64,
    start: f64,
    sweep: f64,
) -> Result<(), DocumentError> {
    tx.add_entity(
        Geometry::Arc(Arc::new(pt(cx, cy), radius, start, sweep).expect("valid arc")),
        layer,
    )?;
    Ok(())
}

fn circle(
    tx: &mut Transaction<'_>,
    layer: LayerId,
    cx: f64,
    cy: f64,
    radius: f64,
) -> Result<(), DocumentError> {
    tx.add_entity(
        Geometry::Circle(Circle::new(pt(cx, cy), radius).expect("valid circle")),
        layer,
    )?;
    Ok(())
}

fn build() -> Result<Document, DocumentError> {
    let mut doc = Document::new();
    doc.transact(|tx| {
        let walls = tx.add_layer("Walls", Color::rgb(235, 110, 90))?;
        let openings = tx.add_layer("DoorsWindows", Color::rgb(90, 200, 230))?;
        let furniture = tx.add_layer("Furniture", Color::rgb(240, 200, 90))?;
        let hidden = tx.add_layer("HiddenNotes", Color::rgb(120, 120, 120))?;

        // ================= 外墙 =================
        // ---- 下墙（y 0..240），入户门洞 x 3000..4200，厨房窗 x 8600..10400 ----
        line(tx, walls, 0.0, 0.0, 3000.0, 0.0)?;
        line(tx, walls, 4200.0, 0.0, 8600.0, 0.0)?;
        line(tx, walls, 10400.0, 0.0, 12000.0, 0.0)?;
        line(tx, walls, 240.0, 240.0, 3000.0, 240.0)?;
        line(tx, walls, 4200.0, 240.0, 8600.0, 240.0)?;
        line(tx, walls, 10400.0, 240.0, 11760.0, 240.0)?;
        // 门洞侧壁
        line(tx, walls, 3000.0, 0.0, 3000.0, 240.0)?;
        line(tx, walls, 4200.0, 0.0, 4200.0, 240.0)?;
        // 厨房窗：侧壁 + 玻璃线
        line(tx, walls, 8600.0, 0.0, 8600.0, 240.0)?;
        line(tx, walls, 10400.0, 0.0, 10400.0, 240.0)?;
        line(tx, openings, 8600.0, 120.0, 10400.0, 120.0)?;

        // ---- 上墙（y 8760..9000），客厅窗 x 1200..3200，卧室窗 x 8600..10200 ----
        line(tx, walls, 0.0, 9000.0, 1200.0, 9000.0)?;
        line(tx, walls, 3200.0, 9000.0, 8600.0, 9000.0)?;
        line(tx, walls, 10200.0, 9000.0, 12000.0, 9000.0)?;
        line(tx, walls, 240.0, 8760.0, 1200.0, 8760.0)?;
        line(tx, walls, 3200.0, 8760.0, 8600.0, 8760.0)?;
        line(tx, walls, 10200.0, 8760.0, 11760.0, 8760.0)?;
        line(tx, walls, 1200.0, 8760.0, 1200.0, 9000.0)?;
        line(tx, walls, 3200.0, 8760.0, 3200.0, 9000.0)?;
        line(tx, openings, 1200.0, 8880.0, 3200.0, 8880.0)?;
        line(tx, walls, 8600.0, 8760.0, 8600.0, 9000.0)?;
        line(tx, walls, 10200.0, 8760.0, 10200.0, 9000.0)?;
        line(tx, openings, 8600.0, 8880.0, 10200.0, 8880.0)?;

        // ---- 左墙（x 0..240），客厅大窗 y 3000..5000 ----
        line(tx, walls, 0.0, 0.0, 0.0, 3000.0)?;
        line(tx, walls, 0.0, 5000.0, 0.0, 9000.0)?;
        line(tx, walls, 240.0, 240.0, 240.0, 3000.0)?;
        line(tx, walls, 240.0, 5000.0, 240.0, 8760.0)?;
        line(tx, walls, 0.0, 3000.0, 240.0, 3000.0)?;
        line(tx, walls, 0.0, 5000.0, 240.0, 5000.0)?;
        line(tx, openings, 120.0, 3000.0, 120.0, 5000.0)?;

        // ---- 右墙（x 11760..12000），卧室窗 y 5800..7400 ----
        line(tx, walls, 12000.0, 0.0, 12000.0, 5800.0)?;
        line(tx, walls, 12000.0, 7400.0, 12000.0, 9000.0)?;
        line(tx, walls, 11760.0, 240.0, 11760.0, 5800.0)?;
        line(tx, walls, 11760.0, 7400.0, 11760.0, 8760.0)?;
        line(tx, walls, 11760.0, 5800.0, 12000.0, 5800.0)?;
        line(tx, walls, 11760.0, 7400.0, 12000.0, 7400.0)?;
        line(tx, openings, 11880.0, 5800.0, 11880.0, 7400.0)?;

        // ================= 内隔墙 =================
        // 竖向隔墙 x 7140..7260：厨房门洞 y 1500..2400，卧室门洞 y 6300..7200
        for x in [7140.0, 7260.0] {
            line(tx, walls, x, 240.0, x, 1500.0)?;
            line(tx, walls, x, 2400.0, x, 6300.0)?;
            line(tx, walls, x, 7200.0, x, 8760.0)?;
        }
        for y in [1500.0, 2400.0, 6300.0, 7200.0] {
            line(tx, walls, 7140.0, y, 7260.0, y)?;
        }
        // 横向隔墙 y 4740..4860：厨房与卧室之间
        line(tx, walls, 7260.0, 4740.0, 11760.0, 4740.0)?;
        line(tx, walls, 7260.0, 4860.0, 11760.0, 4860.0)?;

        // ================= 门（门扇 + 开启弧）=================
        // 入户门：洞宽 1200，铰链在 (4200, 240)，向客厅内开
        line(tx, openings, 4200.0, 240.0, 4200.0, 1440.0)?;
        arc(tx, openings, 4200.0, 240.0, 1200.0, PI, -FRAC_PI_2)?;
        // 卧室门：洞宽 900，铰链在 (7260, 7200)，向卧室内开
        line(tx, openings, 7260.0, 7200.0, 8160.0, 7200.0)?;
        arc(tx, openings, 7260.0, 7200.0, 900.0, -FRAC_PI_2, FRAC_PI_2)?;
        // 厨房门：洞宽 900，铰链在 (7260, 2400)，向厨房内开
        line(tx, openings, 7260.0, 2400.0, 8160.0, 2400.0)?;
        arc(tx, openings, 7260.0, 2400.0, 900.0, -FRAC_PI_2, FRAC_PI_2)?;

        // ================= 客厅家具 =================
        // 沙发（靠下墙）+ 坐垫分隔
        rect(tx, furniture, 700.0, 700.0, 2900.0, 1500.0)?;
        line(tx, furniture, 700.0, 1050.0, 2900.0, 1050.0)?;
        line(tx, furniture, 1433.0, 700.0, 1433.0, 1050.0)?;
        line(tx, furniture, 2166.0, 700.0, 2166.0, 1050.0)?;
        // 茶几
        rect(tx, furniture, 1300.0, 2200.0, 2300.0, 2900.0)?;
        // 电视柜（靠上墙）
        rect(tx, furniture, 1800.0, 8250.0, 3400.0, 8580.0)?;
        // 圆形餐桌 + 四把椅子
        circle(tx, furniture, 4800.0, 3300.0, 650.0)?;
        for (cx, cy) in [
            (5850.0, 3300.0),
            (3750.0, 3300.0),
            (4800.0, 4350.0),
            (4800.0, 2250.0),
        ] {
            circle(tx, furniture, cx, cy, 220.0)?;
        }

        // ================= 卧室家具 =================
        // 双人床 + 枕头 + 被线
        rect(tx, furniture, 8600.0, 6300.0, 10800.0, 8350.0)?;
        line(tx, furniture, 8600.0, 7550.0, 10800.0, 7550.0)?;
        rect(tx, furniture, 8700.0, 7680.0, 9600.0, 8250.0)?;
        rect(tx, furniture, 9800.0, 7680.0, 10700.0, 8250.0)?;
        // 床头柜
        rect(tx, furniture, 8150.0, 7850.0, 8500.0, 8300.0)?;
        rect(tx, furniture, 10900.0, 7850.0, 11250.0, 8300.0)?;
        // 衣柜
        rect(tx, furniture, 7350.0, 5050.0, 8150.0, 6150.0)?;
        line(tx, furniture, 7750.0, 5050.0, 7750.0, 6150.0)?;

        // ================= 厨房家具 =================
        // L 型橱柜（沿右墙与下墙内侧）
        poly(
            tx,
            furniture,
            &[
                (7800.0, 240.0),
                (11760.0, 240.0),
                (11760.0, 3200.0),
                (11160.0, 3200.0),
                (11160.0, 840.0),
                (7800.0, 840.0),
            ],
            true,
        )?;
        // 水槽 + 下水口
        rect(tx, furniture, 9000.0, 400.0, 9900.0, 700.0)?;
        circle(tx, furniture, 9450.0, 550.0, 55.0)?;
        // 灶台两个灶眼
        circle(tx, furniture, 10550.0, 540.0, 130.0)?;
        circle(tx, furniture, 10920.0, 540.0, 130.0)?;
        // 冰箱
        rect(tx, furniture, 7500.0, 3600.0, 8150.0, 4500.0)?;
        line(tx, furniture, 7500.0, 4050.0, 8150.0, 4050.0)?;

        // ================= 隐藏图层（不应显示）=================
        line(tx, hidden, 0.0, 0.0, 12000.0, 9000.0)?;
        circle(tx, hidden, 6000.0, 4500.0, 300.0)?;
        tx.set_layer_visible(hidden, false)?;
        Ok(())
    })?;
    Ok(doc)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "house_plan.rcad".to_owned());
    let doc = build()?;
    save_to_file(&doc, &path)?;
    println!(
        "已生成 {path}：{} 个实体，{} 个图层",
        doc.entity_count(),
        doc.layer_count()
    );
    Ok(())
}
