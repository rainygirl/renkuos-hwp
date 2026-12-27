use super::*;
use serde_json::json;
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Action {
    pub kind: u32,
    pub para: u32,
    pub index: u32,
    pub cell: u32,
    pub a: u32,
    pub b: u32,
    pub value: *const u8,
    pub len: usize,
}
pub type List = extern "C" fn(*mut u8, *const Action);
pub fn list(core: &Core, s: usize, mut emit: impl FnMut(Action, &str)) -> Result<()> {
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
            let mut r = Action {
                para: i as u32,
                index: j as u32,
                ..Default::default()
            };
            match c {
                Control::Table(t) => {
                    r.kind = 3;
                    r.a = t.row_count as u32;
                    r.b = t.col_count as u32;
                    emit(r, "");
                    for (k, cell) in t.cells.iter().enumerate() {
                        r.kind = 4;
                        r.cell = k as u32;
                        r.a = cell.row as u32 + 1;
                        r.b = cell.col as u32 + 1;
                        let text = cell
                            .paragraphs
                            .iter()
                            .map(|p| p.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        emit(r, &text);
                    }
                }
                Control::Equation(e) => {
                    r.kind = 5;
                    r.a = e.font_size;
                    emit(r, &e.script);
                }
                Control::Picture(pic) => {
                    r.kind = 6;
                    r.a = pic.common.width;
                    r.b = pic.common.height;
                    emit(r, "");
                }
                _ => {}
            }
        }
    }
    Ok(())
}
fn move_group(
    core: &mut Core,
    s: usize,
    items: &[Action],
    target: usize,
    offset: usize,
) -> Result<()> {
    use rhwp::document_core::inline_control::{
        InlineControlAddress, InlineControlCaret, InlineControlOwner,
    };
    let owner = |paragraph_index| InlineControlOwner::Body {
        section_index: s,
        paragraph_index,
        cell_path: vec![],
    };
    if items.iter().any(|a| a.para as usize == target) {
        return Err("선택한 개체가 없는 다른 문단에 놓으세요.".into());
    }
    // Insert from the end at one caret. Earlier source indices stay valid.
    for item in items.iter().rev() {
        core.move_inline_control_native(
            &InlineControlAddress {
                owner: owner(item.para as usize),
                control_index: item.index as usize,
            },
            &InlineControlCaret {
                owner: owner(target),
                char_offset: offset,
            },
        )?;
    }
    Ok(())
}

