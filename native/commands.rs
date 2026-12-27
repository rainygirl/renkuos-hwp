// Operations whose input is a logical document position. None of these
// addresses use the repeated or fragmented cell boxes on the current page.
use super::*;
use serde_json::Value;
pub fn grid(core: &Core, s: usize, mut send: impl FnMut(Action, &str)) -> Result<()> {
    objects::list(core, s, |a, _| {
        if a.kind == 4 {
            if let Control::Table(t) =
                &core.document().sections[s].paragraphs[a.para as usize].controls[a.index as usize]
            {
                let v = &t.cells[a.cell as usize];
                send(a, &format!("{} {}", v.row_span, v.col_span));
                return;
            }
        }
        send(a, "")
    })
}

pub fn find(
    core: &Core,
    s: usize,
    q: &str,
    case: bool,
    mut send: impl FnMut(Action),
) -> Result<()> {
    if q.is_empty() {
        return Err("찾을 내용을 입력하세요.".into());
    }
    let hits: Vec<Value> = serde_json::from_str(&core.search_all_text_native(q, case, true)?)?;
    let mut ids = std::collections::HashMap::new();
    let mut id = 3;
    objects::list(core, s, |a, _| {
        if a.kind == 4 {
            ids.insert((a.para as usize, a.index as usize, a.cell as usize), id);
        }
        id += 1;
    })?;
    for (nth, h) in hits.iter().enumerate() {
        let n = |v: &Value| v.as_u64().map(|x| x as usize).ok_or("검색 위치 오류");
        if n(&h["sec"])? != s || h["equationControl"].is_number() || h["cellPath"].is_array() {
            continue;
        }
        let c = &h["cellContext"];
        let (region, cell, i) = if c.is_object() {
            let addr = (n(&c["parentPara"])?, n(&c["ctrlIdx"])?, n(&c["cellIdx"])?);
            let Some(&id) = ids.get(&addr) else { continue };
            (Some(addr), id, n(&c["cellPara"])?)
        } else {
            (None, 0, n(&h["para"])?)
        };
        let ps = surface::paragraphs(core, s, region)?;
        let start = n(&h["charOffset"])?;
        let a = surface::byte(ps, i, start)?;
        let b = surface::byte(ps, i, start + n(&h["length"])?)?;
        if b > a {
            send(Action {
                kind: 54,
                cell,
                a,
                b,
                index: nth as u32,
                value: b"".as_ptr(),
                ..Default::default()
            })
        }
    }
    Ok(())
}

