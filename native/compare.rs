use super::*;
use rhwp::model::paragraph::Paragraph;

fn geometry(a: &rhwp::model::shape::CommonObjAttr) -> String {
    let mm = |v: u32| v as i32 as f64 * 25.4 / 7200.;
    format!(
        "{:.2}×{:.2} mm · 위치 ({:.2}, {:.2}) mm · 순서 {}\0{:?}",
        mm(a.width),
        mm(a.height),
        mm(a.horizontal_offset),
        mm(a.vertical_offset),
        a.z_order,
        (
            a.width,
            a.height,
            a.horizontal_offset,
            a.vertical_offset,
            a.vert_rel_to,
            a.horz_rel_to,
            a.vert_align,
            a.horz_align,
            a.treat_as_char,
            a.text_wrap,
            a.margin,
            a.allow_overlap
        )
    )
}
fn graphic(obj: &rhwp::model::shape::ShapeObject, prefix: &str, out: &mut Vec<String>, depth: u32) {
    if depth > 16 {
        return;
    }
    out.push(format!(
        "{prefix}{} {}",
        obj.shape_name(),
        geometry(obj.common())
    ));
    if let rhwp::model::shape::ShapeObject::Group(g) = obj {
        for child in &g.children {
            graphic(child, "묶음 안 ", out, depth + 1);
        }
    }
}
fn lines(c: &Core, n: usize) -> Result<Vec<String>> {
    let d = c.document();
    let Some(sec) = d.sections.get(n) else {
        return Ok(vec![]);
    };
    fn walk(c: &Core, ps: &[Paragraph], prefix: &str, out: &mut Vec<String>, depth: u32) {
        if depth > 16 {
            return;
        }
        let d = c.document();
        for p in ps {
            let mut style = String::new();
            if let Some(a) = d.doc_info.para_shapes.get(p.para_shape_id as usize) {
                style += &format!(
                    "{:?}",
                    (
                        a.alignment,
                        a.line_spacing,
                        a.line_spacing_type,
                        a.margin_left,
                        a.margin_right,
                        a.indent,
                        a.spacing_before,
                        a.spacing_after,
                        a.head_type,
                        a.para_level,
                        a.border_spacing
                    )
                );
            }
            for r in &p.char_shapes {
                if let Some(a) = d.doc_info.char_shapes.get(r.char_shape_id as usize) {
                    style += &format!(
                        " {}:{}{}{}{:?}{:?}{}{:?}",
                        r.start_pos,
                        a.base_size,
                        if a.bold { "B" } else { "" },
                        if a.italic { "I" } else { "" },
                        a.underline_type,
                        a.text_color,
                        if a.strikethrough { "S" } else { "" },
                        a.font_ids
                            .iter()
                            .enumerate()
                            .map(|(lang, id)| d
                                .doc_info
                                .font_faces
                                .get(lang)
                                .and_then(|faces| faces.get(*id as usize))
                                .map(|f| f.name.as_str()))
                            .collect::<Vec<_>>()
                    );
                    style += &format!(
                        "{:?}{:?}",
                        (
                            a.ratios,
                            a.spacings,
                            a.char_offsets,
                            a.relative_sizes,
                            a.shade_color,
                            a.strike_shape,
                            a.strike_color,
                            a.underline_shape,
                            a.underline_color,
                            a.subscript,
                            a.superscript
                        ),
                        (
                            a.outline_type,
                            a.shadow_type,
                            a.shadow_color,
                            a.shadow_offset_x,
                            a.shadow_offset_y,
                            a.kerning,
                            a.emboss,
                            a.engrave,
                            a.emphasis_dot
                        )
                    );
                }
            }
            out.push(format!("{prefix}{}\0{style}", p.text));
            for ctrl in &p.controls {
                match ctrl {
                    Control::Picture(pic) => {
                        let data = d
                            .bin_data_content
                            .iter()
                            .find(|x| x.id == pic.image_attr.bin_data_id);
                        let key = data
                            .map(|a| blake3::hash(&a.data.load()).to_hex().to_string())
                            .unwrap_or_default();
                        out.push(
                            format!(
                                "{prefix}그림 {} {}",
                                &key[..key.len().min(12)],
                                geometry(&pic.common)
                            ) + &key,
                        );
                        if let Some(cap) = &pic.caption {
                            walk(c, &cap.paragraphs, "그림 캡션 ", out, depth + 1);
                        }
                    }
                    Control::Shape(obj) => graphic(obj, prefix, out, depth),
                    Control::Equation(e) => {
                        out.push(format!(
                            "{prefix}수식 {} {} {} {:?}",
                            e.script,
                            e.font_size,
                            geometry(&e.common),
                            (e.color, e.baseline, &e.font_name)
                        ));
                        if let Some(cap) = &e.caption {
                            walk(c, &cap.paragraphs, "수식 캡션 ", out, depth + 1);
                        }
                    }
                    Control::Table(t) => {
                        out.push(format!(
                            "{prefix}표 {}×{} {} {:?}",
                            t.row_count,
                            t.col_count,
                            geometry(&t.common),
                            (t.repeat_header, t.page_break, t.padding, t.cell_spacing)
                        ));
                        if let Some(cap) = &t.caption {
                            walk(c, &cap.paragraphs, "표 캡션 ", out, depth + 1);
                        }
                        for cell in &t.cells {
                            out.push(format!(
                                "셀 {},{} {}×{}\0{:?}",
                                cell.row + 1,
                                cell.col + 1,
                                cell.width,
                                cell.height,
                                (
                                    cell.padding,
                                    cell.vertical_align,
                                    cell.is_header,
                                    cell.text_direction,
                                    cell.line_wrap
                                )
                            ));
                            walk(
                                c,
                                &cell.paragraphs,
                                &format!(
                                    "셀 {},{} ({}×{}) ",
                                    cell.row + 1,
                                    cell.col + 1,
                                    cell.row_span,
                                    cell.col_span
                                ),
                                out,
                                depth + 1,
                            );
                        }
                    }
                    Control::Header(h) => walk(c, &h.paragraphs, "머리말 ", out, depth + 1),
                    Control::Footer(h) => walk(c, &h.paragraphs, "꼬리말 ", out, depth + 1),
                    Control::Footnote(h) => walk(c, &h.paragraphs, "각주 ", out, depth + 1),
                    Control::Endnote(h) => walk(c, &h.paragraphs, "미주 ", out, depth + 1),
                    _ => {}
                }
            }
        }
    }
    let mut out = vec![];
    walk(c, &sec.paragraphs, "", &mut out, 0);
    for m in &sec.section_def.master_pages {
        walk(c, &m.paragraphs, "바탕쪽 ", &mut out, 0);
    }
    let refs: Vec<serde_json::Value> = serde_json::from_str(&c.list_charts_native()?)?;
    for (i, _) in refs.iter().enumerate().filter(|(_, a)| a["section"] == n) {
        let data: serde_json::Value = serde_json::from_str(&c.get_chart_data_by_index_native(i)?)?;
        out.push(format!("차트 {} {}", i + 1, data["series"]));
    }
    Ok(out)
}
struct Positions<'a>(std::collections::HashMap<&'a str, Vec<usize>>);
impl<'a> Positions<'a> {
    fn new(lines: &'a [String]) -> Self {
        let mut map = std::collections::HashMap::<&str, Vec<usize>>::new();
        for (i, line) in lines.iter().enumerate() {
            map.entry(line).or_default().push(i);
        }
        Self(map)
    }
    fn ahead(&self, pos: usize, target: Option<&String>) -> usize {
        target
            .and_then(|s| self.0.get(s.as_str()))
            .and_then(|indices| indices.get(indices.partition_point(|&i| i <= pos)))
            .map_or(usize::MAX, |&i| i - pos)
    }
}
pub fn report(before: &Core, after: &Core, mut send: impl FnMut(&str)) -> Result<()> {
    for n in 0..before
        .document()
        .sections
        .len()
        .max(after.document().sections.len())
    {
        let a = lines(before, n)?;
        let b = lines(after, n)?;
        let (a_index, b_index) = (Positions::new(&a), Positions::new(&b));
        let (mut i, mut j, mut total) = (0, 0, 0);
        while i < a.len() || j < b.len() {
            let (left, right) = (a.get(i), b.get(j));
            if left == right {
                i += 1;
                j += 1;
                continue;
            }
            let del = a_index.ahead(i, right);
            let ins = b_index.ahead(j, left);
            let added = left.is_none() || ins < del;
            let removed = right.is_none() || del < ins;
            let desc = |v: Option<&String>| {
                v.map(|v| {
                    v.split('\0')
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(100)
                        .collect::<String>()
                })
                .unwrap_or_else(|| "∅".into())
            };
            let l = desc(if added { None } else { left });
            let r = desc(if removed { None } else { right });
            total += 1;
            if total <= 200 {
                let label = if l == r {
                    format!("서식 변경 · {l}")
                } else {
                    format!("{l} → {r}")
                };
                send(&format!("{}구역 · {}번째   {label}", n + 1, j + 1));
            }
            i += usize::from(!added);
            j += usize::from(!removed);
        }
        if total > 200 {
            send(&format!("외 {}건", total - 200))
        }
    }
    Ok(())
}
#[test]
fn alignment() {
    let mut before = load(&[]).unwrap();
    let mut after = load(&[]).unwrap();
    update(&mut before, 0, None, "first\nsecond\nthird", &[]).unwrap();
    update(&mut after, 0, None, "first\nextra\nsecond\nthird", &[]).unwrap();
    let mut diff = vec![];
    report(&before, &after, |s| diff.push(s.to_string())).unwrap();
    assert_eq!(diff.len(), 1, "{diff:?}");
    after
        .apply_char_format_native(0, 0, 0, 3, r#"{"bold":true}"#)
        .unwrap();
    report(&before, &after, |s| diff.push(s.to_string())).unwrap();
    assert!(diff.iter().any(|s| s.contains("서식")));
}

#[test]
fn long_insertion42() {
    let mut a = load(&[]).unwrap();
    let mut b = load(&[]).unwrap();
    update(&mut a, 0, None, "start\nend", &[]).unwrap();
    let text = format!("start\n{}end", "added\n".repeat(150));
    update(&mut b, 0, None, &text, &[]).unwrap();
    for (left, right) in [(&a, &b), (&b, &a)] {
        let mut changes = Vec::new();
        report(left, right, |line| changes.push(line.to_owned())).unwrap();
        assert_eq!(changes.len(), 150);
        assert!(changes
            .iter()
            .all(|s| s.contains('∅') && !s.contains("end")));
    }
}

#[test]
fn geometry_and_spacing43() -> Result<()> {
    let mut a = load(&[])?;
    update(&mut a, 0, None, "문단", &[])?;
    extra::edit(
        &mut a,
        0,
        Action {
            kind: 86,
            ..Default::default()
        },
        b"ellipse",
    )?;
    let mut b = load(&serialize(&a, 0, true)?)?;
    let before = lines(&b, 0)?;
    let p = &mut b.document_mut().sections[0].paragraphs[0];
    let id = p.para_shape_id;
    let Control::Shape(obj) = p
        .controls
        .iter_mut()
        .find(|m| matches!(m, Control::Shape(_)))
        .unwrap()
    else {
        unreachable!()
    };
    obj.common_mut().horizontal_offset += 7200;
    b.document_mut().doc_info.para_shapes[id as usize].margin_left += 300;
    let after = lines(&b, 0)?;
    assert!(before[0] != after[0]);
    assert!(after
        .iter()
        .any(|v| v.contains("타원") && !before.contains(v)));
    Ok(())
}