fn group(core: &mut Core, s: usize, r: Action, data: &[u8]) -> Result<()> {
    let count = r.para as usize;
    if !(1..=256).contains(&count) || data.len() < count * 4 {
        return Err("개체 선택 범위 오류".into());
    }
    let (ids, payload) = data.split_at(count * 4);
    let mut entries = vec![];
    list(core, s, |a, _| entries.push(a))?;
    let mut items = vec![];
    for bytes in ids.chunks_exact(4) {
        let id = u32::from_le_bytes(bytes.try_into()?)
            .checked_sub(3)
            .ok_or("그림 번호 오류")?;
        let a = entries
            .get(id as usize)
            .filter(|a| a.kind == 6 || (r.kind != 18 && matches!(a.kind, 3 | 5)))
            .ok_or("선택한 그림을 찾을 수 없습니다.")?;
        items.push(*a);
    }
    items.sort_by_key(|a| (a.para, a.index));
    items.dedup_by_key(|a| (a.para, a.index));
    if items.len() != count {
        return Err("중복된 개체 번호".into());
    }
    if r.kind == 67 {
        for item in items.into_iter().rev() {
            modify(core, s, Action { kind: 11, ..item }, &[])?;
        }
    } else if r.kind == 18 {
        for item in items {
            modify(core, s, Action { kind: 16, ..item }, payload)?;
        }
    } else {
        let pos: serde_json::Value = serde_json::from_str(&core.hit_test_native(
            r.cell,
            r.a as f64 / 100.,
            r.b as f64 / 100.,
        )?)?;
        if pos["sectionIndex"].as_u64() != Some(s as u64) || pos["controlIndex"].is_number() {
            return Err("같은 구역의 본문에 놓으세요.".into());
        }
        move_group(
            core,
            s,
            &items,
            pos["paragraphIndex"].as_u64().ok_or("문단 오류")? as usize,
            pos["charOffset"].as_u64().ok_or("본문 위치 오류")? as usize,
        )?;
    }
    Ok(())
}
pub fn modify(core: &mut Core, s: usize, r: Action, data: &[u8]) -> Result<Option<u32>> {
    if matches!(r.kind, 18 | 19 | 67) {
        group(core, s, r, data)?;
        return Ok(None);
    }
    if matches!(r.kind,43..=47|51..=53|55..=60|62..=64) {
        commands::edit(core, s, r, data)?;
        return Ok(None);
    }
    let mut created = None;
    let address = |json: &str| -> Result<(u32, u32)> {
        let v: serde_json::Value = serde_json::from_str(json)?;
        Ok((
            v["paraIdx"].as_u64().unwrap_or(r.para as u64) as u32,
            v["controlIdx"].as_u64().ok_or("개체 위치 오류")? as u32,
        ))
    };
    let (i, j, k) = (r.para as usize, r.index as usize, r.cell as usize);
    let p = core
        .document()
        .sections
        .get(s)
        .and_then(|sec| sec.paragraphs.get(i))
        .ok_or("문단 오류")?;
    // rHWP can paint two controls at the same origin in an empty host
    // paragraph. Give a second object its own line, without splitting the first.
    if matches!(r.kind, 5 | 6)
        && p.controls.iter().any(|c| {
            matches!(
                c,
                Control::Table(_) | Control::Picture(_) | Control::Equation(_)
            )
        })
    {
        core.insert_paragraph_native(s, i + 1)?;
        return modify(
            core,
            s,
            Action {
                para: r.para + 1,
                cell: 0,
                ..r
            },
            data,
        );
    }
    let c = p.controls.get(j);
    let (a, b) = (r.a, r.b);
    let off = k.min(p.text.chars().count());
    match r.kind {
        3 => {
            if a == 0 || b == 0 || a > 100 || b > 50 || a * b > 1000 {
                return Err("행 1~100, 열 1~50, 최대 1000셀입니다.".into());
            }
            created = Some(address(
                &core.create_table_native(s, i, off, a as u16, b as u16)?,
            )?);
            if let Some((para, ctrl)) = created {
                core.set_table_properties_native(
                    s,
                    para as usize,
                    ctrl as usize,
                    r#"{"pageBreak":2}"#,
                )?;
            }
        }
        4 => {
            let Some(Control::Table(t)) = c else {
                return Err("표를 찾을 수 없습니다.".into());
            };
            let cell = t.cells.get(k).ok_or("셀을 찾을 수 없습니다.")?;
            if cell.paragraphs.iter().any(|p| !p.controls.is_empty()) {
                return Err("개체가 있는 셀의 교체는 지원하지 않습니다.".into());
            }
            let previous = cell.paragraphs.len();
            let count = cell.paragraphs.iter().map(|p| p.text.chars().count()).sum();
            let value = str::from_utf8(data)?;
            for n in (1..previous).rev() {
                core.merge_paragraph_in_cell_native(s, i, j, k, n)?;
            }
            if count > 0 {
                core.delete_text_in_cell_native(s, i, j, k, 0, 0, count)?;
            }
            let mut pos = 0;
            for (n, line) in value.split('\n').enumerate() {
                if n > 0 {
                    core.split_paragraph_in_cell_native(s, i, j, k, n - 1, pos, None)?;
                }
                if !line.is_empty() {
                    core.insert_text_in_cell_native(s, i, j, k, n, 0, line)?;
                }
                pos = line.chars().count();
            }
        }
        5 | 15 => {
            let script = str::from_utf8(data)?;
            if script.trim().is_empty() || script.len() > 16384 || !(100..=20000).contains(&a) {
                return Err("수식과 글자 크기(1~200pt)를 확인하세요.".into());
            }
            if r.kind == 5 {
                created = Some(address(
                    &core.insert_equation_native(s, i, off, script, a, 0)?,
                )?);
            } else {
                core.set_equation_properties_native(
                    s,
                    i,
                    j,
                    None,
                    None,
                    &json!({"script":script,"fontSize":a}).to_string(),
                )?;
            }
        }
        6 | 16 | 17 => {
            if a > 300000 || b > 300000 {
                return Err("그림이 너무 큽니다.".into());
            }
            if r.kind == 17 {
                if a == 0 || b == 0 {
                    return Err("그림 폭과 높이를 입력하세요.".into());
                }
                core.set_picture_properties_native(
                    s,
                    i,
                    j,
                    &json!({"width":a,"height":b}).to_string(),
                )?;
            } else {
                let ext = match image::guess_format(data)? {
                    image::ImageFormat::Png => "png",
                    image::ImageFormat::Jpeg => "jpg",
                    _ => return Err("PNG 또는 JPEG를 선택하세요.".into()),
                };
                let (w, h) = image::ImageReader::new(std::io::Cursor::new(data))
                    .with_guessed_format()?
                    .into_dimensions()?;
                if w == 0 || h == 0 || w as u64 * h as u64 > 40000000 {
                    return Err("그림 해상도 한도 초과".into());
                }
                if r.kind == 6 {
                    let width = if a == 0 { (w * 75).min(36000) } else { a };
                    let height = if b == 0 {
                        (width as u64 * h as u64 / w as u64).max(1) as u32
                    } else {
                        b
                    };
                    if height > 300000 {
                        return Err("그림 높이를 줄이세요.".into());
                    }
                    let inserted = core.insert_picture_native(
                        s,
                        i,
                        off,
                        &[],
                        data,
                        width,
                        height,
                        w,
                        h,
                        ext,
                        "",
                        None,
                        None,
                    )?;
                    created = Some(address(&inserted)?);
                    let ctrl = created.unwrap().1 as usize;
                    // Anchor at the insertion caret. Floating pictures otherwise
                    // default to the physical top-left corner of the paper.
                    core.set_picture_properties_native(s, i, ctrl, r#"{"treatAsChar":true}"#)?;
                } else {
                    core.assign_picture_image_native(s, i, &[], j, data, w, h, ext)?;
                    if a > 0 && b > 0 {
                        core.set_picture_properties_native(
                            s,
                            i,
                            j,
                            &json!({"width":a,"height":b}).to_string(),
                        )?;
                    }
                }
            }
        }
        7..=10 => {
            let Some(Control::Table(t)) = c else {
                return Err("표 오류".into());
            };
            let (rows, cols) = (t.row_count, t.col_count);
            if a == 0 || b == 0 || a > rows as u32 || b > cols as u32 {
                return Err("행과 열 번호를 확인하세요.".into());
            }
            let (row, col) = ((a - 1) as u16, (b - 1) as u16);
            match r.kind {
                7 => core.insert_table_row_native(s, i, j, row, true)?,
                8 => core.insert_table_column_native(s, i, j, col, true)?,
                9 if rows > 1 => core.delete_table_row_native(s, i, j, row)?,
                10 if cols > 1 => core.delete_table_column_native(s, i, j, col)?,
                _ => return Err("마지막 행 또는 열은 삭제할 수 없습니다.".into()),
            };
        }
        // The toolbar sends an inclusive, one-based rectangle in the grid.
        37..=39 | 41 | 42 | 48 | 49 | 65 => {
            let Some(Control::Table(t)) = c else {
                return Err("표 오류".into());
            };
            let (bottom, right) = (r.cell >> 16, r.cell & 65535);
            if a == 0
                || b == 0
                || bottom < a
                || right < b
                || bottom > t.row_count as u32
                || right > t.col_count as u32
            {
                return Err("셀 블록 범위를 확인하세요.".into());
            }
            let (top, left, bottom, right) = (
                (a - 1) as u16,
                (b - 1) as u16,
                (bottom - 1) as u16,
                (right - 1) as u16,
            );
            let mut selected = vec![];
            for v in &t.cells {
                let end_r = v.row.saturating_add(v.row_span).saturating_sub(1);
                let end_c = v.col.saturating_add(v.col_span).saturating_sub(1);
                if v.row > bottom || v.col > right || end_r < top || end_c < left {
                    continue;
                }
                if v.row < top || v.col < left || end_r > bottom || end_c > right {
                    return Err("병합 셀 전체를 선택하세요.".into());
                }
                selected.push((v.row, v.col, v.row_span > 1 || v.col_span > 1));
            }
            if selected.is_empty() {
                return Err("셀을 선택하세요.".into());
            }
            match r.kind {
                41 | 42 => {
                    use rhwp::model::table::CellSizeAxis;
                    let axis = if r.kind == 41 {
                        CellSizeAxis::Width
                    } else {
                        CellSizeAxis::Height
                    };
                    core.equalize_table_cell_sizes_native(
                        s,
                        i,
                        j,
                        (top, left, bottom, right),
                        axis,
                    )?;
                }
                65 => {
                    let properties = str::from_utf8(data)?;
                    let ids: Vec<_> = t
                        .cells
                        .iter()
                        .enumerate()
                        .filter_map(|(k, v)| {
                            (v.row >= top && v.row <= bottom && v.col >= left && v.col <= right)
                                .then_some(k)
                        })
                        .collect();
                    for k in ids {
                        core.set_cell_properties_native(s, i, j, k, properties)?;
                    }
                }
                48 | 49 => {
                    let rows: Vec<Vec<&str>> = str::from_utf8(data)?
                        .split('\n')
                        .map(|v| v.split('\t').collect())
                        .collect();
                    let fill = rows.len() == 1 && rows[0].len() == 1;
                    if !fill
                        && (rows.len() != usize::from(bottom - top + 1)
                            || rows
                                .iter()
                                .any(|v| v.len() != usize::from(right - left + 1))
                            || selected.iter().any(|v| v.2))
                    {
                        return Err(
                            "붙여넣을 행·열 수와 같은 크기의 병합되지 않은 블록을 선택하세요."
                                .into(),
                        );
                    }
                    let edits = t
                        .cells
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| {
                            v.row >= top && v.row <= bottom && v.col >= left && v.col <= right
                        })
                        .map(|(k, v)| {
                            (
                                k,
                                if fill {
                                    rows[0][0]
                                } else {
                                    rows[(v.row - top) as usize][(v.col - left) as usize]
                                },
                            )
                        })
                        .collect::<Vec<_>>();
                    for (k, text) in edits {
                        modify(
                            core,
                            s,
                            Action {
                                kind: 4,
                                cell: k as u32,
                                ..r
                            },
                            text.as_bytes(),
                        )?;
                    }
                }
                37 => {
                    if selected.len() < 2 {
                        return Err("두 셀 이상을 드래그해 선택하세요.".into());
                    }
                    core.merge_table_cells_native(s, i, j, top, left, bottom, right)?;
                }
                38 => {
                    selected.retain(|v| v.2);
                    if selected.is_empty() {
                        return Err("합쳐진 셀을 선택하세요.".into());
                    }
                    for (row, col, _) in selected.into_iter().rev() {
                        core.split_table_cell_native(s, i, j, row, col)?;
                    }
                }
                _ => {
                    let input = str::from_utf8(data)?;
                    let (dimensions, ratio) = input
                        .split_once('@')
                        .map_or((input, None), |(d, x)| (d, Some(x)));
                    let (rows, cols) = dimensions
                        .split_once(' ')
                        .ok_or("나눌 줄과 칸 수를 입력하세요.")?;
                    let (rows, cols) = (
                        rows.parse::<u16>().unwrap_or(0),
                        cols.parse::<u16>().unwrap_or(0),
                    );
                    if !(1..=100).contains(&rows)
                        || !(1..=50).contains(&cols)
                        || (rows == 1 && cols == 1)
                        || selected.len() * (rows as usize) * (cols as usize) > 1000
                    {
                        return Err(
                            "줄 1~100, 칸 1~50 범위에서 2~1000개 셀로 나눌 수 있습니다.".into()
                        );
                    }
                    let widths = t.get_column_widths();
                    let heights = t.get_row_heights();
                    core.split_table_cells_in_range_native(
                        s, i, j, top, left, bottom, right, rows, cols, true,
                    )?;
                    if let Some(raw) = ratio {
                        let ratio = raw.parse::<i64>()?;
                        if selected.len() != 1
                            || !matches!((rows, cols), (2, 1) | (1, 2))
                            || !(1..1000).contains(&ratio)
                        {
                            return Err("분할 위치를 확인하세요.".into());
                        }
                        let Control::Table(table) =
                            &core.document().sections[s].paragraphs[i].controls[j]
                        else {
                            return Err("표 위치 오류".into());
                        };
                        let at = |row, col| {
                            table
                                .cells
                                .iter()
                                .enumerate()
                                .find(|(_, v)| v.row == row && v.col == col)
                                .ok_or("나눈 셀을 찾지 못했습니다.")
                        };
                        let (k, first) = at(top, left)?;
                        let (k2, second) = at(
                            if rows == 2 { top + first.row_span } else { top },
                            if cols == 2 {
                                left + first.col_span
                            } else {
                                left
                            },
                        )?;
                        let size = |v: &rhwp::model::table::Cell| {
                            i64::from(if rows == 2 { v.height } else { v.width })
                        };
                        let span = size(first) + size(second);
                        let min = if rows == 2 { 400 } else { 600 };
                        if span > 2 * min {
                            let delta = (span * ratio / 1000).clamp(min, span - min) - size(first);
                            let (dx, dy) = if rows == 2 { (0, delta) } else { (delta, 0) };
                            let changes = json!([{"cellIdx":k,"widthDelta":dx,"heightDelta":dy},{"cellIdx":k2,"widthDelta":-dx,"heightDelta":-dy}]);
                            core.resize_table_cells_by_cell_path_native(
                                s,
                                i,
                                &[(j, 0, 0)],
                                &changes.to_string(),
                            )?;
                        }
                    }
                    references::split(core, s, i, j, &widths, &heights)?;
                }
            }
        }
        35 => {
            let Some(Control::Table(t)) = c else {
                return Err("표 오류".into());
            };
            let selected = t.cells.get(k).ok_or("셀 오류")?;
            let mut changes = vec![];
            let delta = a as i32 as i64;
            // A column divider transfers width between adjacent tracks. A
            // merged cell spanning both tracks therefore keeps its width.
            // A row drag grows the last row above the edge and shifts the rest.
            let right = selected.col as usize + selected.col_span as usize;
            let bottom = selected.row as usize + selected.row_span as usize;
            let valid =
                |size: u32, change: i64, min| (min..=300000).contains(&(size as i64 + change));
            let ok = match b {
                1 => {
                    let w = t.get_column_widths();
                    right > 0
                        && right <= w.len()
                        && valid(w[right - 1], delta, 600)
                        && (right == w.len() || valid(w[right], -delta, 600))
                }
                2 => {
                    let h = t.get_row_heights();
                    bottom > 0 && bottom <= h.len() && valid(h[bottom - 1], delta, 400)
                }
                _ => false,
            };
            if !ok {
                return Err("행 또는 열의 크기 범위를 벗어났습니다.".into());
            }
            for (idx, cell) in t.cells.iter().enumerate() {
                let col = cell.col as usize;
                let row = cell.row as usize;
                let dx = if b == 1 && col + cell.col_span as usize == right {
                    delta
                } else if b == 1 && col == right {
                    -delta
                } else {
                    0
                };
                let dy = if b == 2 && row < bottom && row + cell.row_span as usize >= bottom {
                    delta
                } else {
                    0
                };
                if dx != 0 || dy != 0 {
                    if (dx != 0 && !(600..=300000).contains(&(cell.width as i64 + dx)))
                        || (dy != 0 && !(400..=300000).contains(&(cell.height as i64 + dy)))
                    {
                        return Err("셀 크기 범위를 벗어났습니다.".into());
                    }
                    changes.push(json!({"cellIdx":idx,"widthDelta":dx,"heightDelta":dy}));
                }
            }
            core.resize_table_cells_by_cell_path_native(
                s,
                i,
                &[(j, 0, 0)],
                &serde_json::to_string(&changes)?,
            )?;
        }
        36 => {
            use rhwp::document_core::inline_control::{
                InlineControlAddress, InlineControlCaret, InlineControlOwner,
            };
            let pos: serde_json::Value = serde_json::from_str(&core.hit_test_native(
                r.cell,
                a as f64 / 100.,
                b as f64 / 100.,
            )?)?;
            if pos["sectionIndex"].as_u64() != Some(s as u64) || pos["controlIndex"].is_number() {
                return Err("같은 구역의 본문에 놓으세요.".into());
            }
            let target = pos["paragraphIndex"].as_u64().ok_or("본문 위치 오류")? as usize;
            if let Some(dest) = core.document().sections[s].paragraphs.get(target) {
                if dest.controls.iter().enumerate().any(|(n, c)| {
                    (target != i || n != j)
                        && matches!(
                            c,
                            Control::Table(_) | Control::Picture(_) | Control::Equation(_)
                        )
                }) {
                    return Err(
                        "다른 개체와 겹칠 수 있습니다. 개체가 없는 본문 문단으로 옮기세요.".into(),
                    );
                }
            }
            let owner = |paragraph_index| InlineControlOwner::Body {
                section_index: s,
                paragraph_index,
                cell_path: vec![],
            };
            core.move_inline_control_native(
                &InlineControlAddress {
                    owner: owner(i),
                    control_index: j,
                },
                &InlineControlCaret {
                    owner: owner(target),
                    char_offset: pos["charOffset"].as_u64().ok_or("본문 위치 오류")? as usize,
                },
            )?;
        }
        11 => {
            match c {
                Some(Control::Table(_)) => core.delete_control_native(s, i, j)?,
                Some(Control::Equation(_)) => core.delete_equation_control_native(s, i, j)?,
                Some(Control::Picture(_)) => core.delete_picture_control_native(s, i, j)?,
                _ => return Err("개체 오류".into()),
            };
        }
        _ => return Err("알 수 없는 편집 요청".into()),
    }
    // The engine can split the paragraph when creating a table.
    // Return its actual first cell id instead of guessing from the input caret.
    let mut result = None;
    if let Some(addr) = created {
        let mut id = 3;
        list(core, s, |item, _| {
            if (item.para, item.index) == addr
                && item.kind == if r.kind == 3 { 4 } else { r.kind }
                && item.cell == 0
            {
                result = Some(id);
            }
            id += 1;
        })?;
    }
    Ok(result)
}

