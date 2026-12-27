// Use rHWP's chart data model and renderer in both formats. Only finite
// numbers enter the XML. Categories use their original reading order.
use super::*;
use rhwp::model::{
    bin_data::*,
    shape::{OleShape, ShapeObject},
};
use std::io::{Cursor, Write};

fn xml(values: &[f64], plot: u32) -> String {
    let kind = match plot {
        1 => "lineChart",
        2 => "areaChart",
        3 => "pieChart",
        4 => "doughnutChart",
        _ => "barChart",
    };
    let grouping = if plot >= 3 {
        ""
    } else if plot != 0 {
        r#"<c:grouping val="standard"/>"#
    } else {
        r#"<c:barDir val="col"/><c:grouping val="clustered"/>"#
    };
    let points = |labels: bool| {
        values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                format!(
                    r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#,
                    if labels {
                        (i + 1).to_string()
                    } else {
                        v.to_string()
                    }
                )
            })
            .collect::<String>()
    };
    let n = values.len();
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea><c:layout/><c:{kind}>{grouping}<c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:v>값</c:v></c:tx><c:cat><c:strLit><c:ptCount val="{n}"/>{}</c:strLit></c:cat><c:val><c:numLit><c:formatCode>General</c:formatCode><c:ptCount val="{n}"/>{}</c:numLit></c:val></c:ser><c:dLbls><c:showVal val="1"/></c:dLbls><c:axId val="1"/><c:axId val="2"/></c:{kind}><c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="b"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="l"/><c:majorGridlines/><c:crossAx val="1"/></c:valAx></c:plotArea><c:plotVisOnly val="1"/></c:chart></c:chartSpace>"#,
        points(true),
        points(false)
    );
    if plot >= 3 {
        let start = xml.find("<c:axId ").unwrap();
        let end = xml.find("</c:plotArea>").unwrap();
        let hole = if plot == 4 {
            r#"<c:holeSize val="50"/>"#
        } else {
            ""
        };
        xml.replace_range(start..end, &format!("{hole}</c:{kind}>"));
        xml = xml.replacen("<c:ser>", r#"<c:varyColors val="1"/><c:ser>"#, 1);
    }
    xml
}
pub fn insert(c: &mut Core, s: usize, r: Action, plot: u32, values: &[f64]) -> Result<()> {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new()))?;
    file.create_stream("/OOXMLChartContents")?
        .write_all(xml(values, plot).as_bytes())?;
    let Control::Table(t) = &paragraphs(c, s, None)?[r.para as usize].controls[r.index as usize]
    else {
        return Err("표 위치 오류".into());
    };
    write!(
        file.create_stream(LINK)?,
        "{} {} {} {} {}",
        t.common.instance_id,
        r.a,
        r.b,
        r.cell,
        plot
    )?;
    let buf = file.into_inner().into_inner();
    let i = r.para as usize;
    c.split_paragraph_native(s, i, paragraphs(c, s, None)?[i].text.chars().count(), None)?;
    c.create_shape_control_native(
        s,
        i + 1,
        0,
        32000,
        16000,
        0,
        0,
        true,
        "square",
        "rectangle",
        false,
        false,
        &[],
    )?;
    let d = c.document_mut();
    let id = (1..60000u16)
        .find(|id| {
            !d.bin_data_content.iter().any(|a| a.id == *id)
                && !d.doc_info.bin_data_list.iter().any(|a| a.storage_id == *id)
        })
        .ok_or("차트 저장 공간 부족")?;
    d.bin_data_content.push(BinDataContent {
        id,
        extension: "ole".into(),
        data: buf.into(),
    });
    d.doc_info.bin_data_list.push(BinData {
        attr: 0x101,
        data_type: BinDataType::Embedding,
        status: BinDataStatus::Success,
        storage_id: id,
        extension: Some("ole".into()),
        ..Default::default()
    });
    let sh = d.sections[s].paragraphs[i + 1]
        .controls
        .iter_mut()
        .find_map(|a| match a {
            Control::Shape(v) => Some(v),
            _ => None,
        })
        .ok_or("차트 위치 오류")?;
    let ole = OleShape {
        common: sh.common().clone(),
        drawing: sh.drawing().cloned().unwrap_or_default(),
        extent_x: 32000,
        extent_y: 16000,
        bin_data_id: id as u32,
        ..Default::default()
    };
    **sh = ShapeObject::Ole(Box::new(ole));
    c.refresh_section_native(s)?;
    Ok(())
}

