// The native input buffer uses one three-byte scalar per object, regardless of
// the number of characters painted by the field. Return hit boxes in bitmap px.
use super::*;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType as T};
use serde_json::Value;

fn collect(node: &RenderNode, pics: &mut Vec<[f64; 4]>) {
    if !node.visible {
        return;
    }
    let b = &node.bbox;
    if matches!(node.node_type, T::Image(_)) {
        pics.push([b.x, b.y, b.width, b.height]);
    }
    for child in &node.children {
        collect(child, pics);
    }
}
pub fn render(
    core: Core,
    s: usize,
    op: Action,
    input: &[u8],
    xml: bool,
) -> Result<(Vec<u8>, Run, Vec<Action>)> {
    let mut parts = input.splitn(3, |b| *b == 0);
    let text = str::from_utf8(parts.next().unwrap())?;
    let name = str::from_utf8(parts.next().ok_or("파일 이름 오류")?)?;
    let head = op.a != 0;
    let page = op.para;
    let core = if op.index == 1 {
        core
    } else {
        load(&band::change(core, s, op, input, xml)?)?
    };
    let page = page.min(core.page_count().saturating_sub(1));
    let tree = core.build_page_render_tree(page)?;
    let mut pics = vec![];
    let mut items = vec![];
    let info: Value = serde_json::from_str(&core.get_page_info_native(page)?)?;
    let px = |k: &str| info[k].as_f64().unwrap_or_default();
    let left = px("bodyLeft");

    let base = if head {
        px("marginTop")
    } else {
        px("height") - px("marginBottom") - px("marginFooter")
    };
    for node in &tree.root.children {
        if matches!(
            (&node.node_type, head),
            (T::Header, true) | (T::Footer, false)
        ) {
            collect(node, &mut pics);
        }
    }
    // Paint with the very same renderer and page transform used by body editing.
    // Keep the original 150% logical coordinates for inline field hit testing.
    let (pixels, meta) = layout::render(&core, page, op.cell.clamp(150, 300))?;
    let dot = |v: f64| (v * 1.5).round() as u32;
    let mut offset = 0;
    let mut pic = 0;
    for (i, line) in text.split('\n').enumerate() {
        let cursor = |k| -> Option<(f64, f64, f64)> {
            let v: Value = serde_json::from_str(
                &core
                    .get_cursor_rect_in_header_footer_native(
                        s,
                        head,
                        if op.index == 1 { op.b as u8 } else { 0 },
                        i,
                        k,
                        page as i32,
                    )
                    .ok()?,
            )
            .ok()?;
            Some((v["x"].as_f64()?, v["y"].as_f64()?, v["height"].as_f64()?))
        };
        let mut pos = 0;
        let mut rest = line;
        let mut last = cursor(0).unwrap_or((left, base + 20. * i as f64, 14.));
        while !rest.is_empty() {
            let ch = rest.chars().next().unwrap();
            let (kind, bytes, advance) = if let Some(t) = rest.strip_prefix('⟦') {
                let (token, next) = t.split_once('⟧').ok_or("필드 오류")?;
                rest = next;
                if token.starts_with("그림 ") {
                    (2, 3, 1)
                } else {
                    (
                        1,
                        3,
                        if token == "파일 이름" {
                            name.chars().count()
                        } else {
                            1
                        },
                    )
                }
            } else {
                rest = &rest[ch.len_utf8()..];
                (0, ch.len_utf8() as u32, 1)
            };
            let (mut x, mut y, mut h) = last;
            let mut w = 0.;
            pos += advance;
            let next = cursor(pos);
            if kind == 2 {
                if let Some(&[a, b, c, d]) = pics.get(pic) {
                    x = a;
                    y = b;
                    w = c;
                    h = d;
                }
                pic += 1;
            } else if let Some((nx, ny, _)) = next {
                if (ny - y).abs() < h * 0.75 {
                    w = nx - x;
                }
            }
            if w <= 0. {
                w = if kind == 1 { h * 0.65 } else { h * 0.4 };
            }
            items.push(Action {
                kind,
                para: dot(x),
                index: dot(y),
                cell: dot(w).max(if kind == 1 { 11 } else { 1 }),
                a: dot(h),
                b: offset,
                ..Default::default()
            });
            offset += bytes;
            last = next.unwrap_or((x + w, y, h));
            if kind == 2 && rest.is_empty() {
                last = (x + w, y, h);
            }
        }
        items.push(Action {
            kind: 3,
            para: dot(last.0),
            index: dot(last.1),
            cell: 1,
            a: dot(last.2),
            b: offset,
            ..Default::default()
        });
        offset += 1;
    }
    Ok((pixels, meta, items))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live() {
        for head in [true, false] {
            let doc = load(include_bytes!("../tests/fields.hwpx")).unwrap();
            let input = band::content(&doc, 0, head, 0).unwrap().unwrap() + "\0fields.hwpx\0";
            let (data, m, items) = render(
                doc,
                0,
                Action {
                    kind: 34,
                    para: 1,
                    a: head as u32,
                    ..Default::default()
                },
                input.as_bytes(),
                true,
            )
            .unwrap();
            assert!(items
                .iter()
                .all(|r| r.para < m.offset && r.index < m.size as u32));
            assert_eq!(items[0].kind, 2);
            assert!(items[0].cell > 70);
            assert_eq!(items[1].b, 3);
            assert_eq!(
                items.iter().filter(|v| v.kind == 1).count(),
                if head { 3 } else { 1 }
            );
            assert!(data.chunks_exact(4).any(|v| v[0] > v[2].saturating_add(40)));
        }
    }
}
#[test]
fn guest_edits() {
    let doc = load(include_bytes!("../tests/direct.hwpx")).unwrap();
    let header = band::content(&doc, 0, true, 0).unwrap().unwrap();
    assert!(
        header.contains("문서 수정") && header.contains("27.08×9.35"),
        "{header}"
    );
    let footer = band::content(&doc, 0, false, 0).unwrap().unwrap();
    assert!(footer.contains("⟦쪽 번호⟧ / ⟦전체 쪽수⟧"));
    for xml in [true, false] {
        let mut previous = vec![];
        for page in 0..3 {
            let (pixels, meta, items) = render(
                load(include_bytes!("../tests/direct.hwpx")).unwrap(),
                0,
                Action {
                    kind: 34,
                    para: page,
                    a: 0,
                    ..Default::default()
                },
                format!("{footer}\0direct.hwpx\0").as_bytes(),
                xml,
            )
            .unwrap();
            assert_eq!(items.iter().filter(|v| v.kind == 1).count(), 2);
            // A headless build host may have no fonts installed. Verify the
            // actual text on the footer tree before checking painted glyphs.
            fn has_number(n: &RenderNode, expected: &str) -> bool {
                matches!(&n.node_type,T::TextRun(t) if t.display_text.as_deref().is_some_and(|v|v.ends_with(expected)))
                    || n.children.iter().any(|c| has_number(c, expected))
            }
            let tree = doc.build_page_render_tree(page).unwrap();
            assert!(tree
                .root
                .children
                .iter()
                .any(|node| matches!(node.node_type, T::Footer)
                    && has_number(node, &format!("{} / 3", page + 1))));
            if layout::font_db().faces().next().is_some() {
                let start = 4 * meta.offset as usize * (meta.size as usize * 88 / 100);
                assert!(
                    previous.is_empty() || pixels[start..] != previous[start..],
                    "page number did not change"
                );
            }
            previous = pixels;
        }
    }
}
#[test]
fn active_definition() {
    for xml in [false, true] {
        let op = Action {
            kind: 29,
            a: 1,
            b: 1,
            ..Default::default()
        };
        let bytes = folio::run(
            load(include_bytes!("../tests/folio.hwpx")).unwrap(),
            0,
            op,
            "짝수".as_bytes(),
            xml,
        )
        .unwrap();
        let read = |para| {
            folio::run(
                load(&bytes).unwrap(),
                0,
                Action {
                    kind: 28,
                    para,
                    a: 1,
                    index: 1,
                    ..Default::default()
                },
                &[],
                xml,
            )
            .unwrap()
        };
        assert_eq!(read(0)[0], 0);
        let second = read(1);
        assert_eq!(&second[..2], &[1, 1]);
        assert_eq!(&second[2..], "짝수".as_bytes());
    }
}