// Object ids share the order used by list() and the cell text adapter.
// Geometry is in hundredths of a print pixel, just like the caret marks.
pub fn bounds(core: &Core, s: usize, page: u32, mut send: impl FnMut(Action)) -> Result<()> {
    walk(core, s, page, false, |m, _| {
        if m.kind <= 62 {
            send(m)
        }
    })
}
pub fn geometry(core: &Core, s: usize, page: u32, send: impl FnMut(Action, &str)) -> Result<()> {
    walk(core, s, page, true, send)
}
fn walk(
    core: &Core,
    s: usize,
    page: u32,
    detail: bool,
    mut send: impl FnMut(Action, &str),
) -> Result<()> {
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType as T};
    let mut ids = std::collections::HashMap::new();
    list(core, s, |a, _| {
        let id = 3 + ids.len() as u32;
        ids.insert((a.para as usize, a.index as usize, a.kind, a.cell), id);
    })?;
    if ids.is_empty() {
        return Ok(());
    }
    let tree = core.build_page_render_tree(page)?;
    let mut stack: Vec<(&RenderNode, Option<(usize, usize)>)> = vec![(&tree.root, None)];
    while let Some((node, mut table)) = stack.pop() {
        if !node.visible {
            continue;
        }
        let addr = match &node.node_type {
            T::Header | T::Footer | T::MasterPage => continue,
            T::Image(v) if table.is_none() => {
                Some((v.section_index, v.para_index, v.control_index, 6, 0))
            }
            T::Equation(v) if table.is_none() && v.cell_index.is_none() => {
                Some((v.section_index, v.para_index, v.control_index, 5, 0))
            }
            T::Table(v) => {
                if table.is_some() || v.section_index != Some(s) {
                    continue;
                }
                table = v.para_index.zip(v.control_index);
                None
            }
            T::TableCell(v) => {
                let Some((p, c)) = table else { continue };
                let Some(Control::Table(t)) = core.document().sections[s]
                    .paragraphs
                    .get(p)
                    .and_then(|p| p.controls.get(c))
                else {
                    continue;
                };
                let Some(k) = v.model_cell_index.or_else(|| {
                    t.cells
                        .iter()
                        .position(|cell| cell.row == v.row && cell.col == v.col)
                        .map(|x| x as u32)
                }) else {
                    continue;
                };
                Some((Some(s), Some(p), Some(c), 4, k))
            }
            _ => None,
        };
        if let Some((Some(sec), Some(p), Some(c), kind, k)) = addr {
            if sec == s {
                if let Some(&id) = ids.get(&(p, c, kind, k)) {
                    let frame = node.print_bbox.as_ref().unwrap_or(&node.bbox);
                    // The SVG backend paints the layout at natural width.
                    // The stored frame reserves flow space. It may be smaller
                    // and the root can have a non-zero baseline correction.
                    let ink;
                    let b = if let T::Equation(eq) = &node.node_type {
                        let root = &eq.layout_box;
                        let mut sy = 1.;
                        if frame.height > 0. && frame.height < eq.font_size && root.height > 0. {
                            let ratio = frame.height / root.height;
                            if (ratio - 1.).abs() > 0.01 {
                                sy = ratio
                            }
                        }
                        ink = rhwp::renderer::render_tree::BoundingBox::new(
                            frame.x + root.x,
                            frame.y + root.y * sy,
                            root.width,
                            root.height * sy,
                        );
                        &ink
                    } else {
                        frame
                    };
                    let px = |v: f64| (100. * v).round() as u32;
                    let mut label = String::new();
                    if detail && kind == 4 {
                        let Control::Table(t) =
                            &core.document().sections[s].paragraphs[p].controls[c]
                        else {
                            continue;
                        };
                        let Some(v) = t.cells.get(k as usize) else {
                            continue;
                        };
                        extra::nested_marks(node, v, &format!("{p} {c} {k}"), id, &mut send);
                        label = format!(
                            "{p} {c} {} {} {} {}",
                            v.row as u32 + 1,
                            v.col as u32 + 1,
                            v.row as u32 + v.row_span as u32,
                            v.col as u32 + v.col_span as u32
                        );
                    }
                    send(
                        Action {
                            kind: 66 - kind,
                            para: px(b.x),
                            index: px(b.y),
                            cell: px(b.width),
                            a: px(b.height),
                            b: id,
                            value: b"".as_ptr(),
                            len: 0,
                        },
                        &label,
                    );
                    if let (true, T::Equation(v)) = (detail, &node.node_type) {
                        if let Some(Control::Equation(eq)) = core.document().sections[s]
                            .paragraphs
                            .get(p)
                            .and_then(|p| p.controls.get(c))
                        {
                            fraction::parts(id, &eq.script, &v.layout_box, b, &mut send);
                        }
                    }
                }
            }
        }
        stack.extend(node.children.iter().rev().map(|child| (child, table)));
    }
    Ok(())
}
#[test]
fn object_handles() {
    let core = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
    let mut marks = vec![];
    bounds(&core, 0, 0, |m| marks.push(m.kind)).unwrap();
    marks.sort();
    assert_eq!(marks, [60, 61, 62, 62, 62, 62]);
}
#[test]
fn resize_and_reopen() {
    for hwpx in [true, false] {
        let mut doc = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
        let mut table = Action::default();
        list(&doc, 0, |a, _| {
            if a.kind == 3 {
                table = a
            }
        })
        .unwrap();
        let widths = |doc: &Core| {
            let Control::Table(t) = &doc.document().sections[0].paragraphs[table.para as usize]
                .controls[table.index as usize]
            else {
                panic!()
            };
            t.cells
                .iter()
                .map(|c| (c.width, c.height))
                .collect::<Vec<_>>()
        };
        let before = widths(&doc);
        for b in [1, 2] {
            modify(
                &mut doc,
                0,
                Action {
                    kind: 35,
                    a: 500,
                    b,
                    ..table
                },
                &[],
            )
            .unwrap();
        }
        let saved = serialize(&doc, 0, hwpx).unwrap();
        let after = widths(&load(&saved).unwrap());
        for k in 0..4 {
            assert_eq!(
                after[k].0,
                if k % 2 == 0 {
                    before[k].0 + 500
                } else {
                    before[k].0 - 500
                }
            );
            assert_eq!(after[k].1, before[k].1 + if k < 2 { 500 } else { 0 });
        }
    }
}

