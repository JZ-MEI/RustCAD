//! 生成一个演示用 `.rcad` 工程，供手动验证 GUI 与原生格式：
//! `cargo run -p cad-io --example demo_project -- demo.rcad`

use cad_core::{Arc, Circle, Color, Document, Geometry, Polyline, Segment, pt};
use cad_io::save_to_file;
use std::f64::consts::{FRAC_PI_2, PI};

fn line(x0: f64, y0: f64, x1: f64, y1: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x0, y0), pt(x1, y1)))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "demo.rcad".to_owned());

    let mut doc = Document::new();
    doc.transact(|tx| {
        let walls = tx.add_layer("Walls", Color::rgb(230, 90, 80))?;
        let furniture = tx.add_layer("Furniture", Color::rgb(90, 190, 230))?;
        let center = tx.add_layer("Centerlines", Color::rgb(240, 200, 70))?;
        let notes = tx.add_layer("Notes", Color::rgb(160, 160, 160))?;

        // 房间外框 400 × 300
        tx.add_entity(
            Geometry::Polyline(Polyline::new(
                vec![
                    pt(-200.0, -150.0),
                    pt(200.0, -150.0),
                    pt(200.0, 150.0),
                    pt(-200.0, 150.0),
                ],
                true,
            )),
            walls,
        )?;
        // 隔墙与门洞
        tx.add_entity(line(-40.0, -150.0, -40.0, -30.0), walls)?;
        tx.add_entity(line(-40.0, 30.0, -40.0, 150.0), walls)?;
        // 门扇开启弧（0.3 起支持圆弧数据）
        tx.add_entity(
            Geometry::Arc(Arc::new(pt(-40.0, -30.0), 60.0, PI, FRAC_PI_2).unwrap()),
            walls,
        )?;
        // 家具：圆桌 + 两把椅子
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(90.0, 20.0), 45.0).unwrap()),
            furniture,
        )?;
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(10.0, 20.0), 16.0).unwrap()),
            furniture,
        )?;
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(170.0, 20.0), 16.0).unwrap()),
            furniture,
        )?;
        // 中心线
        tx.add_entity(line(-220.0, 0.0, 220.0, 0.0), center)?;
        tx.add_entity(line(0.0, -170.0, 0.0, 170.0), center)?;
        // 隐藏图层上的说明（不应显示）
        tx.add_entity(line(-180.0, 130.0, 180.0, 130.0), notes)?;
        tx.set_layer_visible(notes, false)?;
        Ok(())
    })?;

    save_to_file(&doc, &path)?;
    println!(
        "已生成 {path}：{} 个实体，{} 个图层",
        doc.entity_count(),
        doc.layer_count()
    );
    Ok(())
}
