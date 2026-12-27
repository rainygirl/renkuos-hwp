//! Native format bar. Family indices refer to the same immutable font database
//! used to paint the page. Original per-script font slots survive unrelated edits.
use super::*;
use rhwp::model::style::{Alignment, LineSpacingType, UnderlineType};
use rhwp::renderer::style_resolver::detect_lang_category;
use serde_json::json;
use std::sync::OnceLock;
pub const ALIGN: [&str; 6] = ["left", "center", "right", "justify", "distribute", "split"];

pub(super) fn families() -> &'static [String] {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let db = layout::font_db();
        let mut names: Vec<_> = db
            .faces()
            .filter_map(|face| {
                face.families
                    .iter()
                    .find(|f| f.0.chars().any(|c| ('가'..='힣').contains(&c)))
                    .or_else(|| face.families.first())
                    .map(|f| f.0.clone())
            })
            .collect();
        names.extend(hft::installed().keys().cloned());
        names.sort();
        names.dedup();
        names
    })
}

pub fn edit(core: &mut Core, s: usize, r: Region, op: Action) -> Result<()> {
    let slot = op.a >> 16;
    let op = Action {
        a: op.a & 0xffff,
        ..op
    };
    let props = match op.a {
        16 => json!({"fontName":families().get(op.b as usize).ok_or("글꼴을 찾을 수 없습니다.")?}),
        17 if (100..=409600).contains(&op.b) => json!({"fontSize":op.b}),
        18 if op.b <= 0xffffff => json!({"textColor":format!("#{:06x}",op.b)}),
        19 if op.b <= 0xffffff => json!({"shadeColor":format!("#{:06x}",op.b)}),
        20 => json!({"underline":op.b!=0}),
        21 => json!({"strikethrough":op.b!=0}),
        23 if op.b <= 2 => json!({"superscript":op.b==1,"subscript":op.b==2}),
        24 if op.b <= 7 => json!({"outlineType":op.b}),
        25 if op.b <= 2 => {
            json!({"shadowType":op.b,"shadowOffsetX":10,"shadowOffsetY":10,"shadowColor":"#888888"})
        }
        26 if (50..=200).contains(&op.b) => json!({"ratios": vec![op.b;7]}),
        27 if (-50..=50).contains(&(op.b as i32)) => json!({"spacings": vec![op.b as i32;7]}),
        28 if op.b <= 2 => json!({"emboss":op.b==1,"engrave":op.b==2}),
        29 if (10..=250).contains(&op.b) => json!({"relativeSizes":vec![op.b;7]}),
        30 if (-100..=100).contains(&(op.b as i32)) => json!({"charOffsets":vec![op.b as i32;7]}),
        31 if op.b <= 6 => json!({"emphasisDot":op.b}),
        32 if op.b <= 1 => json!({"kerning":op.b!=0}),
        33 if op.b <= 12 => json!({"underline":true,"underlineShape":op.b}),
        34 if op.b <= 12 => json!({"strikethrough":true,"strikeShape":op.b}),
        35 if op.b <= 3 => {
            json!({"underlineType":(["None","Bottom","Top","Center"][op.b as usize])})
        }
        36 if op.b <= 0xffffff => json!({"underlineColor":format!("#{:06x}",op.b)}),
        37 if op.b <= 0xffffff => json!({"strikeColor":format!("#{:06x}",op.b)}),
        38 if op.b <= 0xffffff => json!({"shadowColor":format!("#{:06x}",op.b)}),
        _ => return Err("잘못된 문자 서식입니다.".into()),
    }
    .to_string();
    if slot == 0 {
        apply(core, s, r, op.para, op.index, &props)?;
    } else if slot <= 7 && matches!(op.a, 16 | 26 | 27 | 29 | 30) {
        apply_slot(core, s, r, op, slot as usize - 1, &props)?;
    } else {
        return Err("글자 모양 언어 오류".into());
    }
    if op.a == 16 {
        let family = &families()[op.b as usize];
        if hft::installed().contains_key(family) {
            for f in core
                .document_mut()
                .doc_info
                .font_faces
                .iter_mut()
                .flatten()
                .filter(|f| f.name == *family && f.raw_data.is_none() && !f.is_embedded)
            {
                f.alt_type = 2;
            }
        }
    }
    Ok(())
}