#[test]
fn guest_objects() {
    let doc = load(include_bytes!("../tests/inline-objects.hwpx")).unwrap();
    let entries = signature(&doc, 0).unwrap();
    assert!(entries.iter().any(|e| e.0 == 3 && (e.1, e.2) == (3, 2)));
    assert!(entries.iter().any(|e| e.0 == 4 && e.3 == "QEMU"));
    assert!(entries.iter().any(|e| e.0 == 4 && e.3 == "123"));
    assert!(entries
        .iter()
        .any(|e| e.0 == 5 && e.3 == "{x^2 + 1} over {y}"));
    assert!(entries
        .iter()
        .any(|e| e.0 == 6 && e.1 > 28000 && e.2 > 10000));
    let mut marks = vec![];
    bounds(&doc, 0, 0, |a| marks.push(a)).unwrap();
    assert_eq!(marks.len(), 8);
    for m in marks.into_iter().filter(|m| m.kind != 62) {
        assert_eq!(
            layout::hit(&doc, 0, 0, m.para + m.cell / 2, m.index + m.a / 2)
                .unwrap()
                .size,
            -(m.b as i32)
        );
    }
}

#[test]
fn consecutive_objects() {
    for hwpx in [false, true] {
        let mut core = load(b"").unwrap();
        for (kind, value) in [
            (5, &b"x^2"[..]),
            (6, &include_bytes!("../tests/picture.png")[..]),
        ] {
            let op = Action {
                kind,
                a: if kind == 5 { 1400 } else { 0 },
                ..Default::default()
            };
            assert!(modify(&mut core, 0, op, value).unwrap().is_some());
            core = load(&serialize(&core, 0, hwpx).unwrap()).unwrap();
        }
        let mut boxes = vec![];
        bounds(&core, 0, 0, |a| boxes.push(a)).unwrap();
        boxes.sort_by_key(|m| m.index);
        assert_eq!(boxes.len(), 2);
        assert!(
            boxes[0].index + boxes[0].a <= boxes[1].index + 100,
            "{} {}",
            boxes[0].index + boxes[0].a,
            boxes[1].index
        );
    }
}