const LINK: &str = "/RenkuSource";
pub fn refresh(c: &mut Core, s: usize) -> Result<()> {
    use std::io::Read;
    let refs: Vec<serde_json::Value> = serde_json::from_str(&c.list_charts_native()?)?;
    for a in refs {
        if a["section"] != s {
            continue;
        }
        let Some(id) = a["nestedCopy"].as_u64() else {
            continue;
        };
        let slot = &c.document().bin_data_content[id as usize];
        let mut file = cfb::CompoundFile::open(Cursor::new(slot.data.load().to_vec()))?;
        if !file.is_stream(LINK) {
            continue;
        }
        let mut link = String::new();
        file.open_stream(LINK)?
            .take(256)
            .read_to_string(&mut link)?;
        let Ok([table_id, left, top, end, plot]): std::result::Result<[u32; 5], _> = link
            .split_whitespace()
            .map(str::parse::<u32>)
            .collect::<std::result::Result<Vec<_>, _>>()?
            .try_into()
        else {
            continue;
        };
        let ps = paragraphs(c, s, None)?;
        let source = ps
            .iter()
            .enumerate()
            .take(a["paragraph"].as_u64().unwrap_or_default() as usize + 1)
            .rev()
            .find_map(|(i, p)| {
                p.controls
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(j, x)| match x {
                        Control::Table(t) if t.common.instance_id == table_id => Some((i, j)),
                        _ => None,
                    })
            });
        let Some((i, j)) = source else { continue };
        let r = Action {
            para: i as _,
            index: j as _,
            a: left,
            b: top,
            cell: end,
            ..Default::default()
        };
        let Ok(values) = extra::chart_values(c, s, r) else {
            continue;
        };
        let new = xml(&values, plot);
        let mut old = vec![];
        file.open_stream("/OOXMLChartContents")?
            .read_to_end(&mut old)?;
        if old != new.as_bytes() {
            file.create_stream("/OOXMLChartContents")?
                .write_all(new.as_bytes())?;
            c.document_mut().bin_data_content[id as usize].data =
                file.into_inner().into_inner().into();
            c.refresh_section_native(s)?;
        }
    }
    Ok(())
}
pub fn unlink(c: &mut Core, n: usize) -> Result<()> {
    let a: serde_json::Value = serde_json::from_str(&c.list_charts_native()?)?;
    if let Some(i) = a[n]["nestedCopy"].as_u64() {
        let slot = &mut c.document_mut().bin_data_content[i as usize];
        let mut file = cfb::CompoundFile::open(Cursor::new(slot.data.load().to_vec()))?;
        if file.is_stream(LINK) {
            file.remove_stream(LINK)?;
            slot.data = file.into_inner().into_inner().into();
        }
    }
    Ok(())
}

#[test]
fn linked_documents() {
    let mut c = load(&[]).unwrap();
    c.insert_text_native(0, 0, 0, "12,3,5,9").unwrap();
    extra::edit(
        &mut c,
        0,
        Action {
            kind: 78,
            a: 0,
            b: 8,
            ..Default::default()
        },
        b"",
    )
    .unwrap();
    let mut grid = Action::default();
    objects::list(&c, 0, |a, _| {
        if a.kind == 3 {
            grid = a
        }
    })
    .unwrap();
    for line in [false, true] {
        let mut doc = load(&serialize(&c, 0, true).unwrap()).unwrap();
        extra::edit(
            &mut doc,
            0,
            Action {
                kind: 80,
                a: 1,
                b: 1,
                cell: 65540,
                ..grid
            },
            if line { b"line" } else { b"" },
        )
        .unwrap();
        let bytes = serialize(&doc, 0, !line).unwrap();
        let check = load(&bytes).unwrap();
        let data: serde_json::Value =
            serde_json::from_str(&check.get_chart_data_by_index_native(0).unwrap()).unwrap();
        assert_eq!(data["plot"], if line { "line" } else { "bar" });
        assert_eq!(data["series"][0]["values"][3], "9");
        if let Ok(dir) = std::env::var("RENKU_FIXTURES") {
            std::fs::write(
                std::path::Path::new(&dir).join(if line { "line.hwp" } else { "linked.hwpx" }),
                bytes,
            )
            .unwrap();
        }
    }
}
#[test]
fn guest_manual_values() {
    let mut doc = load(include_bytes!("../tests/edited-chart.hwp")).unwrap();
    extra::recalc(&mut doc, 0).unwrap();
    let data: serde_json::Value =
        serde_json::from_str(&doc.get_chart_data_by_index_native(0).unwrap()).unwrap();
    assert_eq!(
        data["series"][0]["values"],
        serde_json::json!(["2", "17", "8", "13"])
    );
    assert_eq!(data["plot"], "line");
}

