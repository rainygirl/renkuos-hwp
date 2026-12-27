// Compiled inside the patched rHWP PDF backend. Preserve the visible paths
// from svg2pdf and add a Unicode map only on pages that failed subsetting.
use pdf_writer::{
    types::{SystemInfo, TextRenderingMode, UnicodeCmap},
    Content, Name, Pdf, Rect, Ref, Str,
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Layer {
    pub fonts: Vec<(String, Ref)>,
    runs: Vec<(usize, [f32; 6])>,
}

impl Layer {
    pub fn build(tree: &usvg::Tree, pdf: &mut Pdf, alloc: &mut Ref) -> Self {
        let mut layer = Self::default();
        let mut strings = Vec::new();
        let mut ids = HashMap::new();
        let mut metrics = HashMap::new();
        let mut stack = tree.root().children().iter().rev().collect::<Vec<_>>();
        while let Some(node) = stack.pop() {
            let text = match node {
                usvg::Node::Group(g) if g.opacity().get() > 0. => {
                    stack.extend(g.children().iter().rev());
                    continue;
                }
                usvg::Node::Text(t) => t,
                _ => continue,
            };
            for span in text.layouted().iter().filter(|s| s.visible) {
                for g in &span.positioned_glyphs {
                    if g.text.is_empty() {
                        continue;
                    }
                    let (em, width) = *metrics.entry((g.font, g.id.0)).or_insert_with(|| {
                        tree.fontdb()
                            .with_face_data(g.font, |bytes, index| {
                                let face = ttf_parser::Face::parse(bytes, index).ok()?;
                                let em = face.units_per_em() as f32;
                                Some((
                                    em,
                                    face.glyph_hor_advance(ttf_parser::GlyphId(g.id.0))
                                        .unwrap_or(em as u16)
                                        as f32,
                                ))
                            })
                            .flatten()
                            .unwrap_or((1000., 1000.))
                    });
                    let t = text
                        .abs_transform()
                        .pre_concat(g.outline_transform())
                        .pre_scale(width.max(1.), em);
                    let id = *ids.entry(g.text.as_str()).or_insert_with(|| {
                        strings.push(g.text.as_str());
                        strings.len() - 1
                    });
                    layer.runs.push((
                        id,
                        [
                            t.sx * 0.75,
                            -t.ky * 0.75,
                            t.kx * 0.75,
                            -t.sy * 0.75,
                            t.tx * 0.75,
                            (tree.size().height() - t.ty) * 0.75,
                        ],
                    ));
                }
            }
        }
        if strings.is_empty() {
            return layer;
        }
        let blank = alloc.bump();
        pdf.stream(blank, b"1000 0 d0\n");
        for (index, group) in strings.chunks(255).enumerate() {
            let name = format!("Search{index}");
            let id = alloc.bump();
            let cmap = alloc.bump();
            let mut unicode = UnicodeCmap::<u8>::new(
                Name(name.as_bytes()),
                SystemInfo {
                    registry: Str(b"Adobe"),
                    ordering: Str(b"UCS"),
                    supplement: 0,
                },
            );
            let names: Vec<_> = group
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    unicode.pair_with_multiple((i + 1) as u8, s.chars());
                    format!("g{i}")
                })
                .collect();
            pdf.stream(cmap, &unicode.finish());
            let mut font = pdf.type3_font(id);
            font.bbox(Rect::new(0., -200., 1000., 800.))
                .matrix([0.001, 0., 0., 0.001, 0., 0.])
                .first_char(1)
                .last_char(group.len() as u8)
                .widths(group.iter().map(|_| 1000.))
                .to_unicode(cmap);
            font.encoding_custom()
                .differences()
                .consecutive(1, names.iter().map(|s| Name(s.as_bytes())));
            let mut procs = font.char_procs();
            for glyph in names {
                procs.pair(Name(glyph.as_bytes()), blank);
            }
            layer.fonts.push((name, id));
        }
        layer
    }
    pub fn paint(&self, out: &mut Content) {
        if self.runs.is_empty() {
            return;
        }
        out.save_state()
            .begin_text()
            .set_text_rendering_mode(TextRenderingMode::Invisible);
        let mut active = None;
        for &(id, matrix) in &self.runs {
            let index = id / 255;
            if active != Some(index) {
                out.set_font(Name(self.fonts[index].0.as_bytes()), 1.);
                active = Some(index);
            }
            out.set_text_matrix(matrix)
                .show(Str(&[(id % 255 + 1) as u8]));
        }
        out.end_text().restore_state();
    }
}
