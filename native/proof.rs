use super::*;
use rhwp::document_core::native_interaction::{NativeTextPosition, NativeTextSelection};
// These are editor decorations, never printable content.
pub fn marks(
    c: &Core,
    s: usize,
    page: u32,
    mut draw: impl FnMut(u32, u32, f64, f64, f64, f64),
) -> Result<()> {
    let mut list: Vec<serde_json::Value> = serde_json::from_str(&c.get_memo_list_json())?;
    list.extend(fields(c, s)?);
    let mut trees = std::collections::HashMap::new();
    for m in list {
        if m["sectionIndex"] != s || !m["path"].is_null() || m["author"] != "RenkuHWP" {
            continue;
        }
        let (Some(p), Some(a), Some(b)) = (
            m["paraIndex"].as_u64(),
            m["startCharIdx"].as_u64(),
            m["endCharIdx"].as_u64(),
        ) else {
            continue;
        };
        let pos = |offset: u64| NativeTextPosition {
            section: s as _,
            paragraph: p as _,
            scalar_offset: offset as _,
            cell_path: vec![],
        };
        let kind = match m["text"].as_str().unwrap_or("").chars().next() {
            Some('⌫') => 33,
            Some('∧') => 34,
            Some('∨') => 35,
            Some('⌒') => 36,
            Some('교') => 37,
            _ => 38,
        };
        let mut drawn = false;
        if let Ok(rects) = c.native_selection_rects(&NativeTextSelection {
            anchor: pos(a),
            focus: pos(b),
        }) {
            for part in rects {
                let r = part.bounds;
                if r.width > 0. && r.height > 0. {
                    draw(kind, part.page, r.x, r.y, r.width, r.height);
                    drawn = true;
                }
            }
        }
        if !drawn {
            use rhwp::renderer::render_tree::RenderNodeType as T;
            // A range crossing an inline object has no native selection
            // rectangle. Paint the intersecting text runs independently.
            {
                let tree = trees
                    .entry(page)
                    .or_insert_with(|| c.build_page_render_tree(page as u32).ok());
                let Some(tree) = tree else { continue };
                let mut stack = vec![&tree.root];
                while let Some(n) = stack.pop() {
                    if !n.visible
                        || matches!(
                            n.node_type,
                            T::Header | T::Footer | T::MasterPage | T::Table(_)
                        )
                    {
                        continue;
                    }
                    stack.extend(n.children.iter());
                    let T::TextRun(t) = &n.node_type else {
                        continue;
                    };
                    if t.section_index != Some(s)
                        || t.para_index != Some(p as usize)
                        || t.cell_context.is_some()
                    {
                        continue;
                    }
                    let Some(start) = t.char_start else { continue };
                    let len = t.text.chars().count();
                    let l = (a as usize).saturating_sub(start).min(len);
                    let r = (b as usize).saturating_sub(start).min(len);
                    if l >= r {
                        continue;
                    }
                    let bounds = n.print_bbox.as_ref().unwrap_or(&n.bbox);
                    let dx = bounds.width / len as f64;
                    draw(
                        kind,
                        page as u32,
                        bounds.x + dx * l as f64,
                        bounds.y,
                        dx * (r - l) as f64,
                        bounds.height,
                    );
                }
            }
        }
    }
    Ok(())
}
#[test]
fn proof_position() {
    let c = load(include_bytes!("../tests/proof.hwpx")).unwrap();
    let mut count = 0;
    marks(&c, 0, 0, |_, _, _, _, w, h| {
        if w > 0. && h > 0. {
            count += 1
        }
    })
    .unwrap();
    assert!(count > 0, "{}", c.get_memo_list_json());
}