#[test]
fn merged_grid() {
    let mut doc = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
    let mut table = Action::default();
    list(&doc, 0, |a, _| {
        if a.kind == 3 {
            table = a
        }
    })
    .unwrap();
    let (p, c) = (table.para as usize, table.index as usize);
    doc.insert_table_column_native(0, p, c, 1, true).unwrap();
    doc.insert_table_row_native(0, p, c, 1, true).unwrap();
    let changes: Vec<_> = (0..9)
        .map(|i| json!({"cellIdx":i,"widthDelta":-7000,"heightDelta":500}))
        .collect();
    doc.resize_table_cells_by_cell_path_native(
        0,
        p,
        &[(c, 0, 0)],
        &serde_json::to_string(&changes).unwrap(),
    )
    .unwrap();
    doc.merge_table_cells_native(0, p, c, 0, 0, 0, 1).unwrap();
    doc.merge_table_cells_native(0, p, c, 1, 0, 2, 0).unwrap();
    let data = serialize(&doc, 0, true).unwrap();
    if let Ok(path) = std::env::var("MERGED_FIXTURE") {
        std::fs::write(path, &data).unwrap();
    }
    let cells = |doc: &Core| {
        let Control::Table(t) = &doc.document().sections[0].paragraphs[p].controls[c] else {
            panic!()
        };
        t.cells
            .iter()
            .map(|v| (v.row, v.col, v.row_span, v.col_span, v.width, v.height))
            .collect::<Vec<_>>()
    };
    let base = cells(&doc);
    for hwpx in [true, false] {
        let mut doc = load(&data).unwrap();
        for (row, col, b, d) in [
            (0, 0, 1, 600),
            (1, 0, 1, -200),
            (1, 1, 2, 400),
            (1, 0, 2, 500),
        ] {
            let k = base.iter().position(|v| (v.0, v.1) == (row, col)).unwrap();
            modify(
                &mut doc,
                0,
                Action {
                    kind: 35,
                    cell: k as u32,
                    a: d as u32,
                    b,
                    ..table
                },
                &[],
            )
            .unwrap();
        }
        let result = load(&serialize(&doc, 0, hwpx).unwrap()).unwrap();
        for (r, c, rs, cs, w, h) in cells(&result) {
            let old = base.iter().find(|v| (v.0, v.1) == (r, c)).unwrap();
            assert_eq!((rs, cs), (old.2, old.3));
            assert_eq!(
                w as i64 - old.4 as i64,
                match (c, cs) {
                    (0, 2) => 600,
                    (0, 1) => -200,
                    (1, 1) => 800,
                    _ => -600,
                }
            );
            assert_eq!(
                h as i64 - old.5 as i64,
                match (r, rs) {
                    (0, _) => 0,
                    (1, 2) => 900,
                    (1, 1) => 400,
                    _ => 500,
                }
            );
        }
    }
}