pub fn bookmark(core: &Core, s: usize, name: &str) -> Result<(usize, usize, u32)> {
    let list: Vec<Value> = serde_json::from_str(&core.get_bookmarks_native()?)?;
    let v = list
        .iter()
        .find(|v| v["name"] == name && v["sec"].as_u64() == Some(s as u64))
        .ok_or("현재 구역에서 책갈피를 찾을 수 없습니다.")?;
    let p = v["para"].as_u64().ok_or("문단 오류")? as usize;
    let c = v["ctrlIdx"].as_u64().ok_or("책갈피 오류")? as usize;
    let offset = surface::byte(
        surface::paragraphs(core, s, None)?,
        p,
        v["start"].as_u64().ok_or("위치 오류")? as usize,
    )?;
    Ok((p, c, offset))
}
pub fn edit(core: &mut Core, s: usize, r: Action, data: &[u8]) -> Result<()> {
    let (i, j) = (r.para as usize, r.index as usize);
    match r.kind {
        43 => {
            core.fit_table_to_page_native(s, i, j)?;
        }
        44 => {
            core.split_table_native(s, i, j, r.a.checked_sub(1).ok_or("줄 오류")? as u16)?;
        }
        45 => {
            core.merge_table_with_next_native(s, i, j)?;
        }
        46 => {
            core.transpose_table_cells_in_place_native(s, i, j)?;
        }
        47 => {
            if r.a > 2 {
                return Err("쪽 나눔 설정 오류".into());
            }
            core.set_table_properties_native(
                s,
                i,
                j,
                &serde_json::json!({"pageBreak":r.a}).to_string(),
            )?;
        }
        57 | 58 => {
            let text = str::from_utf8(data)?;
            if text.trim().is_empty() {
                return Err("주석 내용을 입력하세요.".into());
            }
            let value = if r.kind == 57 {
                core.insert_footnote_native(s, i, r.cell as usize)?
            } else {
                core.insert_endnote_native(s, i, r.cell as usize)?
            };
            let v: Value = serde_json::from_str(&value)?;
            let idx = v["controlIdx"].as_u64().ok_or("주석 위치 오류")? as usize;
            core.insert_text_in_footnote_native(s, i, idx, 0, 0, text)?;
        }
        59 | 60 => {
            let name = str::from_utf8(data)?.trim();
            let result = if r.kind == 59 {
                core.add_bookmark_native(s, i, r.cell as usize, name)?
            } else {
                let (p, c, _) = bookmark(core, s, name)?;
                core.delete_bookmark_native(s, p, c)?
            };
            let v: Value = serde_json::from_str(&result)?;
            if v["ok"] == false {
                return Err(v["error"]
                    .as_str()
                    .unwrap_or("책갈피 오류")
                    .to_owned()
                    .into());
            }
        }
        62 => {
            use rhwp::document_core::hyperlink::HyperlinkTarget;
            let uri = str::from_utf8(data)?.trim();
            if !["https://", "http://", "mailto:"]
                .iter()
                .any(|p| uri.starts_with(p))
            {
                return Err("http:// 또는 https://, mailto:로 시작하는 주소를 입력하세요.".into());
            }
            if r.a <= r.cell {
                return Err("한 문단에서 연결할 글자를 선택하세요.".into());
            }
            core.insert_hyperlink_native(
                &HyperlinkTarget::body(s, i),
                r.cell as usize,
                r.a as usize,
                uri,
            )?;
        }
        63 | 64 => {
            let Some(Control::Table(t)) = core
                .document()
                .sections
                .get(s)
                .and_then(|s| s.paragraphs.get(i))
                .and_then(|p| p.controls.get(j))
            else {
                return Err("표 오류".into());
            };
            let ids = t
                .cells
                .iter()
                .enumerate()
                .filter_map(|(k, v)| (v.row == 0).then_some(k))
                .collect::<Vec<_>>();
            let enable = r.kind == 63;
            let split = enable && matches!(t.page_break, rhwp::model::table::TablePageBreak::None);
            for k in ids {
                core.set_cell_properties_native(
                    s,
                    i,
                    j,
                    k,
                    &serde_json::json!({"isHeader":enable}).to_string(),
                )?;
            }
            let mut props = serde_json::json!({"repeatHeader":enable});
            if split {
                props["pageBreak"] = 2.into();
            }
            core.set_table_properties_native(s, i, j, &props.to_string())?;
        }
        51 => {
            core.insert_page_break_native(s, i, r.cell as usize)?;
        }
        52 => {
            core.insert_column_break_native(s, i, r.cell as usize)?;
        }
        53 => {
            if !(1..=8).contains(&r.a) {
                return Err("단 수를 확인하세요.".into());
            }
            core.set_column_def_native(s, r.a as u16, 0, true, 850)?;
        }
        55 | 56 => {
            let (q, repl) = str::from_utf8(data)?
                .split_once('\0')
                .ok_or("바꾸기 오류")?;
            let mut hits = vec![];
            find(core, s, q, r.a != 0, |a| hits.push(a))?;
            if hits.is_empty() {
                return Err("찾는 내용이 없습니다.".into());
            }
            // Work backwards to keep byte offsets stable. Restrict replacement to
            // the same body and cell paragraphs exposed by the native editor.
            let mut cells = vec![];
            objects::list(core, s, |a, _| cells.push(a))?;
            for h in hits
                .into_iter()
                .rev()
                .filter(|h| r.kind == 56 || h.index == r.index)
            {
                let region = if h.cell > 0 {
                    let a = cells[(h.cell - 3) as usize];
                    Some((a.para as usize, a.index as usize, a.cell as usize))
                } else {
                    None
                };
                let ps = surface::paragraphs(core, s, region)?;
                let (p, l) = surface::locate(ps, h.a as usize);
                let (end, u) = surface::locate(ps, h.b as usize);
                if p != end || l >= u || repl.contains(['\n', '\r']) {
                    return Err("한 문단 안의 문자열만 바꿀 수 있습니다.".into());
                }
                if let Some((i, j, k)) = region {
                    core.delete_text_in_cell_native(s, i, j, k, p, l, u - l)?;
                    if !repl.is_empty() {
                        core.insert_text_in_cell_native(s, i, j, k, p, l, repl)?;
                    }
                } else {
                    core.delete_text_native(s, p, l, u - l)?;
                    if !repl.is_empty() {
                        core.insert_text_native(s, p, l, repl)?;
                    }
                }
            }
        }
        _ => return Err("지원하지 않는 작업".into()),
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn table(doc: &Core) -> Action {
        let mut t = Action::default();
        objects::list(doc, 0, |a, _| {
            if a.kind == 3 {
                t = a
            }
        })
        .unwrap();
        t
    }
    #[test]
    fn qemu_across_sheets() {
        for (data, expected, span) in [
            (
                include_bytes!("../tests/highlight.hwp").as_slice(),
                297,
                (4, 2),
            ),
            (
                include_bytes!("../tests/across.hwpx").as_slice(),
                297,
                (4, 2),
            ),
            (
                include_bytes!("../tests/across-split.hwpx").as_slice(),
                312,
                (1, 1),
            ),
        ] {
            let doc = load(data).unwrap();
            let t = table(&doc);
            let Control::Table(grid) =
                &doc.document().sections[0].paragraphs[t.para as usize].controls[t.index as usize]
            else {
                panic!()
            };
            assert_eq!(grid.cells.len(), expected);
            let start = grid
                .cells
                .iter()
                .find(|c| c.row == 48 && c.col == 0)
                .unwrap();
            assert_eq!((start.row_span, start.col_span), span);
            let text = signature(&doc, 0)
                .unwrap()
                .into_iter()
                .map(|v| v.3)
                .collect::<String>();
            for n in 1..=76 {
                assert_eq!(text.matches(&format!("R{n:02}")).count(), 1);
            }
            assert!(doc.page_count() > 1);
        }
    }
    #[test]
    fn repeated_and_colored() {
        for hwpx in [true, false] {
            let mut doc = load(include_bytes!("../tests/long.hwpx")).unwrap();
            let mut op = table(&doc);
            op.a = 1;
            op.kind = 47;
            objects::modify(&mut doc, 0, op, b"").unwrap();
            op.kind = 63;
            objects::modify(&mut doc, 0, op, b"").unwrap();
            op.kind = 65;
            op.a = 49;
            op.b = 1;
            op.cell = 52 << 16 | 2;
            objects::modify(
                &mut doc,
                0,
                op,
                br##"{"fillType":"solid","fillColor":"#dcecff","verticalAlign":2}"##,
            )
            .unwrap();
            let doc = load(&serialize(&doc, 0, hwpx).unwrap()).unwrap();
            let Control::Table(grid) = &doc.document().sections[0].paragraphs[op.para as usize]
                .controls[op.index as usize]
            else {
                panic!()
            };
            assert!(grid.repeat_header);
            assert!(matches!(
                grid.page_break,
                rhwp::model::table::TablePageBreak::CellBreak
            ));
            for c in &grid.cells {
                assert_eq!(c.is_header, c.row == 0);
                if (48..52).contains(&c.row) && c.col < 2 {
                    assert!(matches!(
                        c.vertical_align,
                        rhwp::model::table::VerticalAlign::Bottom
                    ));
                    assert_ne!(c.border_fill_id, grid.cells[5].border_fill_id);
                }
            }
        }
    }
    #[test]
    fn across_sheets() {
        for hwpx in [true, false] {
            let mut doc = load(include_bytes!("../tests/long.hwpx")).unwrap();
            let t = table(&doc);
            let mut cells = vec![];
            grid(&doc, 0, |a, _| cells.push(a)).unwrap();
            assert_eq!(cells.iter().filter(|a| a.kind == 4).count(), 304);
            let mut op = Action {
                a: 49,
                b: 1,
                cell: 52 << 16 | 2,
                ..t
            };
            let addr = (t.para as usize, t.index as usize);
            let cursor: Value = serde_json::from_str(
                &doc.get_cursor_rect_in_cell_native(0, addr.0, addr.1, 204, 0, 0)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(cursor["pageIndex"], 1);
            for action in [37, 38, 39] {
                op.kind = action;
                objects::modify(&mut doc, 0, op, b"1 2").unwrap();
                doc = load(&serialize(&doc, 0, hwpx).unwrap()).unwrap();
                let Control::Table(grid) =
                    &doc.document().sections[0].paragraphs[addr.0].controls[addr.1]
                else {
                    panic!()
                };
                let cell = grid
                    .cells
                    .iter()
                    .find(|c| c.row == 48 && c.col == 0)
                    .unwrap();
                assert_eq!(cell.row_span, if action == 37 { 4 } else { 1 });
                assert_eq!(
                    grid.cells.len(),
                    match action {
                        37 => 297,
                        38 => 304,
                        _ => 312,
                    }
                );
                let text = signature(&doc, 0)
                    .unwrap()
                    .into_iter()
                    .map(|v| v.3)
                    .collect::<String>();
                for n in 1..=76 {
                    assert_eq!(text.matches(&format!("R{n:02}")).count(), 1);
                }
                assert!(doc.page_count() > 1);
            }
        }
    }
    #[test]
    fn search_and_edit() {
        for hwpx in [false, true] {
            let mut doc = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
            let mut hits = vec![];
            find(&doc, 0, "편집", true, |v| hits.push(v)).unwrap();
            assert_eq!(hits.len(), 2);
            assert!(hits.iter().any(|v| v.cell > 0));
            edit(
                &mut doc,
                0,
                Action {
                    kind: 56,
                    ..Default::default()
                },
                "편집\0수정".as_bytes(),
            )
            .unwrap();
            let doc = load(&serialize(&doc, 0, hwpx).unwrap()).unwrap();
            hits.clear();
            find(&doc, 0, "수정", true, |v| hits.push(v)).unwrap();
            assert_eq!(hits.len(), 2);
        }
    }
    #[test]
    fn more_table_commands() {
        let mut doc = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
        let mut t = table(&doc);
        t.a = 1;
        t.b = 1;
        t.cell = 2 << 16 | 2;
        for kind in [49, 41, 42, 43, 46, 44, 45, 48] {
            t.kind = kind;
            if kind == 44 {
                t.a = 2;
            } else {
                t.a = 1;
            }
            let data = if kind == 49 {
                b"1\t2\n3\t4".as_slice()
            } else {
                b""
            };
            objects::modify(&mut doc, 0, t, data).unwrap_or_else(|e| panic!("{kind} {e}"));
            doc = load(&serialize(&doc, 0, true).unwrap()).unwrap();
            let values: Vec<_> = signature(&doc, 0)
                .unwrap()
                .into_iter()
                .filter(|v| v.0 == 4)
                .map(|v| v.3)
                .collect();
            if kind == 46 {
                assert_eq!(values, ["1", "3", "2", "4"])
            }
            if kind == 48 {
                assert_eq!(values, ["", "", "", ""])
            }
        }
    }
}

#[test]
fn inserted_commands() {
    for hwpx in [true, false] {
        for kind in [51, 52, 53, 57, 58, 59, 62] {
            let mut core = load(b"").unwrap();
            core.insert_text_native(0, 0, 0, "우리 문서").unwrap();
            let op = Action {
                kind,
                cell: 1,
                a: 3,
                ..Default::default()
            };
            let text = if kind == 62 {
                "https://example.org"
            } else {
                "본문"
            };
            objects::modify(&mut core, 0, op, text.as_bytes())
                .unwrap_or_else(|e| panic!("{kind} {e}"));
            let data = serialize(&core, 0, hwpx).unwrap_or_else(|e| panic!("{kind} {hwpx} {e}"));
            let mut doc = load(&data).unwrap();
            if kind == 59 {
                assert_eq!(bookmark(&doc, 0, "본문").unwrap().2, 3);
                edit(&mut doc, 0, Action { kind: 60, ..op }, text.as_bytes()).unwrap();
            }
            if kind == 51 {
                assert_eq!(doc.page_count(), 2)
            }
            if kind == 57 || kind == 58 {
                assert!(doc.document().sections[0].paragraphs[0]
                    .controls
                    .iter()
                    .any(|c| match c {
                        Control::Footnote(v) => v.paragraphs[0].text.contains("본문"),
                        Control::Endnote(v) => v.paragraphs[0].text.contains("본문"),
                        _ => false,
                    }));
            }
        }
    }
}