pub fn rename(c: &mut Core, id: usize, names: bool, text: &str) -> Result<()> {
    let old: serde_json::Value = serde_json::from_str(&c.get_chart_data_by_index_native(id)?)?;
    let mut series = old["series"]
        .as_array()
        .ok_or("차트 계열을 읽을 수 없습니다.")?
        .clone();
    let fields = text.split('|').map(str::trim).collect::<Vec<_>>();
    if fields.iter().any(|s| s.is_empty()) {
        return Err("빈 이름을 입력할 수 없습니다.".into());
    }
    let mut labels = old["labels"].clone();
    if names {
        if fields.len() != series.len() {
            return Err("계열 수와 이름 수가 다릅니다.".into());
        }
        for (v, name) in series.iter_mut().zip(fields) {
            v["name"] = name.into();
        }
    } else {
        if old["axis"] != "category" || labels.as_array().map(Vec::len) != Some(fields.len()) {
            return Err("항목 개수와 같은 수의 이름을 입력하세요.".into());
        }
        labels = serde_json::json!(fields);
    }
    let reply: serde_json::Value = serde_json::from_str(&c.set_chart_data_by_index_native(
        id,
        &serde_json::json!({"structure":true,"labels":labels,"series":series}).to_string(),
    )?)?;
    if reply["ok"] != true {
        return Err(reply["message"]
            .as_str()
            .unwrap_or("이 차트에서는 이름을 바꿀 수 없습니다.")
            .into());
    }
    unlink(c, id)
}

#[test]
fn chart_types_and_rendering() -> Result<()> {
    for (kind, values) in [
        ("area", "1,2,3"),
        ("pie", "1,2,3"),
        ("pie", "0,2,0"),
        ("doughnut", "1,2,3"),
    ] {
        let mut c = load(&[])?;
        c.insert_text_native(0, 0, 0, values)?;
        extra::edit(
            &mut c,
            0,
            Action {
                kind: 78,
                b: 5,
                ..Default::default()
            },
            b"",
        )?;
        let mut grid = Action::default();
        objects::list(&c, 0, |a, _| {
            if a.kind == 3 {
                grid = a
            }
        })?;
        extra::edit(
            &mut c,
            0,
            Action {
                kind: 80,
                a: 1,
                b: 1,
                cell: 65539,
                ..grid
            },
            kind.as_bytes(),
        )?;
        for xml in [true, false] {
            let mut d = load(&serialize(&c, 0, xml)?)?;
            rename(&mut d, 0, false, "첫째|둘째|셋째")?;
            rename(&mut d, 0, true, "매출")?;
            let saved = load(&serialize(&d, 0, xml)?)?;
            let data: serde_json::Value =
                serde_json::from_str(&saved.get_chart_data_by_index_native(0)?)?;
            assert_eq!(data["plot"], kind);
            assert_eq!(data["series"][0]["name"], "매출");
            assert_eq!(data["labels"][1], "둘째");
            let svg = saved
                .render_page_svg_layer_with_profile_native(0, rhwp::paint::RenderProfile::Print)?;
            if kind != "pie" || values == "0,2,0" {
                assert!(svg.contains("renku-plot"), "{kind}");
                assert!(svg.contains("매출"));
                assert!(svg.contains("둘째"));
                assert_eq!(svg.contains("<circle "), kind == "doughnut");
            }
            assert!(!layout::pdf(&saved)?.is_empty());
        }
    }
    Ok(())
}