// Build a separate edit for each original run. A mixed selection may
// contain different values even for slots that are not currently visible.
fn apply_slot(
    core: &mut Core,
    s: usize,
    r: Region,
    op: Action,
    lang: usize,
    props: &str,
) -> Result<()> {
    let ps = paragraphs(core, s, r)?;
    let (i, a) = surface::locate(ps, op.para as usize);
    let (j, b) = surface::locate(ps, op.index as usize);
    let mut runs = Vec::new();
    for k in i..=j {
        let p = &ps[k];
        let mut x = if k == i { a } else { 0 };
        let end = if k == j { b } else { p.text.chars().count() };
        let base = surface::byte(ps, k, 0)?;
        let bytes: Vec<_> = p
            .text
            .char_indices()
            .map(|(off, _)| base + off as u32)
            .chain([base + p.text.len() as u32])
            .collect();
        while x < end {
            let id = p.char_shape_id_at(x).unwrap_or(0);
            let mut y = x + 1;
            while y < end && p.char_shape_id_at(y).unwrap_or(0) == id {
                y += 1;
            }
            runs.push((bytes[x], bytes[y], id as usize));
            x = y;
        }
    }
    if runs.is_empty() {
        return Ok(());
    }
    // Let the engine register a previously unseen family and invalidate
    // DocInfo before using the language-specific font id.
    let target = if op.a == 16 {
        let (lo, hi, _) = runs[0];
        apply(core, s, r, lo, hi, props)?;
        let ps = paragraphs(core, s, r)?;
        let (k, x) = surface::locate(ps, lo as usize);
        let id = ps[k].char_shape_id_at(x).ok_or("글꼴 등록 오류")?;
        core.document().doc_info.char_shapes[id as usize].font_ids[lang]
    } else {
        0
    };
    for (lo, hi, id) in runs {
        let cs = core
            .document()
            .doc_info
            .char_shapes
            .get(id)
            .ok_or("글자 모양 오류")?;
        let json = match op.a {
            16 => {
                let mut arr = cs.font_ids;
                arr[lang] = target;
                json!({"fontIds":arr})
            }
            26 => {
                let mut arr = cs.ratios;
                arr[lang] = op.b as u8;
                json!({"ratios":arr})
            }
            27 => {
                let mut arr = cs.spacings;
                arr[lang] = op.b as i8;
                json!({"spacings":arr})
            }
            29 => {
                let mut arr = cs.relative_sizes;
                arr[lang] = op.b as u8;
                json!({"relativeSizes":arr})
            }
            30 => {
                let mut arr = cs.char_offsets;
                arr[lang] = op.b as i8;
                json!({"charOffsets":arr})
            }
            _ => return Err("지원하지 않는 언어별 서식".into()),
        };
        apply(core, s, r, lo, hi, &json.to_string())?;
    }
    Ok(())
}
fn apply(core: &mut Core, s: usize, r: Region, lo: u32, hi: u32, props: &str) -> Result<()> {
    if lo >= hi {
        return Ok(());
    }
    let ps = paragraphs(core, s, r)?;
    let (first, start) = surface::locate(ps, lo as usize);
    let (last, end) = surface::locate(ps, hi as usize);
    for i in first..=last {
        let a = if i == first { start } else { 0 };
        let b = if i == last {
            end
        } else {
            paragraphs(core, s, r)?[i].text.chars().count()
        };
        if a >= b {
            continue;
        }
        if let Some((p, c, k)) = r {
            core.apply_char_format_in_cell_native(s, p, c, k, i, a, b, props)?;
        } else {
            core.apply_char_format_native(s, i, a, b, props)?;
        }
    }
    Ok(())
}