#[test]
fn guest_merged_fraction() {
    let doc = load(include_bytes!("../tests/grid-edited.hwpx")).unwrap();
    let mut table = Action::default();
    let mut script = String::new();
    list(&doc, 0, |a, text| match a.kind {
        3 => table = a,
        5 => script = text.to_owned(),
        _ => {}
    })
    .unwrap();
    assert_eq!(script, "{x^2 + 1} over {y + 2}");
    let Control::Table(t) =
        &doc.document().sections[0].paragraphs[table.para as usize].controls[table.index as usize]
    else {
        panic!()
    };
    let at = |r, c| t.cells.iter().find(|v| v.row == r && v.col == c).unwrap();
    assert_eq!(at(0, 0).col_span, 2);
    assert_eq!(at(1, 0).row_span, 2);
    assert_eq!(at(0, 0).width, at(1, 0).width + at(1, 1).width);
    assert_eq!(at(1, 0).height, at(1, 1).height + at(2, 1).height);
    assert_eq!(at(0, 0).width + at(0, 2).width, 41931);
    let mut parts = vec![];
    geometry(&doc, 0, 0, |m, _| {
        if matches!(m.kind, 63 | 64) {
            parts.push(m)
        }
    })
    .unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!((parts[0].kind, parts[1].kind), (63, 64));
    assert!((parts[0].index + parts[0].a).abs_diff(parts[1].index) <= 1);
}

