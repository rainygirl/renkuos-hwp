use super::*;
use rhwp::model::table::Table;
use std::mem::swap;

// Sort complete rows inside the selected rectangle, keeping column geometry
// and the table's alternating borders at their original addresses.
fn sort(t: &mut Table, (top, left, bottom, right): (u16, u16, u16, u16), mode: &str) -> Result<()> {
    let columns = mode.starts_with("columns-");
    let mode = mode.strip_prefix("columns-").unwrap_or(mode);
    let (mode, keys) = mode.split_once(':').unwrap_or((mode, "1"));
    if !matches!(
        mode.strip_suffix("-header").unwrap_or(mode),
        "text-asc" | "text-desc" | "num-asc" | "num-desc"
    ) {
        return Err("정렬 순서 오류".into());
    }
    let (top, left, bottom, right) = if columns {
        (left, top, right, bottom)
    } else {
        (top, left, bottom, right)
    };
    let lookup = |r, c| {
        if columns {
            t.cell_index_at(c, r)
        } else {
            t.cell_index_at(r, c)
        }
    };
    let keys = keys
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(|key| {
            let (desc, key) = match key.as_bytes().first() {
                Some(b'-') => (true, &key[1..]),
                Some(b'+') => (false, &key[1..]),
                _ => (mode.contains("desc"), key),
            };
            let (numeric, key) = match key.as_bytes().first() {
                Some(b'n' | b'N') => (true, &key[1..]),
                Some(b't' | b'T') => (false, &key[1..]),
                _ => (mode.starts_with("num"), key),
            };
            let direction = match (numeric, desc) {
                (true, true) => "num-desc",
                (true, false) => "num-asc",
                (false, true) => "text-desc",
                (false, false) => "text-asc",
            };
            key.parse::<u16>()
                .ok()
                .filter(|v| *v > 0 && *v <= right - left)
                .map(|v| (left + (v - 1), direction))
                .ok_or("선택한 범위 안의 정렬 기준 번호를 입력하세요.")
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if keys.is_empty() {
        return Err("정렬 기준 번호가 필요합니다.".into());
    }
    // Take the transitive closure of vertical merges before moving any
    // contents. A header crossing multiple rows stays together as well.
    let mut rows = vec![];
    let mut pattern = None;
    let mut start = top;
    while start < bottom {
        let mut indices = vec![];
        let mut spans = vec![];
        let mut stop = start + 1;
        let mut r = start;
        while r < stop {
            let mut col = left;
            while col < right {
                let i = lookup(r, col).ok_or("빈 셀 주소입니다.")?;
                let cell = &t.cells[i];
                let (cr, cc, rs, cs) = if columns {
                    (cell.col, cell.row, cell.col_span, cell.row_span)
                } else {
                    (cell.row, cell.col, cell.row_span, cell.col_span)
                };
                if cr < start
                    || cr > r
                    || cc != col
                    || rs == 0
                    || rs > bottom - cr
                    || cs == 0
                    || cs > right - col
                {
                    return Err("병합 셀 전체가 포함되도록 선택하세요.".into());
                }
                if cr == r {
                    indices.push(i);
                    spans.push((r - start, col, rs, cs));
                    stop = stop.max(r + rs);
                }
                col += cs;
            }
            r += 1;
        }
        let first = start;
        let header = start == top && mode.ends_with("-header");
        start = stop;
        if header {
            continue;
        }
        if indices.is_empty() || pattern.get_or_insert_with(|| spans.clone()) != &spans {
            return Err("정렬할 줄 묶음마다 같은 병합 구조를 선택하세요.".into());
        }
        let mut values = vec![];
        for &(key, _) in &keys {
            let index = lookup(first, key).ok_or("정렬 기준 셀이 없습니다.")?;
            let key = t.cells[index]
                .paragraphs
                .iter()
                .map(|p| p.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            values.push(key);
        }
        rows.push((values, indices))
    }
    if rows.len() < 2 {
        return Err("정렬할 데이터 줄 또는 줄 묶음을 두 개 이상 선택하세요.".into());
    }
    let mut order: Vec<_> = (0..rows.len()).collect();
    // Stable sorts from the least significant key to the primary key.
    for key in (0..keys.len()).rev() {
        let values: Vec<_> = order.iter().map(|&i| (rows[i].0[key].clone(), i)).collect();
        order = sorted_indices(&values, keys[key].1)?
            .into_iter()
            .map(|i| values[i].1)
            .collect();
    }
    let mut values: Vec<_> = rows
        .iter()
        .map(|r| {
            r.1.iter()
                .map(|&i| std::mem::take(&mut t.cells[i].paragraphs))
                .collect::<Vec<_>>()
        })
        .collect();
    for (dst, src) in order.into_iter().enumerate() {
        for (&i, ps) in rows[dst].1.iter().zip(values[src].drain(..)) {
            t.cells[i].paragraphs = ps;
            t.cells[i].dirty_flag = true;
        }
    }
    Ok(())
}

fn transpose(t: &mut Table) -> Result<()> {
    let (nr, nc) = (t.col_count, t.row_count);
    if nr == 0 || nc == 0 || nc > i16::MAX as u16 {
        return Err("행과 열을 바꿀 수 없는 표 크기입니다.".into());
    }
    let width = t
        .get_column_widths()
        .into_iter()
        .try_fold(0u32, u32::checked_add)
        .ok_or("표 너비가 너무 큽니다.")?;
    let height = t.get_row_heights().into_iter().max().unwrap_or(0).max(400);
    let boundary = |col: u16| (width as u64 * col as u64 / nc as u64) as u32;
    let mut sizes = vec![0i16; nr as usize];
    for cell in &mut t.cells {
        swap(&mut cell.row, &mut cell.col);
        swap(&mut cell.row_span, &mut cell.col_span);
        if cell.row >= nr
            || cell.col >= nc
            || cell.row_span == 0
            || cell.col_span == 0
            || cell.row_span > nr - cell.row
            || cell.col_span > nc - cell.col
        {
            return Err("셀 범위 오류".into());
        }
        sizes[cell.row as usize] = sizes[cell.row as usize]
            .checked_add(1)
            .ok_or("셀 수 오류")?;
        let w = boundary(cell.col + cell.col_span) - boundary(cell.col);
        cell.shift_text_area_width(w as i64 - cell.width as i64);
        cell.width = w;
        cell.height = height
            .checked_mul(cell.row_span as u32)
            .ok_or("셀 높이 오류")?;
        cell.dirty_flag = true;
        for p in &mut cell.paragraphs {
            p.invalidate_layout_inputs();
        }
    }
    t.cells.sort_by_key(|z| (z.row, z.col));
    for z in &mut t.zones {
        swap(&mut z.start_row, &mut z.start_col);
        swap(&mut z.end_row, &mut z.end_col);
    }
    t.row_sizes = sizes;
    t.row_count = nr;
    t.col_count = nc;
    t.rebuild_grid();
    t.update_ctrl_dimensions();
    Ok(())
}
fn reflected_offset(end: u16, start: u16, span: u16) -> Result<u16> {
    end.checked_sub(start)
        .and_then(|n| n.checked_sub(span))
        .ok_or_else(|| "병합 셀 전체를 선택하세요.".into())
}
pub fn edit(
    core: &mut Core,
    s: usize,
    r: Action,
    bounds: (u16, u16, u16, u16),
    mode: &str,
) -> Result<()> {
    let (p, j) = (r.para as usize, r.index as usize);
    let Some(Control::Table(table)) = core.document().sections[s]
        .paragraphs
        .get(p)
        .and_then(|p| p.controls.get(j))
    else {
        return Err("표를 선택하세요.".into());
    };
    let mut t = table.clone();
    let (a, b, x, y) = bounds;
    if x > t.row_count || y > t.col_count {
        return Err("표 범위 오류".into());
    }
    if let Some(spec) = mode.strip_prefix("series-") {
        let (direction, params) = spec.split_once(':').ok_or("채우기 방향 오류")?;
        let mut args = params.split_whitespace();
        let first = args
            .next()
            .unwrap_or("1")
            .parse::<i64>()
            .map_err(|_| "시작값을 정수로 입력하세요.")?;
        let step = args
            .next()
            .unwrap_or("1")
            .parse::<i64>()
            .map_err(|_| "증가값을 정수로 입력하세요.")?;
        if args.next().is_some() || !matches!(direction, "row" | "col") {
            return Err("시작값과 증가값만 입력하세요.".into());
        }
        let mut cells = Vec::new();
        for (i, z) in t.cells.iter().enumerate() {
            let end = z.row.saturating_add(z.row_span);
            let limit = z.col.saturating_add(z.col_span);
            if end <= a || z.row >= x || limit <= b || z.col >= y {
                continue;
            }
            if z.row < a || z.col < b || end > x || limit > y {
                return Err("병합 셀 전체를 선택하세요.".into());
            }
            if z.cell_protect()
                || z.paragraphs.len() != 1
                || !z.paragraphs[0].controls.is_empty()
                || !simple(&z.paragraphs[0])
            {
                return Err("보호되지 않은 일반 텍스트 셀만 선택하세요.".into());
            }
            cells.push(i);
        }
        cells.sort_by_key(|&i| {
            let z = &t.cells[i];
            if direction == "col" {
                (z.col, z.row)
            } else {
                (z.row, z.col)
            }
        });
        for (n, i) in cells.into_iter().enumerate() {
            let value = (first as i128 + n as i128 * step as i128).to_string();
            let z = &mut t.cells[i];
            let p = &mut z.paragraphs[0];
            let style = p.char_shape_id_at(0).unwrap_or(0);
            p.delete_text_at(0, p.text.chars().count());
            p.insert_text_at(0, &value);
            p.set_single_char_shape(style);
            p.invalidate_layout_inputs();
            z.dirty_flag = true;
        }
    } else if mode == "transpose" {
        if t.cells.iter().all(|z| z.row_span == 1 && z.col_span == 1) {
            core.transpose_table_cells_in_place_native(s, p, j)?;
            return Ok(());
        }
        transpose(&mut t)?;
    } else if let Some(name) = mode.strip_prefix("field:") {
        let name = name.trim();
        if name.encode_utf16().count() > u16::MAX as usize || name.chars().any(char::is_control) {
            return Err("셀 필드 이름이 너무 길거나 제어 문자가 들어 있습니다.".into());
        }
        let mut count = 0;
        for z in &mut t.cells {
            if (a..x).contains(&z.row) && (b..y).contains(&z.col) {
                count += 1;
                z.field_name = (!name.is_empty()).then(|| name.to_owned());
                z.dirty_flag = true;
            }
        }
        if count == 0 || count != 1 && !name.is_empty() {
            return Err("필드 이름을 지정할 셀 하나를 선택하세요.".into());
        }
    } else if matches!(mode, "flip-x" | "flip-y") {
        let mut pairs = Vec::new();
        for (i, z) in t.cells.iter().enumerate() {
            if !(a..x).contains(&z.row) || !(b..y).contains(&z.col) {
                continue;
            }
            let (r, c) = if mode == "flip-x" {
                (z.row, b + reflected_offset(y, z.col, z.col_span)?)
            } else {
                (a + reflected_offset(x, z.row, z.row_span)?, z.col)
            };
            let j = t.cell_index_at(r, c).ok_or("대칭 위치의 셀이 없습니다.")?;
            let other = &t.cells[j];
            if (other.row, other.col, other.row_span, other.col_span)
                != (r, c, z.row_span, z.col_span)
            {
                return Err("뒤집을 방향의 셀 병합 구조가 대칭이어야 합니다.".into());
            }
            if i < j {
                pairs.push((i, j))
            }
        }
        for (i, j) in pairs {
            let (head, tail) = t.cells.split_at_mut(j);
            swap(&mut head[i].paragraphs, &mut tail[0].paragraphs);
            head[i].dirty_flag = true;
            tail[0].dirty_flag = true;
        }
    } else if let Some(wrap) = mode.strip_prefix("wrap-") {
        let value = match wrap {
            "break" => 0,
            "fit" => 1,
            "keep" => 2,
            _ => return Err("셀 줄 바꿈 설정 오류".into()),
        };
        for z in &mut t.cells {
            if (a..x).contains(&z.row) && (b..y).contains(&z.col) {
                z.line_wrap = value;
                z.dirty_flag = true;
                for p in &mut z.paragraphs {
                    p.invalidate_layout_inputs()
                }
            }
        }
    } else {
        sort(&mut t, bounds, mode)?
    }
    core.document_mut().sections[s].paragraphs[p].controls[j] = Control::Table(t);
    core.refresh_section_native(s)?;
    Ok(())
}
#[test]
fn sort_transpose_and_wrap() -> Result<()> {
    for xml in [true, false] {
        let mut c = load(&[])?;
        let input = "이름,수량,비고\n10,가,A\n2,나,B\n2,다,C";
        update(&mut c, 0, None, input, &[])?;
        extra::edit(
            &mut c,
            0,
            Action {
                kind: 78,
                b: input.len() as _,
                ..Default::default()
            },
            b"",
        )?;
        let mut op = Action::default();
        objects::list(&c, 0, |a, _| {
            if a.kind == 3 {
                op = a
            }
        })?;
        let r = Action {
            kind: 204,
            a: 1,
            b: 1,
            cell: 4 << 16 | 3,
            ..op
        };
        let mut other = load(&serialize(&c, 0, xml)?)?;
        extra::edit(&mut other, 0, r, b"text-desc-header:2,1")?;
        let at = |doc: &Core, i: usize| {
            let Control::Table(t) =
                &doc.document().sections[0].paragraphs[r.para as usize].controls[r.index as usize]
            else {
                panic!()
            };
            t.cells[i].paragraphs[0].text.clone()
        };
        assert_eq!(at(&other, 4), "다");
        let mut mixed = load(&serialize(&c, 0, xml)?)?;
        extra::edit(&mut mixed, 0, r, b"text-desc-header:+n1,-t2")?;
        let mixed = load(&serialize(&mixed, 0, xml)?)?;
        assert_eq!(
            [at(&mixed, 4), at(&mixed, 7), at(&mixed, 10)],
            ["다", "나", "가"]
        );
        extra::edit(&mut other, 0, r, b"series-col:40 -2")?;
        assert_eq!(at(&other, 1), "32");
        extra::edit(&mut other, 0, r, b"columns-num-asc:1")?;
        let reopened = load(&serialize(&other, 0, xml)?)?;
        assert_eq!(at(&reopened, 0), "24");
        assert_eq!(at(&reopened, 11), "34");
        assert!(extra::edit(&mut other, 0, r, b"text-desc:4").is_err());
        extra::edit(&mut c, 0, r, b"num-asc-header")?;
        extra::edit(&mut c, 0, r, b"wrap-fit")?;
        let one = Action {
            cell: 1 << 16 | 1,
            ..r
        };
        extra::edit(&mut c, 0, one, "field:품목".as_bytes())?;
        assert!(extra::edit(&mut c, 0, r, b"field:name").is_err());
        for mode in [b"flip-x", b"flip-y"] {
            extra::edit(&mut c, 0, r, mode)?;
            let Control::Table(t) =
                &c.document().sections[0].paragraphs[r.para as usize].controls[r.index as usize]
            else {
                panic!()
            };
            assert_eq!(
                t.cells[0].paragraphs[0].text,
                if mode == b"flip-x" { "비고" } else { "10" }
            );
            extra::edit(&mut c, 0, r, mode)?;
        }
        let saved = load(&serialize(&c, 0, xml)?)?;
        let (p, j) = (r.para as usize, r.index as usize);
        let Control::Table(t) = &saved.document().sections[0].paragraphs[p].controls[j] else {
            panic!()
        };
        assert_eq!(t.cells[0].field_name.as_deref(), Some("품목"));
        assert_eq!(t.cells[4].paragraphs[0].text, "나");
        assert_eq!(t.cells[7].paragraphs[0].text, "다");
        assert_eq!(t.cells[9].paragraphs[0].text, "10");
        assert_eq!(t.cells[4].line_wrap, 1);
        let mut grouped = load(&serialize(&c, 0, xml)?)?;
        for row in [0, 2] {
            grouped.merge_table_cells_native(0, p, j, row, 2, row + 1, 2)?;
        }
        assert!(extra::edit(&mut grouped, 0, r, b"text-asc-header").is_err());
        extra::edit(&mut grouped, 0, r, b"text-asc")?;
        let reopened = load(&serialize(&grouped, 0, xml)?)?;
        let Control::Table(g) = &reopened.document().sections[0].paragraphs[p].controls[j] else {
            panic!()
        };
        for (row, name) in ["다", "가", "수량", "나"].iter().enumerate() {
            assert_eq!(
                g.cells[g.cell_index_at(row as _, 1).unwrap()].paragraphs[0].text,
                *name
            );
        }
        assert_eq!(g.cells[g.cell_index_at(0, 2).unwrap()].row_span, 2);
        c.merge_table_cells_native(0, p, j, 0, 0, 0, 1)?;
        extra::edit(&mut c, 0, r, b"transpose")?;
        let saved = load(&serialize(&c, 0, xml)?)?;
        let Control::Table(t) = &saved.document().sections[0].paragraphs[p].controls[j] else {
            panic!()
        };
        assert_eq!((t.row_count, t.col_count, t.cells[0].row_span), (3, 4, 2));
        assert_eq!(
            t.cells[t.cell_index_at(0, 3).unwrap()].paragraphs[0].text,
            "10"
        );
        assert!(!layout::pdf(&saved)?.is_empty());
    }
    Ok(())
}

fn sorted_indices<T>(rows: &[(String, T)], mode: &str) -> Result<Vec<usize>> {
    if !matches!(
        mode.trim_end_matches("-header"),
        "text-asc" | "text-desc" | "num-asc" | "num-desc"
    ) {
        return Err("정렬 순서 오류".into());
    }
    let mut numbers = Vec::new();
    for (key, _) in rows {
        let number = if mode.starts_with("num") && !key.is_empty() {
            Some(
                key.replace(',', "")
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or("선택 범위에 숫자가 아닌 값이 있습니다.")?,
            )
        } else {
            None
        };
        numbers.push(number);
    }
    let mut order: Vec<_> = (0..rows.len()).collect();
    order.sort_by(|&x, &y| {
        let (a, u) = (&rows[x].0, numbers[x]);
        let (b, v) = (&rows[y].0, numbers[y]);
        if a.is_empty() != b.is_empty() {
            return a.is_empty().cmp(&b.is_empty());
        }
        let ord = match (u, v) {
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap(),
            _ => a.cmp(b),
        };
        if mode.contains("desc") {
            ord.reverse()
        } else {
            ord
        }
    });

    Ok(order)
}

fn simple(p: &rhwp::model::paragraph::Paragraph) -> bool {
    !(p.controls
        .iter()
        .any(|v| !matches!(v, Control::SectionDef(_) | Control::ColumnDef(_)))
        || !p.range_tags.is_empty()
        || !p.field_ranges.is_empty()
        || !p.orphan_field_ends.is_empty()
        || !p.unpaired_surrogates.is_empty()
        || !p.literal_figure_spaces.is_empty()
        || p.text.contains(['\t', '\u{a0}']))
}

// Keep section controls, page breaks and paragraph identifiers at their
// original positions. Move the text and its character and paragraph styles.
pub fn paragraphs(c: &mut Core, s: usize, a: Action, mode: &str) -> Result<()> {
    let ps = &mut c
        .document_mut()
        .sections
        .get_mut(s)
        .ok_or("구역 오류")?
        .paragraphs;
    if ps.is_empty() || a.a >= a.b {
        return Err("본문에서 두 문단 이상 선택하세요.".into());
    }
    let (start, _) = surface::locate(ps, a.a as _);
    let (q, end) = surface::locate(ps, a.b as _);
    let stop = q + usize::from(end > 0);
    if stop < start + 2 || stop > ps.len() {
        return Err("본문에서 두 문단 이상 선택하세요.".into());
    }
    let mut rows = vec![];
    for p in &ps[start..stop] {
        if !simple(p) {
            return Err("개체·필드·특수 공백·범위 표시가 없는 문단을 선택하세요.".into());
        }
        let mut runs = vec![];
        for i in 0..p.char_offsets.len() {
            let id = p.char_shape_id_at(i).unwrap_or(0);
            if runs.last().map(|&(_, v)| v) != Some(id) {
                runs.push((i, id));
            }
        }
        rows.push((
            p.text.trim().to_lowercase(),
            (
                p.text.clone(),
                p.para_shape_id,
                p.style_id,
                runs,
                p.char_shape_id_at(0).unwrap_or(0),
            ),
        ));
    }
    let order = sorted_indices(&rows, mode)?;
    for (i, src) in order.into_iter().enumerate() {
        if i == src {
            continue;
        }
        let (text, shape, style, runs, first) = &rows[src].1;
        let p = &mut ps[start + i];
        p.delete_text_at(0, p.text.chars().count());
        p.insert_text_at(0, text);
        p.para_shape_id = *shape;
        p.style_id = *style;
        p.set_single_char_shape(*first);
        for (j, &(offset, id)) in runs.iter().enumerate().skip(1) {
            p.apply_char_shape_range(
                offset,
                runs.get(j + 1).map_or(p.char_offsets.len(), |x| x.0),
                id,
            );
        }
        p.invalidate_layout_inputs();
    }
    c.refresh_section_native(s)?;
    Ok(())
}
#[test]
fn paragraph_order() -> Result<()> {
    for xml in [true, false] {
        let mut c = load(&[])?;
        let src = "다라\n가나\n바깥";
        update(
            &mut c,
            0,
            None,
            src,
            &[
                Run {
                    offset: 0,
                    size: 1200,
                    face: 0,
                },
                Run {
                    offset: 10,
                    size: 1600,
                    face: 1,
                },
            ],
        )?;
        let a = Action {
            kind: 205,
            b: 14,
            ..Default::default()
        };
        assert!(extra::edit(&mut c, 0, a, b"num-asc").is_err());
        let (saved, _) = changed(c, 0, a, b"text-asc", xml)?;
        let d = load(&saved)?;
        let (text, runs, _) = body(&d, 0)?;
        assert_eq!(text, "가나\n다라\n바깥");
        assert!(runs.iter().any(|r| r.offset == 3 && r.face & 1 != 0));
        assert!(!layout::pdf(&d)?.is_empty());
    }
    Ok(())
}
