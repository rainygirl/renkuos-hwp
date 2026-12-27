// Commands use document offsets in UTF-8, table coordinates start at one.
use super::*;
use rhwp::model::{
    control::{AutoNumberType, FieldType},
    paragraph::Paragraph,
    table::Table,
};
use serde_json::{json, Value};
fn table(c: &Core, s: usize, r: Action) -> Result<&Table> {
    match paragraphs(c, s, None)?
        .get(r.para as usize)
        .and_then(|p| p.controls.get(r.index as usize))
    {
        Some(Control::Table(t)) => Ok(t),
        _ => Err("표를 선택하세요.".into()),
    }
}
fn nums(v: &str) -> Result<Vec<usize>> {
    Ok(v.split(|x: char| x.is_whitespace() || x == ',')
        .filter(|x| !x.is_empty())
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()?)
}
fn plain(p: &mut Paragraph, text: &str) -> Result<()> {
    if !p.controls.is_empty() {
        return Err("개체가 있는 문단은 덮어쓸 수 없습니다.".into());
    }
    p.delete_text_at(0, p.text.chars().count());
    p.insert_text_at(0, text);
    p.invalidate_layout_inputs();
    Ok(())
}
pub fn recalc(c: &mut Core, s: usize) -> Result<()> {
    let mut ids = vec![];
    for (i, p) in paragraphs(c, s, None)?.iter().enumerate() {
        for (j, ctrl) in p.controls.iter().enumerate() {
            if let Control::Table(t) = ctrl {
                if t.cells
                    .iter()
                    .flat_map(|a| &a.paragraphs)
                    .flat_map(|p| &p.controls)
                    .any(|v| matches!(v,Control::Field(f) if f.field_type==FieldType::Formula))
                {
                    ids.push((i, j))
                }
            }
        }
    }
    for (i, j) in ids {
        c.recalculate_table_formulas(s, i, j, None, true)?;
    }
    chart::refresh(c, s)
}
fn bounds(r: Action) -> Result<(u16, u16, u16, u16)> {
    let (x, y) = (r.cell >> 16, r.cell & 65535);
    if r.a == 0 || r.b == 0 || x < r.a || y < r.b {
        return Err("셀 범위를 확인하세요.".into());
    }
    Ok(((r.a - 1) as u16, (r.b - 1) as u16, x as u16, y as u16))
}
fn area(c: &mut Core, s: usize, r: Action, v: &str) -> Result<()> {
    let (i, j) = (r.para as usize, r.index as usize);
    let (a, b, x, y) = bounds(r)?;
    let t = table(c, s, r)?;
    let mut props = vec![];
    let mut copy = vec![];
    let src = if r.kind == 77 {
        let n = nums(v)?;
        if n.len() != 7 || n[3] == 0 || n[4] == 0 || n[5] < n[3] || n[6] < n[4] {
            return Err("복사한 블록을 확인하세요.".into());
        }
        Some((
            table(
                c,
                n[0],
                Action {
                    para: n[1] as _,
                    index: n[2] as _,
                    ..r
                },
            )?,
            n,
        ))
    } else {
        None
    };
    if let Some((from, n)) = src {
        // Match the entire logical grid before replacing anything, including overlap.
        let h = n[5] - n[3] + 1;
        let w = n[6] - n[4] + 1;
        if a as usize + h > t.row_count as usize || b as usize + w > t.col_count as usize {
            return Err("붙일 표의 크기가 부족합니다.".into());
        }
        for cell in &from.cells {
            let (row, col) = (cell.row as usize + 1, cell.col as usize + 1);
            if !(n[3]..=n[5]).contains(&row) || !(n[4]..=n[6]).contains(&col) {
                continue;
            }
            let k = t
                .cells
                .iter()
                .position(|z| {
                    z.row as usize == a as usize + row - n[3]
                        && z.col as usize == b as usize + col - n[4]
                        && z.row_span == cell.row_span
                        && z.col_span == cell.col_span
                })
                .ok_or("병합 구조가 같은 위치를 선택하세요.")?;
            copy.push((k, cell.clone()));
        }
        if copy.is_empty() {
            return Err("복사할 셀이 없습니다.".into());
        }
        let Control::Table(t) = &mut c.document_mut().sections[s].paragraphs[i].controls[j] else {
            unreachable!()
        };
        for (k, source) in copy {
            let dest = &mut t.cells[k];
            dest.paragraphs = source.paragraphs;
            dest.padding = source.padding;
            dest.vertical_align = source.vertical_align;
            dest.apply_inner_margin = source.apply_inner_margin;
            dest.border_fill_id = source.border_fill_id;
            dest.text_direction = source.text_direction;
            dest.dirty_flag = true;
        }
        c.refresh_section_native(s)?;
        return Ok(());
    }

    if r.kind == 82 {
        let (points, style) = v.split_once('|').ok_or("선택 오류")?;
        let spots = nums(points)?;
        for k in &spots {
            if *k >= t.cells.len() {
                return Err("셀 범위 오류".into());
            }
        }
        if style == "clear" {
            for k in spots {
                objects::modify(
                    c,
                    s,
                    Action {
                        kind: 4,
                        cell: k as _,
                        ..r
                    },
                    b"",
                )?;
            }
        } else {
            for k in spots {
                c.set_cell_properties_native(s, i, j, k, style)?;
            }
        }
        return Ok(());
    }
    for (k, cell) in t.cells.iter().enumerate() {
        let (row, col) = (cell.row, cell.col);
        if row < a || col < b || row >= x || col >= y {
            continue;
        }
        let mut data = json!({});
        if r.kind == 75 {
            for (edge, yes) in [
                ("borderTop", row == a),
                ("borderBottom", row + cell.row_span == x),
                ("borderLeft", col == b),
                ("borderRight", col + cell.col_span == y),
            ] {
                if yes {
                    data[edge] = json!({"type":if v=="none"{0}else{1},"width":7,"color":"#203c59"});
                }
            }
        } else {
            let mut colors = v.split_whitespace();
            let palette = match v {
                "green" => ["#97d6c4", "#e3f5ed"],
                "gray" => ["#c3cad3", "#eef0f3"],
                "orange" => ["#ffbe79", "#fff2df"],
                "blue" | "" => ["#8fbcef", "#e4efff"],
                _ => {
                    let header = colors.next().ok_or("제목 색상")?;
                    let stripe = colors.next().ok_or("줄무늬 색상")?;
                    for code in [header, stripe] {
                        if code.len() != 7
                            || !code.starts_with('#')
                            || !code[1..].bytes().all(|b| b.is_ascii_hexdigit())
                        {
                            return Err("색상 두 개를 #RRGGBB 형식으로 입력하세요.".into());
                        }
                    }
                    [header, stripe]
                }
            };
            data = json!({"fillType":"solid","fillColor":if row==a{palette[0]}else if (row-a)%2==1{palette[1]}else{"#ffffff"},"verticalAlign":1});
        }
        if data != json!({}) {
            props.push((k, data.to_string()))
        }
    }
    for (k, style) in props {
        c.set_cell_properties_native(s, i, j, k, &style)?;
    }
    Ok(())
}
fn convert_table(c: &mut Core, s: usize, r: Action) -> Result<()> {
    let (i, j) = (r.para as usize, r.index as usize);
    if r.kind == 79 {
        let t = table(c, s, r)?;
        if t.cells
            .iter()
            .flat_map(|z| &z.paragraphs)
            .any(|p| !p.controls.is_empty())
        {
            return Err("개체가 들어 있는 표는 문자열로 바꿀 수 없습니다.".into());
        }
        if t.row_count as usize * t.col_count as usize > 100000 {
            return Err("표가 너무 큽니다.".into());
        }
        let mut rows = vec![vec![String::new(); t.col_count as usize]; t.row_count as usize];
        for z in &t.cells {
            *rows
                .get_mut(z.row as usize)
                .and_then(|row| row.get_mut(z.col as usize))
                .ok_or("표 범위 오류")? = z
                .paragraphs
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
        }
        let p = &paragraphs(c, s, None)?[i];
        let off = p
            .control_text_positions()
            .get(j)
            .copied()
            .unwrap_or(0)
            .min(p.text.chars().count());
        c.delete_table_control_native(s, i, j)?;
        let mut at = off;
        for (n, row) in rows.iter().enumerate() {
            if n > 0 {
                c.split_paragraph_native(s, i + n - 1, at, None)?;
                at = 0;
            }
            let line = row.join("\t");
            if !line.is_empty() {
                c.insert_text_native(s, i + n, at, &line)?;
            }
            at += line.chars().count();
        }
    } else {
        let ps = paragraphs(c, s, None)?;
        let (p, l) = surface::locate(ps, r.a as _);
        let (q, u) = surface::locate(ps, r.b as _);
        let body = body(c, s)?.0;
        let text = body
            .get(r.a as usize..r.b as usize)
            .ok_or("글자 범위 오류")?;
        if text.is_empty()
            || ps[p..=q].iter().any(|p| {
                p.controls
                    .iter()
                    .any(|a| !matches!(a, Control::SectionDef(_) | Control::ColumnDef(_)))
            })
        {
            return Err("개체가 없는 본문에서 문자열을 선택하세요.".into());
        }
        let sep = if text.contains('\t') { '\t' } else { ',' };
        let rows: Vec<_> = text
            .lines()
            .map(|line| line.split(sep).collect::<Vec<_>>())
            .collect();
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if rows.len() > 100 || cols > 50 || rows.len() * cols > 1000 || cols == 0 {
            return Err("100줄 50칸, 최대 1000셀까지 가능합니다.".into());
        }
        c.delete_range_native(s, p, l, q, u, None)?;
        let pos: Value =
            serde_json::from_str(&c.create_table_native(s, p, l, rows.len() as _, cols as _)?)?;
        let ctrl = pos["controlIdx"].as_u64().ok_or("표 삽입 실패")? as usize;
        let parent = pos["paraIdx"].as_u64().unwrap_or(p as _) as usize;
        for (n, row) in rows.iter().enumerate() {
            for (k, value) in row.iter().enumerate() {
                if !value.is_empty() {
                    c.insert_text_in_cell_native(s, parent, ctrl, n * cols + k, 0, 0, value)?;
                }
            }
        }
    }
    Ok(())
}
fn columns(c: &mut Core, s: usize, v: &str) -> Result<()> {
    let dimensions: Vec<_> = v
        .split_whitespace()
        .map(|n| {
            n.parse::<f64>()
                .map(|mm| (mm * 7200. / 25.4).round() as i32)
        })
        .collect::<std::result::Result<_, _>>()?;
    let n = dimensions.len().div_ceil(2);
    if !(2..=8).contains(&n)
        || dimensions.len() != 2 * n - 1
        || dimensions
            .iter()
            .enumerate()
            .any(|(k, x)| *x < if k % 2 == 0 { 284 } else { 0 } || *x > 32767)
    {
        return Err("폭 간격 폭 순서로 mm 값을 입력하세요. 예) 60 5 80".into());
    }
    let page = &c.document().sections[s].section_def.page_def;
    if dimensions.iter().sum::<i32>()
        > page.width as i32 - page.margin_left as i32 - page.margin_right as i32 + 2
    {
        return Err("단 너비와 간격이 본문 폭보다 큽니다.".into());
    }
    c.set_column_def_native(s, n as u16, 0, false, dimensions[1] as _)?;
    for ctrl in c.document_mut().sections[s]
        .paragraphs
        .iter_mut()
        .flat_map(|p| &mut p.controls)
    {
        if let Control::ColumnDef(col) = ctrl {
            col.widths = dimensions.iter().step_by(2).map(|x| *x as _).collect();
            col.gaps = dimensions
                .iter()
                .skip(1)
                .step_by(2)
                .map(|x| *x as _)
                .collect();
            col.proportional_widths = false;
            break;
        }
    }
    c.refresh_section_native(s)?;
    Ok(())
}
fn notes(c: &mut Core, s: usize, v: &str) -> Result<()> {
    use rhwp::model::footnote::{Endnote, Footnote};
    let mut count = 0;
    macro_rules! convert {
        ($n:expr,$dst:ident) => {{
            let n = $n;
            let mut p = n.paragraphs.clone();
            for ctrl in p.iter_mut().flat_map(|p| &mut p.controls) {
                if let Control::AutoNumber(a) = ctrl {
                    a.number_type = AutoNumberType::$dst;
                }
            }
            Control::$dst(Box::new($dst {
                number: n.number,
                paragraphs: p,
                before_decoration_letter: n.before_decoration_letter,
                after_decoration_letter: n.after_decoration_letter,
                number_shape: n.number_shape,
                instance_id: n.instance_id,
                list_header_property: n.list_header_property,
                decoration_is_user_char: n.decoration_is_user_char,
            }))
        }};
    }
    for ctrl in c.document_mut().sections[s]
        .paragraphs
        .iter_mut()
        .flat_map(|p| &mut p.controls)
    {
        *ctrl = match ctrl {
            Control::Footnote(n) if v == "end" => convert!(n, Endnote),
            Control::Endnote(n) if v == "foot" => convert!(n, Footnote),
            _ => continue,
        };
        count += 1;
    }
    if count == 0 {
        return Err("변환할 주석이 없습니다.".into());
    }
    c.refresh_section_native(s)?;
    Ok(())
}
fn location(c: &Core, s: usize, id: u32) -> Result<Region> {
    if id == 0 {
        return Ok(None);
    }
    let mut hit = None;
    let mut i = 3;
    objects::list(c, s, |a, _| {
        if id == i && a.kind == 4 {
            hit = Some((a.para as _, a.index as _, a.cell as _))
        }
        i += 1
    })?;
    Ok(Some(hit.ok_or("셀 위치 오류")?))
}
fn style_at(c: &Core, s: usize, r: Action) -> Result<(u32, u16)> {
    let ps = paragraphs(c, s, location(c, s, r.cell)?)?;
    let (i, l) = surface::locate(ps, r.a as _);
    let p = ps.get(i).ok_or("문단 없음")?;
    Ok((
        p.char_shape_id_at(if r.a == r.b {
            l.saturating_sub(1)
        } else {
            l.min(p.text.chars().count().saturating_sub(1))
        })
        .unwrap_or(0),
        p.para_shape_id,
    ))
}
fn paint(c: &mut Core, s: usize, r: Action, mode: &str) -> Result<()> {
    if !matches!(mode, "" | "char" | "para") {
        return Err("모양 붙이기 종류 오류".into());
    }
    let chars = mode != "para";
    let paras = mode != "char";
    let path = location(c, s, r.cell)?;
    let ps = paragraphs(c, s, path)?;
    let (p, l) = surface::locate(ps, r.a as _);
    let (q, u) = surface::locate(ps, r.b as _);
    let mut todo = vec![];
    for i in p..=q {
        if i == q && q > p && u == 0 {
            break;
        }
        let n = ps[i].text.chars().count();
        let range = if p == q && l == u {
            (0, n)
        } else {
            (if i == p { l } else { 0 }, if i == q { u } else { n })
        };
        todo.push((i, range));
    }
    for (i, (a, b)) in todo {
        if let Some((p, j, k)) = path {
            if paras {
                c.set_cell_para_shape_id_native(s, p, j, k, i, r.index as _)?;
            }
            if chars && a < b {
                c.set_char_shape_id_in_cell_native(s, p, j, k, i, a, b, r.para)?;
            }
        } else {
            if paras {
                c.set_para_shape_id_native(s, i, r.index as _)?;
            }
            if chars && a < b {
                c.set_char_shape_id_native(s, i, a, b, r.para)?;
            }
        }
    }
    c.refresh_section_native(s)?;
    Ok(())
}
pub fn chart_values(c: &Core, s: usize, r: Action) -> Result<Vec<f64>> {
    let t = table(c, s, r)?;
    let (a, b, x, y) = bounds(r)?;
    let values: Vec<_> = t
        .cells
        .iter()
        .filter(|z| (a..x).contains(&z.row) && (b..y).contains(&z.col))
        .filter_map(|z| {
            z.paragraphs
                .first()?
                .text
                .replace(',', "")
                .trim()
                .parse::<f64>()
                .ok()
        })
        .filter(|x| x.is_finite())
        .collect();
    if values.is_empty() || values.len() > 4096 {
        return Err("숫자가 들어 있는 셀을 1~4096개 선택하세요.".into());
    }
    Ok(values)
}
pub fn edit(c: &mut Core, s: usize, r: Action, data: &[u8]) -> Result<()> {
    if r.kind == 207 { return document_tools::cleanup(c,s,r,str::from_utf8(data)?); }
    if r.kind == 205 { return grid_edit::paragraphs(c,s,r,str::from_utf8(data)?); }
    if r.kind == 204 { return grid_edit::edit(c,s,r,bounds(r)?,str::from_utf8(data)?); }
    if r.kind == 191 {
        let kind = str::from_utf8(data)?;
        if matches!(kind, "구역 시작" | "바탕쪽" | "문단 시작") {
            return Err("이 부호는 쪽 메뉴에서 편집하세요.".into());
        }
        let filter = [kind.to_owned()];
        let hits = c.control_codes_native(&filter);
        if hits.len() != r.b as usize || hits.is_empty() {
            return Err("목록이 바뀌었습니다. 다시 확인하세요.".into());
        }
        let ids = [r.a as usize];
        if c.erase_control_codes_native(&filter, if r.a == u32::MAX { None } else { Some(&ids) })?
            == 0
        {
            return Err("지울 수 없는 부호입니다.".into());
        }
        return Ok(());
    }
    if matches!(r.kind, 185..=189) {
        return compose::edit(c, s, location(c, s, r.cell)?, r, str::from_utf8(data)?);
    }
    if r.kind == 116 || r.kind == 117 {
        let (query, new) = str::from_utf8(data)?
            .split_once('\0')
            .ok_or("바꿀 내용 오류")?;
        let replacement = new.replace("\\n", "\n").replace("\\t", "\t");
        let mut groups = std::collections::BTreeMap::new();
        let mut index = 0;
        search(c, Action { kind: 103, ..r }, query, |hit, _| {
            if r.kind == 116 || r.index == index {
                groups
                    .entry((hit.para as usize, hit.cell))
                    .or_insert_with(Vec::new)
                    .push((hit.a as usize, hit.b as usize));
            }
            index += 1;
        })?;
        let pattern = find::Pattern::new(query)?;
        let mut changed = std::collections::BTreeSet::new();
        for ((sec, id), hits) in groups.into_iter().rev() {
            let region = location(c, sec, id)?;
            let original = contents(c, sec, region)?.0;
            let mut text = original.clone();
            for (a, b) in hits.into_iter().rev() {
                let value = pattern.replacement(&original, a, b, &replacement)?;
                if text[a..b] == value {
                    continue;
                }
                text.replace_range(a..b, &value);
                update(c, sec, region, &text, &[])?;
            }
            changed.insert(sec);
        }
        for sec in changed {
            recalc(c, sec)?;
        }
        return Ok(());
    }
    if r.kind == 99 {
        return nested_text(c, s, str::from_utf8(data)?);
    }
    let v = str::from_utf8(data)?.trim();
    let (i, j, k) = (r.para as usize, r.index as usize, r.cell as usize);
    let ps = paragraphs(c, s, None)?;
    let (p, l) = surface::locate(ps, r.a as _);
    let (q, u) = surface::locate(ps, r.b as _);
    match r.kind {
        109 => {
            let rows = r.a.clamp(1, 30);
            let cols = r.b.clamp(1, 16);
            let widths = vec![(r.index / cols).clamp(700, 60000); cols as usize];
            let heights = vec![(r.cell / rows).clamp(450, 60000); rows as usize];
            let pos = surface::locate(ps, r.para as usize);
            c.create_table_ex_native(
                s,
                pos.0,
                pos.1,
                rows as _,
                cols as _,
                true,
                Some(&widths),
                Some(&heights),
            )?;
        }
        70 => {
            let formula = v.strip_prefix('=').unwrap_or(v);
            if formula.len() > 512 {
                return Err("계산식이 너무 깁니다.".into());
            }
            let result = c.set_table_cell_formula(s, i, j, k, formula, "%g")?;
            check(&result)?;
        }
        71 => {
            c.remove_table_cell_formulas(s, i, j, k)?;
        }
        72 => recalc(c, s)?,
        73 => {
            let n = nums(v)?;
            if n.len() != 2 || !(1..=20).contains(&n[0]) || !(1..=20).contains(&n[1]) {
                return Err("줄과 칸을 1~20 사이로 지정하세요.".into());
            }
            c.create_table_in_cell_by_path_native(
                s,
                i,
                &[(j, k, 0)],
                0,
                n[0] as _,
                n[1] as _,
                None,
                None,
                true,
            )?;
        }
        74 => {
            let mut parts = v.splitn(3, ' ');
            let row: usize = parts.next().ok_or("줄")?.parse()?;
            let col: usize = parts.next().ok_or("칸")?.parse()?;
            let text = parts.next().unwrap_or("");
            let Control::Table(t) = c.document_mut().sections[s]
                .paragraphs
                .get_mut(i)
                .and_then(|p| p.controls.get_mut(j))
                .ok_or("표 없음")?
            else {
                return Err("표 오류".into());
            };
            let cell = t
                .cells
                .get_mut(k)
                .and_then(|z| {
                    z.paragraphs
                        .iter_mut()
                        .flat_map(|p| &mut p.controls)
                        .find_map(|a| {
                            if let Control::Table(t) = a {
                                Some(t)
                            } else {
                                None
                            }
                        })
                })
                .and_then(|t| {
                    t.cells
                        .iter_mut()
                        .find(|z| z.row as usize + 1 == row && z.col as usize + 1 == col)
                })
                .ok_or("안쪽 표의 줄과 칸을 확인하세요.")?;
            if cell.paragraphs.len() != 1 {
                return Err("한 문단 셀만 바꿀 수 있습니다.".into());
            }
            plain(&mut cell.paragraphs[0], text)?;
            cell.dirty_flag = true;
            c.refresh_section_native(s)?;
        }
        75..=77 | 82 => area(c, s, r, v)?,
        78 | 79 => convert_table(c, s, r)?,
        80 => chart::insert(
            c,
            s,
            r,
            match v {
                "line" => 1,
                "area" => 2,
                "pie" => 3,
                "doughnut" => 4,
                _ => 0,
            },
            &chart_values(c, s, r)?,
        )?,
        81 if v.starts_with("@matrix ") || v.starts_with("@transpose ") => {
            let (mode, rest) = v.split_once(' ').unwrap();
            let (num, raw) = rest
                .trim()
                .split_once(' ')
                .ok_or("차트 번호와 데이터를 입력하세요.")?;
            chart::reshape(
                c,
                num.parse::<usize>()?.checked_sub(1).ok_or("차트 번호")?,
                raw,
                mode == "@transpose",
            )?;
        }
        81 if v.starts_with("@labels ") || v.starts_with("@names ") => {
            let (mode, rest) = v.split_once(' ').unwrap();
            let (num, fields) = rest
                .split_once(' ')
                .ok_or("차트 번호와 이름을 입력하세요.")?;
            chart::rename(
                c,
                num.parse::<usize>()?.checked_sub(1).ok_or("차트 번호")?,
                mode == "@names",
                fields,
            )?;
        }
        81 => {
            let mut parts = v.split_whitespace();
            let id = parts
                .next()
                .ok_or("차트 번호")?
                .parse::<usize>()?
                .checked_sub(1)
                .ok_or("차트 번호")?;
            let series: Vec<_> = parts
                .map(|series| json!({"values":series.split(',').collect::<Vec<_>>()}))
                .collect();
            check(&c.set_chart_data_by_index_native(id, &json!({"series":series}).to_string())?)?;
            chart::unlink(c, id)?;
        }
        83 => paint(c, s, r, v)?,
        84 => {
            if r.a >= r.b {
                return Err("범위를 먼저 선택하세요.".into());
            }
            let place = rhwp::document_core::queries::BookmarkPlace {
                section: s,
                para: p,
                cell_path: vec![],
                header_footer: None,
            };
            check(&c.add_block_bookmark_native(&place, l, q, u, v)?)?;
        }
        118 => crossref::insert(c, s, p, l, v)?,
        119 => {
            crossref::refresh(c)?;
        }
        85 => {
            if p != q || l >= u {
                return Err("참조에 사용할 글자를 한 문단에서 선택하세요.".into());
            }
            c.insert_bookmark_hyperlink_native(
                &rhwp::document_core::hyperlink::HyperlinkTarget::body(s, p),
                l,
                u,
                v,
            )?;
        }
        86 => {
            use rhwp::model::{
                shape::{CurveShape, ShapeObject},
                Point,
            };
            let mut pts = vec![];
            let (w, h) = (r.para.max(1), r.index.max(1));
            let shape = if let Some(path) = v.strip_prefix("curve ") {
                for pair in path.split_whitespace() {
                    let (x, y) = pair.split_once(',').ok_or("곡선 좌표 오류")?;
                    let (x, y) = (x.parse::<u32>()?, y.parse::<u32>()?);
                    if x > w || y > h || pts.len() >= 4096 {
                        return Err("곡선 범위 오류".into());
                    }
                    pts.push(Point {
                        x: x.try_into()?,
                        y: y.try_into()?,
                    });
                }
                if pts.len() < 2 {
                    return Err("곡선을 더 길게 그려 주세요.".into());
                }
                "polygon"
            } else {
                v
            };
            let free = !pts.is_empty();
            let reply = c.create_shape_control_native(
                s,
                p,
                l,
                if free { w } else { w.max(1200) },
                if free { h } else { h.max(800) },
                0,
                0,
                true,
                "Square",
                shape,
                false,
                false,
                &pts,
            )?;
            if free {
                let result: Value = serde_json::from_str(&reply)?;
                let idx = result["controlIdx"].as_u64().ok_or("곡선 삽입 실패")? as usize;
                let Control::Shape(obj) =
                    &mut c.document_mut().sections[s].paragraphs[p].controls[idx]
                else {
                    return Err("곡선 개체 오류".into());
                };
                let ShapeObject::Polygon(poly) = obj.as_ref() else {
                    return Err("곡선 좌표 오류".into());
                };
                let mut drawing = poly.drawing.clone();
                drawing.shape_attr.ctrl_id = rhwp::parser::tags::SHAPE_CURVE_ID;
                drawing.fill = Default::default();
                **obj = ShapeObject::Curve(CurveShape {
                    common: poly.common.clone(),
                    drawing,
                    segment_types: vec![1; pts.len() - 1],
                    points: pts,
                });
                c.refresh_section_native(s)?;
            }
        }
        125 | 126 => {
            let choices: Vec<_> =
                ps.iter()
                    .enumerate()
                    .flat_map(|(i, p)| {
                        p.controls.iter().enumerate().filter_map(move |(j, a)| {
                            matches!(a, Control::Shape(_)).then_some((i, j))
                        })
                    })
                    .collect();
            let selected = nums(v)?
                .into_iter()
                .map(|n| {
                    choices
                        .get(n.checked_sub(1).ok_or("도형 번호")?)
                        .copied()
                        .ok_or("도형 번호 오류")
                })
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if r.kind == 125 {
                c.group_shapes_native(s, &selected)?;
            } else {
                let &[(i, j)] = selected.as_slice() else {
                    return Err("그룹 번호 하나를 입력하세요.".into());
                };
                c.ungroup_shape_native(s, i, j)?;
            }
        }
        87 | 88 => {
            let mut args = v.split_whitespace();
            let n: usize = args.next().ok_or("도형 번호")?.parse()?;
            let (i, j) =
                ps.iter()
                    .enumerate()
                    .flat_map(|(i, p)| {
                        p.controls.iter().enumerate().filter_map(move |(j, a)| {
                            matches!(a, Control::Shape(_)).then_some((i, j))
                        })
                    })
                    .nth(n.checked_sub(1).ok_or("번호")?)
                    .ok_or("도형을 찾을 수 없습니다.")?;
            if r.kind == 88 {
                c.delete_shape_control_native(s, i, j)?;
            } else {
                let w = mm(args.next())?;
                let h = mm(args.next())?;
                let mut props = json!({"width":w,"height":h});
                if let Some(color) = args.next() {
                    props["fillType"] = "solid".into();
                    props["fillColor"] = color.into();
                }
                c.set_shape_properties_native(s, i, j, &props.to_string())?;
            }
        }
        89 => {
            c.split_section_native(s, p, l)?;
        }
        90 => {
            c.merge_section_native(s)?;
        }
        91 => {
            let settings = if let Some(tab) = v.strip_prefix("@tabs ") {
                json!({"defaultTabSpacing":mm(Some(tab.trim()))?}).to_string()
            } else if let Some(grid) = v.strip_prefix("@grid ") {
                let mut values = grid.split_whitespace();
                let mut read = || -> Result<i16> {
                    let x = values
                        .next()
                        .ok_or("줄과 글자 간격을 모두 입력하세요.")?
                        .parse::<f64>()?;
                    if !(0.0..=115.6).contains(&x) {
                        return Err("격자 간격은 0~115.6 mm입니다.".into());
                    }
                    Ok((x * 7200. / 25.4).round() as i16)
                };
                let line = read()?;
                let ch = read()?;
                if values.next().is_some() {
                    return Err("줄과 글자 간격만 입력하세요.".into());
                }
                json!({"lineGrid":line,"charGrid":ch}).to_string()
            } else if v.starts_with('{') {
                v.to_string()
            } else {
                let n = nums(v)?;
                if n.len() != 4 || n.iter().any(|x| *x > 65535) {
                    return Err("쪽, 그림, 표, 수식 시작 번호를 입력하세요.".into());
                }
                json!({"pageNum":n[0],"pictureNum":n[1],"tableNum":n[2],"equationNum":n[3]})
                    .to_string()
            };
            c.set_section_def_native(s, &settings)?;
        }
        92 => columns(c, s, v)?,
        93 if matches!(
            v.split_whitespace().next(),
            Some("@copy" | "@move" | "@remove")
        ) =>
        {
            master_graphic(c, s, v)?
        }
        93 | 94 => {
            let mut pi = 0;
            let (side, v) =
                if let Some(spec) = v.strip_prefix("@paragraph ").filter(|_| r.kind == 93) {
                    let (which, rest) = spec
                        .split_once(char::is_whitespace)
                        .ok_or("쪽 범위와 문단 번호를 입력하세요.")?;
                    let side = match which {
                        "양쪽" => 0,
                        "짝수" => 1,
                        "홀수" => 2,
                        _ => return Err("양쪽, 홀수, 짝수 중 하나를 입력하세요.".into()),
                    };
                    let rest = rest.trim_start();
                    let (num, text) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                    pi = num
                        .parse::<usize>()?
                        .checked_sub(1)
                        .ok_or("문단 번호는 1부터 시작합니다.")?;
                    (side, text)
                } else if let Some(v) = v.strip_prefix("@odd ") {
                    (2, v)
                } else if let Some(v) = v.strip_prefix("@even ") {
                    (1, v)
                } else if r.kind == 94 && v == "@even" {
                    (1, "")
                } else if r.kind == 94 && v == "@odd" {
                    (2, "")
                } else {
                    (0, v)
                };
            let mut slot = c.document().sections[s]
                .section_def
                .master_pages
                .iter()
                .position(|m| !m.is_extension && m.apply_to as u8 == side);
            if slot.is_none() && r.kind == 93 {
                c.create_master_page_native(s, &json!({"applyTo":side}).to_string())?;
                slot = c.document().sections[s]
                    .section_def
                    .master_pages
                    .iter()
                    .position(|m| !m.is_extension && m.apply_to as u8 == side);
            }
            let id = slot.ok_or("해당 바탕쪽이 없습니다.")?;
            let apply = u8::try_from(16 + id)?;
            if r.kind == 94 {
                c.delete_master_page_native(s, apply)?;
            } else {
                let ps = &c.document().sections[s].section_def.master_pages[id].paragraphs;
                if pi > ps.len() || ps.is_empty() {
                    return Err(format!("1~{}번 문단을 지정하세요.", ps.len() + 1).into());
                }
                if pi == ps.len() {
                    let last = ps.last().unwrap();
                    if !last.controls.is_empty() {
                        return Err("개체가 있는 마지막 문단은 나눌 수 없습니다.".into());
                    }
                    c.split_paragraph_in_header_footer_native(
                        s,
                        true,
                        apply,
                        pi - 1,
                        last.text.chars().count(),
                        None,
                    )?;
                }
                let old = &c.document().sections[s].section_def.master_pages[id].paragraphs[pi];
                let count = old.text.chars().count();
                if count > 0 {
                    c.delete_text_in_header_footer_native(s, true, apply, pi, 0, count)?;
                }
                c.insert_text_in_header_footer_native(s, true, apply, pi, 0, v)?;
            }
        }
        95 => {
            let sec = &mut c.document_mut().sections[s];
            let dir = v.parse::<u8>()?;
            sec.section_def.text_direction = dir;
            sec.section_def.flags = (sec.section_def.flags & !0x70000) | ((dir as u32) << 16);
            for a in sec.paragraphs.iter_mut().flat_map(|p| &mut p.controls) {
                if let Control::SectionDef(d) = a {
                    d.text_direction = dir;
                    d.flags = sec.section_def.flags;
                }
            }
            c.refresh_section_native(s)?;
        }
        96 => {
            let mut args = v.split_whitespace();
            let foot = args.next() == Some("foot");
            let fmt = match args.next() {
                Some("2") => "circledDigit",
                Some("3") => "upperRoman",
                Some("4") => "upperAlpha",
                Some("5") => "hangulSyllable",
                _ => "digit",
            };
            let start = args.next().unwrap_or("1").parse::<u16>()?;
            let props =
                json!({"numberFormat":fmt,"startNumber":start,"numbering":"restartSection"})
                    .to_string();
            if foot {
                c.apply_footnote_shape_native(s, &props)?;
            } else {
                c.apply_endnote_shape_native(s, &props)?;
            }
        }
        97 => notes(c, s, v)?,
        98 => {
            if p != q || l >= u {
                return Err("한 문단 안에서 교정할 글자를 선택하세요.".into());
            }
            if proof::insert(c, s, p, l, u, v)? {
                return Ok(());
            }
            c.insert_memo_json_native(
                s,
                p,
                l,
                u,
                &json!({"author":"RenkuHWP","text":v}).to_string(),
            )
            .map_err(|e| format!("{e:?}"))?;
        }
        _ => return Err("명령 오류".into()),
    }
    Ok(())
}
fn mm(x: Option<&str>) -> Result<u32> {
    let val = x.ok_or("크기 오류")?.parse::<f64>()?;
    if !(1.0..=500.).contains(&val) {
        return Err("1~500 mm로 입력하세요.".into());
    }
    Ok((val * 7200. / 25.4).round() as u32)
}
fn check(result: &str) -> Result<()> {
    let json: Value = serde_json::from_str(result)?;
    if json["ok"] == false {
        return Err(json["error"]
            .as_str()
            .unwrap_or("입력값을 확인하세요.")
            .to_owned()
            .into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn op(kind: u32) -> Action {
        Action {
            kind,
            ..Default::default()
        }
    }
    fn saved(c: &Core, xml: bool) -> Core {
        load(&serialize(c, 0, xml).unwrap()).unwrap()
    }
    fn grid(c: &Core) -> Action {
        let mut r = None;
        objects::list(c, 0, |a, _| {
            if a.kind == 3 {
                r = Some(a)
            }
        })
        .unwrap();
        r.unwrap()
    }
    fn numbers() -> Core {
        let mut c = load(&[]).unwrap();
        c.insert_text_native(0, 0, 0, "12,3,").unwrap();
        edit(
            &mut c,
            0,
            Action {
                a: 0,
                b: 5,
                ..op(78)
            },
            b"",
        )
        .unwrap();
        c
    }
    #[test]
    fn search_cells36() -> Result<()> {
        let mut c = numbers();
        c.split_section_native(0, 0, 0)?;
        c.insert_text_native(1, 0, 0, "본문12")?;
        let mut hits = vec![];
        search(&c, op(103), r"(?r)\d+", |a, _| hits.push((a.para, a.cell)))?;
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert!(hits.contains(&(1, 0)) && hits.iter().any(|&(s, k)| s == 0 && k > 0));
        edit(&mut c, 0, op(116), b"(?r)\\d+\0X")?;
        let c = saved(&c, true);
        let mut replaced = vec![];
        search(&c, op(103), "X", |a, _| replaced.push((a.para, a.cell)))?;
        assert_eq!(hits, replaced);
        Ok(())
    }
    #[test]
    fn formulas_and_text() {
        for xml in [false, true] {
            let mut c = numbers();
            let r = grid(&c);
            let text = |c: &Core| table(c, 0, r).unwrap().cells[2].paragraphs[0].text.clone();
            edit(
                &mut c,
                0,
                Action {
                    kind: 70,
                    cell: 2,
                    ..r
                },
                b"=SUM(A1:B1)",
            )
            .unwrap();
            assert_eq!(text(&c), "15");
            let mut c = saved(&c, xml);
            objects::modify(
                &mut c,
                0,
                Action {
                    kind: 4,
                    cell: 1,
                    ..r
                },
                b"8",
            )
            .unwrap();
            recalc(&mut c, 0).unwrap();
            let c = saved(&c, xml);
            assert_eq!(text(&c), "20", "xml={xml}");
            let mut c = numbers();
            edit(&mut c, 0, Action { kind: 79, ..r }, b"").unwrap();
            assert_eq!(
                body(&saved(&c, xml), 0).unwrap().0.trim_end_matches('\n'),
                "12\t3\t"
            );
        }
    }
    #[test]
    fn layouts() {
        for xml in [false, true] {
            for (kind, text) in [
                (92, "60 5 80"),
                (93, "Master"),
                (95, "1"),
                (89, ""),
                (86, "rectangle"),
                (96, "foot 3 7"),
                (96, "end 3 7"),
                (84, "target"),
                (98, "revise"),
            ] {
                let mut c = load(&[]).unwrap();
                c.insert_text_native(0, 0, 0, "hello").unwrap();
                edit(
                    &mut c,
                    0,
                    Action {
                        a: 1,
                        b: 4,
                        para: 4000,
                        index: 2000,
                        ..op(kind)
                    },
                    text.as_bytes(),
                )
                .unwrap_or_else(|e| panic!("{kind} {e}"));
                let c = saved(&c, xml);
                let sec = &c.document().sections[0];
                let d = &sec.section_def;
                let valid = match kind {
                    92 => sec.paragraphs.iter().flat_map(|p| &p.controls).any(
                        |a| matches!(a,Control::ColumnDef(d) if !d.same_width&&d.widths.len()==2),
                    ),
                    93 => d
                        .master_pages
                        .iter()
                        .any(|m| m.paragraphs.iter().any(|p| p.text.contains("Master"))),
                    95 => d.text_direction == 1,
                    89 => c.document().sections.len() == 2,
                    86 => sec.paragraphs[0]
                        .controls
                        .iter()
                        .any(|a| matches!(a, Control::Shape(_))),
                    96 => {
                        if text.starts_with("foot") {
                            d.footnote_shape.start_number == 7
                        } else {
                            d.endnote_shape.start_number == 7
                        }
                    }
                    84 => c.get_bookmarks_native().unwrap().contains("target"),
                    98 => sec.paragraphs[0]
                        .controls
                        .iter()
                        .any(|a| matches!(a, Control::Field(_))),
                    _ => false,
                };
                assert!(valid, "{kind} {text} xml={xml}");
            }
        }
    }
    #[test]
    fn tables() {
        for kind in [73, 75, 76, 77, 80, 82] {
            let mut c = numbers();
            let r = grid(&c);
            let value = format!("0 {} {} 1 1 1 1", r.para, r.index);
            let mut a = Action {
                kind,
                a: 1,
                b: 1,
                cell: 65539,
                ..r
            };
            if kind == 73 {
                a.cell = 2;
            }
            if kind == 77 {
                a.b = 2;
            }
            edit(
                &mut c,
                0,
                a,
                match kind {
                    73 => b"2 2",
                    77 => value.as_bytes(),
                    82 => b"0 2|clear",
                    _ => b"",
                },
            )
            .unwrap_or_else(|e| panic!("{kind} {e}"));
            if kind == 73 {
                edit(&mut c, 0, Action { kind: 74, ..a }, b"1 1 sample").unwrap();
            }
            for xml in [false, true] {
                let doc = saved(&c, xml);
                let t = table(&doc, 0, r).unwrap();
                if kind == 77 {
                    assert_eq!(t.cells[1].paragraphs[0].text, "12")
                }
                if kind == 82 {
                    assert!(t.cells[0].paragraphs[0].text.is_empty())
                }
                if kind == 73 {
                    assert!(t.cells[2].paragraphs[0].controls.iter().any(
                        |a| matches!(a,Control::Table(t) if t.cells[0].paragraphs[0].text=="sample")
                    ))
                }
                if kind == 80 {
                    let mut doc = doc;
                    let grid = grid(&doc);
                    let region = Some((grid.para as usize, grid.index as usize, 1));
                    update(&mut doc, 0, region, "95", &[]).unwrap();
                    recalc(&mut doc, 0).unwrap();
                    let data = doc.get_chart_data_by_index_native(0).unwrap();
                    assert!(data.contains("95"), "{data}");
                    edit(&mut doc, 0, op(81), b"1 15,28").unwrap();
                    recalc(&mut doc, 0).unwrap();
                    let after = saved(&doc, xml).get_chart_data_by_index_native(0).unwrap();
                    assert!(after.contains("28"), "{after}");
                }
            }
        }
    }
}

fn search(c: &Core, r: Action, v: &str, mut send: impl FnMut(Action, &str)) -> Result<()> {
    let pattern = if r.kind == 103 {
        Some(find::Pattern::new(v)?)
    } else {
        None
    };
    let query = v.to_owned();
    let pt = query
        .trim_end_matches("pt")
        .parse::<f64>()
        .ok()
        .map(|v| (v * 100.).round() as i32);
    let mut hits = 0;
    for s in 0..c.document().sections.len() {
        let mut regions = vec![(0, None)];
        let mut id = 3;
        objects::list(c, s, |a, _| {
            if a.kind == 4 {
                regions.push((
                    id,
                    Some((a.para as usize, a.index as usize, a.cell as usize)),
                ))
            }
            id += 1
        })?;
        for (id, region) in regions {
            let ps = paragraphs(c, s, region)?;
            let mut report = |a: usize, b: usize| {
                hits += 1;
                if hits <= 50000 {
                    send(
                        Action {
                            kind: r.kind,
                            para: s as _,
                            cell: id,
                            a: a as _,
                            b: b as _,
                            ..Default::default()
                        },
                        "",
                    );
                }
            };
            if r.kind == 103 {
                let text = ps
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if let Some(pattern) = &pattern {
                    pattern.scan(&text, &mut report);
                }
            } else {
                let mut base = 0;
                for p in ps {
                    let mut start = None;
                    for (i, (off, _)) in p.text.char_indices().enumerate() {
                        let style = p.char_shape_id_at(i).unwrap_or(0);
                        let matched = c
                            .document()
                            .doc_info
                            .char_shapes
                            .get(style as usize)
                            .is_some_and(|shape| match query.as_str() {
                                "굵게" | "bold" => shape.bold,
                                "기울임" | "italic" => shape.italic,
                                "밑줄" => {
                                    shape.underline_type != rhwp::model::style::UnderlineType::None
                                }
                                "취소선" => shape.strikethrough,
                                "위 첨자" => shape.superscript,
                                "아래 첨자" => shape.subscript,
                                "외곽선" => shape.outline_type != 0,
                                "형광펜" => shape.shade_color != 0xffffffff,
                                "같은 모양" => style == r.index,
                                _ => pt == Some(shape.base_size),
                            });
                        if matched {
                            start.get_or_insert(base + off);
                        } else if let Some(from) = start.take() {
                            report(from, base + off);
                        }
                    }
                    if let Some(from) = start {
                        report(from, base + p.text.len())
                    }
                    base += p.text.len() + 1;
                }
            }
        }
    }
    if hits > 50000 {
        return Err("검색 결과가 5만 개를 넘습니다. 조건을 좁혀 주세요.".into());
    }
    Ok(())
}
fn words(text: &str, mut send: impl FnMut(Action, &str)) -> Result<()> {
    let mut candidates = std::collections::HashSet::new();
    for line in include_str!("hanja.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let mut fields = line.splitn(3, ':');
        let key = fields.next().unwrap_or_default();
        let value = fields.next().unwrap_or_default();
        let result = if key == text {
            value
        } else if value == text {
            key
        } else {
            continue;
        };
        if !result.is_empty() && candidates.insert(result) {
            send(Action::default(), result);
        }
    }
    if candidates.is_empty() {
        return Err("선택한 단어에 해당하는 한자나 독음이 없습니다.".into());
    }
    Ok(())
}
pub fn query(
    c: &Core,
    s: usize,
    r: Action,
    data: &[u8],
    mut send: impl FnMut(Action, &str),
) -> Result<()> {
    match r.kind {
        206 => send(r,&document_tools::report(c,str::from_utf8(data)?)),
        190 => {
            let filter = [str::from_utf8(data)?.to_owned()];
            for (i, h) in c.control_codes_native(&filter).iter().enumerate() {
                let label = format!(
                    "{}구역 · {}문단 · {}번째 위치{}",
                    h.section + 1,
                    h.para + 1,
                    h.offset + 1,
                    if h.path.is_empty() {
                        ""
                    } else {
                        " · 개체 안"
                    }
                );
                send(Action { a: i as _, ..r }, &label);
            }
        }
        127 => {
            let refs: Vec<Value> = serde_json::from_str(&c.list_charts_native()?)?;
            for n in 0..refs.len() {
                let chart: Value = serde_json::from_str(&c.get_chart_data_by_index_native(n)?)?;
                if let Some(groups) = chart["series"].as_array() {
                    if r.a == 3 {
                        send(r, &format!("{} {}", n + 1, chart::matrix(&chart)?));
                        continue;
                    }
                    if r.a == 1 || r.a == 2 {
                        let names: Vec<_> = if r.a == 1 {
                            chart["labels"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|v| v.as_str().unwrap_or(""))
                                .collect()
                        } else {
                            groups
                                .iter()
                                .map(|v| v["name"].as_str().unwrap_or(""))
                                .collect()
                        };
                        send(r, &format!("{} {}", n + 1, names.join("|")));
                        continue;
                    }
                    let mut values = vec![(n + 1).to_string()];
                    for group in groups {
                        if let Some(items) = group["values"].as_array() {
                            values.push(
                                items
                                    .iter()
                                    .map(|x| x.as_str().unwrap_or(""))
                                    .collect::<Vec<_>>()
                                    .join(","),
                            );
                        }
                    }
                    send(r, &values.join(" "));
                }
            }
        }
        100 => {
            let v = str::from_utf8(data)?;
            let mut map = std::collections::HashMap::new();
            let mut chars = include_str!("chinese.txt")
                .lines()
                .nth(r.a as usize)
                .ok_or("변환 오류")?
                .chars();
            while let (Some(a), Some(b)) = (chars.next(), chars.next()) {
                map.insert(a, b);
            }
            let out: String = v.chars().map(|a| *map.get(&a).unwrap_or(&a)).collect();
            send(r, &out);
        }
        101 => words(str::from_utf8(data)?, send)?,
        102 => {
            let (id, para) = style_at(c, s, r)?;
            send(
                Action {
                    para: id,
                    index: para as _,
                    ..r
                },
                "",
            );
        }
        103 | 104 => search(c, r, str::from_utf8(data)?, send)?,
        105 => compare::report(&load(data)?, c, |text| send(r, text))?,
        106 => {
            let t = table(c, s, r)?;
            if let Some(cell) = t.cells.get(r.cell as usize) {
                if data == b"field" {
                    send(r, cell.field_name.as_deref().unwrap_or_default());
                    return Ok(());
                }
                for ctrl in cell.paragraphs.iter().flat_map(|p| &p.controls) {
                    if let Control::Field(f) = ctrl {
                        if f.field_type == FieldType::Formula {
                            send(r, f.command.split("??").next().unwrap_or_default());
                        }
                    }
                }
            }
        }
        107 => {
            let a: Vec<Value> = serde_json::from_str(&c.get_bookmarks_native()?)?;
            let name = str::from_utf8(data)?.trim();
            for b in a.iter().filter(|x| x["name"] == name && x["sec"] == s) {
                let ps = paragraphs(c, s, None)?;
                let start = surface::byte(
                    ps,
                    b["para"].as_u64().ok_or("시작 문단 오류")? as _,
                    b["start"].as_u64().ok_or("시작 위치 오류")? as _,
                )?;
                let end = if let (Some(p), Some(off)) = (b["endPara"].as_u64(), b["end"].as_u64()) {
                    surface::byte(ps, p as _, off as _)?
                } else {
                    start
                };
                send(
                    Action {
                        a: start,
                        b: end,
                        ..r
                    },
                    "",
                );
            }
        }
        108 => {
            for n in 0..c.document().sections.len() {
                for m in proof::fields(c, n)? {
                    send(r, m["text"].as_str().unwrap_or(""));
                }
            }
            let a: Value = serde_json::from_str(&c.get_memo_list_json())?;
            if let Some(list) = a.as_array() {
                for item in list {
                    if let Some(t) = item["text"].as_str() {
                        for line in t.lines() {
                            send(r, line)
                        }
                    }
                }
            } else {
                send(r, &a.to_string());
            }
        }
        _ => return Err("잘못된 조회".into()),
    }
    Ok(())
}
#[test]
fn lookups() {
    let mut c = load(&[]).unwrap();
    c.insert_text_native(0, 0, 0, "한국").unwrap();
    c.split_paragraph_native(0, 0, 2, None).unwrap();
    c.insert_text_native(0, 1, 0, "한글").unwrap();
    for (kind, text, target) in [
        (100, "漢字", "汉字"),
        (101, "한국", "韓國"),
        (103, "국\\n한", ""),
        (104, "bold", ""),
    ] {
        let mut hits = vec![];
        query(
            &c,
            0,
            Action {
                kind,
                ..Default::default()
            },
            text.as_bytes(),
            |a, v| hits.push((a, v.to_string())),
        )
        .unwrap();
        if kind == 104 {
            assert!(hits.is_empty());
            continue;
        }
        assert!(hits.iter().any(|h| h.1 == target), "{kind}");
        if kind == 103 {
            assert_eq!((hits[0].0.a, hits[0].0.b), (3, 10))
        }
    }
}
#[test]
fn note_and_link() {
    for xml in [true, false] {
        let mut c = load(&[]).unwrap();
        c.insert_text_native(0, 0, 0, "가나다라마바사").unwrap();
        let r = Action {
            kind: 84,
            a: 0,
            b: 6,
            ..Default::default()
        };
        edit(&mut c, 0, r, b"target").unwrap();
        edit(
            &mut c,
            0,
            Action {
                kind: 85,
                a: 9,
                b: 15,
                ..r
            },
            b"target",
        )
        .unwrap();
        let mut items = vec![];
        let doc = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        query(&doc, 0, Action { kind: 107, ..r }, b"target", |a, _| {
            items.push((a.a, a.b))
        })
        .unwrap();
        assert_eq!(items, [(0, 6)]);
        let mut c = load(&[]).unwrap();
        commands::edit(&mut c, 0, Action { kind: 57, ..r }, b"test").unwrap();
        for (target, foot) in [("end", false), ("foot", true)] {
            edit(&mut c, 0, Action { kind: 97, ..r }, target.as_bytes()).unwrap();
            c = load(&serialize(&c, 0, xml).unwrap()).unwrap();
            assert!(c.document().sections[0].paragraphs[0]
                .controls
                .iter()
                .any(|a| match a {
                    Control::Footnote(n) => foot && n.paragraphs[0].text.contains("test"),
                    Control::Endnote(n) => !foot && n.paragraphs[0].text.contains("test"),
                    _ => false,
                }));
        }
    }
}

// Resolve each printed inner cell to an explicit path, never a screen index.
// Resolve siblings using the parent paragraph and control in the render tree.
pub fn nested_marks(
    node: &rhwp::renderer::render_tree::RenderNode,
    cell: &rhwp::model::table::Cell,
    addr: &str,
    id: u32,
    send: &mut impl FnMut(Action, &str),
) {
    use rhwp::renderer::render_tree::RenderNodeType as T;
    let tables = cell.paragraphs.iter().enumerate().flat_map(|(p, v)| {
        v.controls.iter().enumerate().filter_map(move |(j, a)| {
            if let Control::Table(t) = a {
                Some((p, j, t))
            } else {
                None
            }
        })
    });
    let tables: Vec<_> = tables.collect();
    if tables.is_empty() {
        return;
    }
    let mut stack: Vec<_> = node.children.iter().map(|v| (v, None)).collect();
    while let Some((n, mut current)) = stack.pop() {
        if !n.visible {
            continue;
        }
        if let T::Table(grid) = &n.node_type {
            let parent = grid
                .cell_context
                .as_ref()
                .and_then(|ctx| ctx.path.last())
                .map(|v| v.cell_para_index)
                .or(grid.para_index);
            current = tables
                .iter()
                .position(|(p, j, _)| Some(*p) == parent && Some(*j) == grid.control_index);
        }
        if let T::TableCell(z) = &n.node_type {
            let Some(&(p, j, t)) = current
                .and_then(|k| tables.get(k))
                .or_else(|| (tables.len() == 1).then_some(&tables[0]))
            else {
                continue;
            };
            let Some((index, inner)) = t
                .cells
                .iter()
                .enumerate()
                .find(|(_, v)| v.row == z.row && v.col == z.col)
            else {
                continue;
            };
            let path = format!("{addr} {p} {j} {index}");
            if !inner.paragraphs.is_empty()
                && inner.paragraphs.iter().all(|p| p.controls.is_empty())
            {
                let b = n.print_bbox.as_ref().unwrap_or(&n.bbox);
                let px = |n: f64| (n * 100.).round() as u32;
                send(
                    Action {
                        kind: 68,
                        para: px(b.x),
                        index: px(b.y),
                        cell: px(b.width),
                        a: px(b.height),
                        b: id,
                        ..Default::default()
                    },
                    &format!(
                        "{path} 0|{}",
                        inner
                            .paragraphs
                            .iter()
                            .map(|p| p.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    ),
                );
            } else {
                nested_marks(n, inner, &path, id, send);
            }
        } else {
            stack.extend(n.children.iter().map(|v| (v, current)));
        }
    }
}
fn nested_text(c: &mut Core, s: usize, v: &str) -> Result<()> {
    let (addr, text) = v.split_once('|').ok_or("안쪽 셀 경로 오류")?;
    let a = nums(addr)?;
    if a.len() < 7 || a.len() % 3 != 1 {
        return Err("안쪽 셀 위치 오류".into());
    }
    let lines = text.split('\n').collect::<Vec<_>>();
    let mut parent = paragraphs(c, s, None)?.get(a[0]).ok_or("셀 문단 오류")?;
    let mut path = vec![];
    let mut old = vec![];
    for step in a[1..].chunks_exact(3) {
        let Some(Control::Table(t)) = parent.controls.get(step[0]) else {
            return Err("표 경로 오류".into());
        };
        let cell = t.cells.get(step[1]).ok_or("셀 위치 오류")?;
        path.push((step[0], step[1], step[2]));
        parent = cell.paragraphs.get(step[2]).ok_or("문단 위치 오류")?;
        if path.len() == a.len() / 3 {
            if cell.paragraphs.iter().any(|p| !p.controls.is_empty()) {
                return Err("개체가 있는 안쪽 셀입니다.".into());
            }
            old = cell.paragraphs.iter().map(|p| p.text.clone()).collect();
        }
    }
    for i in (lines.len()..old.len()).rev() {
        path.last_mut().unwrap().2 = i;
        c.merge_paragraph_in_cell_by_path(s, a[0], &path)?;
        let tail = old.pop().unwrap();
        old.last_mut().unwrap().push_str(&tail);
    }
    while old.len() < lines.len() {
        path.last_mut().unwrap().2 = old.len() - 1;
        c.split_paragraph_in_cell_by_path(
            s,
            a[0],
            &path,
            old.last().unwrap().chars().count(),
            None,
        )?;
        old.push(String::new());
    }
    for (i, (before, line)) in old.iter().zip(lines).enumerate() {
        if before == line {
            continue;
        }
        path.last_mut().unwrap().2 = i;
        if !before.is_empty() {
            c.delete_text_in_cell_by_path(s, a[0], &path, 0, before.chars().count())?;
        }
        if !line.is_empty() {
            c.insert_text_in_cell_by_path(s, a[0], &path, 0, line)?;
        }
    }
    Ok(())
}
#[test]
fn inner_marks() {
    let mut c = load(include_bytes!("../tests/extended.hwpx")).unwrap();
    let mut cells = vec![];
    objects::geometry(&c, 0, 0, |a, v| {
        if a.kind == 68 {
            cells.push(v.to_owned())
        }
    })
    .unwrap();
    assert_eq!(cells.len(), 8);
    let addr = cells.iter().find_map(|v| v.strip_suffix("|test")).unwrap();
    nested_text(&mut c, 0, &format!("{addr}|안녕\n둘째")).unwrap();
    for xml in [false, true] {
        let mut d = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        let mut labels = vec![];
        objects::geometry(&d, 0, 0, |a, v| {
            if a.kind == 68 {
                labels.push(v.to_owned())
            }
        })
        .unwrap();
        assert!(labels.iter().any(|v| v.ends_with("|안녕\n둘째")));
        nested_text(&mut d, 0, &format!("{addr}|하나")).unwrap();
    }
    nested_text(&mut c, 0, &format!("{addr}|안녕")).unwrap();
    for xml in [false, true] {
        let c = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        let mut hits = 0;
        objects::geometry(&c, 0, 0, |a, v| {
            if a.kind == 68 && v.ends_with("|안녕") {
                hits += 1
            }
        })
        .unwrap();
        assert_eq!(hits, 1);
    }
}
#[test]
fn sketch_and_paint() {
    let mut c = load(&[]).unwrap();
    c.insert_text_native(0, 0, 0, "abcd").unwrap();
    c.apply_char_format_native(0, 0, 0, 2, r#"{"bold":true}"#)
        .unwrap();
    let (style, para) = style_at(&c, 0, Action::default()).unwrap();
    edit(
        &mut c,
        0,
        Action {
            kind: 83,
            a: 2,
            b: 4,
            para: style,
            index: para as _,
            ..Default::default()
        },
        b"",
    )
    .unwrap();
    edit(
        &mut c,
        0,
        Action {
            kind: 109,
            para: 4,
            index: 22000,
            cell: 13000,
            a: 3,
            b: 2,
            ..Default::default()
        },
        b"",
    )
    .unwrap();
    for xml in [true, false] {
        let c = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        assert_eq!(signature(&c, 0).unwrap().len(), 7);
        assert!(body(&c, 0).unwrap().1.iter().all(|v| v.face & 1 == 1));
    }
}
#[test]
fn guest_advanced() {
    let c = load(include_bytes!("../tests/chart.hwp")).unwrap();
    let mut inner = vec![];
    objects::geometry(&c, 0, 0, |a, t| {
        if a.kind == 68 {
            inner.push(t.to_owned())
        }
    })
    .unwrap();
    assert!(inner.iter().any(|s| s.ends_with("|edited")));
    assert!(inner.iter().any(|s| s.ends_with("|test")));
    assert!(signature(&c, 0).unwrap().iter().any(|v| v.0 == 6));
    let c = load(include_bytes!("../tests/proof.hwpx")).unwrap();
    assert!(c.get_memo_list_json().contains("revise"));
    assert_eq!(body(&c, 0).unwrap().0, "before");
}

#[test]
fn replace_document() {
    let mut c = load(&[]).unwrap();
    update(&mut c, 0, None, "first\nsecond\nfirst\nsecond", &[]).unwrap();
    edit(
        &mut c,
        0,
        Action {
            kind: 116,
            ..Default::default()
        },
        b"st\\nse\0-",
    )
    .unwrap();
    assert_eq!(body(&c, 0).unwrap().0, "fir-cond\nfir-cond");
}

#[test]
fn groups() {
    let mut c = load(&[]).unwrap();
    for shape in ["polygon", "arc"] {
        edit(
            &mut c,
            0,
            Action {
                kind: 86,
                ..Default::default()
            },
            shape.as_bytes(),
        )
        .unwrap();
    }
    edit(
        &mut c,
        0,
        Action {
            kind: 125,
            ..Default::default()
        },
        b"1 2",
    )
    .unwrap();
    for xml in [true, false] {
        let mut d = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        edit(
            &mut d,
            0,
            Action {
                kind: 126,
                ..Default::default()
            },
            b"1",
        )
        .unwrap();
        assert_eq!(
            paragraphs(&d, 0, None)
                .unwrap()
                .iter()
                .flat_map(|p| &p.controls)
                .filter(|v| matches!(v, Control::Shape(_)))
                .count(),
            2
        );
    }
}

#[test]
fn alternate_masters() {
    let mut c = load(&[]).unwrap();
    for text in ["@odd odd", "@even even"] {
        edit(
            &mut c,
            0,
            Action {
                kind: 93,
                ..Default::default()
            },
            text.as_bytes(),
        )
        .unwrap();
    }
    for xml in [false, true] {
        let d = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        let pages = &d.document().sections[0].section_def.master_pages;
        for (side, text) in [(1, "even"), (2, "odd")] {
            assert!(
                pages
                    .iter()
                    .any(|p| p.apply_to as u8 == side && p.paragraphs[0].text == text),
                "{xml} {side}"
            );
        }
    }
}
#[test]
fn drawing30() -> Result<()> {
    for v in [
        "curve 0,0 1000,1300 2500,400 3000,0",
        "connector-arc-arrow",
        "connector-straight-arrow",
        "connector-stroke-arrow",
    ] {
        let mut c = load(&[])?;
        edit(
            &mut c,
            0,
            Action {
                kind: 86,
                para: 3000,
                index: 1300,
                ..Default::default()
            },
            v.as_bytes(),
        )?;
        for xml in [false, true] {
            let bytes = serialize(&c, 0, xml)?;
            let doc = load(&bytes)?;
            let shape = doc.document().sections[0].paragraphs[0]
                .controls
                .iter()
                .find_map(|v| {
                    if let Control::Shape(s) = v {
                        Some(s.as_ref())
                    } else {
                        None
                    }
                })
                .ok_or("그리기 개체 누락")?;
            if v.starts_with("curve") {
                let rhwp::model::shape::ShapeObject::Curve(s) = shape else {
                    panic!("curve {xml}")
                };
                assert_eq!(s.points.len(), 4);
                assert_eq!(s.segment_types, vec![1, 1, 1]);
            }
        }
    }
    Ok(())
}
#[test]
fn search30() -> Result<()> {
    let mut c = load(&[])?;
    update(&mut c, 0, None, "가 AbC abc abcd\nabc", &[])?;
    for (q, count) in [("(?i)ABC", 4), ("(?w)abc", 2)] {
        let mut matches = vec![];
        search(
            &c,
            Action {
                kind: 103,
                ..Default::default()
            },
            q,
            |a, _| matches.push((a.a, a.b)),
        )?;
        assert_eq!(matches.len(), count);
    }
    edit(
        &mut c,
        0,
        Action {
            kind: 116,
            ..Default::default()
        },
        b"(?w)abc\0X",
    )?;
    assert_eq!(body(&c, 0)?.0, "가 AbC X abcd\nX");
    Ok(())
}

fn master_graphic(core: &mut Core, s: usize, value: &str) -> Result<()> {
    use rhwp::model::shape::{CommonObjAttr, TextWrap};
    fn attr(control: &mut Control) -> Option<&mut CommonObjAttr> {
        match control {
            Control::Picture(p) => Some(&mut p.common),
            Control::Shape(v) => Some(v.common_mut()),
            _ => None,
        }
    }
    let mut args = value.split_whitespace();
    let command = args.next().ok_or("바탕쪽 명령 누락")?;
    let side = match args.next() {
        Some("양쪽") => 0,
        Some("짝수") => 1,
        Some("홀수") => 2,
        _ => return Err("양쪽, 홀수, 짝수 중 하나를 먼저 입력하세요.".into()),
    };
    let n = args
        .next()
        .ok_or("그림·도형 번호 누락")?
        .parse::<usize>()?
        .checked_sub(1)
        .ok_or("번호는 1부터 시작합니다.")?;
    let mut coord = || -> Result<u32> {
        let x = args.next().ok_or("위치 누락")?.parse::<f64>()?;
        if !(0.0..=1100.).contains(&x) {
            return Err("위치를 mm 단위로 입력하세요.".into());
        }
        Ok((x * 7200. / 25.4).round() as u32)
    };
    let (x, y) = if command == "@remove" {
        (0, 0)
    } else {
        (coord()?, coord()?)
    };
    if args.next().is_some() {
        return Err("입력 항목이 너무 많습니다.".into());
    }
    let is_graphic = |c: &Control| matches!(c, Control::Shape(_) | Control::Picture(_));
    let slot = |c: &Core| {
        c.document().sections[s]
            .section_def
            .master_pages
            .iter()
            .position(|p| !p.is_extension && p.apply_to as u8 == side)
    };
    let copied = if command == "@copy" {
        let mut v = core.document().sections[s]
            .paragraphs
            .iter()
            .flat_map(|p| p.controls.iter())
            .filter(|a| is_graphic(a))
            .nth(n)
            .ok_or("본문 그림·도형 번호를 확인하세요.")?
            .clone();
        if slot(core).is_none() {
            core.create_master_page_native(s, &json!({"applyTo":side}).to_string())?;
        }
        let mut id = 0u32;
        for sec in &core.document().sections {
            for control in sec
                .paragraphs
                .iter()
                .chain(
                    sec.section_def
                        .master_pages
                        .iter()
                        .flat_map(|m| m.paragraphs.iter()),
                )
                .flat_map(|p| p.controls.iter())
            {
                let a = match control {
                    Control::Picture(p) => &p.common,
                    Control::Shape(v) => v.common(),
                    _ => continue,
                };
                id = id.max(a.instance_id);
            }
        }
        attr(&mut v).ok_or("복사할 수 없는 개체")?.instance_id =
            id.checked_add(1).ok_or("개체 번호 한도")?;
        Some(v)
    } else {
        None
    };
    let id = slot(core).ok_or("바탕쪽이 없습니다.")?;
    let sec = &mut core.document_mut().sections[s];
    let page = &sec.section_def.page_def;
    if x >= page.width || y >= page.height {
        return Err("용지 안에 위치를 지정하세요.".into());
    }
    let ps = &mut sec.section_def.master_pages[id].paragraphs;
    let (pi, ci) = if let Some(v) = copied {
        let mut p = Paragraph::new_empty();
        p.char_count += 8;
        p.control_mask |= 1 << 11;
        p.controls.push(v);
        p.ctrl_data_records.push(None);
        ps.push(p);
        (ps.len() - 1, 0)
    } else {
        ps.iter()
            .enumerate()
            .flat_map(|(pi, p)| {
                p.controls
                    .iter()
                    .enumerate()
                    .map(move |(ci, c)| (pi, ci, c))
            })
            .filter(|v| is_graphic(v.2))
            .nth(n)
            .map(|(pi, ci, _)| (pi, ci))
            .ok_or("바탕쪽 그림·도형 번호를 확인하세요.")?
    };
    if command == "@remove" {
        if attr(&mut ps[pi].controls[ci])
            .ok_or("해당 개체가 없습니다.")?
            .locked
        {
            return Err("잠긴 개체입니다.".into());
        }
        ps[pi].remove_control(ci);
        if ps[pi].text.is_empty() && ps[pi].controls.is_empty() && ps.len() > 1 {
            ps.remove(pi);
        }
    } else {
        let a = attr(&mut ps[pi].controls[ci]).ok_or("해당 개체가 없습니다.")?;
        if a.locked {
            return Err("잠긴 개체입니다.".into());
        }
        a.attr = 0;
        a.horizontal_offset = x;
        a.vertical_offset = y;
        a.vert_rel_to = Default::default();
        a.horz_rel_to = Default::default();
        a.vert_align = Default::default();
        a.horz_align = Default::default();
        a.treat_as_char = false;
        a.text_wrap = TextWrap::BehindText;
        a.flow_with_text = false;
        a.allow_overlap = true;
    }
    sec.raw_stream = None;
    // Hand the master list to the editor so HWP raw records and the section
    // definition used by serialization follow the modified model.
    core.insert_text_in_header_footer_native(s, true, u8::try_from(id + 16)?, 0, 0, "")?;
    core.refresh_section_native(s)?;
    Ok(())
}
#[test]
fn master30() -> Result<()> {
    let mut c = load(&[])?;
    edit(
        &mut c,
        0,
        Action {
            kind: 86,
            ..Default::default()
        },
        b"ellipse",
    )?;
    objects::modify(
        &mut c,
        0,
        Action {
            kind: 6,
            a: 3000,
            b: 2000,
            ..Default::default()
        },
        include_bytes!("../tests/picture.png"),
    )?;
    for i in [1, 2] {
        master_graphic(&mut c, 0, &format!("@copy 양쪽 {i} 15 20"))?;
    }
    for xml in [false, true] {
        let mut d = load(&serialize(&c, 0, xml)?)?;
        master_graphic(&mut d, 0, "@move 양쪽 1 25 30")?;
        let mut d = load(&serialize(&d, 0, xml)?)?;
        let ps = &d.document().sections[0].section_def.master_pages[0].paragraphs;
        let items = ps
            .iter()
            .flat_map(|p| p.controls.iter())
            .filter_map(|v| match v {
                Control::Shape(q) => Some(q.common()),
                Control::Picture(q) => Some(&q.common),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].horizontal_offset, 7087);
        let ps = &mut d.document_mut().sections[0].section_def.master_pages[0].paragraphs;
        let p = ps
            .iter_mut()
            .rev()
            .find(|p| !p.controls.is_empty())
            .unwrap();
        p.insert_text_at(0, "보존");
        master_graphic(&mut d, 0, "@remove 양쪽 2")?;
        let d = load(&serialize(&d, 0, xml)?)?;
        assert!(d.document().sections[0].section_def.master_pages[0]
            .paragraphs
            .iter()
            .any(|p| p.text == "보존"));
        assert_eq!(
            d.document().sections[0].section_def.master_pages[0]
                .paragraphs
                .iter()
                .flat_map(|p| &p.controls)
                .filter(|v| matches!(v, Control::Shape(_) | Control::Picture(_)))
                .count(),
            1
        );
    }
    Ok(())
}

#[test]
fn regex_capture37() -> Result<()> {
    let mut c = load(&[])?;
    update(&mut c, 0, None, "제12조 제3조\n제42조", &[])?;
    edit(
        &mut c,
        0,
        Action {
            kind: 116,
            ..Default::default()
        },
        "(?r)제(?P<num>[0-9]+)(조)\0$2 ${num} ($$)".as_bytes(),
    )?;
    assert_eq!(body(&c, 0)?.0, "조 12 ($) 조 3 ($)\n조 42 ($)");
    edit(
        &mut c,
        0,
        Action {
            kind: 116,
            ..Default::default()
        },
        "조\0$1".as_bytes(),
    )?;
    assert_eq!(body(&c, 0)?.0, "$1 12 ($) $1 3 ($)\n$1 42 ($)");
    Ok(())
}

#[test]
fn selective_paint() -> Result<()> {
    let mut c = load(&[])?;
    update(&mut c, 0, None, "가A\nB\nC", &[])?;
    c.apply_char_format_native(0, 0, 0, 1, r#"{"bold":true}"#)?;
    c.apply_para_format_native(0, 0, r#"{"alignment":"center"}"#)?;
    let (style, para) = style_at(
        &c,
        0,
        Action {
            a: 3,
            b: 3,
            ..Default::default()
        },
    )?;
    assert_eq!(
        style,
        paragraphs(&c, 0, None)?[0].char_shape_id_at(0).unwrap()
    );
    let op = Action {
        kind: 83,
        para: style,
        index: para as _,
        a: 5,
        b: 7,
        ..Default::default()
    };
    let old = paragraphs(&c, 0, None)?[1].para_shape_id;
    assert_ne!(para, old);
    edit(&mut c, 0, op, b"char")?;
    assert_eq!(paragraphs(&c, 0, None)?[1].para_shape_id, old);
    assert_eq!(paragraphs(&c, 0, None)?[1].char_shape_id_at(0), Some(style));
    edit(&mut c, 0, op, b"para")?;
    assert_eq!(paragraphs(&c, 0, None)?[1].para_shape_id, para);
    assert_eq!(paragraphs(&c, 0, None)?[2].para_shape_id, old);
    edit(&mut c, 0, Action { a: 7, b: 8, ..op }, b"para")?;
    assert_ne!(paragraphs(&c, 0, None)?[2].char_shape_id_at(0), Some(style));
    Ok(())
}

#[test]
fn codes40() -> Result<()> {
    let mut c = load(include_bytes!("../tests/compose39.hwpx"))?;
    for kind in ["덧말", "글자 겹치기"] {
        let mut count = 0;
        query(
            &c,
            0,
            Action {
                kind: 190,
                ..Default::default()
            },
            kind.as_bytes(),
            |_, _| count += 1,
        )?;
        assert_eq!(count, 1);
        edit(
            &mut c,
            0,
            Action {
                kind: 191,
                b: 1,
                ..Default::default()
            },
            kind.as_bytes(),
        )?;
        assert!(c.control_codes_native(&[kind.to_owned()]).is_empty());
    }
    assert_eq!(c.control_codes_native(&["표".to_owned()]).len(), 1);
    Ok(())
}

#[test]
fn master_paragraph_and_section43() -> Result<()> {
    let mut c = load(&[])?;
    for (kind, v) in [
        (93, "@paragraph 홀수 1 첫 문단"),
        (93, "@paragraph 홀수 2 둘째 문단"),
        (93, "@paragraph 홀수 1 변경"),
        (91, "@tabs 12"),
        (91, "@grid 8 5"),
        (
            91,
            r#"{"hideMasterPage":true,"hideFill":true,"hideBorder":true}"#,
        ),
    ] {
        edit(
            &mut c,
            0,
            Action {
                kind,
                ..Default::default()
            },
            v.as_bytes(),
        )?;
    }
    for xml in [false, true] {
        let d = load(&serialize(&c, 0, xml)?)?;
        let def = &d.document().sections[0].section_def;
        let ps = &def
            .master_pages
            .iter()
            .find(|m| m.apply_to as u8 == 2)
            .unwrap()
            .paragraphs;
        assert_eq!(ps[0].text, "변경");
        assert_eq!(ps[1].text, "둘째 문단");
        assert_eq!((def.line_grid, def.char_grid), (2268, 1417), "xml={xml}");
        assert_eq!(def.default_tab_spacing, 3402);
        assert!(
            def.hide_master_page && def.hide_border && def.hide_fill,
            "xml={xml}"
        );
    }
    Ok(())
}
