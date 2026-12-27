// Round-trip header/footer controls through editable labels. Picture references
// are local indices, never paths taken from the document.
use super::*;
use rhwp::model::{
    control::{AutoNumber, AutoNumberType, Field, FieldType, Parameter, ParameterList},
    header_footer::HeaderFooterApply,
    paragraph::{FieldRange, Paragraph},
};
use serde_json::json;
type Location = (usize, usize);
fn find(core: &Core, s: usize, head: bool, scope: u32) -> Result<Option<Location>> {
    let apply = match scope {
        0 => HeaderFooterApply::Both,
        1 => HeaderFooterApply::Even,
        2 => HeaderFooterApply::Odd,
        _ => return Err("쪽 범위 오류".into()),
    };
    let mut found = None;
    for (i, p) in core
        .document()
        .sections
        .get(s)
        .ok_or("구역 오류")?
        .paragraphs
        .iter()
        .enumerate()
    {
        for (j, c) in p.controls.iter().enumerate() {
            let matched = match c {
                Control::Header(h) => head && h.apply_to == apply,
                Control::Footer(h) => !head && h.apply_to == apply,
                _ => false,
            };
            if matched && found.replace((i, j)).is_some() {
                return Err("같은 범위에 여러 정의가 있습니다.".into());
            }
        }
    }
    Ok(found)
}
fn paras(c: &Control) -> &[Paragraph] {
    match c {
        Control::Header(h) => &h.paragraphs,
        Control::Footer(h) => &h.paragraphs,
        _ => unreachable!(),
    }
}
fn path_field(f: &Field) -> bool {
    f.field_type == FieldType::Path && f.command == "$F"
}
fn project(paragraphs: &[Paragraph]) -> Result<(String, Vec<Control>)> {
    let mut lines = vec![];
    let mut pictures = vec![];
    for p in paragraphs {
        let chars = p.text.chars().collect::<Vec<_>>();
        let mut line = String::new();
        let mut start = 0;
        let positions = p.control_text_positions();
        for (j, c) in p.controls.iter().enumerate() {
            let mut at = positions
                .get(j)
                .copied()
                .unwrap_or(chars.len())
                .min(chars.len());
            let (label, end) = match c {
                Control::Picture(pic) => {
                    pictures.push(c.clone());
                    (
                        format!(
                            "그림 {} {:.2}×{:.2}",
                            pictures.len(),
                            pic.common.width as f64 * 25.4 / 7200.,
                            pic.common.height as f64 * 25.4 / 7200.
                        ),
                        at,
                    )
                }
                Control::AutoNumber(n)
                    if matches!(
                        n.number_type,
                        AutoNumberType::Page | AutoNumberType::TotalPage
                    ) =>
                {
                    let name = if n.number_type == AutoNumberType::Page {
                        "쪽 번호"
                    } else {
                        "전체 쪽수"
                    };
                    (
                        name.to_string(),
                        at + usize::from(chars.get(at) == Some(&' ')),
                    )
                }
                Control::Field(f) if path_field(f) => {
                    let range = p
                        .field_ranges
                        .iter()
                        .find(|v| v.control_idx == j)
                        .ok_or("파일 이름 필드 범위 오류")?;
                    at = range.start_char_idx;
                    ("파일 이름".to_string(), range.end_char_idx)
                }
                _ => {
                    return Err(
                        "지원하지 않는 머리말·꼬리말 개체를 보호하기 위해 편집할 수 없습니다."
                            .into(),
                    )
                }
            };
            if at < start || end > chars.len() {
                return Err("필드가 겹쳐 편집할 수 없습니다.".into());
            }
            line.extend(chars[start..at].iter());
            line.push('⟦');
            line.push_str(&label);
            line.push('⟧');
            start = end;
        }
        line.extend(chars[start..].iter());
        lines.push(line);
    }
    Ok((lines.join("\n"), pictures))
}
pub fn content(core: &Core, s: usize, head: bool, scope: u32) -> Result<Option<String>> {
    let Some((i, j)) = find(core, s, head, scope)? else {
        return Ok(None);
    };
    Ok(Some(
        project(paras(
            &core.document().sections[s].paragraphs[i].controls[j],
        ))?
        .0,
    ))
}
fn new_picture(core: &mut Core, s: usize, data: &[u8], w: u32, h: u32) -> Result<Control> {
    // Use the same validated image import as the body editor, with a temporary
    // paragraph. Keep the new BinData, restore the original paragraph.
    let saved = std::mem::replace(
        &mut core.document_mut().sections[s].paragraphs[0],
        Paragraph::new_empty(),
    );
    objects::modify(
        core,
        s,
        Action {
            kind: 6,
            a: w,
            b: h,
            ..Default::default()
        },
        data,
    )?;
    let temp = std::mem::replace(&mut core.document_mut().sections[s].paragraphs[0], saved);
    temp.controls
        .into_iter()
        .find(|c| matches!(c, Control::Picture(_)))
        .ok_or_else(|| "그림 등록 오류".into())
}
fn dimension(n: &str) -> Result<u32> {
    let v = n.parse::<f64>()? * 7200. / 25.4;
    if !(1.0..=300000.).contains(&v) {
        return Err("그림 크기를 확인하세요.".into());
    }
    Ok(v.round() as u32)
}
fn filename(id: u32) -> Control {
    let param = |k: &str| Parameter::String {
        name: Some(k.to_string()),
        value: "$F".into(),
        preserve_space: false,
    };
    Control::Field(Field {
        field_type: FieldType::Path,
        command: "$F".into(),
        field_id: id,
        ctrl_id: rhwp::parser::tags::FIELD_PATH,
        parameters: ParameterList {
            name: Some(String::new()),
            items: vec![
                Parameter::Integer {
                    name: Some("Prop".into()),
                    value: 8,
                },
                param("Command"),
                param("Format"),
            ],
        },
        ..Default::default()
    })
}
fn gap(p: &mut Paragraph, n: u32) {
    p.char_count += n;
}
fn append(p: &mut Paragraph, text: &str) {
    for ch in text.chars() {
        p.char_offsets.push(p.char_count - 1);
        p.text.push(ch);
        p.char_count += if ch == '\t' { 8 } else { ch.len_utf16() as u32 };
    }
}
fn set(core: &mut Core, s: usize, loc: Location, lines: Vec<Paragraph>) {
    let section = &mut core.document_mut().sections[s];
    section.raw_stream = None;
    match &mut section.paragraphs[loc.0].controls[loc.1] {
        Control::Header(h) => h.paragraphs = lines,
        Control::Footer(h) => h.paragraphs = lines,
        _ => unreachable!(),
    }
}
pub fn change(mut core: Core, s: usize, op: Action, input: &[u8], xml: bool) -> Result<Vec<u8>> {
    let mut packet = input.splitn(3, |b| *b == 0);
    let text = str::from_utf8(packet.next().unwrap())?
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let name = str::from_utf8(packet.next().ok_or("파일 이름 오류")?)?;
    let mut tail = packet.next().ok_or("그림 자료 오류")?;
    let mut images = vec![];
    while !tail.is_empty() {
        let len = u32::from_le_bytes(tail.get(..4).ok_or("그림 오류")?.try_into()?) as usize;
        images.push(tail.get(4..4 + len).ok_or("그림 크기 오류")?);
        tail = &tail[4 + len..];
    }
    let head = op.a != 0;
    if find(&core, s, head, op.b)?.is_none() {
        core.create_header_footer_native(s, head, op.b as u8)?;
    }
    let loc = find(&core, s, head, op.b)?.ok_or("머리말 위치 오류")?;
    let old = paras(&core.document().sections[s].paragraphs[loc.0].controls[loc.1]).to_vec();
    let (_, pictures) = project(&old)?;
    let mut lines = vec![];
    let mut sizes = vec![];
    let mut field_id = core
        .document()
        .sections
        .iter()
        .flat_map(|s| &s.paragraphs)
        .flat_map(|p| &p.controls)
        .flat_map(|c| {
            std::iter::once(c).chain(
                match c {
                    Control::Header(h) => &h.paragraphs,
                    Control::Footer(h) => &h.paragraphs,
                    _ => &[][..],
                }
                .iter()
                .flat_map(|p| &p.controls),
            )
        })
        .filter_map(|c| {
            if let Control::Field(f) = c {
                Some(f.field_id)
            } else {
                None
            }
        })
        .max()
        .unwrap_or(0);
    for (i, line) in text.split('\n').enumerate() {
        let template = old.get(i).or(old.last()).ok_or("빈 문단 오류")?;
        let mut p = Paragraph::new_empty_like(template);
        p.char_count = 1;
        p.has_para_text = true;
        let mut rest = line;
        while let Some((plain, after)) = rest.split_once('⟦') {
            append(&mut p, plain);
            let (token, next) = after.split_once('⟧').ok_or("필드 표시가 잘렸습니다.")?;
            rest = next;
            let j = p.controls.len();
            let control = match token {
                "쪽 번호" | "전체 쪽수" => {
                    append(&mut p, " ");
                    gap(&mut p, 7);
                    p.control_mask |= 1 << 18;
                    let kind = if token == "쪽 번호" {
                        AutoNumberType::Page
                    } else {
                        AutoNumberType::TotalPage
                    };
                    match template.controls.get(j) {
                        Some(Control::AutoNumber(n)) if n.number_type == kind => {
                            Control::AutoNumber(n.clone())
                        }
                        _ => Control::AutoNumber(AutoNumber {
                            number_type: kind,
                            number: 1,
                            assigned_number: 1,
                            ..Default::default()
                        }),
                    }
                }
                "파일 이름" => {
                    let start = p.char_offsets.len();
                    gap(&mut p, 8);
                    append(&mut p, name);
                    gap(&mut p, 8);
                    p.control_mask |= (1 << 3) | (1 << 4);
                    p.field_ranges.push(FieldRange {
                        start_char_idx: start,
                        end_char_idx: p.char_offsets.len(),
                        control_idx: j,
                        ..Default::default()
                    });
                    field_id = field_id.checked_add(1).ok_or("필드 수 초과")?;
                    filename(field_id)
                }
                _ => {
                    let (id, sz) = token
                        .strip_prefix("그림 ")
                        .and_then(|v| v.split_once(' '))
                        .ok_or("필드 표시를 확인하세요.")?;
                    let (w, h) = sz.split_once('×').ok_or("그림 치수 오류")?;
                    let (w, h) = (dimension(w)?, dimension(h)?);
                    gap(&mut p, 8);
                    p.control_mask |= 1 << 11;
                    if let Some(idx) = id.strip_prefix('+') {
                        let data = images
                            .get(idx.parse::<usize>()?)
                            .ok_or("새 그림을 다시 선택하세요.")?;
                        new_picture(&mut core, s, data, w, h)?
                    } else {
                        let c = pictures
                            .get(id.parse::<usize>()?.wrapping_sub(1))
                            .ok_or("그림 번호 오류")?
                            .clone();
                        if let Control::Picture(pic) = &c {
                            if pic.common.width.abs_diff(w) > 1 || pic.common.height.abs_diff(h) > 1
                            {
                                sizes.push((i, j, w, h));
                            }
                        }
                        c
                    }
                }
            };
            p.controls.push(control);
            p.ctrl_data_records.push(None);
        }
        append(&mut p, rest);
        lines.push(p);
    }
    set(&mut core, s, loc, lines);
    for (i, j, w, h) in sizes {
        core.set_header_footer_picture_properties_native(
            s,
            loc.0,
            loc.1,
            i,
            j,
            &json!({"width":w,"height":h}).to_string(),
        )?;
    }
    if op.kind == 34 {
        // In the disposable preview, make this definition visible even when
        // editing the opposite parity. Never persist the override.
        for other in 0..3 {
            if other != op.b && find(&core, s, head, other)?.is_some() {
                core.delete_header_footer_native(s, head, other as u8)?;
            }
        }
        let (i, j) = find(&core, s, head, op.b)?.ok_or("쪽 범위 오류")?;
        match &mut core.document_mut().sections[s].paragraphs[i].controls[j] {
            Control::Header(h) => h.apply_to = HeaderFooterApply::Both,
            Control::Footer(h) => h.apply_to = HeaderFooterApply::Both,
            _ => unreachable!(),
        }
        return Ok(if xml {
            core.export_hwpx_native()?
        } else {
            core.export_hwp_with_adapter()?
        });
    }
    let expected = content(&core, s, head, op.b)?;
    let out = serialize(&core, s, xml)?;
    let check = load(&out)?;
    if content(&check, s, head, op.b)? != expected {
        return Err("그림 또는 필드 저장 검증 실패".into());
    }
    Ok(out)
}
// Update the displayed result of $F on Save As. The opening and closing field
// slots are outside the result; move later text and formatting by the delta.
pub fn rename(mut core: Core, s: usize, name: &str, xml: bool) -> Result<Vec<u8>> {
    let mut changed = false;
    for section in &mut core.document_mut().sections {
        for outer in &mut section.paragraphs {
            for c in &mut outer.controls {
                let ps = match c {
                    Control::Header(h) => &mut h.paragraphs,
                    Control::Footer(h) => &mut h.paragraphs,
                    _ => continue,
                };
                for p in ps {
                    let mut fields=p.field_ranges.iter().filter(|r|matches!(p.controls.get(r.control_idx),Some(Control::Field(f)) if path_field(f))).map(|r|(r.start_char_idx,r.end_char_idx,r.control_idx)).collect::<Vec<_>>();
                    fields.sort_unstable();
                    for (a, b, j) in fields.into_iter().rev() {
                        if a >= b || b > p.char_offsets.len() {
                            continue;
                        }
                        let old = p.text.chars().skip(a).take(b - a).collect::<String>();
                        if old == name {
                            continue;
                        }
                        let start = p.char_offsets[a];
                        let end = start + old.encode_utf16().count() as u32;
                        let delta =
                            name.encode_utf16().count() as i64 - old.encode_utf16().count() as i64;
                        let count = name.chars().count();
                        let shift = |v: u32| (v as i64 + delta) as u32;
                        let mut offset = start;
                        let offsets = name.chars().map(|ch| {
                            let at = offset;
                            offset += ch.len_utf16() as u32;
                            at
                        });
                        let byte = p.text.chars().take(a).map(char::len_utf8).sum::<usize>();
                        if p.text.get(byte..byte + old.len()) != Some(old.as_str()) {
                            return Err("필드 위치 오류".into());
                        }
                        p.text.replace_range(byte..byte + old.len(), name);
                        for v in &mut p.char_offsets[b..] {
                            *v = shift(*v);
                        }
                        p.char_offsets.splice(a..b, offsets);
                        for r in &mut p.field_ranges {
                            if r.control_idx == j {
                                r.end_char_idx = a + count;
                            } else if r.start_char_idx >= b {
                                r.start_char_idx = r.start_char_idx - (b - a) + count;
                                r.end_char_idx = r.end_char_idx - (b - a) + count;
                            }
                        }
                        for cs in &mut p.char_shapes {
                            if cs.start_pos >= end {
                                cs.start_pos = shift(cs.start_pos)
                            } else if cs.start_pos > start {
                                cs.start_pos = start
                            }
                        }
                        p.char_count = shift(p.char_count);
                        p.line_segs.clear();
                        section.raw_stream = None;
                        changed = true;
                    }
                }
            }
        }
    }
    if changed {
        serialize(&core, s, xml)
    } else {
        Ok(vec![])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed() {
        for xml in [false, true] {
            let op = Action {
                a: 1,
                ..Default::default()
            };
            let core = load(include_bytes!("../tests/folio.hwpx")).unwrap();
            let mut data =
                "⟦그림 +0 14.00×7.00⟧ 로고 ⟦쪽 번호⟧ / ⟦전체 쪽수⟧ ⟦파일 이름⟧\0test.hwpx\0"
                    .as_bytes()
                    .to_vec();
            let logo = include_bytes!("../tests/picture.png");
            data.extend((logo.len() as u32).to_le_bytes());
            data.extend(logo);
            let out = change(core, 0, op, &data, xml).unwrap();
            let doc = load(&out).unwrap();
            let svg = doc.render_page_svg_native(1).unwrap();
            assert!(
                svg.contains("<image ") && svg.contains(">2</text>") && svg.contains(">3</text>")
            );
            let renamed = rename(load(&out).unwrap(), 0, "김문서.hwp", xml).unwrap();
            let new_doc = load(&renamed).unwrap();
            assert!(new_doc
                .render_page_svg_native(0)
                .unwrap()
                .contains(">김</text>"));
            let label = content(&doc, 0, true, 0).unwrap().unwrap();
            assert_eq!(
                label,
                "⟦그림 1 14.00×7.00⟧ 로고 ⟦쪽 번호⟧ / ⟦전체 쪽수⟧ ⟦파일 이름⟧"
            );
            let edited = label.replace("14.00", "17.00").replace("로고", "수정") + "\0test.hwpx\0";
            let out = change(doc, 0, op, edited.as_bytes(), xml).unwrap();
            assert!(content(&load(&out).unwrap(), 0, true, 0)
                .unwrap()
                .unwrap()
                .contains("17.00"));
        }
    }
}
#[test]
fn isolated_controls() {
    for xml in [false, true] {
        let op = Action {
            a: 0,
            ..Default::default()
        };
        let mut doc = load(include_bytes!("../tests/fields.hwpx")).unwrap();
        for label in [
            "⟦그림 1 14.00×7.00⟧",
            "⟦쪽 번호⟧",
            "⟦전체 쪽수⟧",
            "⟦파일 이름⟧",
            "⟦쪽 번호⟧⟦전체 쪽수⟧",
            "⟦파일 이름⟧ · ⟦쪽 번호⟧",
            "본문만",
        ] {
            let data = format!("{label}\0fields.hwpx\0");
            let out = change(doc, 0, op, data.as_bytes(), xml)
                .unwrap_or_else(|e| panic!("{label} {xml}: {e}"));
            doc = load(&out).unwrap();
            assert_eq!(content(&doc, 0, false, 0).unwrap().as_deref(), Some(label));
        }
    }
}
#[test]
fn guest_bands() {
    for file in [
        include_bytes!("../tests/fields.hwpx").as_slice(),
        include_bytes!("../tests/fields.hwp").as_slice(),
    ] {
        let core = load(file).unwrap();
        assert_eq!(core.page_count(), 3);
        let head = content(&core, 0, true, 0).unwrap().unwrap();
        for token in [
            "⟦그림 1 18.00×7.00⟧",
            "⟦파일 이름⟧",
            "⟦쪽 번호⟧",
            "⟦전체 쪽수⟧",
        ] {
            assert!(head.contains(token), "{head}");
        }
        let foot = content(&core, 0, false, 0).unwrap().unwrap();
        assert!(foot.contains("⟦그림 1 14.00×7.00⟧") && foot.contains("⟦쪽 번호⟧"));
        for i in 0..3 {
            let svg = core.render_page_svg_native(i).unwrap();
            assert_eq!(svg.matches("<image ").count(), 2);
        }
    }
}
