// Supplemental print geometry for positioned text emitted by the print SVG backend.
use super::*;
use std::collections::HashMap;

fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    Some(tag.split_once(key)?.1.split_once('"')?.0)
}
fn coord(tag: &str, key: &str) -> Option<f64> {
    attr(tag, key)?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

// Text with an explicit width ratio has no x/y attributes. Only translate the
// origin of an axis-aligned text run. Preserve scale, advance and rotation.
pub fn scaled(tag: &str, unit: f64, shift: f64) -> Option<String> {
    let (pre, tail) = tag.split_once(" transform=\"translate(")?;
    let (xy, scale) = tail.split_once(") scale(")?;
    let (sx, sy) = scale.split_once(')')?.0.split_once(',')?;
    if sy != "1"
        || !scale.split_once(')')?.1.starts_with('"')
        || !(0.1..=5.).contains(&sx.parse::<f64>().ok()?)
    {
        return None;
    }
    let (x, y) = xy.split_once(',')?;
    let snap = |s: &str, delta: f64| {
        let v = s.parse::<f64>().ok()? + delta;
        v.is_finite().then(|| (v * 6.25 + 1e-7).floor() * unit)
    };
    Some(format!(
        "{pre} transform=\"translate({:.6},{:.6}) scale({scale}",
        snap(x, shift)?,
        snap(y, 0.)?
    ))
}

// A font switch can split one shadowed label into several shadow/ink pairs.
// Paint all shadows before the foreground of the same line.
fn shadow_line(s: &str) -> Option<String> {
    let mut first = Vec::new();
    let mut second = Vec::new();
    let mut rows = Vec::new();
    let mut colors = Vec::new();
    for part in s.split_inclusive("</text>") {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        if !t.starts_with("<text ") || !t.ends_with("</text>") {
            return None;
        }
        let y = coord(t, " y=\"")?;
        let color = attr(t, " fill=\"")?;
        if !rows.contains(&y) {
            rows.push(y);
            colors.push(color)
        }
        if rows.len() > 2 {
            return None;
        }
        if y == rows[0] && colors[0] == color {
            first.push(t)
        } else if rows.get(1) == Some(&y) && colors[1] == color {
            second.push(t)
        } else {
            return None;
        }
    }
    if rows.len() != 2
        || colors[0] == colors[1]
        || first.len() != second.len()
        || first.len() < 2
        || (rows[0] - rows[1]).abs() > 5.
    {
        return None;
    }
    let mut offset = None;
    for (a, b) in first.iter().zip(&second) {
        let dx = coord(a, " x=\"")? - coord(b, " x=\"")?;
        if dx.abs() > 5.
            || offset.is_some_and(|d: f64| (d - dx).abs() > 0.00001)
            || a.split_once('>')?.1 != b.split_once('>')?.1
            || attr(a, " font-family=\"") != attr(b, " font-family=\"")
        {
            return None;
        }
        offset = Some(dx);
    }
    first.extend(second);
    Some(first.join("\n"))
}

#[derive(Default)]
pub struct Hints {
    picture_pairs: Vec<([f64; 4], f64)>,
    // Width, nominal height, first text, baseline offset in device dots.
    centers: Vec<(u32, u32, String, f64)>,
    clipped: Vec<String>,
    word_breaks: HashMap<String, Vec<usize>>,
    cell_spaces: HashMap<String, Vec<usize>>,
    fit_lines: HashMap<String, FitLine>,
    cell_slack: HashMap<String, i64>,
    cell_insets: HashMap<(u32, u32, String), (f64, bool)>,
    // Non-final lines indexed by the visible text. Keep the positions of
    // word spaces since the print SVG omits them.
    spaces: HashMap<String, (Vec<usize>, f64, f64, u32, i64)>,
    // Inline table cells keyed by width and height. A leading space before
    // the object uses a half-em, independent of the table's first run.
    anchors: HashMap<(u32, u32), Vec<(f64, f64)>>,
}
impl Hints {
    pub fn new(core: &Core) -> Self {
        let mut hints = Self::default();
        for border in &core.document().doc_info.border_fills {
            if let Some(fill) = &border.fill.solid {
                if fill.pattern_color == 0 && fill.pattern_type < 0 {
                    let value = fill.background_color;
                    hints.clipped.push(format!(
                        "#{:02x}{:02x}{:02x}",
                        value & 255,
                        (value >> 8) & 255,
                        (value >> 16) & 255
                    ));
                }
            }
        }
        for (page, p) in core.document().sections.iter().flat_map(|s| {
            s.paragraphs
                .iter()
                .map(move |p| (&s.section_def.page_def, p))
        }) {
            if !p.line_segs.is_empty() {
                let chars: Vec<_> = p.text.chars().collect();
                for line in 1..=p.line_segs.len() {
                    let start = p.utf16_pos_to_char_idx(p.line_seg_text_start(line - 1));
                    let last = line == p.line_segs.len();
                    let end = if last {
                        chars.len()
                    } else {
                        p.utf16_pos_to_char_idx(p.line_seg_text_start(line))
                    };
                    let Some(slice) = chars.get(start..end) else {
                        continue;
                    };
                    let mut key = String::new();
                    let mut gaps = vec![];
                    let mut n = 0;
                    for &ch in slice {
                        if ch == ' ' {
                            if n > 0 || !p.controls.is_empty() {
                                gaps.push(n)
                            }
                        } else {
                            key.push(ch);
                            n += 1
                        }
                    }
                    gaps.retain(|i| *i < n);
                    if last || gaps.len() < 2 {
                        if !gaps.is_empty() && key.bytes().any(|c| c.is_ascii_alphabetic()) {
                            hints.word_breaks.insert(key, gaps);
                        }
                        continue;
                    }
                    {
                        let seg = &p.line_segs[line - 1];
                        let body = page
                            .layout_paper_size()
                            .0
                            .saturating_sub(page.margin_left)
                            .saturating_sub(page.margin_right);
                        // The paragraph renderer stretches to the column. On a
                        // full-width line the stored right edge can be a few
                        // HWPUNIT shorter. Snap the two edges independently.
                        let slack = body as i64 - seg.segment_width as i64;
                        let (left, right) = if (1..=3).contains(&slack)
                            && seg.column_start == 0
                            && page.margin_gutter == 0
                        {
                            let origin = page.margin_left as f64 / 12.;
                            let edge = origin + seg.segment_width as f64 / 12.;
                            let snap = |v: f64| ((v * 2.).round() / 2. - v) / 6.25;
                            (snap(origin), snap(edge) - slack as f64 / 75.)
                        } else {
                            (0., 0.)
                        };
                        hints
                            .spaces
                            .insert(key, (gaps, left, right, page.margin_left, slack));
                    }
                }
            }
            // Two inline pictures after an inline table share the next
            // line's baseline. A single intervening space advances half an em.
            if let [Control::Table(t), Control::Picture(a), Control::Picture(b)] =
                p.controls.as_slice()
            {
                if t.common.treat_as_char
                    && a.common.treat_as_char
                    && b.common.treat_as_char
                    && p.text == " "
                    && p.line_segs.len() == 2
                {
                    if let Some(shape) = p.char_shapes.first().and_then(|r| {
                        core.document()
                            .doc_info
                            .char_shapes
                            .get(r.char_shape_id as usize)
                    }) {
                        hints.picture_pairs.push((
                            [
                                a.common.width,
                                a.common.height,
                                b.common.width,
                                b.common.height,
                            ]
                            .map(|d| d as f64 / 12.),
                            shape.base_size as f64 / 24.,
                        ));
                    }
                }
            }
            for ctrl in &p.controls {
                let Control::Table(t) = ctrl else { continue };
                if p.text == " "
                    && t.common.treat_as_char
                    && t.cell_spacing == 0
                    && t.outer_margin_left >= 0
                {
                    if let Some(style) = p
                        .char_shapes
                        .first()
                        .and_then(|run| {
                            core.document()
                                .doc_info
                                .char_shapes
                                .get(run.char_shape_id as usize)
                        })
                        .filter(|v| v.ratios[0] == 100 && v.spacings[0] == 0 && v.base_size > 0)
                    {
                        let base = style.base_size as f64 / 2. + t.outer_margin_left as f64;
                        let mut starts = HashMap::from([(0u16, 0u32)]);
                        for cell in &t.cells {
                            if let Some(&start) = starts.get(&cell.col) {
                                starts
                                    .entry(cell.col.saturating_add(cell.col_span))
                                    .or_insert(start.saturating_add(cell.width));
                                hints
                                    .anchors
                                    .entry((cell.width, cell.height))
                                    .or_default()
                                    .push((
                                        base + start as f64,
                                        (style.base_size as f64 / 16.).max(25.001),
                                    ));
                            }
                        }
                    }
                }
                let mut heights = HashMap::new();
                for cell in t.cells.iter().filter(|c| c.row_span == 1) {
                    let pad = if cell.apply_inner_margin {
                        cell.padding
                    } else {
                        t.padding
                    };
                    for para in &cell.paragraphs {
                        if cell.line_wrap == 1
                            && para.line_segs.len() == 1
                            && para.char_shapes.len() == 1
                            && para.controls.is_empty()
                            && core
                                .document()
                                .doc_info
                                .para_shapes
                                .get(para.para_shape_id as usize)
                                .is_some_and(|s| {
                                    s.alignment == rhwp::model::style::Alignment::Center
                                })
                        {
                            if let Some(shape) = core
                                .document()
                                .doc_info
                                .char_shapes
                                .get(para.char_shapes[0].char_shape_id as usize)
                                .filter(|s| {
                                    s.spacings[0] == s.spacings[1]
                                        && s.ratios[0] == s.ratios[1]
                                        && (10..=100).contains(&s.ratios[0])
                                        && s.spacings[0] <= 0
                                })
                            {
                                hints.fit_lines.insert(
                                    para.text.replace(' ', ""),
                                    FitLine {
                                        text: para.text.clone(),
                                        em: shape.base_size as f64 * shape.ratios[0] as f64 / 100.,
                                        rate: (100. + shape.spacings[0] as f64) / 100.,
                                        width: para.line_segs[0].segment_width as f64,
                                    },
                                );
                            }
                        }
                        if para.line_segs.len() < 2 {
                            continue;
                        }
                        let chars: Vec<_> = para.text.chars().collect();
                        for line in 1..para.line_segs.len() {
                            let a = para.utf16_pos_to_char_idx(para.line_seg_text_start(line - 1));
                            let b = para.utf16_pos_to_char_idx(para.line_seg_text_start(line));
                            let Some(slice) = chars.get(a..b) else {
                                continue;
                            };
                            let mut key = String::new();
                            let mut gaps = vec![];
                            let mut n = 0;
                            for &ch in slice {
                                if ch == ' ' {
                                    if n > 0 {
                                        gaps.push(n)
                                    }
                                } else {
                                    key.push(ch);
                                    n += 1
                                }
                            }
                            gaps.retain(|&i| i < n);
                            if gaps.len() >= 2 {
                                if let Some(shape) = core
                                    .document()
                                    .doc_info
                                    .para_shapes
                                    .get(para.para_shape_id as usize)
                                {
                                    let slack = cell.width as i64
                                        - pad.left as i64
                                        - pad.right as i64
                                        - para.line_segs[line - 1].segment_width as i64
                                        - (shape.margin_left as i64 + shape.margin_right as i64)
                                            / 2;
                                    if (1..=3).contains(&slack)
                                        && shape.alignment == rhwp::model::style::Alignment::Justify
                                    {
                                        hints.cell_slack.insert(key.clone(), slack);
                                    }
                                }
                                hints.cell_spaces.insert(key, gaps);
                            }
                        }
                    }
                    if cell.paragraphs.len() == 1 && cell.paragraphs[0].line_segs.len() == 1 {
                        let para = &cell.paragraphs[0];
                        let left = pad.left as i64;
                        let width_diff = para.line_segs[0].segment_width as i64 - cell.width as i64
                            + left
                            + pad.right as i64;
                        if width_diff.abs() <= 4 && !para.text.is_empty() {
                            use rhwp::model::style::Alignment;
                            let align = core
                                .document()
                                .doc_info
                                .para_shapes
                                .get(para.para_shape_id as usize)
                                .map(|s| s.alignment);
                            let multiplier = match align {
                                Some(Alignment::Right) => 1.,
                                Some(Alignment::Center) => 0.5,
                                _ => 0.,
                            };
                            let visible = para
                                .text
                                .chars()
                                .filter(|v| !v.is_whitespace())
                                .collect::<String>();
                            hints.cell_insets.insert(
                                (cell.width, cell.height, visible),
                                (
                                    multiplier * width_diff as f64 / 75.,
                                    multiplier == 0.5 && width_diff == 0,
                                ),
                            );
                        }
                    }
                    for item in cell.paragraphs.iter().flat_map(|p| &p.controls) {
                        if let Control::Picture(pic) = item {
                            let needed = pic
                                .common
                                .height
                                .saturating_add(pad.top as u32 + pad.bottom as u32);
                            let h = heights.entry(cell.row).or_insert(0u32);
                            *h = (*h).max(needed);
                        }
                    }
                }
                for cell in &t.cells {
                    if cell.row_span != 1
                        || !matches!(
                            cell.vertical_align,
                            rhwp::model::table::VerticalAlign::Center
                        )
                        || cell.paragraphs.len() != 1
                    {
                        continue;
                    }
                    let para = &cell.paragraphs[0];
                    if !para.controls.is_empty() || para.text.is_empty() {
                        continue;
                    }
                    if let Some(&h) = heights.get(&cell.row) {
                        let extra = h.saturating_sub(cell.height);
                        if extra > 0 && extra <= t.padding.top as u32 + t.padding.bottom as u32 {
                            hints.centers.push((
                                cell.width,
                                cell.height,
                                para.text.clone(),
                                (extra as f64 / 24.).round(),
                            ));
                        }
                    }
                }
            }
        }
        hints
    }
    pub fn inline_pair(&self, image: &str, rest: &str, dx: f64, dy: f64) -> Option<(f64, f64)> {
        if self.picture_pairs.is_empty() {
            return None;
        }
        let next = rest.split_once("<image")?.1.split_once('>')?.0;
        let size = |tag: &str| {
            Some((
                coord(tag, " width=\"")? / dx,
                coord(tag, " height=\"")? / dy,
            ))
        };
        let (w, h) = size(image)?;
        let (u, v) = size(next)?;
        let (_, space) = self.picture_pairs.iter().find(|(dims, _)| {
            dims.iter()
                .zip([w, h, u, v])
                .all(|(a, b)| (a - b).abs() < 1.01)
        })?;
        let x = coord(next, " x=\"")?;
        let y = coord(next, " y=\"")?;
        if (coord(image, " x=\"")? + w * dx - x).abs() > dx
            || coord(image, " y=\"")? < y + v * dy - dy
        {
            return None;
        }
        Some((
            x - space.round() * dx - w * dx,
            y + ((v - h) * 0.85).round() * dy,
        ))
    }
    pub fn preserves_precision(&self, tag: &str) -> bool {
        attr(tag, " fill=\"").is_some_and(|color| self.clipped.iter().any(|v| v == color))
    }
    pub fn prepare(&self, svg: String) -> String {
        if !svg.contains("url(#cell-clip-") {
            return svg;
        }
        let margin = svg
            .split_once("<clipPath id=\"body-clip-")
            .and_then(|(_, s)| coord(s.split_once("<rect ")?.1, "x=\""));
        let mut offsets = HashMap::new();
        let mut dims = HashMap::new();
        for item in svg.split("<clipPath id=\"cell-clip-").skip(1) {
            if let Some((id, rest)) = item.split_once("\"><rect ") {
                if let Some((tag, _)) = rest.split_once('>') {
                    if let (Some(w), Some(h)) = (coord(tag, " width=\""), coord(tag, " height=\""))
                    {
                        let key = ((w * 75.).round() as u32, (h * 75.).round() as u32);
                        dims.insert(id, key);
                        if let (Some(left), Some(x), Some(options)) =
                            (margin, coord(tag, "x=\""), self.anchors.get(&key))
                        {
                            let actual = (x - left) * 75.;
                            if let Some((target, _)) = options
                                .iter()
                                .filter(|(v, bound)| (actual - v).abs() <= *bound)
                                .min_by(|a, b| {
                                    (a.0 - actual).abs().total_cmp(&(b.0 - actual).abs())
                                })
                            {
                                offsets.insert(id, (target - actual) / 75.);
                            }
                        }
                    }
                }
            }
        }
        const CLIP: &str = "<g clip-path=\"url(#cell-clip-";
        let mut out = String::with_capacity(svg.len());
        let mut rest = svg.as_str();
        while let Some((head, tail)) = rest.split_once(CLIP) {
            out.push_str(head);
            out.push_str(CLIP);
            rest = tail;
            let Some((id, body)) = tail.split_once(")\">") else {
                break;
            };
            let Some((cell, after)) = body.split_once("</g>") else {
                break;
            };
            if cell.contains("<g ") || !cell.contains("<text ") {
                continue;
            }
            let Some((prefix, _)) = cell.split_once("<text ") else {
                continue;
            };
            let text = &cell[prefix.len()..];
            let mut changed = shadow_line(text);
            if let Some(&(w, h)) = dims.get(id) {
                if self.centers.iter().any(|v| v.0 == w && v.1 == h) {
                    let chars = text
                        .split("<text ")
                        .skip(1)
                        .filter_map(|t| t.split_once('>')?.1.split_once("</text>").map(|v| v.0))
                        .collect::<String>();
                    if let Some(v) = self
                        .centers
                        .iter()
                        .find(|v| v.0 == w && v.1 == h && v.2 == chars)
                    {
                        if let Some(y) = coord(text, " y=\"") {
                            let raw = attr(text, " y=\"").unwrap();
                            changed = Some(text.replace(
                                &format!(" y=\"{raw}\""),
                                &format!(" y=\"{}\"", y + v.3 / 6.25),
                            ));
                        }
                    }
                }
            }
            if text.contains("font-family=\"&apos;돋움체&apos;") {
                if let Some(&(w, h)) = dims.get(id) {
                    let chars = text
                        .split("<text ")
                        .skip(1)
                        .filter_map(|t| t.split_once('>')?.1.split_once("</text>").map(|v| v.0))
                        .collect::<String>();
                    if let (Some(&(adjust, centered)), Some(x)) =
                        (self.cell_insets.get(&(w, h, chars)), coord(text, " x=\""))
                    {
                        // A centered line spanning the exact saved width
                        // keeps its fractional half-width on the device.
                        let target = if centered {
                            x
                        } else {
                            (((x + adjust) * 18.75 + 0.5 - 1e-6).floor()) / 18.75
                        };
                        *offsets.entry(id).or_insert(0.) += target - x;
                    }
                }
            }
            if let Some(offset) = offsets.get(id).filter(|d| d.abs() > 0.001) {
                let old = changed.as_deref().unwrap_or(text);
                let mut result = String::new();
                for run in old.split_inclusive("</text>") {
                    if let Some(raw) = attr(run, " x=\"") {
                        if let Ok(x) = raw.parse::<f64>() {
                            result.push_str(&run.replacen(
                                &format!(" x=\"{raw}\""),
                                &format!(" x=\"{}\"", x + offset),
                                1,
                            ));
                            continue;
                        }
                    }
                    result.push_str(run);
                }
                changed = Some(result);
            }
            if let Some(run) = changed {
                out.push_str(id);
                out.push_str(")\">");
                out.push_str(prefix);
                out.push_str(&run);
                out.push_str("</g>");
                rest = after;
            }
        }
        out.push_str(rest);
        out
    }
}

// Human Myeongjo uses an extra 1/20 em per synthetically bold syllable.
// Keep the accumulated advance across script changes on the same baseline.
#[derive(Default)]
pub struct Tracking {
    y: f64,
    x: f64,
    delta: f64,
    label: bool,
    shrink: Vec<f64>,
    index: usize,
}
impl Tracking {
    pub fn offset(&self) -> f64 {
        self.delta - self.shrink.get(self.index).copied().unwrap_or_default()
    }
    pub fn next(&mut self, tag: &str, rest: &str, hints: &Hints, sheet: Option<usize>) -> f64 {
        let Some((x, y)) = coord(tag, " x=\"").zip(coord(tag, " y=\"")) else {
            *self = Self::default();
            return 0.;
        };
        if (self.y - y).abs() > 0.0001 || x <= self.x {
            self.shrink = justified(tag, rest, hints, sheet).unwrap_or_default();
            self.index = 0;
            self.delta = 0.;
            self.label = false;
        }
        self.x = x;
        self.y = y;
        let before = self.delta - self.shrink.get(self.index).copied().unwrap_or_default();
        self.index += 1;
        // Limit this adjustment to mixed-script labels delimited by
        // bold Latin punctuation. A whole bold paragraph uses normal widths.
        if rest.starts_with("(</text>") {
            self.label = tag.contains(" font-weight=\"bold\"")
                && !tag.contains("font-family=\"&apos;바탕&apos;");
        }
        if rest.starts_with(")</text>") {
            self.label = false;
        }
        if self.label
            && tag.contains("font-family=\"&apos;휴먼명조&apos;")
            && tag.contains(" stroke-width=")
            && rest
                .chars()
                .next()
                .is_some_and(|c| ('가'..='힣').contains(&c))
        {
            // Do not add tracking to a run whose advance has already
            // been compressed or expanded by the justification pass.
            if let Some(size) = coord(tag, " font-size=\"") {
                let next = rest
                    .split_once("</text>")
                    .map(|v| v.1.trim_start())
                    .filter(|s| s.starts_with("<text "))
                    .and_then(|s| s.split_once('>'))
                    .map(|s| s.0);
                if next.is_some_and(|t| {
                    coord(t, " x=\"").is_some_and(|nx| (nx - x - size).abs() < 0.01)
                        && coord(t, " y=\"") == Some(y)
                }) {
                    self.delta += size * 0.05;
                }
            }
        }
        before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_rotation_or_scaling_loss() {
        let t = r#"<text transform="translate(11.23,12.43) scale(0.85,1)" fill="black">"#;
        let out = scaled(t, 0.16, 0.).unwrap();
        assert!(out.contains("translate(11.200000,12.320000) scale(0.85,1)"));
        assert!(scaled(&t.replace("scale", "rotate"), 0.16, 0.).is_none());
        assert!(scaled(&t.replace("0.85,1", "0.85,1.2"), 0.16, 0.).is_none());
    }
    #[test]
    fn detached_folio_order() {
        let input = r##"<clipPath id="body-clip-1"><rect x="5" y="4" height="100"/></clipPath><g clip-path="url(#body-clip-1)"><text x="5" y="20">가</text></g><text x="8.1" y="110">-</text><text x="16.4" y="110">2</text><text x="24.4" y="110">-</text>"##;
        let out = folio_first(input.into());
        assert!(out.find(">2<") < out.find(">가<"));
        assert_eq!(out.matches("<text ").count(), 4);
        let body = input.replace("110", "65");
        assert_eq!(folio_first(body.clone()), body);
    }
    #[test]
    fn order_shadowed_runs() {
        let text = r#"<text x="2" y="4" fill="gray">가</text><text x="1" y="3" fill="black">가</text><text x="12" y="4" fill="gray">1</text><text x="11" y="3" fill="black">1</text>"#;
        let result = shadow_line(text).unwrap();
        assert!(result.rfind("gray").unwrap() < result.find("black").unwrap());
        assert!(shadow_line(&text.replace("11", "10")).is_none());
        assert!(shadow_line(&text.replace("black", "gray")).is_none());
    }
}

// Hanword paints a detached, dash-delimited folio before the body. Preserve
// nested group transforms and the order of all other header/footer content.
pub fn folio_first(mut svg: String) -> String {
    fn locate(svg: &str) -> Option<(usize, usize, usize, String)> {
        let at = svg.find(r#"<g clip-path="url(#body-clip-"#)?;
        let clip = svg
            .split_once("<clipPath id=\"body-clip-")?
            .1
            .split_once("<rect ")?
            .1
            .split_once('>')?
            .0;
        let bottom = coord(clip, " y=\"")? + coord(clip, " height=\"")?;
        let mut level = 0usize;
        let mut first = None;
        let mut prev = 0.;
        let mut x = 0.;
        let mut base = 0.;
        let mut run = String::new();
        let mut digits = 0;
        for (start, _) in svg[at..].match_indices('<') {
            let i = at + start;
            let tail = &svg[i..];
            if tail.starts_with("</g>") {
                level = level.checked_sub(1)?;
                continue;
            }
            if tail.starts_with("<g ") || tail.starts_with("<g>") {
                level += 1;
                continue;
            }
            if level != 0 || !tail.starts_with("<text ") {
                continue;
            }
            let (tag, after) = tail.split_once('>')?;
            let (ch, _) = after.split_once("</text>")?;
            let y = coord(tag, " y=\"")?;
            if y <= bottom {
                continue;
            }
            let raw = attr(tag, " x=\"")?;
            let pos = raw.parse::<f64>().ok()? * 6.25;
            if first.is_none() {
                if ch != "-" {
                    return None;
                }
                first = Some(i);
                base = y;
                x = pos.round();
            } else {
                if y != base
                    || pos <= prev
                    || !(ch == "-" || ch.chars().all(|v| v.is_ascii_digit()))
                {
                    return None;
                }
                x += (pos - prev).round();
            }
            prev = pos;
            let end = i + tag.len() + 1 + ch.len() + 7;
            run.push_str(&svg[i..end].replacen(
                &format!(" x=\"{raw}\""),
                &format!(" x=\"{}\"", x / 6.25),
                1,
            ));
            if ch == "-" && digits > 0 {
                return Some((at, first?, end, run));
            }
            if ch != "-" {
                digits += 1
            }
            if digits > 10 || !svg[end..].trim_start().starts_with("<text ") {
                return None;
            }
        }
        None
    }
    if let Some((at, start, end, run)) = locate(&svg) {
        svg.replace_range(start..end, "");
        svg.insert_str(at, &run);
    }
    svg
}

// Two-up printing retains part of the half-unit lost when a fullwidth
// advance with percentage tracking is rounded. Estimate it midway between
// continuous and integer tracking and reclaim the drift at word spaces.
// Ignore any run whose native advance or tracking cannot be verified.
fn paired_tracking(parts: &[(&str, &str)], x: &[f64], gaps: &[usize], shifts: &mut [f64]) {
    if gaps.is_empty() || parts.len() < 2 {
        return;
    }
    let hangul = |i: usize| {
        parts[i]
            .1
            .chars()
            .next()
            .is_some_and(|c| ('가'..='힣').contains(&c))
    };
    let mut drift = 0.;
    for i in 0..parts.len() - 1 {
        shifts[i] -= drift;
        if !hangul(i) {
            continue;
        }
        let Some(em) = coord(parts[i].0, " font-size=\"").map(|v| v * 18.75) else {
            continue;
        };
        let j = if !gaps.contains(&(i + 1)) {
            i
        } else if i > 0
            && hangul(i - 1)
            && !gaps.contains(&i)
            && attr(parts[i - 1].0, " font-size=\"") == attr(parts[i].0, " font-size=\"")
        {
            i - 1
        } else {
            continue;
        };
        let step = (x[j + 1] - x[j]) * 18.75;
        let rate = (step * 100. / em).round();
        if !(90.0..=110.0).contains(&rate) || (step - step.round()).abs() > 0.001 {
            continue;
        }
        let fraction = em * rate / 100. - step;
        if (fraction.abs() - 0.5).abs() < 0.001 {
            drift += fraction * 0.5 / 18.75;
        }
    }
    *shifts.last_mut().unwrap() -= drift;
    for (i, s) in shifts.iter_mut().enumerate() {
        *s += drift * gaps.partition_point(|&j| j <= i) as f64 / gaps.len() as f64;
    }
}

// Reclaim the width of synthetic bold from word spacing on justified lines.
// The stored line boundary must match, including punctuation and script runs.
fn justified(tag: &str, rest: &str, hints: &Hints, sheet: Option<usize>) -> Option<Vec<f64>> {
    let malgun =
        tag.contains("font-family=\"&apos;맑은 고딕&apos;") && !tag.contains("font-weight=");
    if hints.spaces.is_empty() && !malgun && !tag.contains("font-family=\"&apos;바탕&apos;") {
        return None;
    }
    let y = coord(tag, " y=\"")?;
    let mut key = String::new();
    let mut parts = vec![];
    let mut current = tag;
    let mut body = rest;
    loop {
        let (ch, next) = body.split_once("</text>")?;
        let ch = match ch {
            "&lt;" => "<",
            "&gt;" => ">",
            "&amp;" => "&",
            "&quot;" => "\"",
            "&apos;" => "'",
            v if v.chars().count() == 1 => v,
            _ => return None,
        };
        key.push_str(ch);
        parts.push((current, ch));
        let mut next = next.trim_start();
        if next.starts_with("<circle ") {
            next = next.split_once("/>")?.1.trim_start();
        }
        if !next.starts_with("<text ") {
            break;
        }
        (current, body) = next.split_once('>')?;
        if (coord(current, " y=\"")? - y).abs() > 0.0001 {
            break;
        }
    }
    let positions = parts
        .iter()
        .map(|(t, _)| coord(t, " x=\""))
        .collect::<Option<Vec<_>>>()?;
    if malgun
        && parts.iter().all(|(t, _)| {
            t.contains("font-family=\"&apos;맑은 고딕&apos;")
                && !t.contains("font-weight=")
                && attr(t, " font-size=\"") == attr(tag, " font-size=\"")
        })
    {
        if let Some(v) = latin_offsets(&key, &positions, tag, None) {
            return Some(v.into_iter().map(|d| -d).collect());
        }
    }
    let Some((gaps, left, right, origin, slack)) = hints.spaces.get(&key) else {
        let (offsets, _) = mixed_advances(
            &parts,
            hints.word_breaks.get(&key).map_or(&[], Vec::as_slice),
            &positions,
        );
        return Some(offsets.into_iter().map(|v| -(v as f64) / 18.75).collect());
    };
    // The portrait tail of a two-up job already includes justification.
    // Preserve word advances on ordinary lines, without stretching it again.
    if sheet == Some(2) {
        return None;
    }
    let mut probe = Tracking::default();
    probe.y = y;
    let blank = Hints::default();
    for (i, (t, c)) in parts.iter().enumerate() {
        let next = parts.get(i + 1).map(|v| v.0).unwrap_or_default();
        probe.next(t, &format!("{c}</text>{next}>"), &blank, None);
    }
    // A drawn middle dot has an invisible text proxy. Restore its bold
    // advance when it inherits synthetic weight from a Korean run.
    let mut extra = 0.;
    let mut prefixes = vec![];
    for (i, (t, c)) in parts.iter().enumerate() {
        prefixes.push(extra);
        if *c == "·" && i > 0 && t.contains("fill-opacity=\"0\"") {
            let prev = parts[i - 1].0;
            if prev.contains("&apos;휴먼명조&apos;") && prev.contains(" stroke-width=") {
                extra += coord(t, " font-size=\"")? * 0.05;
            }
        }
    }
    if probe.delta + extra == 0. && (*left != 0. || *right != 0. || key.contains('▴')) {
        let (offsets, drift) = mixed_advances(&parts, gaps, &positions);
        let slack = *slack + drift * 4;
        let inner = &gaps[gaps.partition_point(|&i| i == 0)..];
        if let Some(mut correction) = distributed(&positions, inner, *origin, slack).or_else(|| {
            if inner.len() == gaps.len() {
                None
            } else {
                distributed(&positions, gaps, *origin, slack)
            }
        }) {
            if sheet.is_some() {
                paired_tracking(&parts, &positions, inner, &mut correction);
            }
            return Some(
                correction
                    .into_iter()
                    .zip(offsets)
                    .map(|(v, d)| v - d as f64 / 18.75)
                    .collect(),
            );
        }
    }
    if key.contains('▴') && probe.delta + extra == 0. {
        let (offsets, drift) = mixed_advances(&parts, gaps, &positions);
        return Some(
            offsets
                .into_iter()
                .enumerate()
                .map(|(i, d)| {
                    let fraction = gaps.partition_point(|&v| v <= i) as f64 / gaps.len() as f64;
                    (drift as f64 * fraction - d as f64) / 18.75
                        - left * (1. - fraction)
                        - right * fraction
                })
                .collect(),
        );
    }
    if probe.delta + extra == 0. && *left == 0. && *right == 0. {
        return None;
    }
    Some(
        prefixes
            .into_iter()
            .enumerate()
            .map(|(i, prefix)| {
                let fraction = gaps.partition_point(|&v| v <= i) as f64 / gaps.len() as f64;
                (probe.delta + extra) * fraction
                    - prefix
                    - left * (1. - fraction)
                    - right * fraction
            })
            .collect(),
    )
}

fn cell_position(tag: &str) -> Option<(f64, f64)> {
    if let Some(t) = attr(tag, " transform=\"") {
        let (origin, scale) = t.strip_prefix("translate(")?.split_once(") scale(")?;
        scale.strip_suffix(",1)")?.parse::<f64>().ok()?;
        let (x, y) = origin.split_once(',')?;
        return Some((x.parse().ok()?, y.parse().ok()?));
    }
    coord(tag, " x=\"").zip(coord(tag, " y=\""))
}

#[derive(Default)]
pub struct Bullet {
    y: f64,
    x: f64,
    shift: f64,
    offsets: Vec<f64>,
    index: usize,
}
impl Bullet {
    pub fn next(&mut self, tag: &str, rest: &str, hints: &Hints) -> f64 {
        let Some((x, y)) = cell_position(tag) else {
            *self = Self::default();
            return 0.;
        };
        if self.y != y || x <= self.x {
            self.shift = 0.;
            self.offsets = cell_line(tag, rest, hints).unwrap_or_default();
            self.index = 0;
        }
        self.x = x;
        self.y = y;
        let before = self.shift + self.offsets.get(self.index).copied().unwrap_or_default();
        self.index += 1;
        // Malgun Gothic's small square occupies 0.97 em on the print grid.
        if rest.starts_with("▪</text>") && tag.contains("&apos;맑은 고딕&apos;") {
            if let Some(size) = coord(tag, " font-size=\"") {
                self.shift -= 0.03 * size
            }
        }
        before
    }
}

// Stored widths are integer HWPUNIT. The print engine advances text in
// four-unit (1/1800 inch) steps, but distributes whole HWPUNIT per space.
// Quantize cumulative displacement, not each word's starting coordinate.
fn distributed(x: &[f64], gaps: &[usize], margin: u32, slack: i64) -> Option<Vec<f64>> {
    let n = gaps.len() as f64;
    // Initial spaces participate in justification even when no SVG
    // glyph represents them. Recover the step from the first inner gap.
    let prefix = gaps.partition_point(|&i| i == 0);
    let first = *gaps.get(prefix)?;
    if gaps.get(prefix + 1) == Some(&first) {
        return None;
    }
    // Eliminate integral glyph widths: only the residue modulo four
    // of the expansion per word matters to the print grid.
    let extra = ((x.get(first)? - x[0]) * 75. * n)
        .round()
        .rem_euclid(4. * n);
    let step = ((extra - slack as f64) / n).floor();
    let mut result = Vec::with_capacity(x.len());
    let origin = margin as f64;
    let mut j = 0;
    for (i, &raw) in x.iter().enumerate() {
        while gaps.get(j) == Some(&i) {
            j += 1
        }
        let fixed = (raw * 75. - origin - extra * j as f64 / n) / 4.;
        if (fixed - fixed.round()).abs() > 0.002 {
            return None;
        }
        let target = (origin / 4.).round() + fixed.round() + ((step * j as f64) / 4. + 0.5).floor();
        result.push(raw - target * 4. / 75.);
    }
    Some(result)
}

// A compressed row may distribute fractional tracking across every
// glyph. Restore integral device advances only for a uniform residual.
fn cell_line(tag: &str, rest: &str, hints: &Hints) -> Option<Vec<f64>> {
    let y = cell_position(tag)?.1;
    let mut positions = vec![];
    let mut key = String::new();
    let (mut t, mut body) = (tag, rest);
    loop {
        let (ch, tail) = body.split_once("</text>")?;
        let ch = match ch {
            "&amp;" => "&",
            "&lt;" => "<",
            "&gt;" => ">",
            "&quot;" => "\"",
            "&apos;" => "'",
            _ => ch,
        };
        if ch.chars().count() != 1 {
            return None;
        }
        key.push_str(ch);
        positions.push(cell_position(t)?.0);
        let tail = tail.trim_start();
        if !tail.starts_with("<text ") {
            break;
        }
        (t, body) = tail.split_once('>')?;
        if cell_position(t)?.1 != y {
            break;
        }
    }
    let n = positions.len();
    if let Some(transform) = attr(tag, " transform=\"") {
        let scale = transform
            .split_once("scale(")?
            .1
            .strip_suffix(",1)")?
            .parse::<f64>()
            .ok()?;
        let fit = hints.fit_lines.get(&key)?;
        if !key.chars().all(|c| ('가'..='힣').contains(&c))
            || !(0.1..1.).contains(&scale)
            || (fit.em - scale * coord(tag, " font-size=\"")? * 75.).abs() > 0.01
        {
            return None;
        }
        return fit.corrections(&positions);
    }
    if tag.contains("&apos;맑은 고딕&apos;") && !tag.contains("font-weight=") {
        if let Some(v) = hints
            .fit_lines
            .get(&key)
            .and_then(|v| v.corrections(&positions))
        {
            return Some(v);
        }
        if let Some(v) = latin_offsets(&key, &positions, tag, None) {
            return Some(v);
        }
        if let Some(v) = latin_offsets(&key, &positions, tag, hints.cell_spaces.get(&key)) {
            return Some(v);
        }
    }
    if key.starts_with('▪') && tag.contains("&apos;맑은 고딕&apos;") {
        let gaps = hints.cell_spaces.get(&key)?;
        let delta = coord(tag, " font-size=\"")? * 0.03;
        return Some(
            (0..n)
                .map(|i| delta * gaps.partition_point(|&v| v <= i) as f64 / gaps.len() as f64)
                .collect(),
        );
    }
    if let (Some(gaps), Some(&slack)) = (hints.cell_spaces.get(&key), hints.cell_slack.get(&key)) {
        let origin = (positions[0] * 75.).round() as u32;
        if let Some(offsets) = distributed(&positions, gaps, origin, slack) {
            return Some(offsets.into_iter().map(|v| -v).collect());
        }
    }
    if n >= 4 && key.chars().all(|c| c.is_ascii() || c == '∼') {
        let mut advances = positions.windows(2).map(|p| {
            let v = (p[1] - p[0]) * 18.75;
            (v.round() - v) / 18.75
        });
        let first = advances.next()?;
        if first.abs() < 1e-6 || first.abs() > 0.01 || advances.any(|v| (v - first).abs() > 0.00001)
        {
            return None;
        }
        let mut result: Vec<_> = (0..n).map(|i| first * i as f64).collect();
        // Apply the same adjacent 600/1800 dpi residue correction as
        // Latin words after removing uniform inter-character compression.
        if tag.contains("&apos;맑은 고딕&apos;") && !tag.contains("font-weight=") {
            let em = coord(tag, " font-size=\"")? * 18.75;
            let chars: Vec<_> = key.chars().collect();
            let mut start = 0;
            while start < n {
                let end = start
                    + chars[start..]
                        .iter()
                        .take_while(|c| c.is_ascii_graphic())
                        .count();
                if let Some((w, d)) = metrics("Malgun Gothic", em, &chars[start..end]) {
                    let adjusted = word_offsets(&w, &d, 100);
                    let mut raw = 0;
                    for (j, &advance) in w.iter().enumerate() {
                        result[start + j] += (adjusted[j] - raw) as f64 / 18.75;
                        raw += advance;
                    }
                }
                start = end + 1;
            }
        }
        return Some(result);
    }
    None
}
// For a squeezed centered line the printer first narrows blanks, then
// removes equal HWPUNIT from the inter-character gaps. The last glyph
// retains its ink advance. Only use this when overflow is measurable.
struct FitLine {
    text: String,
    em: f64,
    rate: f64,
    width: f64,
}
impl FitLine {
    fn corrections(&self, positions: &[f64]) -> Option<Vec<f64>> {
        let metric =
            rhwp::renderer::font_metrics_data::find_metric("Malgun Gothic", false, false)?.metric;
        let chars = self.text.trim_end().chars().collect::<Vec<_>>();
        let count = positions.len();
        if count < 3 || self.width <= 0. || self.em <= 0. {
            return None;
        }
        let space = ((self.em * (self.rate - 0.20)) / 8.).round() * 4.;
        let mut widths = vec![];
        let mut full = 0.;
        for (i, &ch) in chars.iter().enumerate() {
            let nominal = match ch {
                ' ' => self.em / 8.,
                '가'..='힣' => self.em / 4.,
                _ if ch.is_ascii_graphic() => {
                    self.em * metric.get_width(ch)? as f64 / metric.em_size as f64 / 4.
                }
                _ => return None,
            }
            .round();
            full += 4. * (nominal * self.rate).floor();
            widths.push(if ch == ' ' {
                space
            } else if i + 1 == chars.len() {
                nominal * 4.
            } else {
                (nominal * self.rate).floor() * 4.
            });
        }
        let excess = widths.iter().sum::<f64>() - self.width;
        if excess <= 0. || full <= self.width || space <= 0. {
            return None;
        }
        let squeeze = (excess / (count - 1) as f64).floor();
        let mut result = vec![];
        let mut x = 0.;
        // Infer a missing initial blank from pairs with the same fullwidth
        // advance on this line, one separated and one adjacent.
        let leading = chars.iter().take_while(|&&v| v == ' ').count();
        let mut start = positions[0];
        if leading != 0 {
            let indices: Vec<_> = chars
                .iter()
                .enumerate()
                .filter_map(|(i, &v)| (v != ' ').then_some(i))
                .collect();
            let mut steps = [None; 2];
            for (pair, xy) in indices.windows(2).zip(positions.windows(2)) {
                let gaps = pair[1] - pair[0] - 1;
                if gaps < 2 && ('가'..='힣').contains(&chars[pair[0]]) {
                    steps[gaps] = Some(xy[1] - xy[0]);
                }
            }
            let blank = steps[1]? - steps[0]?;
            if blank <= 0. || blank > self.em / 75. {
                return None;
            }
            start -= leading as f64 * blank;
        }
        for (ch, width) in chars.into_iter().zip(widths) {
            if ch == ' ' {
                x += width;
                continue;
            }
            let offset = start + x / 75. - positions.get(result.len())?;
            if offset.abs() > self.em / 300. || width <= squeeze {
                return None;
            }
            result.push(offset);
            x += width - squeeze;
        }
        (result.len() == count).then_some(result)
    }
}

#[cfg(test)]
mod spacing_tests {
    use super::*;
    #[test]
    fn squeezed_line_with_and_without_leading_blank() {
        let fit = FitLine {
            text: "가나다라".into(),
            em: 1000.,
            rate: 1.,
            width: 4000.,
        };
        assert!(fit.corrections(&[0., 13., 26., 39.]).is_none());
        let fit = FitLine {
            width: 3700.,
            ..fit
        };
        let adjusted = fit.corrections(&[0., 12., 24., 36.]).unwrap();
        assert!(adjusted.iter().all(|v| v.abs() < 1e-8));
        let fit = FitLine {
            text: " 가나다라".into(),
            ..fit
        };
        assert!(fit.corrections(&[5., 16., 27., 38.]).is_none());
    }
    #[test]
    fn scaled_hangul_fit() {
        let fit = FitLine {
            text: "가나다라마바사 아자".into(),
            em: 960.,
            rate: 1.,
            width: 8940.,
        };
        let positions: Vec<_> = (0..9)
            .map(|i| (i as f64 * 940. + if i >= 7 { 460. } else { 0. }) / 75.)
            .collect();
        let shift = fit.corrections(&positions).unwrap();
        for (i, d) in shift.iter().enumerate() {
            let expect = (i as f64 * 950. + if i >= 7 { 384. } else { 0. }) / 75.;
            assert!((positions[i] + d - expect).abs() < 1e-6);
        }
    }
    #[test]
    fn distribute_after_initial_spaces() {
        let x = [
            (100. + 2. * 6. / 4.) / 75.,
            (200. + 3. * 6. / 4.) / 75.,
            (300. + 4. * 6. / 4.) / 75.,
        ];
        let shift = distributed(&x, &[0, 0, 1, 2], 100, 2).unwrap();
        for (i, expected) in [104., 204., 304.].into_iter().enumerate() {
            assert!(((x[i] - shift[i]) * 75. - expected).abs() < 1e-6);
        }
    }
}
// Hanword positions a word in thirds of a 600 dpi dot. Adjust each
// nominal advance by half the difference between adjacent signed
// residues, wrapping the last glyph back to the first. Apply tracking
// to the integer part and carry the remaining half steps separately.
fn word_offsets(widths: &[i64], residues: &[i64], rate: i64) -> Vec<i64> {
    let mut half_steps = 0;
    let mut offsets = vec![0];
    for (i, &w) in widths.iter().enumerate() {
        let delta = residues[(i + 1) % widths.len()] - residues[i];
        let adjusted = w + delta.div_euclid(2);
        let advance = (adjusted * rate + 49) / 100;
        half_steps += advance * 2 + delta.rem_euclid(2);
        offsets.push((half_steps + 1) / 2);
    }
    offsets
}

// Verify the SVG advances before changing any position. This also
// recovers the blanks omitted by the print SVG emitter.
fn latin_offsets(
    key: &str,
    positions: &[f64],
    tag: &str,
    gaps: Option<&Vec<usize>>,
) -> Option<Vec<f64>> {
    if positions.len() < 4
        || !key.chars().all(|c| c.is_ascii_graphic() || c == '–')
        || !key.bytes().any(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let em = coord(tag, " font-size=\"")? * 18.75;
    if !(20.0..=3000.).contains(&em) {
        return None;
    }
    let (widths, residues) = metrics("Malgun Gothic", em, &key.chars().collect::<Vec<_>>())?;
    let raw = positions
        .windows(2)
        .map(|pair| (pair[1] - pair[0]) * 18.75)
        .collect::<Vec<_>>();
    let mut expanded = None;
    let rate = (50..=120).find(|&r| {
        let space = ((em / 2.).round() as i64 * r + 49) / 100;
        let mut gap_width = None;
        let mut count = 0;
        let mut natural = true;
        for (i, (&x, &w)) in raw.iter().zip(&widths).enumerate() {
            let d = x - ((w * r + 49) / 100) as f64;
            if d.abs() < 0.001 {
                continue;
            }
            let n = (d / space as f64).round();
            if !(1.0..=8.0).contains(&n) || (d - n * space as f64).abs() > 0.001 {
                natural = false
            }
            if !natural && gaps.is_none() {
                return false;
            }
            if let Some(g) = gaps {
                if g.get(count) != Some(&(i + 1))
                    || d < space as f64
                    || (d - *gap_width.get_or_insert(d)).abs() > 0.001
                {
                    return false;
                }
                count += 1;
            }
        }
        if !natural {
            if count < 2 || gaps.map(Vec::len) != Some(count) {
                return false;
            }
            expanded = gap_width;
        }
        true
    })?;
    let mut out = vec![];
    let mut shift = 0;
    let mut start = 0;
    for i in 0..widths.len() {
        if i < raw.len() && (raw[i] - ((widths[i] * rate + 49) / 100) as f64).abs() < 0.001 {
            continue;
        }
        let word = word_offsets(&widths[start..=i], &residues[start..=i], rate);
        for j in start..=i {
            let delta = (shift + word[j - start]) as f64 / 18.75;
            out.push(positions[start] - positions[j] + delta);
        }
        shift += word.last()?
            - widths[start..=i]
                .iter()
                .map(|w| (w * rate + 49) / 100)
                .sum::<i64>();
        start = i + 1;
    }
    if let Some(gap) = expanded {
        let gaps = gaps?;
        let step = ((gap - shift as f64 / gaps.len() as f64) * 4. + 1e-6).floor();
        let origin = positions[0] * 18.75;
        for (i, x) in out.iter_mut().enumerate() {
            let j = gaps.partition_point(|&g| g <= i) as f64;
            *x += (origin.round() - origin + (step * j / 4. + 0.5).floor() - gap * j) / 18.75;
        }
    }
    Some(out)
}
// Derive both sets of advances from the font at the corresponding
// rounded ppem. A 14 pt face is 117 dots at 600 dpi and 350 at 1800.
fn metrics(name: &str, em: f64, chars: &[char]) -> Option<(Vec<i64>, Vec<i64>)> {
    let m = rhwp::renderer::font_metrics_data::find_metric(name, false, false)?.metric;
    let mut widths = vec![];
    let mut residues = vec![];
    for &c in chars {
        let unit = m.get_width(c)? as f64 / m.em_size as f64;
        let w = (unit * em.round()).round() as i64;
        widths.push(w);
        residues.push(w - 3 * (unit * (em / 3.).round()).round() as i64);
    }
    Some((widths, residues))
}

fn mixed_advances(parts: &[(&str, &str)], gaps: &[usize], x: &[f64]) -> (Vec<i64>, i64) {
    let mut shift = 0;
    let mut offsets = vec![0; parts.len()];
    let mut i = 0;
    while i < parts.len() {
        let (tag, c) = parts[i];
        // Halfwidth Japanese punctuation falls back to HCR Batang at
        // 485/1000 em. Its advance is rounded before applying tracking.
        if i + 1 < parts.len() && !gaps.contains(&(i + 1)) {
            let size = coord(tag, " font-size=\"").unwrap_or_default();
            let em = (size * 18.75).round() as i64;
            let step = ((x[i + 1] - x[i]) * 18.75).round() as i64;
            if matches!(c, "｢" | "｣" | "･")
                && tag.contains("font-family=\"&apos;바탕&apos;")
                && em > 0
            {
                let rate = ((step * 200 + em / 2) / em).clamp(50, 150);
                if ((em * rate + 100) / 200 - step).abs() <= 1 {
                    offsets[i] = shift;
                    shift += (((em * 485 + 500) / 1000) * rate + 49) / 100 - step;
                    i += 1;
                    continue;
                }
            }
            if c == "‧"
                && tag.contains("font-family=\"&apos;Haansoft Batang&apos;")
                && em > 0
                && (step * 1000 - em * 175).abs() <= 1000
            {
                offsets[i] = shift;
                shift += (em * 444 + 1024) / 2048 - step;
                i += 1;
                continue;
            }
        }
        // The Windows 2022 fallback for Batang's missing small triangle
        // is Segoe UI Symbol (1764/2048 em). Recover tracking from the
        // full-em advance of the preceding layout pass.
        if c == "▴" && tag.contains("font-family=\"&apos;바탕&apos;") {
            offsets[i] = shift;
            if let Some(size) = coord(tag, " font-size=\"") {
                let em = (size * 18.75).round() as i64;
                let width = if i + 1 < x.len() && !gaps.contains(&(i + 1)) {
                    (x[i + 1] - x[i]) * 18.75
                } else {
                    em as f64
                };
                if let Some(rate) = (50..=150).find(|r| {
                    (width - ((em * r + 50) / 100) as f64).abs() < 0.001
                        || (width - ((em * r + 49) / 100) as f64).abs() < 0.001
                }) {
                    let glyph = (em * 1764 + 1024) / 2048;
                    shift += (glyph * rate + 49) / 100 - width.round() as i64;
                }
            }
            i += 1;
            continue;
        }
        let valid = |ch: &str| ch.len() == 1 && ch.as_bytes()[0].is_ascii_graphic();
        let malgun =
            tag.contains("font-family=\"&apos;맑은 고딕&apos;") && !tag.contains("font-weight=");
        let face = if malgun { "맑은 고딕" } else { "바탕" };
        let family = format!("font-family=\"&apos;{face}&apos;");
        if !valid(c) || !tag.contains(&family) {
            offsets[i] = shift;
            i += 1;
            continue;
        }
        let size = attr(tag, " font-size=\"");
        let mut end = i + 1;
        while end < parts.len()
            && valid(parts[end].1)
            && !gaps.contains(&end)
            && attr(parts[end].0, " font-size=\"") == size
            && parts[end].0.contains(&family)
        {
            end += 1
        }
        let run = || {
            if end - i < 2 {
                return None;
            }
            let em = coord(tag, " font-size=\"")? * 18.75;
            let chars = parts[i..end]
                .iter()
                .map(|v| v.1.as_bytes()[0] as char)
                .collect::<Vec<_>>();
            let (widths, residues) =
                metrics(if malgun { "Malgun Gothic" } else { "Batang" }, em, &chars)?;
            let rate = (50..=120).find(|&r| {
                x[i..end].windows(2).zip(&widths).all(|(xy, &w)| {
                    ((xy[1] - xy[0]) * 18.75 - ((w * r + 49) / 100) as f64).abs() < 0.001
                })
            })?;
            let positions = word_offsets(&widths, &residues, rate);
            Some((positions, widths, rate))
        };
        if let Some((positions, widths, rate)) = run() {
            let mut original = 0;
            for (j, &w) in widths.iter().enumerate() {
                offsets[i + j] = shift + positions[j] - original;
                original += (w * rate + 49) / 100;
            }
            shift += positions[widths.len()] - original;
        } else {
            offsets[i..end].fill(shift);
        }
        i = end;
    }
    (offsets, shift)
}

#[test]
fn printer_word_advances() {
    let (w, d) = metrics(
        "Malgun Gothic",
        300.,
        &"Copyright".chars().collect::<Vec<_>>(),
    )
    .unwrap();
    let run = word_offsets(&w, &d, 77);
    assert_eq!(&run[..9], &[0, 147, 286, 425, 539, 620, 678, 818, 952]);
    let (w, d) = metrics("Batang", 350., &['E', 'a', 'w']).unwrap();
    assert_eq!(w, [235, 190, 283]);
    assert_eq!(d, [-2, 1, -2]);
}

#[test]
fn picture_pair_baseline() {
    let mut hints = Hints::default();
    hints.picture_pairs.push(([100., 30., 90., 50.], 6.));
    let picture = r#"<image x="50" y="80" width="100" height="30"/>"#;
    let rest = r#"<image x="150" y="20" width="90" height="50"/>"#;
    assert_eq!(hints.inline_pair(picture, rest, 1., 1.), Some((44., 37.)));
    assert_eq!(hints.inline_pair(picture, "", 1., 1.), None);
}

#[test]
fn mixed_symbol_widths() {
    let tag = r#"<text font-family="&apos;바탕&apos;" font-size="18.666666666666668">"#;
    let parts = [(tag, "｢"), (tag, "말"), (tag, "｣"), (tag, "가")];
    let (shifts, total) =
        mixed_advances(&parts, &[], &[0., 175. / 18.75, 525. / 18.75, 700. / 18.75]);
    assert_eq!(shifts, [0, -5, -5, -10]);
    assert_eq!(total, -10);
}
