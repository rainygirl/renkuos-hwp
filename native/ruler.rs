//! Ruler data in HWPUNIT (7200/in); ParaShape lengths have an extra factor of two.
use super::*;
use rhwp::model::style::{ParaShape, TabItem};
use serde_json::{json, Value};

fn shape(core: &Core, s: usize, r: Region, i: usize) -> Result<&ParaShape> {
    let id = paragraphs(core, s, r)?
        .get(i)
        .ok_or("문단 위치 오류")?
        .para_shape_id;
    core.document()
        .doc_info
        .para_shapes
        .get(id as usize)
        .ok_or_else(|| "문단 모양 오류".into())
}
fn tabs(core: &Core, ps: &ParaShape) -> Vec<TabItem> {
    core.document()
        .doc_info
        .tab_defs
        .get(ps.tab_def_id as usize)
        .map(|t| t.tabs.clone())
        .unwrap_or_default()
}
pub fn edit(core: &mut Core, s: usize, r: Region, op: Action) -> Result<()> {
    let kind = op.a & 255;
    if matches!(op.a & 0xffff, 16..=21 | 23..=38) && op.a >> 16 <= 7 {
        return format::edit(core, s, r, op);
    }
    if kind < 4 {
        let key = ["marginLeft", "marginRight", "marginTop", "marginBottom"][kind as usize];
        core.set_page_def_native(s, &json!({(key):op.b}).to_string())?;
        return Ok(());
    }
    let ps = paragraphs(core, s, r)?;
    let lo = op.index.min(op.para);
    let hi = op.index.max(op.para);
    let first = surface::locate(ps, lo as usize).0;
    let last = surface::locate(ps, hi.saturating_sub(u32::from(hi != lo)) as usize).0;
    let definition = match kind {
        59 if op.b < 15 => {
            let levels=(1..=7).map(|level|json!({"format":format!("^{level}."),"numberFormat":op.b,"start":1,"align":0,"useInstWidth":true,"autoIndent":true,"widthAdjust":0,"textOffset":50})).collect::<Vec<_>>();
            core.set_numbering_native(0, &json!({"levels":levels}).to_string())?
        }
        60 => {
            let ch = char::from_u32(op.b)
                .filter(|v| !v.is_whitespace())
                .ok_or("글머리표 문자 오류")?;
            core.create_bullet_native(&json!({"char":ch}).to_string(), None)?
        }
        62 => {
            if !matches!(
                shape(core, s, r, first)?.head_type,
                rhwp::model::style::HeadType::Number | rhwp::model::style::HeadType::Outline
            ) {
                return Err("번호 문단을 선택하세요.".into());
            }
            let (mode, n) = match op.b {
                0 => (0, 1),
                u32::MAX => (1, 1),
                n => (2, n),
            };
            if let Some((p, c, k)) = r {
                core.renku_cell_restart(s, p, c, k, first, mode, n)?;
            } else {
                core.set_numbering_restart_native(s, first, mode, n)?;
            }
            return Ok(());
        }
        _ => 0,
    };
    for i in first..=last {
        let style = shape(core, s, r, i)?;
        let data=match kind{
 59|60 if definition>0=>json!({"headType":if kind==59{"Number"}else{"Bullet"},"paraLevel":0,"numberingId":definition}),
 61 if op.b<7 && matches!(style.head_type,rhwp::model::style::HeadType::Number|rhwp::model::style::HeadType::Bullet|rhwp::model::style::HeadType::Outline)=>json!({"paraLevel":op.b}),
 61=>return Err("번호·글머리표·개요 문단을 선택하세요.".into()),
 40..=44 if (-100000..=100000).contains(&(op.b as i32)) && (kind==44||op.b<=100000)=>{
 let key=["marginLeft","marginRight","spacingBefore","spacingAfter","indent"][(kind-40)as usize];
 json!({(key):(op.b as i32)*2})
 },
 45..=47 if (1..=100000).contains(&op.b)=>json!({"lineSpacing":op.b,"lineSpacingType":(["Fixed","Minimum","SpaceOnly"][(kind-45)as usize])}),
 48..=55 if op.b<=1=>{
 let key=["widowOrphan","keepWithNext","keepLines","pageBreakBefore","fontLineHeight","singleLine","autoSpaceKrEn","autoSpaceKrNum"][(kind-48)as usize];
 json!({(key):op.b!=0})
 },
 56 if op.b<3=>json!({"englishBreakUnit":op.b}),
 58 if op.b<=7=>json!({"headType":if op.b==0{"None"}else{"Outline"},"paraLevel":op.b.saturating_sub(1),"numberingId":0}),
 57 if op.b<2=>json!({"koreanBreakUnit":op.b}),
 22 if (1..=500).contains(&op.b)=>json!({"lineSpacing":op.b,"lineSpacingType":"Percent"}),
 10..=15=>json!({"alignment":format::ALIGN[(kind-10)as usize]}),
 4=>json!({"indent":(op.b as i32).saturating_mul(2)}),
 5..=9=>{
 let mut items=tabs(core,style);
 let mut fill=0;
 if op.a>>8!=0{
 let old=(op.a>>8)-1;
 if let Some(n)=items.iter().position(|t|t.position==old){fill=items.remove(n).fill_type;}
 }
 if kind!=9{
 items.retain(|t|t.position!=op.b);
 items.push(TabItem{position:op.b,tab_type:(kind-5)as u8,fill_type:fill});
 items.sort_by_key(|t|t.position);
 }
 json!({"tabStops":items.into_iter().map(|t|json!({"position":t.position,"type":t.tab_type,"fill":t.fill_type})).collect::<Vec<_>>()})
 }
 _=>return Err("줄자 명령 오류".into())
 }.to_string();
        if let Some((p, c, k)) = r {
            core.apply_para_format_in_cell_native(s, p, c, k, i, &data)?;
        } else {
            core.apply_para_format_native(s, i, &data)?;
        }
    }
    Ok(())
}

