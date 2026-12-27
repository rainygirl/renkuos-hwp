// rHWP 0.9.3 lays out vertical cells but ignores section text direction for
// body runs. Use disposable borderless frames only in the print projection.
// Each offset below belongs to the original body, including paragraph breaks.
use super::*;
use rhwp::model::paragraph::{ColumnBreakType, Paragraph};
pub struct Flow {
    pub print: Core,
    // Original paragraph -> projected paragraph for the original objects.
    hosts: Vec<Vec<usize>>,
    ids: Vec<Vec<u32>>,
    offsets: Vec<Vec<Vec<Vec<u32>>>>,
}
#[derive(Clone, Copy)]
pub struct Glyph {
    pub page: u32,
    pub start: u32,
    pub end: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl Flow {
    pub fn new(core: &Core) -> Result<Option<Self>> {
        let doc = core.document();
        let enabled = |s: &rhwp::model::document::Section| s.section_def.text_direction == 1;
        if !doc.sections.iter().any(enabled) {
            return Ok(None);
        }
        let mut print = Core::new_empty();
        print.set_document(doc.clone());
        let mut offsets = vec![vec![]; doc.sections.len()];
        let mut hosts = vec![vec![]; doc.sections.len()];
        let mut ids = vec![vec![]; doc.sections.len()];
        for (s, section) in doc
            .sections
            .iter()
            .enumerate()
            .filter(|(_, sec)| enabled(sec))
        {
            let page = &section.section_def.page_def;
            let width = page
                .width
                .saturating_sub(page.margin_left + page.margin_right + page.margin_gutter)
                .saturating_sub(600)
                .max(1500);
            let column = section
                .paragraphs
                .iter()
                .flat_map(|p| &p.controls)
                .find_map(|a| match a {
                    Control::ColumnDef(col) if col.column_count > 1 => Some(col),
                    _ => None,
                });
            let width = column.map_or(width, |col| {
                if !col.same_width && !col.proportional_widths {
                    if let Some(w) = col.widths.iter().copied().filter(|w| *w > 0).min() {
                        return (w as u32).saturating_sub(500).max(1500);
                    }
                }
                (width.saturating_sub((col.column_count as u32 - 1) * col.spacing.max(0) as u32)
                    / col.column_count as u32)
                    .max(1500)
            });
            let special = |p: &Paragraph| {
                p.controls.iter().any(|a| {
                    !matches!(
                        a,
                        Control::SectionDef(_)
                            | Control::ColumnDef(_)
                            | Control::Header(_)
                            | Control::Footer(_)
                            | Control::PageNumberPos(_)
                    )
                })
            };
            let mixed = section.paragraphs.iter().any(special);
            let height = page
                .height
                .saturating_sub(
                    page.margin_top + page.margin_bottom + page.margin_header + page.margin_footer,
                )
                .saturating_sub(2200)
                .max(1800);
            let mut frames: Vec<Vec<Paragraph>> = vec![vec![]];
            let mut pages = vec![vec![]];
            let mut anchors = vec![0];
            let mut heights = vec![0u32];
            let mut x = 0u64;
            let mut base = 0;
            let mut separate = false;
            for (pi, p) in section.paragraphs.iter().enumerate() {
                let mut force = matches!(p.column_type, ColumnBreakType::Page);
                force |= separate || special(p);
                separate = special(p);
                if p.text.is_empty() && special(p) {
                    base += 1;
                    continue;
                }
                let chars = p.text.char_indices().collect::<Vec<_>>();
                let mut first = 0;
                loop {
                    let mut end = first;
                    let mut w = 0u64;
                    let mut h = 0u64;
                    while end < chars.len() {
                        let id = p.char_shape_id_at(end).unwrap_or(0) as usize;
                        let size = doc
                            .doc_info
                            .char_shapes
                            .get(id)
                            .map(|cs| cs.base_size.max(100) as u64)
                            .unwrap_or(1000);
                        if end > first && h + size > height as u64 * 9 / 10 {
                            break;
                        }
                        w = w.max(size);
                        h += size;
                        end += 1;
                    }
                    let cost = w.max(1000) * 17 / 10;
                    if x > 0 && (force || x + cost > width as u64) {
                        frames.push(vec![]);
                        pages.push(vec![]);
                        heights.push(0);
                        anchors.push(pi);
                        x = 0;
                    }
                    if x == 0 {
                        *anchors.last_mut().unwrap() = pi;
                    }
                    let size = heights.last_mut().unwrap();
                    *size = (*size).max((h * 12 / 10 + 1800).min(height as u64) as u32);
                    force = false;
                    x += cost;
                    let mut cp = Paragraph::new_empty_like(p);
                    let left = chars.get(first).map_or(p.text.len(), |v| v.0);
                    let right = chars.get(end).map_or(p.text.len(), |v| v.0);
                    cp.insert_text_at(0, &p.text[left..right]);
                    let mut head = first;
                    while head < end {
                        let id = p.char_shape_id_at(head).unwrap_or(0);
                        let mut stop = head + 1;
                        while stop < end && p.char_shape_id_at(stop) == Some(id) {
                            stop += 1;
                        }
                        cp.apply_char_shape_range(head - first, stop - first, id);
                        head = stop;
                    }
                    let mut bytes: Vec<u32> = chars[first..end]
                        .iter()
                        .map(|(n, _)| base + *n as u32)
                        .collect();
                    bytes.push(base + right as u32);
                    pages.last_mut().unwrap().push(bytes);
                    frames.last_mut().unwrap().push(cp);
                    if end == chars.len() {
                        break;
                    }
                    first = end;
                }
                base += p.text.len() as u32 + 1;
            }
            let sec = &mut print.document_mut().sections[s];
            sec.paragraphs.clear();
            let mut targets = vec![];
            let mut f = 0;
            for (pi, p) in section.paragraphs.iter().enumerate() {
                let mut host = p.clone();
                host.delete_text_at(0, p.text.chars().count());
                host.invalidate_layout_inputs();
                hosts[s].push(sec.paragraphs.len());
                let has_frame = anchors.get(f) == Some(&pi) && !frames[f].is_empty();
                if special(p) || (!has_frame && !p.controls.is_empty()) {
                    sec.paragraphs.push(host.clone());
                    offsets[s].push(vec![]);
                    host = Paragraph::new_empty();
                }
                while anchors.get(f) == Some(&pi) && !frames[f].is_empty() {
                    targets.push(sec.paragraphs.len());
                    if f > 0 && !mixed && column.is_none() {
                        host.column_type = ColumnBreakType::Page;
                    }
                    sec.paragraphs.push(host);
                    offsets[s].push(std::mem::take(&mut pages[f]));
                    host = Paragraph::new_empty();
                    f += 1;
                }
            }
            if sec.paragraphs.is_empty() {
                sec.paragraphs.push(Paragraph::new_empty());
                offsets[s].push(vec![]);
            }
            print.refresh_section_native(s)?;
            for (f, i) in targets.into_iter().enumerate().rev() {
                let lines = std::mem::take(&mut frames[f]);
                let height = if mixed { heights[f] } else { height };
                let json = print.create_table_ex_native(
                    s,
                    i,
                    0,
                    1,
                    1,
                    true,
                    Some(&[width]),
                    Some(&[height]),
                )?;
                let data: serde_json::Value = serde_json::from_str(&json)?;
                let j = data["controlIdx"].as_u64().ok_or("세로 문단 위치 오류")? as usize;
                let a = &mut print.document_mut().sections[s].paragraphs[i].controls[j];
                let Control::Table(t) = a else {
                    return Err("세로 조판 오류".into());
                };
                t.border_fill_id = 0;
                let cell = &mut t.cells[0];
                cell.border_fill_id = 0;
                cell.vertical_align = rhwp::model::table::VerticalAlign::Top;
                cell.text_direction = 1;
                cell.paragraphs = lines;
                cell.dirty_flag = true;
            }
            print.refresh_section_native(s)?;
            let mut id = 3;
            ids[s] = vec![0; 3];
            objects::list(&print, s, |a, _| {
                let synthetic = !offsets[s][a.para as usize].is_empty();
                ids[s].push(if synthetic {
                    0
                } else {
                    let n = id;
                    id += 1;
                    n
                });
            })?;
        }
        Ok(Some(Self {
            print,
            offsets,
            hosts,
            ids,
        }))
    }
    pub fn active(&self, s: usize) -> bool {
        !self.offsets[s].is_empty()
    }
    pub fn projected(&self, s: usize, i: usize) -> usize {
        self.hosts[s].get(i).copied().unwrap_or(i)
    }
    pub fn original_id(&self, s: usize, id: u32) -> u32 {
        self.ids[s].get(id as usize).copied().unwrap_or(0)
    }
    pub fn geometry(&self, s: usize, page: u32, mut send: impl FnMut(Action, &str)) -> Result<()> {
        objects::geometry(&self.print, s, page, |mut item, label| {
            item.b = self.original_id(s, item.b);
            if item.b == 0 {
                return;
            }
            if let Some((p, rest)) = label
                .split_once(' ')
                .filter(|_| matches!(item.kind, 62 | 68))
            {
                if let Ok(i) = p.parse::<usize>() {
                    if let Some(pi) = self.hosts[s].iter().position(|v| *v == i) {
                        send(item, &format!("{pi} {rest}"));
                        return;
                    }
                }
            }
            send(item, label)
        })
    }
    pub fn glyphs(&self, s: usize) -> Result<Vec<Glyph>> {
        use rhwp::renderer::render_tree::RenderNodeType as T;
        let mut out = vec![];
        for page in 0..self.print.page_count() {
            let tree = self.print.build_page_render_tree(page)?;
            let mut todo = vec![&tree.root];
            while let Some(n) = todo.pop() {
                if let T::TextRun(t) = &n.node_type {
                    if t.is_vertical && t.section_index == Some(s) {
                        if let (Some(ctx), Some(i), Some(k)) =
                            (&t.cell_context, t.para_index, t.char_start)
                        {
                            if let Some(bytes) = self.offsets[s]
                                .get(ctx.parent_para_index)
                                .and_then(|lines| lines.get(i))
                            {
                                if k + 1 < bytes.len() {
                                    let b = n.print_bbox.as_ref().unwrap_or(&n.bbox);
                                    out.push(Glyph {
                                        page,
                                        start: bytes[k],
                                        end: bytes[k + 1],
                                        x: b.x,
                                        y: b.y,
                                        w: b.width,
                                        h: b.height,
                                    });
                                }
                            }
                        }
                    }
                }
                todo.extend(n.children.iter().rev());
            }
        }
        Ok(out)
    }
}
pub fn render(c: &Core, page: u32, scale: u32, source: &[u8]) -> Result<(Vec<u8>, Run)> {
    let f = Flow::new(c)?;
    let doc = f.as_ref().map_or(c, |f| &f.print);
    layout::render_cached(
        doc,
        page.min(doc.page_count().saturating_sub(1)),
        scale,
        source,
    )
}
pub fn pdf(c: &Core) -> Result<Vec<u8>> {
    let f = Flow::new(c)?;
    layout::pdf(f.as_ref().map_or(c, |f| &f.print))
}
pub fn hit(f: &Flow, s: usize, page: u32, x: u32, y: u32) -> Result<Run> {
    if let Ok(mut object) = layout::hit(&f.print, s, page, x, y) {
        if object.size != 0 {
            let id = f.original_id(s, object.size.unsigned_abs());
            if id != 0 {
                object.size = object.size.signum() * id as i32;
                return Ok(object);
            }
        }
    }
    let (x, y) = (x as f64 / 100., y as f64 / 100.);
    let mut distance = f64::MAX;
    let mut offset = 0;
    for g in f.glyphs(s)?.into_iter().filter(|g| g.page == page) {
        let d = (x - g.x - g.w / 2.).powi(2) + (y - g.y - g.h / 2.).powi(2);
        if d < distance {
            distance = d;
            offset = if y < g.y + g.h / 2. { g.start } else { g.end };
        }
    }
    Ok(Run {
        offset,
        size: 0,
        face: 0,
    })
}
#[test]
fn vertical_body() {
    let mut c = load(&[]).unwrap();
    c.insert_text_native(0, 0, 0, "세로ABC").unwrap();
    c.split_paragraph_native(0, 0, 5, None).unwrap();
    c.insert_text_native(0, 1, 0, "다음").unwrap();
    extra::edit(
        &mut c,
        0,
        Action {
            kind: 95,
            ..Default::default()
        },
        b"1",
    )
    .unwrap();
    let f = Flow::new(&c).unwrap().unwrap();
    let g = f.glyphs(0).unwrap();
    assert_eq!(g.len(), 7);
    assert!(g[1].y > g[0].y && g[5].x < g[0].x);
    assert_eq!(
        hit(
            &f,
            0,
            0,
            (g[1].x * 100.) as u32,
            ((g[1].y + 1.) * 100.) as u32
        )
        .unwrap()
        .offset,
        3
    );
    assert!(pdf(&c).unwrap().starts_with(b"%PDF"));
}

#[test]
fn guest_vertical_roundtrip() {
    let c = load(include_bytes!("../tests/vertical.hwpx")).unwrap();
    assert_eq!(
        body(&c, 0).unwrap().0,
        "한글 세로쓰기 2027\n두 번째 문단입니다."
    );
    assert_eq!(c.document().sections[0].section_def.text_direction, 1);
    let flow = Flow::new(&c).unwrap().unwrap();
    let glyphs = flow.glyphs(0).unwrap();
    assert!(glyphs.last().unwrap().x < glyphs.first().unwrap().x);
    assert!(include_bytes!("../tests/vertical.pdf").starts_with(b"%PDF"));
}

#[test]
fn mixed() {
    for bytes in [
        include_bytes!("../tests/inline-objects.hwpx").as_slice(),
        include_bytes!("../tests/extended.hwpx").as_slice(),
    ] {
        let mut c = load(bytes).unwrap();
        c.insert_text_native(0, 0, 0, "세로문장").unwrap();
        extra::edit(
            &mut c,
            0,
            Action {
                kind: 95,
                ..Default::default()
            },
            b"1",
        )
        .unwrap();
        if let Ok(dir) = std::env::var("RENKU_FIXTURES") {
            std::fs::write(
                std::path::Path::new(&dir).join("mixed.hwpx"),
                serialize(&c, 0, true).unwrap(),
            )
            .unwrap();
        }
        let f = Flow::new(&c).unwrap().unwrap();
        let glyphs = f.glyphs(0).unwrap();
        assert!(glyphs.len() >= 4);
        assert!(glyphs[1].y > glyphs[0].y);
        let mut ids = vec![];
        for p in 0..f.print.page_count() {
            f.geometry(0, p, |a, _| {
                if (60..=62).contains(&a.kind) {
                    ids.push(a.b)
                }
            })
            .unwrap();
        }
        assert!(!ids.is_empty());
        let mut expected = vec![];
        objects::list(&c, 0, |a, _| expected.push(a.kind)).unwrap();
        for (i, k) in expected.iter().enumerate() {
            if *k != 3 {
                assert!(ids.contains(&(i as u32 + 3)), "{ids:?} {expected:?}")
            }
        }
        assert!(pdf(&c).unwrap().starts_with(b"%PDF"));
    }
}