#[test]
fn block_operations() {
    for hwpx in [false, true] {
        let mut doc = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
        let mut op = Action::default();
        list(&doc, 0, |a, _| {
            if a.kind == 3 {
                op = a
            }
        })
        .unwrap();
        modify(
            &mut doc,
            0,
            Action {
                kind: 4,
                cell: 1,
                ..op
            },
            "옆 칸".as_bytes(),
        )
        .unwrap();
        op.a = 1;
        op.b = 1;
        op.cell = (1 << 16) | 2;
        for (kind, count) in [(37, 3), (38, 4), (39, 6)] {
            op.kind = kind;
            modify(&mut doc, 0, op, b"2 1").unwrap();
            doc = load(&serialize(&doc, 0, hwpx).unwrap()).unwrap();
            let items = signature(&doc, 0).unwrap();
            assert!(items.iter().any(|v| v.0 == 4 && v.3.contains("옆 칸")));
            assert_eq!(items.iter().filter(|v| v.0 == 4).count(), count);
            assert!(items.iter().any(|v| v.0 == 4 && v.3.contains("한글")));
        }
    }
}

#[test]
fn guest_combined_edits() {
    for file in [
        include_bytes!("../tests/combined.hwpx").as_slice(),
        include_bytes!("../tests/combined.hwp").as_slice(),
    ] {
        let core = load(file).unwrap();
        let items = signature(&core, 0).unwrap();
        assert!(items.iter().any(|v| v.0 == 3 && v.1 == 2 && v.2 == 4));
        assert_eq!(items.iter().filter(|v| v.0 == 4).count(), 5);
        assert!(items
            .iter()
            .any(|v| v.0 == 5 && v.3 == "sqrt {{x_{k}^{3}} over {y^2 + 4}}"));
        let mut spans = vec![];
        geometry(&core, 0, 0, |m, label| {
            if m.kind == 62 {
                spans.push(label.to_string())
            }
        })
        .unwrap();
        assert!(spans.iter().any(|v| v.ends_with(" 1 1 1 4")));
    }
}
#[test]
fn guest_matrix_edits() {
    let core = load(include_bytes!("../tests/matrix.hwpx")).unwrap();
    let items = signature(&core, 0).unwrap();
    assert_eq!(
        items[0].3,
        "pmatrix {{a} over {b} & {x^2} # {sqrt {x^2 + y^2}} & {a} over {b^3}}"
    );
    let mut values = vec![];
    geometry(&core, 0, 0, |m, label| {
        if m.kind == 64 || m.kind == 65 {
            let v: Vec<usize> = label
                .split_whitespace()
                .map(|s| s.parse().unwrap())
                .collect();
            values.push(&items[0].3[v[0]..v[1]]);
        }
    })
    .unwrap();
    assert_eq!(values, ["b", "x^2 + y^2", "b^3"]);
}

#[test]
fn long_table() {
    let mut core = load(b"").unwrap();
    let id = modify(
        &mut core,
        0,
        Action {
            kind: 3,
            a: 76,
            b: 4,
            ..Default::default()
        },
        &[],
    )
    .unwrap()
    .unwrap();
    let mut t = Action::default();
    list(&core, 0, |a, _| {
        if a.kind == 3 {
            t = a
        }
    })
    .unwrap();
    let (p, c) = (t.para as usize, t.index as usize);
    for row in 0..76 {
        core.insert_text_in_cell_native(0, p, c, row * 4, 0, 0, &format!("R{:02}", row + 1))
            .unwrap();
    }
    let data = serialize(&core, 0, true).unwrap();
    if let Ok(path) = std::env::var("LONG_DOC") {
        std::fs::write(path, &data).unwrap();
    }
    let doc = load(&data).unwrap();
    assert!(doc.page_count() > 1);
    let mut seen = std::collections::HashSet::new();
    for page in 0..doc.page_count() {
        geometry(&doc, 0, page, |m, _| {
            if m.kind == 62 {
                seen.insert(m.b);
            }
        })
        .unwrap();
    }
    assert_eq!(seen.len(), 304);
    assert!(seen.contains(&(id + 303)));
}

