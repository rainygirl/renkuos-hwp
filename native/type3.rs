// Preserve text and native Type 3 rasterization for plain HFT print pages.
// Any unhandled paint, link, clip or transform uses the full SVG backend.
use crate::{contour::Glyph, hft};
use pdf_writer::{
    types::{SystemInfo, UnicodeCmap},
    Name, Pdf, Rect, Ref, Str,
};
use roxmltree::Node;
use std::fmt::Write;
struct Subset {
    family: String,
    glyphs: Vec<(char, &'static Glyph)>,
}
struct Page {
    w: f32,
    h: f32,
    ops: String,
}
fn num(n: Node, k: &str) -> Option<f64> {
    let v = n.attribute(k)?.parse::<f64>().ok()?;
    (v.is_finite() && v.abs() < 100000.).then_some(v)
}
fn page(svg: &str, fonts: &mut Vec<Subset>) -> Option<Page> {
    let doc = roxmltree::Document::parse(svg).ok()?;
    let root = doc.root_element();
    let w = (num(root, "width")? * 0.75).round();
    let h = (num(root, "height")? * 0.75).round();
    let mut items = root.children().filter(Node::is_element);
    let defs = items.next()?;
    let bg = items.next()?;
    let group = items.next()?;
    if items.next().is_some()
        || !defs.has_tag_name("defs")
        || !bg.has_tag_name("rect")
        || bg.attribute("fill")? != "#ffffff"
        || !group.has_tag_name("g")
        || group.attributes().len() != 1
    {
        return None;
    }
    let clip = defs.first_element_child()?;
    if !clip.has_tag_name("clipPath")
        || group.attribute("clip-path")? != format!("url(#{})", clip.attribute("id")?)
    {
        return None;
    }
    let r = clip.first_element_child()?;
    if !r.has_tag_name("rect") || r.attributes().len() != 4 {
        return None;
    }
    let (x, y, cw, ch) = (
        num(r, "x")?,
        num(r, "y")?,
        num(r, "width")?,
        num(r, "height")?,
    );
    let dx = w / (num(bg, "width")? * 6.25).round();
    let dy = h / (num(bg, "height")? * 6.25).round();
    if !(0.10..0.14).contains(&dx) || !(0.10..0.14).contains(&dy) {
        return None;
    }
    let mut ops = format!(
        "q {:.6} {:.6} {:.6} {:.6} re W n\n",
        x * 0.75,
        h - (y + ch) * 0.75,
        cw * 0.75,
        ch * 0.75
    );
    for g in group.children().filter(Node::is_element) {
        if !g.has_tag_name("g") || g.attributes().len() != 1 {
            return None;
        }
        let m = g
            .attribute("transform")?
            .strip_prefix("matrix(")?
            .strip_suffix(')')?
            .split_whitespace()
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        if m.len() != 6
            || [m[1], m[2], m[4], m[5]] != [0.; 4]
            || (m[0] - dx / 0.12).abs() > 1e-8
            || (m[3] - dy / 0.12).abs() > 1e-8
        {
            return None;
        }
        for t in g.children().filter(Node::is_element) {
            if !t.has_tag_name("text")
                || t.children().count() != 1
                || t.first_element_child().is_some()
                || t.attribute("fill")? != "#000000"
                || t.attributes().any(|a| {
                    !matches!(
                        a.name(),
                        "x" | "y" | "fill" | "font-family" | "font-size" | "font-weight"
                    )
                })
            {
                return None;
            }
            let family = t
                .attribute("font-family")?
                .split(',')
                .next()?
                .trim_matches('\'');
            let mut chars = t.text()?.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            let glyph = hft::installed().get(family)?.glyph(c)?;
            let subset = fonts
                .iter()
                .position(|v| {
                    v.family == family
                        && (v.glyphs.len() < 255 || v.glyphs.iter().any(|a| a.0 == c))
                })
                .unwrap_or_else(|| {
                    fonts.push(Subset {
                        family: family.to_owned(),
                        glyphs: Vec::new(),
                    });
                    fonts.len() - 1
                });
            let table = &mut fonts[subset].glyphs;
            let id = table.iter().position(|a| a.0 == c).unwrap_or_else(|| {
                table.push((c, glyph));
                table.len() - 1
            });
            let (tx, ty, size) = (
                (num(t, "x")? * 6.25).round(),
                (num(t, "y")? * 6.25).round(),
                (num(t, "font-size")? * 6.25).round(),
            );
            if size <= 0. {
                return None;
            }
            writeln!(ops,"q {dx:.6} 0 0 -{dy:.6} 0 {h} cm BT /F{subset} {size} Tf 1 0 0 -1 {tx} {ty} Tm <{id:02X}> Tj ET Q").ok()?;
        }
    }
    ops.push_str("Q\n");
    Some(Page {
        w: w as f32,
        h: h as f32,
        ops,
    })
}
pub fn export(svg: &[String]) -> Option<Vec<u8>> {
    let mut fonts = Vec::new();
    let pages = svg
        .iter()
        .map(|s| page(s, &mut fonts))
        .collect::<Option<Vec<_>>>()?;
    if fonts.is_empty() {
        return None;
    }
    let mut pdf = Pdf::new();
    let mut serial = 2;
    let mut alloc = || {
        serial += 1;
        Ref::new(serial)
    };
    let mut ids = Vec::new();
    for (index, subset) in fonts.iter().enumerate() {
        let name = format!("F{index}");
        let id = alloc();
        let cmap = alloc();
        let mut unicode = UnicodeCmap::<u8>::new(
            Name(name.as_bytes()),
            SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"UCS"),
                supplement: 0,
            },
        );
        let mut names = Vec::new();
        for (i, (c, glyph)) in subset.glyphs.iter().enumerate() {
            let stream = alloc();
            pdf.stream(stream, glyph.pdf.as_bytes());
            unicode.pair(i as u8, *c);
            names.push((format!("HFT{i}"), stream));
        }
        pdf.stream(cmap, &unicode.finish());
        let mut font = pdf.type3_font(id);
        font.bbox(Rect::new(0., -200., 1000., 1000.))
            .matrix([0.001, 0., 0., 0.001, 0., 0.])
            .first_char(0)
            .last_char((names.len() - 1) as u8)
            .widths(names.iter().map(|_| 1000.))
            .to_unicode(cmap);
        font.encoding_custom()
            .differences()
            .consecutive(0, names.iter().map(|v| Name(v.0.as_bytes())));
        let mut procs = font.char_procs();
        for (n, stream) in &names {
            procs.pair(Name(n.as_bytes()), *stream);
        }
        ids.push((name, id));
    }
    let mut kids = Vec::new();
    for p in pages {
        let id = alloc();
        kids.push(id);
        let content = alloc();
        pdf.stream(content, p.ops.as_bytes());
        let mut page = pdf.page(id);
        page.parent(Ref::new(2))
            .media_box(Rect::new(0., 0., p.w, p.h))
            .contents(content);
        let mut resources = page.resources();
        let mut list = resources.fonts();
        for (name, id) in &ids {
            list.pair(Name(name.as_bytes()), *id);
        }
    }
    pdf.pages(Ref::new(2)).count(kids.len() as i32).kids(kids);
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    Some(pdf.finish())
}