pub fn describe(
    core: &Core,
    s: usize,
    r: Region,
    i: usize,
    page: u32,
    flags: u32,
    mut send: impl FnMut(Action, &str),
) -> Result<()> {
    let info: Value = serde_json::from_str(&core.get_page_info_native(page)?)?;
    let current = info["sectionIndex"].as_u64() == Some(s as u64);
    let px = |k: &str| info[k].as_f64().unwrap_or_default();
    let hu = |v: f64| (v * 75.).round() as u32;
    send(
        Action {
            kind: 40,
            para: hu(px("bodyLeft")),
            index: hu(px("bodyRight")),
            cell: hu(px("marginTop") + px("marginHeader")),
            a: hu(px("height") - px("marginBottom") - px("marginFooter")),
            b: current as u32,
            ..Default::default()
        },
        "",
    );
    let d = &core.document().sections[s].section_def.page_def;
    send(
        Action {
            kind: 41,
            para: d.margin_left,
            index: d.margin_right,
            cell: d.margin_top,
            a: d.margin_bottom,
            b: (info["bindingMirrored"] == true) as u32,
            ..Default::default()
        },
        "",
    );
    if current {
        if let Ok(style) = shape(core, s, r, i) {
            send(
                Action {
                    kind: 42,
                    para: (style.margin_left / 2) as u32,
                    index: (style.indent / 2) as u32,
                    cell: (style.margin_right / 2) as u32,
                    a: r.is_some() as u32,
                    ..Default::default()
                },
                "",
            );
            for t in tabs(core, style) {
                send(
                    Action {
                        kind: 43,
                        para: t.position,
                        index: t.tab_type as u32,
                        ..Default::default()
                    },
                    "",
                )
            }
        }
    }
    if flags & 12 == 0 {
        return Ok(());
    }
    // Visit only visible lines. The print renderer never receives editing marks.
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    fn visit(node: &RenderNode, f: &mut impl FnMut(&RenderNode)) {
        if node.visible {
            f(node);
            for n in &node.children {
                visit(n, f)
            }
        }
    }
    let tree = core.build_page_render_tree(page)?;
    let dot = |v: f64| (v * 100.).round() as u32;
    visit(&tree.root, &mut |node| {
        let b = &node.bbox;
        if flags & 4 != 0 {
            if let Some(label) = node.control_code_label() {
                // Page layout also creates empty header/footer areas for margins.
                // Use document controls for these two labels instead.
                if matches!(
                    node.node_type,
                    RenderNodeType::Header | RenderNodeType::Footer
                ) {
                    return;
                }
                send(
                    Action {
                        kind: 44,
                        para: dot(b.x),
                        index: dot(b.y),
                        a: 1400,
                        b: page,
                        ..Default::default()
                    },
                    label,
                );
            }
        }
        let RenderNodeType::TextRun(t) = &node.node_type else {
            return;
        };
        if t.is_vertical || t.rotation != 0. {
            return;
        }
        if flags & 8 != 0 && (t.is_para_end || t.is_line_break_end) {
            send(
                Action {
                    kind: 45,
                    para: dot(if t.text.is_empty() {
                        b.x
                    } else {
                        b.x + b.width
                    }),
                    index: dot(b.y),
                    a: dot(b.height),
                    b: page,
                    ..Default::default()
                },
                if t.is_line_break_end { "↓" } else { "↵" },
            );
        }
        if flags & 4 == 0 || !t.text.contains(' ') {
            return;
        }
        let (Some(section), Some(p), Some(start)) = (t.section_index, t.para_index, t.char_start)
        else {
            return;
        };
        for (i, ch) in t.text.chars().enumerate() {
            if ch != ' ' {
                continue;
            }
            let cursor = match &t.cell_context {
                None => core.get_cursor_rect_native(section, p, start + i),
                Some(ctx) if ctx.path.len() == 1 && !ctx.in_textbox => {
                    let step = &ctx.path[0];
                    core.get_cursor_rect_in_cell_native(
                        section,
                        ctx.parent_para_index,
                        step.control_index,
                        step.cell_index,
                        step.cell_para_index,
                        start + i,
                    )
                }
                _ => continue,
            };
            let Some(pos) = cursor
                .ok()
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            else {
                continue;
            };
            if pos["pageIndex"].as_u64() != Some(page as u64) {
                continue;
            }
            if let Some(x) = pos["x"].as_f64() {
                send(
                    Action {
                        kind: 46,
                        para: dot(x),
                        index: dot(b.y),
                        a: dot(b.height),
                        b: page,
                        ..Default::default()
                    },
                    "∨",
                );
            }
        }
    });
    if flags & 4 == 0 {
        return Ok(());
    }
    let names:Vec<String>="구역 시작|새 단 정의|머리말|꼬리말|차트|미주|책갈피|하이퍼링크|감추기|쪽 번호|쪽 번호 위치|새 쪽 번호|강제 쪽 나눔|단 나누기|탭|묶음 빈 칸|고정폭 빈 칸|바탕쪽|양식 개체|누름틀|메모|문단 번호 모양|개요 문단".split('|').map(String::from).collect();
    let section = info["sectionIndex"].as_u64().unwrap_or_default() as usize;
    for code in core.control_codes_native(&names) {
        if code.section != section {
            continue;
        }
        let cursor = match code.path.as_slice() {
            [] => core.get_cursor_rect_native(section, code.para, code.offset),
            [step] if step.area == "cell" => core.get_cursor_rect_in_cell_native(
                section,
                code.para,
                step.control_index,
                step.cell_index,
                step.cell_para_index,
                code.offset,
            ),
            _ => continue,
        };
        let Ok(json) = cursor else { continue };
        let v: Value = serde_json::from_str(&json)?;
        if v["pageIndex"].as_u64() != Some(page as u64) {
            continue;
        }
        let pos = |k: &str| (v[k].as_f64().unwrap_or_default() * 100.).round() as u32;
        let (kind, label) = match code.kind {
            "탭" => (45, "→".into()),
            "강제 줄 나눔" => (45, "↓".into()),
            "묶음 빈 칸" | "고정폭 빈 칸" => (45, "°".into()),
            k => (44, format!("[{k}]")),
        };
        send(
            Action {
                kind,
                para: pos("x"),
                index: pos("y"),
                a: pos("height"),
                b: page,
                ..Default::default()
            },
            &label,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ruler_roundtrip() {
        let mut core = load(include_bytes!("../tests/inline.hwpx")).unwrap();
        let mut labels = vec![];
        describe(&core, 0, None, 0, 0, 12, |a, l| {
            if a.kind >= 44 {
                labels.push((l.to_string(), a.para, a.index))
            }
        })
        .unwrap();
        assert!(!labels.iter().any(|(l, _, _)| l == "[머리말]"));
        for key in ["[표]", "[그림]", "[수식]", "↵", "∨"] {
            assert!(labels.iter().any(|(l, _, _)| l == key))
        }
        for (a, b) in [(0, 7200), (2, 3600), (4, 1200), (5, 5000)] {
            edit(
                &mut core,
                0,
                None,
                Action {
                    a,
                    b,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        for hwpx in [true, false] {
            let doc = load(&serialize(&core, 0, hwpx).unwrap()).unwrap();
            let d = &doc.document().sections[0].section_def.page_def;
            assert_eq!((d.margin_left, d.margin_top), (7200, 3600));
            let ps = shape(&doc, 0, None, 0).unwrap();
            assert_eq!(ps.indent, 2400);
            assert!(tabs(&doc, ps).iter().any(|t| t.position == 5000));
        }
    }
}

#[test]
fn qemu_ruler_and_tabs() {
    let mut doc = load(include_bytes!("../tests/ruler.hwpx")).unwrap();
    let d = &doc.document().sections[0].section_def.page_def;
    assert_eq!((d.margin_left, d.margin_top), (7087, 4252));
    let style = shape(&doc, 0, None, 0).unwrap();
    assert_eq!(style.indent, 5670);
    let has = |core: &Core, pos| {
        tabs(core, shape(core, 0, None, 0).unwrap())
            .iter()
            .any(|t| t.position == pos)
    };
    assert!(has(&doc, 14173));
    for (old, new, kind) in [(14173, 15000, 5), (15000, 0, 9)] {
        edit(
            &mut doc,
            0,
            None,
            Action {
                a: ((old + 1) << 8) | kind,
                b: new,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!has(&doc, old));
        if new != 0 {
            assert!(has(&doc, new))
        }
    }
    let mut codes = Vec::new();
    for flags in [0, 4, 8] {
        codes.clear();
        describe(&doc, 0, None, 0, 0, flags, |a, _| {
            if a.kind >= 44 {
                codes.push(a.kind)
            }
        })
        .unwrap();
        assert_eq!(codes.contains(&44), flags == 4);
        assert_eq!(codes.contains(&46), flags == 4);
        assert_eq!(codes.contains(&45), flags == 8);
    }
}

#[test]
fn paragraph37() -> Result<()> {
    for xml in [true, false] {
        let mut c = load(include_bytes!("../tests/RenkuHWP.hwpx"))?;
        let mut cell = None;
        objects::list(&c, 0, |a, _| {
            if a.kind == 4 && cell.is_none() {
                cell = Some((a.para as usize, a.index as usize, a.cell as usize))
            }
        })?;
        assert!(cell.is_some());
        for r in [None, cell] {
            for (a, b) in [
                (40, 1200),
                (41, 430),
                (42, 200),
                (43, 350),
                (44, (-200i32) as u32),
                (45, 1700),
                (48, 1),
                (49, 1),
                (50, 1),
                (51, 1),
                (54, 1),
                (55, 1),
                (56, 2),
                (57, 1),
            ] {
                edit(
                    &mut c,
                    0,
                    r,
                    Action {
                        a,
                        b,
                        ..Default::default()
                    },
                )?;
            }
        }
        let saved = load(&serialize(&c, 0, xml)?)?;
        for r in [None, cell] {
            let p = shape(&saved, 0, r, 0)?;
            assert_eq!(
                (
                    p.margin_left,
                    p.margin_right,
                    p.spacing_before,
                    p.spacing_after,
                    p.indent
                ),
                (2400, 860, 400, 700, -400),
                "{xml} {r:?}"
            );
            assert_eq!(p.line_spacing, 1700);
            assert_eq!(
                p.line_spacing_type,
                rhwp::model::style::LineSpacingType::Fixed
            );
            assert_eq!(p.attr1 >> 16 & 15, 15);
            assert_eq!(p.attr1 >> 5 & 7, 6);
            assert_eq!(p.attr2 >> 4 & 3, 3);
        }
    }
    Ok(())
}

#[test]
fn outline_heading_pdf() -> Result<()> {
    let mut core = load(&[])?;
    update(&mut core, 0, None, "제목\n본문", &[])?;
    let op = Action {
        a: 58,
        b: 2,
        para: 0,
        index: 7,
        ..Default::default()
    };
    edit(&mut core, 0, None, op)?;
    for xml in [true, false] {
        let mut c = load(&serialize(&core, 0, xml)?)?;
        let nav: Value = serde_json::from_str(&c.get_outline_navigation_native()?)?;
        assert_eq!(nav["outline"].as_array().unwrap().len(), 1, "{nav}");
        assert_eq!(shape(&c, 0, None, 0)?.para_level, 1);
        let bytes = layout::pdf(&c)?;
        assert!(bytes.windows(9).any(|s| s == b"/Outlines"));
        edit(&mut c, 0, None, Action { b: 0, ..op })?;
        let nav: Value = serde_json::from_str(&c.get_outline_navigation_native()?)?;
        assert!(nav["outline"].as_array().unwrap().is_empty());
    }
    Ok(())
}

#[test]
fn paragraph_lists40() -> Result<()> {
    use rhwp::model::style::HeadType;
    for xml in [false, true] {
        let mut c = load(&[])?;
        update(&mut c, 0, None, "가\n나\n다", &[])?;
        let op = Action {
            a: 59,
            b: 8,
            index: 8,
            ..Default::default()
        };
        edit(&mut c, 0, None, op)?;
        edit(
            &mut c,
            0,
            None,
            Action {
                a: 61,
                b: 1,
                para: 4,
                ..op
            },
        )?;
        edit(
            &mut c,
            0,
            None,
            Action {
                a: 60,
                b: '★' as u32,
                para: 8,
                index: 11,
                ..op
            },
        )?;
        let mut d = load(&serialize(&c, 0, xml)?)?;
        assert_eq!(shape(&d, 0, None, 0)?.head_type, HeadType::Number);
        assert_eq!(shape(&d, 0, None, 1)?.para_level, 1);
        assert_eq!(shape(&d, 0, None, 2)?.head_type, HeadType::Bullet);
        edit(&mut d, 0, None, Action { a: 62, b: 5, ..op })?;
        edit(
            &mut d,
            0,
            None,
            Action {
                a: 58,
                b: 0,
                index: 11,
                ..op
            },
        )?;
        assert_eq!(shape(&d, 0, None, 2)?.head_type, HeadType::None);
        assert_eq!(body(&d, 0)?.0, "가\n나\n다");
    }
    Ok(())
}

#[test]
fn cell_restarts42() -> Result<()> {
    for xml in [false, true] {
        let mut c = load(&[])?;
        c.create_table_native(0, 0, 0, 1, 2)?;
        let j = paragraphs(&c, 0, None)?[0]
            .controls
            .iter()
            .position(|v| matches!(v, Control::Table(_)))
            .unwrap();
        let left = Some((0, j, 0));
        let right = Some((0, j, 1));
        let op = Action {
            a: 59,
            b: 0,
            index: 7,
            ..Default::default()
        };
        for r in [left, right] {
            update(&mut c, 0, r, "가\n나", &[])?;
            edit(&mut c, 0, r, op)?;
        }
        let id = shape(&c, 0, left, 0)?.numbering_id;
        edit(&mut c, 0, right, Action { a: 62, b: 0, ..op })?;
        assert_eq!(shape(&c, 0, right, 0)?.numbering_id, id);
        edit(
            &mut c,
            0,
            right,
            Action {
                a: 62,
                b: 8,
                para: 4,
                ..op
            },
        )?;
        let d = load(&serialize(&c, 0, xml)?)?;
        let old = shape(&d, 0, left, 1)?.numbering_id;
        assert_eq!(shape(&d, 0, right, 0)?.numbering_id, old);
        let new = shape(&d, 0, right, 1)?.numbering_id;
        assert_ne!(old, new);
        assert_eq!(
            d.document().doc_info.numberings[new as usize - 1].start_number,
            8
        );
    }
    Ok(())
}