pub fn describe(
    core: &Core,
    s: usize,
    r: Region,
    op: Action,
    mut send: impl FnMut(Action, &str),
) -> Result<()> {
    if op.b & 16 != 0 {
        for (n, name) in families().iter().enumerate() {
            send(
                Action {
                    kind: 51,
                    a: n as u32,
                    ..Default::default()
                },
                name,
            )
        }
    }
    let ps = paragraphs(core, s, r)?;
    let doc = &core.document().doc_info;
    let lo = op.para.min(op.index);
    let hi = op.para.max(op.index);
    let (first, start) = surface::locate(ps, lo as usize);
    let (last, end) = surface::locate(ps, hi as usize);
    let mut family: Option<&str> = None;
    let mut size = None;
    let mut alignment = None;
    // A mixed selection has no single value. Keep this distinct from black or off.
    let mut values = [None; 5];
    let mut merge = |index: usize, v: u32| {
        values[index] = Some(if values[index].is_some_and(|n| n != v) {
            u32::MAX
        } else {
            v
        });
    };
    let rgb = |bgr: u32| bgr.swap_bytes() >> 8;
    for (i, p) in ps.iter().enumerate().take(last + 1).skip(first) {
        if i == last && end == 0 && i != first {
            break;
        }
        if let Some(ps) = doc.para_shapes.get(p.para_shape_id as usize) {
            merge(
                4,
                if ps.line_spacing_type == LineSpacingType::Percent {
                    ps.line_spacing.max(0) as u32
                } else {
                    0
                },
            );
        }
        let align = doc
            .para_shapes
            .get(p.para_shape_id as usize)
            .map_or(6, |ps| match ps.alignment {
                Alignment::Left => 0,
                Alignment::Center => 1,
                Alignment::Right => 2,
                Alignment::Justify => 3,
                Alignment::Distribute => 4,
                Alignment::Split => 5,
            });
        alignment = Some(if alignment.is_some_and(|old| old != align) {
            6
        } else {
            align
        });
        let mut inspect = |n: usize, c: char| {
            let id = p.char_shape_id_at(n).unwrap_or(0) as usize;
            if let Some(cs) = doc.char_shapes.get(id) {
                merge(0, rgb(cs.text_color));
                merge(1, rgb(cs.shade_color));
                merge(2, u32::from(cs.underline_type == UnderlineType::Bottom));
                merge(3, u32::from(cs.strikethrough));
                let lang = detect_lang_category(c);
                let name = doc
                    .font_faces
                    .get(lang)
                    .and_then(|f| f.get(cs.font_ids[lang] as usize))
                    .or_else(|| doc.font_faces.first()?.get(cs.font_ids[0] as usize))
                    .map_or("", |f| f.name.as_str());
                family = Some(if family.is_some_and(|old| old != name) {
                    ""
                } else {
                    name
                });
                size = Some(if size.is_some_and(|old| old != cs.base_size) {
                    0
                } else {
                    cs.base_size
                });
            }
        };
        if lo == hi {
            let n = start.saturating_sub(1);
            inspect(n, p.text.chars().nth(n).unwrap_or('가'));
        } else {
            let a = if i == first { start } else { 0 };
            let b = if i == last { end } else { usize::MAX };
            for (n, c) in p.text.chars().enumerate().take(b).skip(a) {
                inspect(n, c);
            }
        }
    }
    send(
        Action {
            kind: 52,
            para: values[0].unwrap_or(0),
            index: values[1].unwrap_or(0xffffff),
            cell: values[2].unwrap_or(0),
            a: values[3].unwrap_or(0),
            b: values[4].unwrap_or(0),
            ..Default::default()
        },
        "",
    );
    send(
        Action {
            kind: 50,
            a: size.unwrap_or(1000).max(0) as u32,
            b: alignment.unwrap_or(6),
            ..Default::default()
        },
        family.unwrap_or(""),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn current(core: &Core, r: Region, lo: u32, hi: u32) -> (String, u32, u32) {
        let mut value = None;
        describe(
            core,
            0,
            r,
            Action {
                para: lo,
                index: hi,
                ..Default::default()
            },
            |a, name| value = Some((name.to_string(), a.a, a.b)),
        )
        .unwrap();
        value.unwrap()
    }
    #[test]
    fn format_round_trip() {
        let mut core = load(include_bytes!("../tests/inline.hwpx")).unwrap();
        let mut cell = None;
        objects::list(&core, 0, |a, _| {
            if a.kind == 4 && cell.is_none() {
                cell = Some((a.para as usize, a.index as usize, a.cell as usize))
            }
        })
        .unwrap();
        assert!(cell.is_some());
        for r in [None, cell] {
            let end = if r.is_none() { 7 } else { 6 };
            apply(&mut core, 0, r, 0, end, r#"{"fontName":"Noto Serif"}"#).unwrap();
            edit(
                &mut core,
                0,
                r,
                Action {
                    a: 17,
                    b: 1450,
                    index: end,
                    ..Default::default()
                },
            )
            .unwrap();
            for n in 0..6 {
                ruler::edit(
                    &mut core,
                    0,
                    r,
                    Action {
                        a: 10 + n,
                        index: end,
                        ..Default::default()
                    },
                )
                .unwrap();
                assert_eq!(current(&core, r, 0, end), ("Noto Serif".into(), 1450, n));
            }
            assert_eq!(current(&core, r, 0, end + 1).1, 0);
        }
        for hwpx in [false, true] {
            let out = load(&serialize(&core, 0, hwpx).unwrap()).unwrap();
            for r in [None, cell] {
                assert_eq!(current(&out, r, 0, 6), ("Noto Serif".into(), 1450, 5));
            }
        }
    }
}

#[test]
fn guest_toolbar_document() {
    let doc = load(include_bytes!("../tests/formatted.hwpx")).unwrap();
    let mut cell = None;
    objects::list(&doc, 0, |a, _| {
        if a.kind == 4 && cell.is_none() {
            cell = Some((a.para as usize, a.index as usize, a.cell as usize))
        }
    })
    .unwrap();
    assert!(cell.is_some());
    for (region, font, pt, align) in [
        (None, "Noto Serif", 1650, 1),
        (cell, "Noto Sans CJK KR", 1200, 2),
    ] {
        let mut found = false;
        describe(
            &doc,
            0,
            region,
            Action {
                index: 6,
                ..Default::default()
            },
            |item, name| {
                if item.kind == 50 {
                    assert_eq!((name, item.a, item.b), (font, pt, align));
                    found = true;
                }
            },
        )
        .unwrap();
        assert!(found)
    }
}

#[cfg(test)]
mod decorations {
    use super::*;
    fn state(doc: &Core, r: Region, end: u32) -> [u32; 5] {
        let mut vals = None;
        describe(
            doc,
            0,
            r,
            Action {
                index: end,
                ..Default::default()
            },
            |a, _| {
                if a.kind == 52 {
                    vals = Some([a.para, a.index, a.cell, a.a, a.b])
                }
            },
        )
        .unwrap();
        vals.unwrap()
    }
    #[test]
    fn effects() {
        let mut doc = load(include_bytes!("../tests/inline.hwpx")).unwrap();
        let mut cell = None;
        objects::list(&doc, 0, |a, _| {
            if a.kind == 4 && cell.is_none() {
                cell = Some((a.para as usize, a.index as usize, a.cell as usize))
            }
        })
        .unwrap();
        assert!(cell.is_some());
        for r in [None, cell] {
            for (a, b) in [(18, 0x2468ac), (19, 0xffcc99), (20, 1), (21, 1), (22, 185)] {
                ruler::edit(
                    &mut doc,
                    0,
                    r,
                    Action {
                        index: 6,
                        a,
                        b,
                        ..Default::default()
                    },
                )
                .unwrap();
            }
            assert_eq!(state(&doc, r, 6), [0x2468ac, 0xffcc99, 1, 1, 185]);
            assert_eq!(state(&doc, r, 7)[0], u32::MAX);
        }
        for hwpx in [true, false] {
            let mut out = load(&serialize(&doc, 0, hwpx).unwrap()).unwrap();
            for r in [None, cell] {
                assert_eq!(
                    state(&out, r, 6),
                    [0x2468ac, 0xffcc99, 1, 1, 185],
                    "hwpx={hwpx} cell={r:?}"
                );
                for (a, b) in [(18, 0), (19, 0xffffff), (20, 0), (21, 0), (22, 160)] {
                    ruler::edit(
                        &mut out,
                        0,
                        r,
                        Action {
                            index: 6,
                            a,
                            b,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                }
                assert_eq!(state(&out, r, 6), [0, 0xffffff, 0, 0, 160]);
            }
        }
    }
}

#[test]
fn guest_ink_document() {
    let doc = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
    let mut cell = None;
    objects::list(&doc, 0, |a, _| {
        if a.kind == 4 && cell.is_none() {
            cell = Some((a.para as usize, a.index as usize, a.cell as usize))
        }
    })
    .unwrap();
    assert!(cell.is_some());
    for (r, expected) in [
        (None, [0x0066cc, 0xffff99, 1, 0, 200]),
        (cell, [0, 0xffffff, 0, 1, 175]),
    ] {
        let mut result = None;
        describe(
            &doc,
            0,
            r,
            Action {
                index: 6,
                ..Default::default()
            },
            |a, _| {
                if a.kind == 52 {
                    result = Some([a.para, a.index, a.cell, a.a, a.b]);
                }
            },
        )
        .unwrap();
        assert_eq!(result, Some(expected));
    }
}

#[test]
fn effects36() {
    for hwpx in [false, true] {
        let mut c = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
        let mut cell = None;
        objects::list(&c, 0, |a, _| {
            if a.kind == 4 && cell.is_none() {
                cell = Some((a.para as usize, a.index as usize, a.cell as usize))
            }
        })
        .unwrap();
        for r in [None, cell] {
            for (a, b) in [
                (23, 1),
                (23, 2),
                (24, 1),
                (25, 1),
                (26, 90),
                (27, (-3i32) as u32),
                (28, 1),
            ] {
                ruler::edit(
                    &mut c,
                    0,
                    r,
                    Action {
                        a,
                        b,
                        index: 3,
                        ..Default::default()
                    },
                )
                .unwrap();
            }
        }
        let c = load(&serialize(&c, 0, hwpx).unwrap()).unwrap();
        for r in [None, cell] {
            let id = paragraphs(&c, 0, r).unwrap()[0]
                .char_shape_id_at(0)
                .unwrap();
            let sh = &c.document().doc_info.char_shapes[id as usize];
            assert!(
                sh.subscript && !sh.superscript && sh.emboss && !sh.engrave,
                "{hwpx} {r:?} {sh:?}"
            );
            assert_eq!((sh.outline_type, sh.shadow_type), (1, 1));
            assert_eq!(sh.ratios, [90; 7]);
            assert_eq!(sh.spacings, [-3; 7]);
        }
    }
}

#[test]
fn extended37() -> Result<()> {
    for xml in [true, false] {
        let mut c = load(&[])?;
        update(&mut c, 0, None, "첫째\n둘째", &[])?;
        for (a, b) in [
            (26, 93),
            (27, -1),
            (29, 85),
            (30, -12),
            (31, 1),
            (32, 1),
            (33, 11),
            (34, 7),
        ] {
            ruler::edit(
                &mut c,
                0,
                None,
                Action {
                    a,
                    b: b as u32,
                    index: 13,
                    ..Default::default()
                },
            )?;
        }
        let c = load(&serialize(&c, 0, xml)?)?;
        for para in paragraphs(&c, 0, None)? {
            let sh = &c.document().doc_info.char_shapes[para.char_shape_id_at(0).unwrap() as usize];
            assert_eq!(
                (
                    sh.spacings[0],
                    sh.ratios[0],
                    sh.relative_sizes[0],
                    sh.char_offsets[0]
                ),
                (-1, 93, 85, -12)
            );
            assert_eq!(
                (
                    sh.emphasis_dot,
                    sh.kerning,
                    sh.underline_shape,
                    sh.strike_shape
                ),
                (1, true, 11, 7),
                "{xml}"
            );
        }
    }
    Ok(())
}

#[test]
fn script_specific_format() -> Result<()> {
    let mut core = load(&[])?;
    update(&mut core, 0, None, "가B나C", &[])?;
    let op = Action {
        index: 8,
        ..Default::default()
    };
    edit(
        &mut core,
        0,
        None,
        Action {
            a: 26,
            b: 90,
            index: 4,
            ..op
        },
    )?;
    edit(
        &mut core,
        0,
        None,
        Action {
            a: 26 | (2 << 16),
            b: 72,
            ..op
        },
    )?;
    edit(
        &mut core,
        0,
        None,
        Action {
            a: 27 | (1 << 16),
            b: (-7i32) as u32,
            ..op
        },
    )?;
    let name = families()
        .iter()
        .position(|v| v == "RenkuHanja" || v.contains("Hanja"))
        .unwrap_or(0);
    let before = core.document().doc_info.char_shapes
        [paragraphs(&core, 0, None)?[0].char_shape_id_at(0).unwrap() as usize]
        .font_ids;
    edit(
        &mut core,
        0,
        None,
        Action {
            a: 16 | (3 << 16),
            b: name as u32,
            ..op
        },
    )?;
    for xml in [false, true] {
        let c = load(&serialize(&core, 0, xml)?)?;
        for i in 0..4 {
            let cs = &c.document().doc_info.char_shapes
                [paragraphs(&c, 0, None)?[0].char_shape_id_at(i).unwrap() as usize];
            assert_eq!(cs.ratios[0], if i < 2 { 90 } else { 100 });
            assert_eq!(cs.ratios[1], 72);
            assert_eq!(cs.spacings, [-7, 0, 0, 0, 0, 0, 0]);
            for lang in 0..7 {
                if lang != 2 {
                    assert_eq!(cs.font_ids[lang], before[lang]);
                }
            }
            assert_eq!(
                c.document().doc_info.font_faces[2][cs.font_ids[2] as usize].name,
                families()[name]
            );
        }
    }
    Ok(())
}

#[test]
fn decoration_colors() -> Result<()> {
    let mut c = load(&[])?;
    c.insert_text_native(0, 0, 0, "장식")?;
    for (a, b) in [
        (33, 1),
        (34, 1),
        (25, 1),
        (35, 2),
        (36, 0x123456),
        (37, 0x347823),
        (38, 0x781234),
    ] {
        edit(
            &mut c,
            0,
            None,
            Action {
                a,
                b,
                index: 6,
                ..Default::default()
            },
        )?;
    }
    for xml in [false, true] {
        let d = load(&serialize(&c, 0, xml)?)?;
        let id = paragraphs(&d, 0, None)?[0].char_shape_id_at(0).unwrap();
        let cs = &d.document().doc_info.char_shapes[id as usize];
        assert_eq!(cs.underline_type, UnderlineType::Top, "xml={xml}");
        assert_eq!(cs.underline_color & 0xffffff, 0x563412, "xml={xml}");
        assert_eq!(cs.strike_color & 0xffffff, 0x237834, "xml={xml}");
        assert_eq!(cs.shadow_color & 0xffffff, 0x341278, "xml={xml}");
    }
    Ok(())
}
