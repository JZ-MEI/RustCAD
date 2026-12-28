//! 动态字段展开：%DATE% / %TIME% / %DWG% / %ENTITIES% / %LAYERS% / %UNITS%。

use cad_core::Document;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) const FIELD_TOKENS: [(&str, &str); 6] = [
    ("%DATE%", "当前日期（UTC）"),
    ("%TIME%", "当前时间（UTC）"),
    ("%DWG%", "当前图纸文件名"),
    ("%ENTITIES%", "当前实体总数"),
    ("%LAYERS%", "当前图层总数"),
    ("%UNITS%", "当前长度单位"),
];

pub(crate) struct FieldContext {
    pub dwg: String,
    pub entities: usize,
    pub layers: usize,
    pub units: &'static str,
    pub date: String,
    pub time: String,
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

pub(crate) fn current_utc_datetime() -> (String, String) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    (
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{hour:02}:{minute:02}"),
    )
}

pub(crate) fn context_for(doc: &Document, path: Option<&Path>) -> FieldContext {
    let dwg = path
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("未命名")
        .to_string();
    let (date, time) = current_utc_datetime();
    FieldContext {
        dwg,
        entities: doc.entity_count(),
        layers: doc.layer_count(),
        units: doc.units().unit.label(),
        date,
        time,
    }
}

pub(crate) fn expand(content: &str, ctx: &FieldContext) -> String {
    if !content.contains('%') {
        return content.to_string();
    }
    content
        .replace("%DATE%", &ctx.date)
        .replace("%TIME%", &ctx.time)
        .replace("%DWG%", &ctx.dwg)
        .replace("%ENTITIES%", &ctx.entities.to_string())
        .replace("%LAYERS%", &ctx.layers.to_string())
        .replace("%UNITS%", ctx.units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_known_tokens() {
        let ctx = FieldContext {
            dwg: "图纸.rcad".to_string(),
            entities: 12,
            layers: 3,
            units: "毫米",
            date: "2026-01-02".to_string(),
            time: "03:04".to_string(),
        };
        assert_eq!(
            expand(
                "日期 %DATE% 时间 %TIME% 文件 %DWG% 实体 %ENTITIES% 图层 %LAYERS% 单位 %UNITS%",
                &ctx
            ),
            "日期 2026-01-02 时间 03:04 文件 图纸.rcad 实体 12 图层 3 单位 毫米"
        );
        assert_eq!(expand("无字段", &ctx), "无字段");
    }
}
