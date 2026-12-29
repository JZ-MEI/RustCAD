//! 持久化快照边界：`Document::to_project` / `Document::from_project`。

use cad_core::{
    Arc, Circle, Color, DEFAULT_LINE_WEIGHT, Document, DocumentError, EntityData, EntityStyle,
    EntityStyleData, Geometry, LayerData, LineType, Polyline, ProjectData, Revision, Segment, pt,
};
use uuid::Uuid;

fn line(x1: f64, y1: f64, x2: f64, y2: f64) -> Geometry {
    Geometry::Line(Segment::new(pt(x1, y1), pt(x2, y2)))
}

fn sample_doc() -> Document {
    let mut doc = Document::new();
    doc.transact(|tx| {
        let walls = tx.add_layer("Walls", Color::rgb(200, 100, 50))?;
        let hidden = tx.add_layer("Hidden", Color::rgb(1, 2, 3))?;
        tx.add_entity(line(0.0, 0.0, 10.0, 0.0), tx.default_layer())?;
        tx.add_entity(
            Geometry::Circle(Circle::new(pt(5.0, 5.0), 2.5).unwrap()),
            walls,
        )?;
        tx.add_entity(
            Geometry::Arc(Arc::new(pt(-3.0, 2.0), 4.0, 0.25, 1.5).unwrap()),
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

#[test]
fn project_roundtrip_preserves_everything_and_keeps_uuids() {
    let mut doc = sample_doc();
    // 制造墓碑与撤销/重做历史：这些都不应进入快照
    let doomed = doc
        .transact(|tx| tx.add_entity(line(100.0, 100.0, 200.0, 200.0), tx.default_layer()))
        .unwrap();
    let doomed_uuid = doc.entity(doomed).unwrap().persistent_id();
    doc.transact(|tx| tx.remove_entity(doomed)).unwrap();
    doc.undo().unwrap();
    doc.redo().unwrap();
    doc.take_changes();

    let project = doc.to_project();
    assert_eq!(project.layers.len(), 3);
    assert_eq!(project.entities.len(), 4);
    // 墓碑实体不在快照中
    assert!(project.entities.iter().all(|e| e.id != doomed_uuid));

    let mut loaded = Document::from_project(project.clone()).unwrap();
    assert_eq!(loaded.to_project(), project);

    // 快照层：修订号归零、无撤销历史、无待处理通知、索引与实体一致
    assert_eq!(loaded.revision(), Revision::INITIAL);
    assert!(!loaded.can_undo());
    assert!(!loaded.can_redo());
    assert!(loaded.take_changes().is_empty());
    assert_eq!(loaded.entity_count(), 4);
    assert_eq!(loaded.layer_count(), 3);
    assert_eq!(loaded.spatial_index().revision(), Revision::INITIAL);
    assert_eq!(loaded.spatial_index().len(), 4);

    // UUID 保持不变，句柄可解析
    for layer in &project.layers {
        let handle = loaded.layer_by_uuid(layer.id).unwrap();
        let loaded_layer = loaded.layer(handle).unwrap();
        assert_eq!(loaded_layer.name(), layer.name);
        assert_eq!(loaded_layer.color(), layer.color);
        assert_eq!(loaded_layer.is_visible(), layer.visible);
        assert_eq!(loaded_layer.is_locked(), layer.locked);
    }
    let loaded_default = loaded.layer(loaded.default_layer()).unwrap();
    assert_eq!(loaded_default.persistent_id(), project.default_layer);

    for entity in &project.entities {
        let handle = loaded.entity_by_uuid(entity.id).unwrap();
        let loaded_entity = loaded.entity(handle).unwrap();
        assert_eq!(loaded_entity.geometry(), &entity.geometry);
        let layer_uuid = loaded.layer(loaded_entity.layer()).unwrap().persistent_id();
        assert_eq!(layer_uuid, entity.layer);
        let bb = loaded_entity.bounding_box().unwrap();
        assert!(
            loaded
                .spatial_index()
                .query_point(bb.center())
                .contains(&handle)
        );
    }

    // 加载后的文档可继续编辑
    let added = loaded
        .transact(|tx| tx.add_entity(line(7.0, 8.0, 9.0, 10.0), tx.default_layer()))
        .unwrap();
    assert_eq!(loaded.revision().value(), 1);
    assert!(loaded.entity(added).is_some());
    assert_eq!(loaded.entity_count(), 5);
    assert_eq!(loaded.spatial_index().len(), 5);
}

#[test]
fn handles_are_reassigned_but_uuids_stable() {
    let doc = sample_doc();
    let project = doc.to_project();
    let loaded = Document::from_project(project.clone()).unwrap();
    // 默认图层在新文档中仍是首个分配的句柄
    assert_eq!(
        loaded
            .layer(loaded.default_layer())
            .unwrap()
            .persistent_id(),
        project.default_layer
    );
    // 原文档的句柄不保证等于新文档句柄，但按 UUID 查找总能找到
    for entity in &project.entities {
        let new_handle = loaded.entity_by_uuid(entity.id).unwrap();
        assert_eq!(
            loaded.entity(new_handle).unwrap().persistent_id(),
            entity.id
        );
    }
}

#[test]
fn empty_document_roundtrips() {
    let doc = Document::new();
    let project = doc.to_project();
    assert_eq!(project.layers.len(), 1);
    assert!(project.entities.is_empty());
    let loaded = Document::from_project(project.clone()).unwrap();
    assert_eq!(loaded.to_project(), project);
    assert_eq!(loaded.entity_count(), 0);
    assert!(loaded.spatial_index().is_empty());
}

#[test]
fn from_project_rejects_invalid_data() {
    let base = sample_doc().to_project();

    // 没有图层
    let err = Document::from_project(ProjectData {
        default_layer: Uuid::nil(),
        layers: vec![],
        entities: vec![],
        entity_styles: vec![],
        blocks: vec![],
        units: Default::default(),
        named_views: vec![],
        layer_states: vec![],
        markups: vec![],
        text_styles: vec![],
        current_text_style: String::new(),
        leader_styles: vec![],
        current_leader_style: String::new(),
        table_styles: vec![],
        current_table_style: String::new(),
        layouts: vec![],
        current_layout: String::new(),
        sheets: vec![],
        sheet_set_title: String::new(),
        xrefs: vec![],
        constraints: vec![],
        parameters: vec![],
        block_definition_attributes: Vec::new(),
        block_ref_attributes: Vec::new(),
        dimension_associations: Vec::new(),
        dimension_styles: vec![cad_core::NamedDimensionStyle::standard()],
        current_dimension_style: "Standard".to_string(),
        pdf_underlay_pages: Vec::new(),
        hatch_patterns: Vec::new(),
    })
    .unwrap_err();
    assert_eq!(err, DocumentError::NoLayers);

    // 默认图层不在列表中
    let missing = Uuid::now_v7();
    let mut data = base.clone();
    data.default_layer = missing;
    assert_eq!(
        Document::from_project(data).unwrap_err(),
        DocumentError::MissingDefaultLayer(missing)
    );

    // 实体引用未知图层
    let mut data = base.clone();
    data.entities[0].layer = missing;
    assert_eq!(
        Document::from_project(data).unwrap_err(),
        DocumentError::UnknownLayer(missing)
    );

    // 重复的图层 ID（换一个不重名的名称，确保命中 ID 校验）
    let mut data = base.clone();
    let mut dup_layer = data.layers[0].clone();
    dup_layer.name = "Clone".to_string();
    let dup_layer_id = dup_layer.id;
    data.layers.push(dup_layer);
    assert_eq!(
        Document::from_project(data).unwrap_err(),
        DocumentError::DuplicatePersistentId(dup_layer_id)
    );

    // 重复的实体 ID
    let mut data = base.clone();
    let dup_entity = data.entities[0].clone();
    let dup_entity_id = dup_entity.id;
    data.entities.push(dup_entity);
    assert_eq!(
        Document::from_project(data).unwrap_err(),
        DocumentError::DuplicatePersistentId(dup_entity_id)
    );

    // 图层名为空 / 重复（不区分大小写）
    let mut data = base.clone();
    data.layers[1].name = "   ".to_string();
    assert_eq!(
        Document::from_project(data).unwrap_err(),
        DocumentError::EmptyLayerName
    );
    let mut data = base.clone();
    data.layers[2].name = data.layers[1].name.to_uppercase();
    let upper = data.layers[2].name.clone();
    assert_eq!(
        Document::from_project(data).unwrap_err(),
        DocumentError::DuplicateLayerName(upper)
    );

    // 非法几何：空多段线 / 非有限坐标
    let default = base.default_layer;
    let layer0 = base.layers[0].id;
    let bad_polyline = ProjectData {
        default_layer: default,
        layers: vec![LayerData {
            id: layer0,
            name: "0".into(),
            color: Color::WHITE,
            linetype: LineType::Continuous,
            lineweight: DEFAULT_LINE_WEIGHT,
            transparency: 0.0,
            visible: true,
            locked: false,
        }],
        entities: vec![EntityData {
            id: Uuid::now_v7(),
            layer: layer0,
            geometry: Geometry::Polyline(Polyline::new(vec![pt(0.0, 0.0)], false)),
        }],
        entity_styles: vec![],
        blocks: vec![],
        units: Default::default(),
        named_views: vec![],
        layer_states: vec![],
        markups: vec![],
        text_styles: vec![],
        current_text_style: String::new(),
        leader_styles: vec![],
        current_leader_style: String::new(),
        table_styles: vec![],
        current_table_style: String::new(),
        layouts: vec![],
        current_layout: String::new(),
        sheets: vec![],
        sheet_set_title: String::new(),
        xrefs: vec![],
        constraints: vec![],
        parameters: vec![],
        block_definition_attributes: Vec::new(),
        block_ref_attributes: Vec::new(),
        dimension_associations: Vec::new(),
        dimension_styles: vec![cad_core::NamedDimensionStyle::standard()],
        current_dimension_style: "Standard".to_string(),
        pdf_underlay_pages: Vec::new(),
        hatch_patterns: Vec::new(),
    };
    assert_eq!(
        Document::from_project(bad_polyline).unwrap_err(),
        DocumentError::PolylineTooShort
    );

    let bad_line = ProjectData {
        default_layer: default,
        layers: vec![LayerData {
            id: layer0,
            name: "0".into(),
            color: Color::WHITE,
            linetype: LineType::Continuous,
            lineweight: DEFAULT_LINE_WEIGHT,
            transparency: 0.0,
            visible: true,
            locked: false,
        }],
        entities: vec![EntityData {
            id: Uuid::now_v7(),
            layer: layer0,
            geometry: line(0.0, 0.0, f64::NAN, 1.0),
        }],
        entity_styles: vec![],
        blocks: vec![],
        units: Default::default(),
        named_views: vec![],
        layer_states: vec![],
        markups: vec![],
        text_styles: vec![],
        current_text_style: String::new(),
        leader_styles: vec![],
        current_leader_style: String::new(),
        table_styles: vec![],
        current_table_style: String::new(),
        layouts: vec![],
        current_layout: String::new(),
        sheets: vec![],
        sheet_set_title: String::new(),
        xrefs: vec![],
        constraints: vec![],
        parameters: vec![],
        block_definition_attributes: Vec::new(),
        block_ref_attributes: Vec::new(),
        dimension_associations: Vec::new(),
        dimension_styles: vec![cad_core::NamedDimensionStyle::standard()],
        current_dimension_style: "Standard".to_string(),
        pdf_underlay_pages: Vec::new(),
        hatch_patterns: Vec::new(),
    };
    assert_eq!(
        Document::from_project(bad_line).unwrap_err(),
        DocumentError::NonFiniteGeometry
    );
}

#[test]
fn layer_and_entity_styles_roundtrip_through_project() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let (a, b, c) = doc
        .transact(|tx| {
            let walls = tx.add_layer("Walls", Color::rgb(200, 50, 40))?;
            tx.set_layer_linetype(walls, LineType::DashDot)?;
            tx.set_layer_lineweight(walls, 1.0)?;
            let a = tx.add_entity(line(0.0, 0.0, 10.0, 0.0), default)?;
            let b = tx.add_entity(line(0.0, 5.0, 10.0, 5.0), walls)?;
            let c = tx.add_entity(line(0.0, 10.0, 10.0, 10.0), walls)?;
            tx.set_entity_color(b, Some(Color::rgb(30, 220, 120)))?;
            tx.set_entity_linetype(b, Some(LineType::Dotted))?;
            tx.set_entity_lineweight(b, Some(2.0))?;
            Ok((a, b, c))
        })
        .unwrap();

    // 解析样式：逐项回退图层
    let style_b = doc.resolved_style(b).unwrap();
    assert_eq!(style_b.color, Color::rgb(30, 220, 120));
    assert_eq!(style_b.linetype, LineType::Dotted);
    assert_eq!(style_b.lineweight, 2.0);
    let style_c = doc.resolved_style(c).unwrap();
    assert_eq!(style_c.color, Color::rgb(200, 50, 40));
    assert_eq!(style_c.linetype, LineType::DashDot);
    assert_eq!(style_c.lineweight, 1.0);
    let style_a = doc.resolved_style(a).unwrap();
    assert_eq!(style_a.color, Color::WHITE);
    assert_eq!(style_a.linetype, LineType::Continuous);
    assert_eq!(style_a.lineweight, DEFAULT_LINE_WEIGHT);

    // 快照只记录非随层的实体覆盖
    let project = doc.to_project();
    assert_eq!(project.entity_styles.len(), 1);
    assert_eq!(
        project.entity_styles[0].id,
        doc.entity(b).unwrap().persistent_id()
    );
    assert_eq!(
        project.entity_styles[0].color,
        Some(Color::rgb(30, 220, 120))
    );
    let walls_data = project.layers.iter().find(|l| l.name == "Walls").unwrap();
    assert_eq!(walls_data.linetype, LineType::DashDot);
    assert_eq!(walls_data.lineweight, 1.0);

    // 重建后样式与解析结果保持不变
    let loaded = Document::from_project(project).unwrap();
    let b_uuid = doc.entity(b).unwrap().persistent_id();
    let loaded_b = loaded.entity_by_uuid(b_uuid).unwrap();
    assert_eq!(loaded.resolved_style(loaded_b).unwrap(), style_b);
    assert_eq!(loaded.to_project().entity_styles.len(), 1);
}

#[test]
fn style_edits_support_undo_redo_and_validation() {
    let mut doc = Document::new();
    let default = doc.default_layer();
    let id = doc
        .transact(|tx| tx.add_entity(line(0.0, 0.0, 5.0, 0.0), default))
        .unwrap();

    doc.transact(|tx| tx.set_layer_color(default, Color::rgb(10, 20, 30)))
        .unwrap();
    doc.transact(|tx| tx.set_layer_linetype(default, LineType::Dashed))
        .unwrap();
    doc.transact(|tx| tx.set_layer_lineweight(default, 0.7))
        .unwrap();
    assert_eq!(
        doc.resolved_style(id).unwrap().color,
        Color::rgb(10, 20, 30)
    );
    assert_eq!(doc.resolved_style(id).unwrap().linetype, LineType::Dashed);
    assert_eq!(doc.resolved_style(id).unwrap().lineweight, 0.7);

    // 非法线宽被拒绝且不产生修改
    let rev = doc.revision();
    assert_eq!(
        doc.transact(|tx| tx.set_layer_lineweight(default, -1.0))
            .unwrap_err(),
        DocumentError::InvalidLineweight(-1.0)
    );
    assert_eq!(
        doc.transact(|tx| tx.set_entity_lineweight(id, Some(99.0)))
            .unwrap_err(),
        DocumentError::InvalidLineweight(99.0)
    );
    assert_eq!(
        doc.transact(|tx| tx.set_layer_linetype(Default::default(), LineType::Dotted))
            .unwrap_err(),
        DocumentError::LayerNotFound(Default::default())
    );
    assert_eq!(doc.revision(), rev);

    // 实体覆盖与撤销
    doc.transact(|tx| {
        tx.set_entity_style(
            id,
            EntityStyle {
                color: Some(Color::rgb(255, 0, 0)),
                linetype: Some(LineType::DashDot),
                lineweight: Some(1.4),
                transparency: None,
            },
        )
    })
    .unwrap();
    let style = doc.resolved_style(id).unwrap();
    assert_eq!(style.color, Color::rgb(255, 0, 0));
    doc.undo().unwrap();
    assert_eq!(doc.entity(id).unwrap().style(), EntityStyle::BY_LAYER);
    doc.redo().unwrap();
    assert_eq!(doc.resolved_style(id).unwrap().linetype, LineType::DashDot);

    // 持久化中的非法线宽被拒绝
    let mut project = doc.to_project();
    project.layers[0].lineweight = f32::NAN;
    assert!(matches!(
        Document::from_project(project),
        Err(DocumentError::InvalidLineweight(w)) if w.is_nan()
    ));
    let mut project = doc.to_project();
    project.entity_styles.push(EntityStyleData {
        id: doc.entity(id).unwrap().persistent_id(),
        color: None,
        linetype: None,
        lineweight: Some(-0.5),
        transparency: None,
    });
    assert_eq!(
        Document::from_project(project).unwrap_err(),
        DocumentError::InvalidLineweight(-0.5)
    );
}
