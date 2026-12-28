//! 39–44 参数化约束元数据事务测试。

use cad_core::{
    Constraint, ConstraintKind, Document, DocumentError, Parameter, PointPart, PointRef,
};
use uuid::Uuid;

#[test]
fn constraints_and_parameters_transactions_and_roundtrip() {
    let mut doc = Document::new();
    let uuid = Uuid::now_v7();
    doc.transact(|tx| {
        tx.save_parameter(Parameter {
            name: "w".into(),
            expression: "100".into(),
        })?;
        tx.save_parameter(Parameter {
            name: "half".into(),
            expression: "w / 2".into(),
        })?;
        tx.add_constraint(Constraint::geometric(ConstraintKind::Horizontal {
            entity: uuid,
        }))?;
        tx.add_constraint(Constraint::dimensional(
            ConstraintKind::Distance {
                a: PointRef {
                    entity: uuid,
                    part: PointPart::Start,
                },
                b: PointRef {
                    entity: uuid,
                    part: PointPart::End,
                },
            },
            "half",
        ))?;
        Ok(())
    })
    .unwrap();
    assert_eq!(doc.parameters().len(), 2);
    assert_eq!(doc.constraints().len(), 2);

    let loaded = Document::from_project(doc.to_project()).unwrap();
    assert_eq!(loaded.to_project(), doc.to_project());

    // 非法参数（循环引用）被拒绝且回滚
    let bad = doc.transact(|tx| {
        tx.save_parameter(Parameter {
            name: "cycle".into(),
            expression: "cycle + 1".into(),
        })
    });
    assert!(matches!(bad, Err(DocumentError::InvalidAnnotation(_))));
    assert_eq!(doc.parameters().len(), 2);

    // 删除约束与参数，可撤销
    doc.transact(|tx| tx.remove_constraint(1)).unwrap();
    assert_eq!(doc.constraints().len(), 1);
    doc.undo().unwrap();
    assert_eq!(doc.constraints().len(), 2);
    doc.transact(|tx| tx.remove_parameter("half")).unwrap();
    assert_eq!(doc.parameters().len(), 1);
    // 尺寸约束空表达式被拒绝
    assert!(
        doc.transact(|tx| tx.add_constraint(Constraint {
            kind: ConstraintKind::Radius { entity: uuid },
            expression: Some("  ".into()),
        }))
        .is_err()
    );
}
