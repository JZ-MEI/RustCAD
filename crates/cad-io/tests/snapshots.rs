//! insta 快照测试：容器内 `manifest.json` 文本与解码后的几何载荷结构。
//! UUID 为运行时生成的 v7 随机值，快照中用过滤器替换为 `<uuid>`。

use cad_core::{
    Arc, Circle, Color, Document, EntityStyle, Geometry, LineType, Polyline, Segment, pt,
};
use cad_io::{GEOMETRY_ENTRY, GeometryPayload, MANIFEST_ENTRY, save_to_bytes};
use insta::with_settings;
use std::io::{Cursor, Read};
use zip::ZipArchive;

const UUID_RE: &str = r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";

fn snapshot_doc() -> Document {
    let mut doc = Document::new();
    doc.transact(|tx| {
        let walls = tx.add_layer("Walls", Color::rgb(200, 100, 50))?;
        let hidden = tx.add_layer("Hidden", Color::rgb(1, 2, 3))?;
        tx.set_layer_linetype(walls, LineType::DashDot)?;
        tx.set_layer_lineweight(walls, 1.0)?;
        let line_id = tx.add_entity(
            Geometry::Line(Segment::new(pt(0.0, 0.0), pt(10.0, 0.0))),
            tx.default_layer(),
        )?;
        tx.set_entity_style(
            line_id,
            EntityStyle {
                color: Some(Color::rgb(30, 200, 220)),
                linetype: Some(LineType::Dashed),
                lineweight: Some(1.4),
                transparency: None,
            },
        )?;
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(5.0, 5.0), 2.5).unwrap()),
            walls,
        )?;
        tx.add_entity(
            Geometry::Arc(Arc::new(pt(-3.0, 2.0), 4.0, 0.25, -1.5).unwrap()),
            walls,
        )?;
        tx.add_entity(
            Geometry::Polyline(Polyline::new(
                vec![pt(0.0, 0.0), pt(1.0, 1.0), pt(2.0, 0.0)],
                true,
            )),
            hidden,
        )?;
        tx.set_layer_visible(hidden, false)?;
        tx.set_layer_locked(walls, true)?;
        Ok(())
    })
    .unwrap();
    doc
}

fn read_entry(archive_bytes: &[u8], name: &str) -> Vec<u8> {
    let mut archive = ZipArchive::new(Cursor::new(archive_bytes)).unwrap();
    let mut entry = archive.by_name(name).unwrap();
    let mut buffer = Vec::new();
    entry.read_to_end(&mut buffer).unwrap();
    buffer
}

#[test]
fn manifest_json_snapshot() {
    let bytes = save_to_bytes(&snapshot_doc()).unwrap();
    let manifest = String::from_utf8(read_entry(&bytes, MANIFEST_ENTRY)).unwrap();
    with_settings!({filters => vec![(UUID_RE, "<uuid>")]}, {
        insta::assert_snapshot!("manifest_json", manifest);
    });
}

#[test]
fn geometry_payload_snapshot() {
    let bytes = save_to_bytes(&snapshot_doc()).unwrap();
    let payload = read_entry(&bytes, GEOMETRY_ENTRY);
    let payload: GeometryPayload = postcard::from_bytes(&payload).unwrap();
    let rendered = format!(
        "entities:\n{:#?}\nblocks:\n{:#?}\n",
        payload.entities, payload.blocks
    );
    with_settings!({filters => vec![(UUID_RE, "<uuid>")]}, {
        insta::assert_snapshot!("geometry_payload", rendered);
    });
}