// A proofreading field occupies two 8-unit slots on the UTF-16 storage axis.
const KINDS: [(&str, &str, &str); 5] = [
    ("⌫ 삭제", "DELETE", "Delete"),
    ("교체 → ", "SIMPLECHANGE", "SimpleChange"),
    ("∧ 삽입", "SIMPLEINSERT", "SimpleInsert"),
    ("∨ 띄우기", "SPLIT", "Split"),
    ("⌒ 붙이기", "ATTACH", "Attach"),
];
pub fn insert(c: &mut Core, s: usize, p: usize, l: usize, u: usize, label: &str) -> Result<bool> {
    let Some((prefix, kind, command)) = KINDS.iter().find(|row| label.starts_with(row.0)) else {
        return Ok(false);
    };
    let value = label[prefix.len()..].trim();
    if value.contains([';', '\n', '\r']) {
        return Err("교정 문구에는 세미콜론이나 줄 바꿈을 넣을 수 없습니다.".into());
    }
    use rhwp::model::{
        control::{Field, FieldType},
        paragraph::FieldRange,
    };
    use rhwp::parser::tags;
    let id = c
        .document()
        .sections
        .iter()
        .flat_map(|s| &s.paragraphs)
        .flat_map(|p| &p.controls)
        .filter_map(|x| match x {
            Control::Field(f) => Some(f.field_id),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("필드 ID 초과")?;
    let para = &mut c.document_mut().sections[s].paragraphs[p];
    if l >= u
        || u > para.char_offsets.len()
        || para
            .field_ranges
            .iter()
            .any(|r| l < r.end_char_idx && u > r.start_char_idx)
    {
        return Err("다른 필드와 겹치지 않는 글자를 선택하세요.".into());
    }
    let idx = para
        .control_text_positions()
        .iter()
        .position(|pos| *pos > l)
        .unwrap_or(para.controls.len());
    let begin = para.char_offsets[l];
    let end = para.char_offsets[u - 1]
        + para
            .text
            .chars()
            .nth(u - 1)
            .ok_or("교정 범위 오류")?
            .len_utf16() as u32;
    let shift = |n: u32| n + 8 * (u32::from(n >= begin) + u32::from(n >= end));
    para.char_count = para.char_count.checked_add(16).ok_or("문단 길이 초과")?;
    for v in &mut para.char_offsets {
        *v = shift(*v);
    }
    for shape in &mut para.char_shapes {
        if shape.start_pos != 0 {
            shape.start_pos = shift(shape.start_pos)
        }
    }
    for tag in &mut para.range_tags {
        tag.start = shift(tag.start);
        tag.end = shift(tag.end);
    }
    for r in &mut para.field_ranges {
        if r.control_idx >= idx {
            r.control_idx += 1
        }
    }
    para.field_ranges.push(FieldRange {
        start_char_idx: l,
        end_char_idx: u,
        control_idx: idx,
        ..Default::default()
    });
    para.field_ranges.sort_by_key(|r| r.start_char_idx);
    para.align_ctrl_data_records();
    para.ctrl_data_records.insert(idx, None);
    let mut f = Field {
        field_id: id,
        ..Default::default()
    };
    f.field_type = FieldType::Unknown;
    f.raw_type = Some(format!("PROOFREADING_MARKS_{kind}"));
    f.ctrl_id = match *kind {
        "DELETE" => tags::FIELD_PROOFREADING_DELETE,
        "SIMPLECHANGE" => tags::FIELD_PROOFREADING_SIMPLECHANGE,
        _ => tags::FIELD_UNKNOWN,
    };
    f.hyperlink_format = None;
    f.command = if value.is_empty() {
        format!("$Revision{command};")
    } else {
        format!("$Revision{command}?{value};")
    };
    para.controls.insert(idx, Control::Field(f));
    para.invalidate_layout_inputs();
    c.refresh_section_native(s)?;
    Ok(true)
}
pub fn fields(c: &Core, s: usize) -> Result<Vec<serde_json::Value>> {
    let mut out = vec![];
    for (i, p) in paragraphs(c, s, None)?.iter().enumerate() {
        for r in &p.field_ranges {
            let Some(Control::Field(f)) = p.controls.get(r.control_idx) else {
                continue;
            };
            let name = f
                .raw_type
                .as_deref()
                .and_then(|v| v.strip_prefix("PROOFREADING_MARKS_"));
            let cmd = f.command.trim_end_matches(';');
            let (op, param) = cmd.split_once('?').unwrap_or((cmd, ""));
            let row = KINDS
                .iter()
                .find(|v| Some(v.1) == name || op.strip_prefix("$Revision") == Some(v.2));
            let text = match row {
                Some(v) => format!("{} {}", v.0.trim(), param),
                None if name.is_some() => format!("{} {}", name.unwrap(), param),
                _ => continue,
            };
            out.push(serde_json::json!({"author":"RenkuHWP","sectionIndex":s,"paraIndex":i,"startCharIdx":r.start_char_idx,"endCharIdx":r.end_char_idx,"text":text.trim()}));
        }
    }
    Ok(out)
}
#[test]
fn native_fields() {
    for (label, kind, _) in KINDS {
        let mut c = load(&[]).unwrap();
        c.insert_text_native(0, 0, 0, "한글 교정 문서").unwrap();
        let value = if kind == "SIMPLECHANGE" {
            "교체 → 정정"
        } else {
            label
        };
        assert!(insert(&mut c, 0, 0, 3, 5, value).unwrap());
        for xml in [true, false] {
            let bytes = serialize(&c, 0, xml).unwrap();
            let d = load(&bytes).unwrap();
            let marks = fields(&d, 0).unwrap();
            assert_eq!(
                marks.len(),
                1,
                "{kind} {xml} {:?}",
                paragraphs(&d, 0, None).unwrap()[0].field_ranges
            );
            assert_eq!(marks[0]["startCharIdx"], 3);
            assert_eq!(marks[0]["endCharIdx"], 5);
            assert_eq!(marks[0]["text"], value);
        }
    }
}