#[test]
fn drawn_split() {
    let mut c = load(&[]).unwrap();
    c.create_table_ex_native(0, 0, 0, 1, 1, true, Some(&[20000]), Some(&[8000]))
        .unwrap();
    let mut grid = Action::default();
    list(&c, 0, |a, _| {
        if a.kind == 3 {
            grid = a
        }
    })
    .unwrap();
    modify(
        &mut c,
        0,
        Action {
            kind: 39,
            a: 1,
            b: 1,
            cell: 65537,
            ..grid
        },
        b"1 2@300",
    )
    .unwrap();
    for xml in [true, false] {
        let d = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        let Control::Table(t) =
            &d.document().sections[0].paragraphs[grid.para as usize].controls[grid.index as usize]
        else {
            panic!()
        };
        assert_eq!((t.cells[0].width, t.cells[1].width), (6000, 14000));
    }
}

#[test]
fn pictures24() {
    let png = |rgb| {
        let mut bytes = vec![];
        image::RgbImage::from_pixel(100, 55, image::Rgb(rgb))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    };
    for xml in [false, true] {
        let mut core = load(&[]).unwrap();
        update(
            &mut core,
            0,
            None,
            "그림 하나\n그림 둘\n여기에 놓기\n끝",
            &[],
        )
        .unwrap();
        for (i, color) in [[13, 91, 185], [35, 160, 82]].into_iter().enumerate() {
            modify(
                &mut core,
                0,
                Action {
                    kind: 6,
                    para: i as u32,
                    cell: 0,
                    ..Default::default()
                },
                &png(color),
            )
            .unwrap();
        }
        let base = serialize(&core, 0, xml).unwrap();
        let pics = |doc: &Core| {
            let mut v = vec![];
            list(doc, 0, |a, _| {
                if a.kind == 6 {
                    v.push(a)
                }
            })
            .unwrap();
            v
        };
        let ids = |doc: &Core| {
            pics(doc)
                .iter()
                .map(|a| {
                    match &doc.document().sections[0].paragraphs[a.para as usize].controls
                        [a.index as usize]
                    {
                        Control::Picture(p) => p.image_attr.bin_data_id,
                        _ => panic!(),
                    }
                })
                .collect::<Vec<_>>()
        };
        let mut doc = load(&base).unwrap();
        let items = pics(&doc);
        assert_eq!(items.len(), 2);
        let mut data = vec![];
        for id in [3u32, 4] {
            data.extend(id.to_le_bytes());
        }
        data.extend(png([193, 74, 34]));
        modify(
            &mut doc,
            0,
            Action {
                kind: 18,
                para: 2,
                ..Default::default()
            },
            &data,
        )
        .unwrap();
        let after = serialize(&doc, 0, xml).unwrap();
        assert_ne!(ids(&doc), ids(&load(&base).unwrap()));
        let marked = revisions::annotate(&after, &base).unwrap();
        let (y, n) = revisions::projections(&marked).unwrap().unwrap();
        let pixels = |d: &Core| {
            ids(d)
                .into_iter()
                .map(|id| d.document().bin_data_content[id as usize - 1].data.load())
                .collect::<Vec<_>>()
        };
        assert_eq!(pixels(&load(&y).unwrap()), pixels(&doc));
        assert_eq!(pixels(&load(&n).unwrap()), pixels(&load(&base).unwrap()));
        let mut doc = load(&base).unwrap();
        move_group(&mut doc, 0, &items, 2, 0).unwrap();
        let moved = serialize(&doc, 0, xml).unwrap();
        assert_eq!(
            pics(&load(&moved).unwrap())
                .iter()
                .map(|a| a.para)
                .collect::<Vec<_>>(),
            [2, 2]
        );
        let both = revisions::annotate(&moved, &base).unwrap();
        let (y, n) = revisions::projections(&both).unwrap().unwrap();
        verify(&load(&base).unwrap(), &load(&n).unwrap(), 0).unwrap();
        verify(&doc, &load(&y).unwrap(), 0).unwrap();
        if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
            for (name, bytes) in [("pictures", base), ("replaced", marked), ("moved", both)] {
                std::fs::write(
                    format!("{dir}/{name}24.{}", if xml { "hwpx" } else { "hwp" }),
                    bytes,
                )
                .unwrap();
            }
        }
    }
}

#[test]
fn selection25() {
    for xml in [false, true] {
        let mut c = load(&[]).unwrap();
        update(
            &mut c,
            0,
            None,
            "표 하나\n수식 하나\n표 둘\n수식 둘\n여기로 이동",
            &[],
        )
        .unwrap();
        for i in [3, 1] {
            c.insert_equation_native(0, i, 0, "x over y", 1700, 0)
                .unwrap();
        }
        for i in [2, 0] {
            c.create_table_native(0, i, 0, 1, 2).unwrap();
        }
        let src = serialize(&c, 0, xml).unwrap();
        if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
            std::fs::write(
                format!("{dir}/selection25.{}", if xml { "hwpx" } else { "hwp" }),
                &src,
            )
            .unwrap();
        }
        let mut d = load(&src).unwrap();
        let mut ids = vec![];
        let mut id = 3u32;
        list(&d, 0, |a, _| {
            if matches!(a.kind, 3 | 5) {
                ids.extend(id.to_le_bytes());
            }
            id += 1;
        })
        .unwrap();
        assert_eq!(ids.len(), 16);
        modify(
            &mut d,
            0,
            Action {
                kind: 67,
                para: 4,
                ..Default::default()
            },
            &ids,
        )
        .unwrap();
        assert!(
            signature(&load(&serialize(&d, 0, xml).unwrap()).unwrap(), 0)
                .unwrap()
                .is_empty()
        );
    }
}