// A shared category column followed by named numeric series. Escape the
// separators in external data so a prefilled field is safe to submit again.
pub fn matrix(data: &serde_json::Value) -> Result<String> {
    let escape = |s: &str| {
        s.replace('\\', "\\\\")
            .replace('|', "\\|")
            .replace(';', "\\;")
    };
    let mut rows = vec![];
    let join = |values: &serde_json::Value| -> Result<String> {
        Ok(values
            .as_array()
            .ok_or("차트 항목을 읽을 수 없습니다.")?
            .iter()
            .map(|v| escape(v.as_str().unwrap_or("")))
            .collect::<Vec<_>>()
            .join("|"))
    };
    rows.push(join(&data["labels"])?);
    for group in data["series"].as_array().ok_or("차트 계열이 없습니다.")? {
        rows.push(format!(
            "{}|{}",
            escape(group["name"].as_str().unwrap_or("")),
            join(&group["values"])?
        ));
    }
    Ok(rows.join(";"))
}
pub fn reshape(c: &mut Core, id: usize, raw: &str, transpose: bool) -> Result<()> {
    let old: serde_json::Value = serde_json::from_str(&c.get_chart_data_by_index_native(id)?)?;
    if old["axis"] != "category" || old["labelsShared"] != true || old["labelsMultiLevel"] == true {
        return Err("한 줄의 공통 항목명이 있는 차트에서만 구조를 바꿀 수 있습니다.".into());
    }
    let mut rows = vec![];
    let mut row = vec![];
    let mut field = String::new();
    let mut escaped = false;
    for ch in raw.chars() {
        if escaped {
            field.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '|' | ';' => {
                row.push(std::mem::take(&mut field));
                if ch == ';' {
                    rows.push(std::mem::take(&mut row))
                }
            }
            _ => field.push(ch),
        }
    }
    if escaped {
        return Err("마지막 역빗금을 확인하세요.".into());
    }
    row.push(field);
    rows.push(row);
    let mut labels = rows.remove(0);
    if rows.is_empty()
        || rows.len().saturating_mul(labels.len()) > 4096
        || labels.iter().any(|s| s.trim().is_empty())
    {
        return Err("항목명과 계열을 입력하세요. 값은 4096개까지 지원합니다.".into());
    }
    let mut names = Vec::new();
    for row in &mut rows {
        if row.len() != labels.len() + 1 || row[0].trim().is_empty() {
            return Err("계열명 뒤에 항목 수만큼 값을 입력하세요.".into());
        }
        names.push(row.remove(0));
        for value in row {
            if !value.trim().parse::<f64>().is_ok_and(f64::is_finite) {
                return Err("각 항목에 유한한 숫자를 입력하세요.".into());
            }
            *value = value.trim().to_owned();
        }
    }
    if transpose {
        rows = (0..labels.len())
            .map(|j| rows.iter().map(|r| r[j].clone()).collect())
            .collect();
        std::mem::swap(&mut labels, &mut names);
    }
    if rows.len() != 1 && !matches!(old["plot"].as_str(), Some("bar" | "line")) {
        return Err("여러 계열은 막대·꺾은선 차트에서 지원합니다.".into());
    }
    let series: Vec<_> = names
        .into_iter()
        .zip(rows)
        .map(|(name, values)| serde_json::json!({"name":name,"values":values}))
        .collect();
    let reply: serde_json::Value = serde_json::from_str(&c.set_chart_data_by_index_native(
        id,
        &serde_json::json!({"structure":true,"labels":labels,"series":series}).to_string(),
    )?)?;
    if reply["ok"] != true {
        return Err(reply["message"]
            .as_str()
            .unwrap_or("이 차트의 구조를 바꿀 수 없습니다.")
            .into());
    }
    unlink(c, id)
}

#[test]
fn matrix_roundtrip() -> Result<()> {
    for xml in [true, false] {
        let mut doc = load(include_bytes!("../tests/edited-chart.hwp"))?;
        let text = r"봄|여름|가을;서울\|동부|1|2|3;부산\;서부|4|5|6";
        reshape(&mut doc, 0, text, false)?;
        let mut saved = load(&serialize(&doc, 0, xml)?)?;
        let read = |d: &Core| -> Result<String> {
            matrix(&serde_json::from_str(
                &d.get_chart_data_by_index_native(0)?,
            )?)
        };
        assert_eq!(read(&saved)?, text);
        reshape(&mut saved, 0, text, true)?;
        assert_eq!(
            read(&saved)?,
            r"서울\|동부|부산\;서부;봄|1|4;여름|2|5;가을|3|6"
        );
        reshape(&mut saved, 0, "봄;매출|5", false)?;
        assert!(reshape(&mut saved, 0, "봄;매출|NaN", false).is_err());
        assert_eq!(read(&saved)?, "봄;매출|5");
    }
    Ok(())
}
