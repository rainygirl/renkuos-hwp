use super::*;
use rhwp::document_core::native_interaction::*;
use rhwp::model::paragraph::Paragraph;
pub type Region = Option<(usize, usize, usize)>;
pub fn paragraphs(core: &Core, s: usize, r: Region) -> Result<&[Paragraph]> {
    let ps = &core
        .document()
        .sections
        .get(s)
        .ok_or("구역 오류")?
        .paragraphs;
    if let Some((i, c, k)) = r {
        if let Some(Control::Table(t)) = ps.get(i).and_then(|p| p.controls.get(c)) {
            return Ok(&t.cells.get(k).ok_or("셀 오류")?.paragraphs);
        }
        return Err("표 오류".into());
    }
    Ok(ps)
}
#[repr(C)]
struct Input {
    text: *const u8,
    length: usize,
    runs: *const Run,
    count: usize,
    edits: *const Action,
    edit_count: usize,
}
pub fn locate(ps: &[Paragraph], mut offset: usize) -> (usize, usize) {
    for (i, p) in ps.iter().enumerate() {
        if offset <= p.text.len() {
            return (
                i,
                p.text
                    .char_indices()
                    .take_while(|(n, _)| *n < offset)
                    .count(),
            );
        }
        offset -= p.text.len() + 1;
    }
    (
        ps.len().saturating_sub(1),
        ps.last().map_or(0, |p| p.text.chars().count()),
    )
}
pub fn byte(ps: &[Paragraph], i: usize, n: usize) -> Result<u32> {
    let p = ps.get(i).ok_or("문단 오류")?;
    Ok((ps[..i].iter().map(|p| p.text.len() + 1).sum::<usize>()
        + p.text
            .char_indices()
            .nth(n)
            .map_or(p.text.len(), |(j, _)| j)) as u32)
}
pub unsafe fn request(
    mut core: Core,
    s: usize,
    op: Action,
    hwpx: bool,
    ctx: *mut u8,
    receive: Receive,
    emit: objects::List,
) -> Result<()> {
    let mut r = None;
    if op.cell != 0 {
        let mut id = 3;
        objects::list(&core, s, |a, _| {
            if id == op.cell && a.kind == 4 {
                r = Some((a.para as usize, a.index as usize, a.cell as usize))
            }
            id += 1;
        })?;
        if r.is_none() {
            return Err("셀 위치 오류".into());
        }
    }
    if op.kind == 20 {
        let (text, runs, _) = contents(&core, s, r)?;
        receive(ctx, text.as_ptr(), text.len(), runs.as_ptr(), runs.len(), 1);
        return Ok(());
    }
    if !op.value.is_null() {
        let input = &*op.value.cast::<Input>();
        let text = str::from_utf8(slice::from_raw_parts(input.text, input.length))?;
        let runs = if input.count == 0 {
            &[]
        } else {
            slice::from_raw_parts(input.runs, input.count)
        };
        update(&mut core, s, r, text, runs)?;
        if r.is_some() {
            extra::recalc(&mut core, s)?;
        }
        if input.edit_count > 0 {
            for edit in slice::from_raw_parts(input.edits, input.edit_count) {
                format::edit(&mut core, s, r, *edit)?;
            }
        }
    }
    if op.kind == 25 {
        ruler::edit(&mut core, s, r, op)?;
    }
    if op.kind == 21 || op.kind == 25 {
        let out = serialize(&core, s, hwpx)?;
        receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
        return Ok(());
    }
    let flow = vertical::Flow::new(&core)?;
    let vertical = flow.as_ref().filter(|f| f.active(s));
    let print = flow.as_ref().map_or(&core, |f| &f.print);
    if op.kind == 24 {
        let hit = if let Some(f) = vertical {
            vertical::hit(f, s, op.a, op.para, op.index)?
        } else {
            layout::hit(print, s, op.a, op.para, op.index)?
        };
        receive(ctx, b"".as_ptr(), 0, &hit, 1, 1);
        return Ok(());
    }
    let ps = paragraphs(&core, s, r)?;
    let position = |off: u32| {
        let (i, n) = locate(ps, off as usize);
        NativeTextPosition {
            section: s as u32,
            paragraph: r.map_or(i, |v| vertical.map_or(v.0, |f| f.projected(s, v.0))) as u32,
            scalar_offset: n as u32,
            cell_path: r
                .map(|(_, c, k)| NativeCellPathEntry {
                    control: c as u32,
                    cell: k as u32,
                    paragraph: i as u32,
                })
                .into_iter()
                .collect(),
        }
    };
    if op.kind == 23 {
        let direction = if op.b == 0 {
            NativeVerticalDirection::Up
        } else {
            NativeVerticalDirection::Down
        };
        let pos = print
            .native_move_vertical(&position(op.index), direction, None)?
            .position;
        let i = pos.cell_path.last().map_or(pos.paragraph, |c| c.paragraph);
        let hit = Run {
            offset: byte(ps, i as usize, pos.scalar_offset as usize)?,
            size: 0,
            face: 0,
        };
        receive(ctx, b"".as_ptr(), 0, &hit, 1, 1);
        return Ok(());
    }
    let (i, n) = locate(ps, op.index as usize);
    let cursor = if let Some((p, c, k)) = r {
        print.get_cursor_rect_in_cell_native(
            s,
            vertical.map_or(p, |f| f.projected(s, p)),
            c,
            k,
            i,
            n,
        )
    } else {
        print.get_cursor_rect_native(s, i, n)
    };
    let mut page = op.a.min(print.page_count().saturating_sub(1));
    let rect = |kind, b, x: f64, y: f64, w: f64, h: f64| {
        let px = |v: f64| (v * 100.).round() as u32;
        emit(
            ctx,
            &Action {
                kind,
                b,
                para: px(x),
                index: px(y),
                cell: px(w),
                a: px(h),
                value: b"".as_ptr(),
                len: 0,
            },
        );
    };
    if let Some(f) = vertical.filter(|_| r.is_none()) {
        let glyphs = f.glyphs(s)?;
        let mut caret = None;
        let (a, b) = (op.para.min(op.index), op.para.max(op.index));
        for g in &glyphs {
            if a < g.end && g.start < b {
                rect(31, g.page, g.x, g.y, g.w, g.h);
            }
            if g.start <= op.index {
                caret = Some(g);
            }
        }
        if let Some(g) = caret.or(glyphs.first()) {
            if op.b & 2 != 0 {
                page = g.page;
            }
            let y = g.y + if op.index >= g.end { g.h } else { 0. };
            rect(30, g.page, g.x, y, g.w, 1.);
        } else if let Ok(json) = cursor {
            let v: serde_json::Value = serde_json::from_str(&json)?;
            rect(
                30,
                page,
                v["x"].as_f64().unwrap_or(0.),
                v["y"].as_f64().unwrap_or(0.),
                12.,
                1.,
            );
        }
    } else {
        if let Ok(json) = cursor {
            let v: serde_json::Value = serde_json::from_str(&json)?;
            let p = v["pageIndex"].as_u64().unwrap_or(0) as u32;
            if op.b & 2 != 0 {
                page = p
            }
            let num = |v: &serde_json::Value| v.as_f64().unwrap_or(0.);
            rect(30, p, num(&v["x"]), num(&v["y"]), 0., num(&v["height"]));
            let b = &v["cellBounds"];
            if !b.is_null() {
                rect(
                    32,
                    p,
                    num(&b["x"]),
                    num(&b["y"]),
                    num(&b["w"]),
                    num(&b["h"]),
                )
            }
        }
        if op.para != op.index {
            let selection = NativeTextSelection {
                anchor: position(op.para),
                focus: position(op.index),
            };
            if let Ok(rects) = print.native_selection_rects(&selection) {
                for part in rects {
                    let b = part.bounds;
                    rect(31, part.page, b.x, b.y, b.width, b.height)
                }
            }
        }
    }
    if vertical.is_none() {
        proof::marks(&core, s, page, rect)?;
    }
    let send = |mut item: Action, label: &str| {
        item.value = label.as_ptr();
        item.len = label.len();
        emit(ctx, &item)
    };
    if let Some(f) = vertical {
        f.geometry(s, page, send)?;
    } else {
        objects::geometry(print, s, page, send)?;
    }
    format::describe(&core, s, r, op, |mut item, label| {
        item.value = label.as_ptr();
        item.len = label.len();
        emit(ctx, &item)
    })?;
    ruler::describe(print, s, r, i, page, op.b, |mut item, label| {
        item.value = label.as_ptr();
        item.len = label.len();
        emit(ctx, &item)
    })?;
    if op.b & 1 != 0 || page != op.a {
        // The low bits select overlays. Geometry remains in document units.
        let dpi = (op.b >> 16).clamp(150, 300);
        let (pixels, meta) = layout::render(print, page, dpi)?;
        receive(
            ctx,
            pixels.as_ptr(),
            pixels.len(),
            &meta,
            1,
            page as i32 + 1,
        )
    } else {
        receive(ctx, b"".as_ptr(), 0, std::ptr::null(), 0, page as i32 + 1)
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retina_preview_preserves_hit_boxes() -> Result<()> {
        #[derive(Default)]
        struct Capture {
            pixels: usize,
            size: (u32, i32),
            boxes: Vec<[u32; 5]>,
        }
        extern "C" fn bitmap(ctx: *mut u8, _: *const u8, len: usize, runs: *const Run,
                             count: usize, _: i32) {
            if count > 0 {
                let out = unsafe { &mut *ctx.cast::<Capture>() };
                let meta = unsafe { &*runs };
                out.size = (meta.offset, meta.size);
                out.pixels = len;
            }
        }
        extern "C" fn marker(ctx: *mut u8, item: *const Action) {
            let out = unsafe { &mut *ctx.cast::<Capture>() };
            let a = unsafe { &*item };
            if (30..=43).contains(&a.kind) {
                out.boxes.push([a.kind, a.para, a.index, a.cell, a.a]);
            }
        }
        let preview = |percent: u32| -> Result<Capture> {
            let doc = load(include_bytes!("../tests/inline.hwpx"))?;
            let op = Action {
                kind: 22,
                index: 6,
                b: (percent << 16) | 1,
                ..Default::default()
            };
            let mut out = Capture::default();
            unsafe {
                request(doc, 0, op, true, (&mut out as *mut Capture).cast(), bitmap, marker)?;
            }
            assert_eq!(out.pixels, out.size.0 as usize * out.size.1 as usize * 4);
            assert!(out.boxes.iter().any(|item| item[0] == 30));
            Ok(out)
        };
        let base = preview(0)?;
        for scale in [150, 225, 300] {
            let hi = preview(scale)?;
            assert_eq!(hi.boxes, base.boxes);
            assert!((hi.size.0 as f32 - base.size.0 as f32 * scale as f32 / 150.).abs() < 2.);
            assert!((hi.size.1 as f32 - base.size.1 as f32 * scale as f32 / 150.).abs() < 2.);
        }
        Ok(())
    }

    #[test]
    fn inline_edit() {
        let mut core = load(include_bytes!("../tests/inline.hwpx")).unwrap();
        let (body, runs, _) = contents(&core, 0, None).unwrap();
        assert!(body.starts_with("RenkuOS HWP 지면 직접 편집"));
        assert_eq!(runs[0].face & 1, 1);
        let mut region = None;
        objects::list(&core, 0, |a, _| {
            if a.kind == 4 && region.is_none() {
                region = Some((a.para as usize, a.index as usize, a.cell as usize))
            }
        })
        .unwrap();
        let (i, c, k) = region.unwrap();
        let (cell, runs, _) = contents(&core, 0, region).unwrap();
        assert_eq!(cell.trim(), "한글 편집");
        let pos: serde_json::Value = serde_json::from_str(
            &core
                .get_cursor_rect_in_cell_native(0, i, c, k, 0, 1)
                .unwrap(),
        )
        .unwrap();
        let x = pos["x"].as_f64().unwrap();
        let y = pos["y"].as_f64().unwrap() + pos["height"].as_f64().unwrap() / 2.;
        let hit = layout::hit(
            &core,
            0,
            0,
            (100. * x).round() as u32,
            (100. * y).round() as u32,
        )
        .unwrap();
        assert_eq!(hit.size, 4);
        assert_eq!(hit.offset, 3);
        let text = "직접 편집\n둘째 줄";
        update(&mut core, 0, region, text, &runs).unwrap();
        let ps = paragraphs(&core, 0, region).unwrap();
        for (off, _) in text.char_indices() {
            let (i, n) = locate(ps, off);
            assert_eq!(byte(ps, i, n).unwrap() as usize, off);
        }
        for xml in [true, false] {
            let saved = serialize(&core, 0, xml).unwrap();
            let doc = load(&saved).unwrap();
            assert_eq!(contents(&doc, 0, region).unwrap().0, text);
            assert_eq!(contents(&doc, 0, None).unwrap().0, body);
        }
    }
}
