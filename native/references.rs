// When a cell splits the document grid gains tracks, including in unrelated
// rows. Translate explicit A1 references to the old track's leading edge.
use super::*;
fn tracks(before: &[u32], after: &[u32]) -> Vec<usize> {
    fn edges(widths: &[u32]) -> Vec<u64> {
        let mut n = 0;
        widths
            .iter()
            .map(|w| {
                let v = n;
                n += u64::from(*w);
                v
            })
            .collect()
    }
    let target = edges(after);
    if before.len() >= after.len() {
        return (0..before.len()).collect();
    }
    let mut min = 0;
    edges(before)
        .into_iter()
        .enumerate()
        .map(|(i, off)| {
            let end = after.len() - (before.len() - i);
            let idx = (min..=end)
                .min_by_key(|k| off.abs_diff(target[*k]))
                .unwrap_or(min);
            min = idx + 1;
            idx
        })
        .collect()
}
fn translate(text: &str, cols: &[usize], rows: &[usize]) -> String {
    let mut out = String::new();
    let bytes = text.as_bytes();
    let mut pos = 0;
    let mut quoted = false;
    while pos < bytes.len() {
        let start = pos;
        if bytes[pos] == b'"' {
            quoted = !quoted;
        }
        if !quoted
            && bytes[pos].is_ascii_alphabetic()
            && (pos == 0 || !bytes[pos - 1].is_ascii_alphanumeric())
        {
            let mut col = 0usize;
            while pos < bytes.len() && bytes[pos].is_ascii_alphabetic() {
                col = col
                    .saturating_mul(26)
                    .saturating_add((bytes[pos].to_ascii_uppercase() - b'A' + 1) as _);
                pos += 1;
            }
            let digit = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                pos += 1;
            }
            if let Ok(n) = text[digit..pos].parse::<usize>() {
                if col <= cols.len() && n > 0 && n <= rows.len() && bytes.get(pos) != Some(&b'(') {
                    let mut k = cols[col - 1] + 1;
                    let mut name = vec![];
                    while k > 0 {
                        k -= 1;
                        name.push((b'A' + (k % 26) as u8) as char);
                        k /= 26;
                    }
                    out.extend(name.into_iter().rev());
                    out += &(rows[n - 1] + 1).to_string();
                    continue;
                }
            }
        } else {
            pos += text[pos..].chars().next().unwrap().len_utf8();
        }
        out += &text[start..pos];
    }
    out
}
pub fn split(
    c: &mut Core,
    s: usize,
    i: usize,
    j: usize,
    widths: &[u32],
    heights: &[u32],
) -> Result<()> {
    let Control::Table(t) = &c.document().sections[s].paragraphs[i].controls[j] else {
        return Err("표가 없습니다.".into());
    };
    let cols = tracks(widths, &t.get_column_widths());
    let rows = tracks(heights, &t.get_row_heights());
    let mut updates = vec![];
    for (k, cell) in t.cells.iter().enumerate() {
        for field in cell.paragraphs.iter().flat_map(|p| &p.controls) {
            if let Control::Field(f) = field {
                if f.field_type != rhwp::model::control::FieldType::Formula {
                    continue;
                }
                if let Some((expr, tail)) = f.command.split_once("??") {
                    let edited = translate(expr, &cols, &rows);
                    if edited != expr {
                        let format = tail.split(";;").next().unwrap_or("%g");
                        updates.push((k, edited, format.to_string()));
                    }
                }
            }
        }
    }
    for (k, expr, fmt) in updates {
        c.set_table_cell_formula(s, i, j, k, &expr, &fmt)?;
    }
    Ok(())
}
#[test]
fn guest_formula_on_split() {
    for xml in [false, true] {
        let mut c = load(include_bytes!("../tests/extended.hwpx")).unwrap();
        let mut a = Action::default();
        objects::list(&c, 0, |x, _| {
            if x.kind == 3 {
                a = x
            }
        })
        .unwrap();
        let (i, j) = (a.para as usize, a.index as usize);
        objects::modify(
            &mut c,
            0,
            Action {
                kind: 39,
                a: 3,
                b: 2,
                cell: 3 << 16 | 2,
                ..a
            },
            b"1 2",
        )
        .unwrap();
        extra::recalc(&mut c, 0).unwrap();
        let c = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        let Control::Table(t) = &c.document().sections[0].paragraphs[i].controls[j] else {
            panic!()
        };
        assert_eq!(t.cells[3].paragraphs[0].text, "20");
        for idx in [5, 6] {
            assert!(t.cells[idx]
                .paragraphs
                .iter()
                .flat_map(|p| &p.controls)
                .any(|v| matches!(v,Control::Table(t) if t.cells[1].paragraphs[0].text=="test")));
        }
    }
}
