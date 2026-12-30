//! PDF 底图异步渲染与错误边界测试。

use cad_core::{Document, Geometry, Image, pt};
use cad_render::{
    SceneSnapshot, pdf_page_info, pdf_underlay_failed, pdf_underlay_pending,
    pdf_underlay_work_pending, render_pdf_page, take_pdf_underlay_updates,
};
use std::time::{Duration, Instant};

fn tiny_pdf() -> Vec<u8> {
    let stream = "0 0 0 RG 2 w 10 10 m 190 90 l S\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << >> /Contents 4 0 R >>"
            .to_string(),
        format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn wait_for_pdf_update(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if take_pdf_underlay_updates() > 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let pending = pdf_underlay_work_pending();
    panic!("PDF 底图后台渲染未在 {timeout:?} 内完成（pending={pending}）");
}

#[test]
fn pdf_underlay_renders_in_background_and_reports_failures() {
    let dir = std::env::temp_dir().join(format!(
        "rustcad-pdf-async-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf_path = dir.join("underlay.pdf");
    std::fs::write(&pdf_path, tiny_pdf()).unwrap();
    let path = pdf_path.to_string_lossy().to_string();

    assert_eq!(pdf_page_info(&path, 0).expect("page info").page_count, 1);
    assert!(pdf_page_info(&path, 1).is_none());
    assert!(render_pdf_page(&path, 1, 200).is_none());
    let raster = render_pdf_page(&path, 0, 300).expect("sync render");
    assert!(raster.width > 0 && raster.height > 0);

    let mut doc = Document::new();
    doc.transact(|tx| {
        let layer = tx.default_layer();
        tx.add_entity(
            Geometry::Image(Image {
                path: path.clone(),
                insertion: pt(0.0, 0.0),
                width: 200.0,
                height: 100.0,
                rotation: 0.0,
                opacity: 1.0,
                pdf_page: Some(0),
            }),
            layer,
        )
    })
    .unwrap();

    // 首次构建场景不应在主线程同步渲染 PDF
    let started = Instant::now();
    let first_scene = SceneSnapshot::from_document(&doc);
    assert!(first_scene.images().is_empty());
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(pdf_underlay_work_pending() || pdf_underlay_pending(&path, 0));
    wait_for_pdf_update(Duration::from_secs(10));
    assert!(!pdf_underlay_pending(&path, 0));
    assert!(!pdf_underlay_failed(&path, 0));

    // 后台完成后重建场景即可从缓存取到纹理
    let second_scene = SceneSnapshot::from_document(&doc);
    assert_eq!(second_scene.images().len(), 1);
    let image = &second_scene.images()[0];
    assert!(image.raster.width > 0 && image.raster.height > 0);
    assert!(
        image
            .raster
            .pixels
            .chunks_exact(4)
            .any(|p| p[0] < 240 || p[1] < 240 || p[2] < 240)
    );

    // 损坏 PDF 与缺失文件不会 panic，并在后台标记失败
    let bad_path = dir.join("bad.pdf");
    std::fs::write(&bad_path, b"not a pdf").unwrap();
    let bad = bad_path.to_string_lossy().to_string();
    assert!(render_pdf_page(&bad, 0, 200).is_none());
    let missing = dir.join("missing.pdf").to_string_lossy().to_string();
    assert!(render_pdf_page(&missing, 0, 200).is_none());
    // 超过大小上限的 PDF 在读取前即被拒绝
    let huge = dir.join("huge.pdf");
    let huge_file = std::fs::File::create(&huge).unwrap();
    huge_file.set_len(cad_render::MAX_PDF_BYTES + 1).unwrap();
    drop(huge_file);
    let huge = huge.to_string_lossy().to_string();
    assert!(pdf_page_info(&huge, 0).is_none());
    assert!(render_pdf_page(&huge, 0, 200).is_none());

    let mut bad_doc = Document::new();
    bad_doc
        .transact(|tx| {
            let layer = tx.default_layer();
            tx.add_entity(
                Geometry::Image(Image {
                    path: bad.clone(),
                    insertion: pt(0.0, 0.0),
                    width: 100.0,
                    height: 100.0,
                    rotation: 0.0,
                    opacity: 1.0,
                    pdf_page: Some(0),
                }),
                layer,
            )
        })
        .unwrap();
    let _ = SceneSnapshot::from_document(&bad_doc);
    wait_for_pdf_update(Duration::from_secs(5));
    assert!(pdf_underlay_failed(&bad, 0));
    assert!(!pdf_underlay_work_pending());
    // 再次构建场景不会因为失败而无限重试
    let failed_scene = SceneSnapshot::from_document(&bad_doc);
    assert!(failed_scene.images().is_empty());
    assert!(!pdf_underlay_work_pending());

    let _ = std::fs::remove_dir_all(&dir);
}
