use super::*;
use resvg::{tiny_skia, usvg};
use std::{
    fs,
    path::Path,
    sync::{Arc, OnceLock},
};

pub fn font_db() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        let mut dirs = vec![
            "/system/data/fonts".to_string(),
            "/boot/home/config/non-packaged/data/fonts".to_string(),
            "/boot/home/config/data/fonts".to_string(),
        ];
        if let Ok(path) = std::env::var("HWP_FONTS") {
            dirs.splice(
                0..0,
                std::env::split_paths(&path).map(|p| p.to_string_lossy().into_owned()),
            );
        }
        for d in dirs {
            for sub in ["", "otfonts", "ttfonts"] {
                for file in fs::read_dir(Path::new(&d).join(sub))
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let p = file.path();
                    if matches!(
                        p.extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_lowercase()
                            .as_str(),
                        "ttf" | "otf" | "ttc"
                    ) {
                        if let Ok(data) = fs::read(p) {
                            db.load_font_data(data);
                        }
                    }
                }
            }
        }
        let family = db
            .faces()
            .find(|f| f.post_script_name.contains("CJKkr"))
            .or_else(|| db.faces().next())
            .map(|f| f.families[0].0.clone())
            .unwrap_or_default();
        let serif = db
            .faces()
            .find(|f| {
                f.post_script_name == "NanumMyeongjo"
                    || f.post_script_name.starts_with("NanumMyeongjo-")
            })
            .map(|f| f.families[0].0.clone())
            .unwrap_or_else(|| family.clone());
        db.set_serif_family(&serif);
        db.set_monospace_family("Noto Mono");
        db.set_sans_serif_family(&family);
        Arc::new(db)
    })
    .clone()
}

// The sheet is expressed in whole PostScript points, while the background
// has the unrounded HWP paper dimensions. Convert absolute text origins to
// printer dots before mapping them into the cropped page. Do not rescale
// strokes or images, or snap local coordinates in transformed subtrees.
fn has_fill(svg: &str) -> bool {
    svg.split("<rect ")
        .skip(1)
        .filter(|v| {
            v.split('>')
                .next()
                .is_some_and(|tag| tag.contains(" fill=\"#"))
        })
        .nth(1)
        .is_some()
}
#[cfg(test)]
fn printer_grid(svg: String, reduced: bool) -> String {
    grid(svg, reduced, &Default::default())
}
// Cell border coordinates are already in cropped paper space. Snap both
// endpoints before extending horizontal rules to cover vertical joins.
fn border(tag: &str, dx: f64, dy: f64) -> Option<String> {
    if !tag.starts_with("<line x1=")
        || tag.contains(" transform=")
        || tag.contains("stroke-dasharray")
    {
        return None;
    }
    let n = |key| {
        tag.split_once(key)?
            .1
            .split_once('"')?
            .0
            .parse::<f64>()
            .ok()
    };
    let mut x1 = n(" x1=\"")?;
    let mut x2 = n(" x2=\"")?;
    let y1 = n(" y1=\"")?;
    let y2 = n(" y2=\"")?;
    let width = n(" stroke-width=\"")?;
    if (x1 != x2 && y1 != y2) || width <= 0. || width > 4.8 {
        return None;
    }
    let snap = |v: f64, d: f64| (v / d + 1e-6).floor() * d;
    x1 = snap(x1, dx);
    x2 = snap(x2, dx);
    if y1 == y2 && x2 > x1 {
        let half = width / 0.32;
        x1 -= (half + 1e-6).floor() * dx;
        x2 += (half - 1e-6).ceil() * dx;
    }
    let rest = tag.split_once(" y2=\"")?.1.split_once('"')?.1;
    Some(format!(
        r#"<line x1="{x1}" y1="{}" x2="{x2}" y2="{}"{rest}"#,
        snap(y1, dy),
        snap(y2, dy)
    ))
}

// Hanword strokes the outside of a closed table once more after the
// individual cell rules. Isolated lines and incomplete frames stay single.
fn frame_edges(svg: &str) -> std::collections::HashSet<usize> {
    let mut borders = std::collections::HashSet::new();
    let mut iter = svg.match_indices("<line x1=").peekable();
    while let Some((start, _)) = iter.next() {
        let mut at = start;
        let mut lines = Vec::new();
        loop {
            let Some((line, after)) = svg[at..].split_once('>') else {
                break;
            };
            let number = |k: &str| line.split_once(k)?.1.split_once('"')?.0.parse::<f64>().ok();
            if let (Some(x), Some(y), Some(u), Some(v)) = (
                number("x1=\""),
                number("y1=\""),
                number("x2=\""),
                number("y2=\""),
            ) {
                lines.push((svg.len() - at, x, y, u, v));
            }
            let next = svg.len() - after.trim_start().len();
            if !iter.peek().is_some_and(|(i, _)| *i == next) {
                break;
            }
            at = iter.next().unwrap().0;
        }
        if lines.len() < 4 {
            continue;
        }
        let l = lines.iter().map(|v| v.1).fold(f64::INFINITY, f64::min);
        let t = lines.iter().map(|v| v.2).fold(f64::INFINITY, f64::min);
        let r = lines.iter().map(|v| v.3).fold(f64::NEG_INFINITY, f64::max);
        let b = lines.iter().map(|v| v.4).fold(f64::NEG_INFINITY, f64::max);
        let mut outline = Vec::new();
        for (i, x, y, u, v) in lines {
            if x == l && u == r && y == v && (y == t || y == b)
                || y == t && v == b && x == u && (x == l || x == r)
            {
                outline.push(i)
            }
        }
        if outline.len() == 4 && l < r && t < b {
            borders.extend(outline);
        }
    }
    borders
}
fn grid(svg: String, reduced: bool, hints: &print_text::Hints) -> String {
    device_grid(svg, reduced, hints, None)
}
fn device_grid(
    svg: String,
    mut reduced: bool,
    hints: &print_text::Hints,
    pair: Option<usize>,
) -> String {
    let svg = print_text::folio_first(hints.prepare(svg));
    fn number(tag: &str, key: &str) -> Option<f64> {
        tag.split_once(key)?.1.split_once('"')?.0.parse().ok()
    }
    let Some(root) = svg.split('>').next() else {
        return svg;
    };
    let Some((_, paper)) = svg.split_once(r#"<rect x="0" y="0" width=""#) else {
        return svg;
    };
    let paper = &paper[..paper.find('>').unwrap_or(paper.len())];
    let step = |key: &str, actual: Option<f64>| {
        let size = number(root, key)?;
        let extent = actual?;
        (extent >= size && extent - size < 1.34 && size > 1.)
            .then_some(size / (extent * 6.25).round())
    };
    let Some(dx) = step(
        " width=\"",
        paper.split_once('"').and_then(|x| x.0.parse().ok()),
    ) else {
        return svg;
    };
    let Some(dy) = step(" height=\"", number(paper, " height=\"")) else {
        return svg;
    };
    // In a printer-scaled body, margins and offsets from the body origin
    // are rounded independently. Leave arbitrary nested transforms alone.
    let origin = svg
        .split_once("<clipPath id=\"body-clip-")
        .and_then(|(_, t)| {
            let rect = t.split_once("<rect ")?.1.split_once('>')?.0;
            Some((number(rect, "x=\"")?, number(rect, " y=\"")?))
        });
    // The body origin is rounded on the 600 dpi grid. The ink
    // displacement from that margin retains its sub-dot precision.
    let margin_shift = origin
        .map(|(left, _)| {
            let dots = left * 6.25;
            (dots.round() * 3. + 1. - (dots * 3.).round()) / 18.75
        })
        .unwrap_or_default();
    let mut sheet = None;
    let mut result = String::with_capacity(svg.len());
    let mut rest = svg.as_str();
    let mut surface = false;
    let mut groups = Vec::new();
    let mut depth = 0;
    let mut cells = 0usize;
    let has_cells = svg.contains("id=\"cell-clip-");
    let borders = frame_edges(&svg);
    let mut tracking = print_text::Tracking::default();
    let mut bullet = print_text::Bullet::default();
    while let Some(start) = rest.find('<') {
        result.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find('>') else { break };
        let mut tag = &rest[..=end];
        rest = &rest[end + 1..];
        if (tag.starts_with("<g ") || tag == "<g>") && !tag.ends_with("/>") {
            let local = tag.contains(" transform=");
            if local && depth == 0 {
                sheet = tag.split_once("transform=\"matrix(").and_then(|(_, s)| {
                    let m = s
                        .split_once(')')?
                        .0
                        .split_whitespace()
                        .map(str::parse::<f64>)
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .ok()?;
                    if m.len() != 6
                        || [m[1], m[2], m[4], m[5]] != [0.; 4]
                        || (m[0] - dx * 6.25).abs() > 1e-8
                        || (m[3] - dy * 6.25).abs() > 1e-8
                    {
                        return None;
                    }
                    origin
                });
            }
            let cell = tag.contains("url(#cell-clip-");
            cells += cell as usize;
            if cell {
                bullet = Default::default();
            }
            groups.push((local, cell));
            depth += local as usize;
        } else if tag == "</g>" {
            if let Some((local, cell)) = groups.pop() {
                cells -= cell as usize;
                depth -= local as usize;
            }
        }
        // Hancom PDF 1.3 switches from six decimal places to three
        // after a solid fill. The white sheet itself is not a shape.
        if tag.starts_with("<rect ") && tag.contains(" fill=\"#") {
            if surface && (pair.is_some() || cells == 0 || !hints.preserves_precision(tag)) {
                reduced = true;
            }
            surface = true;
        }
        if depth == 0
            && cells == 0
            && tag.starts_with("<circle ")
            && rest.trim_start().starts_with("<text ")
        {
            if let Some((proxy, after)) = rest.trim_start().split_once('>') {
                if after.starts_with("·</text>") && proxy.contains("fill-opacity=\"0\"") {
                    let offset = tracking.offset();
                    if let Some(cx) = number(tag, " cx=\"").filter(|_| offset != 0.) {
                        let (head, tail) = tag.split_once(" cx=\"").unwrap();
                        result.push_str(&format!("{head} cx=\"{}", cx + offset));
                        result.push_str(&tail[tail.find('"').unwrap()..]);
                        continue;
                    }
                }
            }
        }
        if depth == 0 && cells == 0 && tag.starts_with("<line ") && has_cells {
            if let Some(line) = border(tag, dx, dy) {
                if borders.contains(&(rest.len() + tag.len())) {
                    result.push_str(&line);
                }
                result.push_str(&line);
                continue;
            }
        }
        // Hanword's device bitmap edges are inclusive. Convert the upper
        // left of an already quantized interior image from the one-based
        // raster frame while preserving crop windows and transformed art.
        // Quantize the full bitmap before clipping a horizontally cropped
        // JPEG. The viewport itself remains at the original cell boundary.
        if depth == 0 && tag.starts_with("<svg x=") && rest.starts_with("<image width=") {
            let viewport = || -> Option<String> {
                let img = rest.split_once('>')?.0;
                if !img.contains("data:image/jpeg;") {
                    return None;
                }
                let width = number(img, " width=\"")?;
                let height = number(img, " height=\"")?;
                let (head, tail) = tag.split_once(" viewBox=\"")?;
                let (view, tail) = tail.split_once('"')?;
                let v = view
                    .split_whitespace()
                    .map(str::parse::<f64>)
                    .collect::<std::result::Result<Vec<_>, _>>()
                    .ok()?;
                if v.len() != 4
                    || v[1] != 0.
                    || v[3] != height
                    || v[0] < 0.
                    || v[2] <= 0.
                    || v[2] >= width
                {
                    return None;
                }
                let (w, h) = (number(tag, " width=\"")?, number(tag, " height=\"")?);
                let full = (w * width / v[2] / dx).floor() * dx;
                if full <= 0. || h <= dy {
                    return None;
                }
                let left = ((w * v[0] / v[2] / dx).floor() + 1.) * dx;
                Some(format!(
                    "{head} viewBox=\"{} {} {} {height}\"{tail}",
                    left * width / full,
                    dy * height / h,
                    w * width / full
                ))
            };
            if let Some(view) = viewport() {
                result.push_str(&view);
                continue;
            }
        }
        if depth == 0 && tag.starts_with("<image ") && !tag.contains(" transform=") {
            if let Some((x, y)) = number(tag, " x=\"").zip(number(tag, " y=\"")) {
                let on_grid =
                    |v: f64, step: f64| v > step && (v / step - (v / step).round()).abs() < 0.001;
                let pair = hints.inline_pair(tag, rest, dx, dy);
                if pair.is_some() || on_grid(x, dx) && on_grid(y, dy) {
                    let (x, y) = pair.unwrap_or((x, y));
                    for (k, value) in [(" x=\"", x - dx), (" y=\"", y - dy)] {
                        if let Some((head, tail)) = tag.split_once(k) {
                            result.push_str(head);
                            result.push_str(k);
                            result.push_str(&format!("{value:.7}"));
                            tag = &tail[tail.find('"').unwrap()..];
                        }
                    }
                }
            }
        }
        let shift = if cells == 0
            && tag.starts_with("<text ")
            && (depth == 0 || depth == 1 && sheet.is_some())
        {
            tracking.next(tag, rest, hints, pair) + if depth == 0 { margin_shift } else { 0. }
        } else if cells > 0 && depth == 0 && tag.starts_with("<text ") {
            bullet.next(tag, rest, hints)
        } else {
            0.
        };
        if depth == 1 && tag.starts_with("<text ") && !tag.contains(" transform=") {
            if let Some((left, top)) = sheet.filter(|_| hft::uses_contour(tag) || reduced) {
                for (key, base) in [(" x=\"", left), (" y=\"", top), (" font-size=\"", 0.)] {
                    if let (Some(value), Some((prefix, tail))) =
                        (number(tag, key), tag.split_once(key))
                    {
                        let adjust = if key == " x=\"" { shift } else { 0. };
                        let mut dots =
                            (base * 6.25).round() + ((value + adjust - base) * 6.25 + 1e-7).round();
                        if reduced {
                            if key == " x=\"" {
                                dots = ((value + adjust) * 6.25 + 1e-7).floor();
                            }
                            let step = if key == " x=\"" { dx } else { dy };
                            dots *= 0.16 / step;
                        }
                        result.push_str(prefix);
                        result.push_str(key);
                        result.push_str(&format!("{:.6}", dots / 6.25));
                        tag = &tail[tail.find('"').unwrap()..];
                    }
                }
            }
        }
        if depth == 0 && reduced && tag.starts_with("<text ") && tag.contains(" transform=") {
            if let Some(changed) = print_text::scaled(tag, 0.16, shift) {
                result.push_str(&changed);
                continue;
            }
        }
        if depth == 0 && tag.starts_with("<text ") && !tag.contains(" transform=") {
            // A single glyph already has its own position. TextLength
            // includes tracking and must not distort the outline a second time.
            let glyph = rest
                .split_once("</text>")
                .is_some_and(|(s, _)| s.chars().count() == 1);
            let mut anchor = None;
            for (key, unit) in [(" x=\"", dx), (" y=\"", dy), (" font-size=\"", dy)] {
                if let Some(value) = number(tag, key) {
                    if let Some((prefix, tail)) = tag.split_once(key) {
                        result.push_str(prefix);
                        result.push_str(key);
                        let dots = if key.starts_with(" font") {
                            (value * 6.25).round().max(1.)
                        } else if let Some((_, top)) =
                            origin.filter(|&(_, top)| key == " y=\"" && value >= top)
                        {
                            // Round the top margin and baseline displacement separately
                            // on the 600 dpi device. Glyph advances use a different grid.
                            (top * 6.25 + 1e-7).round() + ((value - top) * 6.25 + 1e-7).round()
                        } else {
                            ((value + if key == " x=\"" { shift } else { 0. }) * 6.25 + 1e-7)
                                .floor()
                        };
                        let precision = if reduced { 1000.0 } else { 1_000_000.0 };
                        let unit = (unit * 0.75 * precision).round() / precision / 0.75;
                        // The two-up driver scales logical coordinates before snapping
                        // them to 600 dpi. Undo the outer SVG transform here.
                        let (dots, unit) = if let Some(side) = pair {
                            let tail_sheet = side == 2;
                            let scale = 0.67;
                            let px = if reduced || tail_sheet {
                                0.12
                            } else if key == " x=\"" {
                                0.120004
                            } else {
                                0.119804
                            };
                            let d = match key {
                                " x=\"" => {
                                    let x = value + shift;
                                    // The outer group already includes the full-precision
                                    // right-sheet translation, even after a precision change.
                                    let origin = if side == 1 {
                                        3300. * (0.120004 - px)
                                    } else {
                                        0.
                                    };
                                    (((x * 6.25 * scale - 1e-7).ceil() * px - origin) / 0.75 - 0.16)
                                        / scale
                                }
                                " y=\"" => {
                                    ((value * 6.25 * scale + 0.45).round() * px / 0.75) / scale
                                }
                                _ => (value * 6.25 * scale).round().max(1.) * px / 0.75 / scale,
                            };
                            (d, 1.)
                        } else {
                            (dots, unit)
                        };
                        if key == " x=\"" {
                            anchor = Some(dots * unit)
                        }
                        result.push_str(&format!("{:.6}", dots * unit));
                        tag = &tail[tail.find('"').unwrap()..];
                    }
                }
            }
            if glyph {
                if let Some((head, tail)) = tag.split_once(" textLength=\"") {
                    if let Some((_, after)) =
                        tail.split_once("\" lengthAdjust=\"spacingAndGlyphs\"")
                    {
                        result.push_str(head);
                        tag = after;
                    }
                }
                if let Some(x) =
                    anchor.filter(|_| !reduced && tag.ends_with('>') && !tag.ends_with("/>"))
                {
                    let ratio = (dx * 750000.).round() / (dy * 750000.).round();
                    result.push_str(&tag[..tag.len() - 1]);
                    result.push_str(&format!(
                        " transform=\"matrix({ratio:.8} 0 0 1 {:.7} 0)\">",
                        x * (1. - ratio)
                    ));
                    continue;
                }
            }
        }
        result.push_str(tag);
    }
    result.push_str(rest);
    result
}

// Match the first requested family, including localized and PostScript names,
// before consulting rHWP's fallback list. Resolve both render paths alike.

fn key(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}
fn families(
    db: &usvg::fontdb::Database,
    fallback: bool,
) -> std::collections::HashMap<String, &str> {
    let mut names = std::collections::HashMap::new();
    for f in db.faces() {
        let Some((family, _)) = f.families.first() else {
            continue;
        };
        if family.contains(['"', '\'', '<', '>', '&', ',', '\\']) {
            continue;
        }
        for n in f
            .families
            .iter()
            .map(|p| p.0.as_str())
            .chain([f.post_script_name.as_str()])
        {
            names.entry(key(n)).or_insert(family.as_str());
        }
    }
    for (ko, en) in [
        ("바탕", "Batang"),
        ("바탕체", "BatangChe"),
        ("돋움", "Dotum"),
        ("돋움체", "DotumChe"),
        ("맑은 고딕", "Malgun Gothic"),
        ("굴림", "Gulim"),
        ("굴림체", "GulimChe"),
        ("함초롬바탕", "HCR Batang"),
        ("함초롬돋움", "HCR Dotum"),
        ("한컴바탕", "Haansoft Batang"),
        ("휴먼명조", "HYMyeongJo-Extra"),
    ] {
        if let Some(&family) = names.get(&key(en)) {
            names.entry(key(ko)).or_insert(family);
        }
    }
    // Only resolve an alias when an actual face exists. Never overwrite a
    // directly matched family (some packages ship localized faces separately).
    for (ko, en) in include_str!("Hanword2022Fonts.tsv")
        .lines()
        .filter_map(|row| row.split_once('\t'))
    {
        if let Some(&family) = names.get(&key(en)).or_else(|| names.get(&key(ko))) {
            names.entry(key(ko)).or_insert(family);
            names.entry(key(en)).or_insert(family);
        }
    }
    if !fallback {
        return names;
    }
    // Do not let installing HCR change the substitution for an unrelated
    // missing face. Batang and HCR Batang have different outlines/metrics.
    for name in [
        "바탕",
        "바탕체",
        "Batang",
        "BatangChe",
        "휴먼명조",
        "한양신명조",
    ] {
        if let Some(&fallback) = names.get(&key("NanumMyeongjo")) {
            names.entry(key(name)).or_insert(fallback);
        }
    }
    for name in [
        "맑은 고딕",
        "Malgun Gothic",
        "굴림",
        "Gulim",
        "굴림체",
        "GulimChe",
        "HY헤드라인M",
    ] {
        if let Some(&fallback) = names.get(&key("Noto Sans CJK KR")) {
            names.entry(key(name)).or_insert(fallback);
        }
    }
    names
}

// Resolve explicit document substitutions ahead of generic fallback. A TTF
// substitute is a rendering choice, never a change to the stored HFT face.
fn document_families<'a>(
    core: &Core,
    db: &'a usvg::fontdb::Database,
) -> std::collections::HashMap<String, &'a str> {
    let installed = families(db, false);
    let mut result = families(db, true);
    for face in hft::installed().values().filter(|f| f.outline_only()) {
        let k = key(&face.family);
        if !installed.contains_key(&k) {
            if let Some(&matched) = face
                .substitutes()
                .iter()
                .find_map(|candidate| installed.get(&key(candidate)))
            {
                result.insert(k, matched);
            }
        }
    }
    for face in core.document().doc_info.font_faces.iter().flatten() {
        let k = key(&face.name);
        if k.is_empty() || installed.contains_key(&k) {
            continue;
        }
        let candidates = [
            face.subst_font
                .as_ref()
                .filter(|sf| sf.font_type != 2)
                .map(|sf| sf.face.as_str()),
            face.alt_name
                .as_deref()
                .filter(|_| face.subst_font.is_none()),
            face.default_name.as_deref(),
        ];
        if let Some(&family) = candidates
            .into_iter()
            .flatten()
            .find_map(|name| installed.get(&key(name)))
        {
            result.insert(k, family);
        }
    }
    result
}
pub fn font_report(core: &Core) -> String {
    let db = font_db();
    let installed = families(&db, false);

    let mut private = usvg::fontdb::Database::new();
    for data in embedded(core) {
        private.load_font_data(data);
    }
    let included = families(&private, false);
    let available = document_families(core, &db);
    let inside = document_families(core, &private);
    let mut entries = std::collections::BTreeSet::new();
    for face in core.document().doc_info.font_faces.iter().flatten() {
        let k = key(&face.name);
        let state = if let Some(hft) = hft::installed().get(&face.name) {
            if !hft.contours.is_empty() {
                "HFT 한글 윤곽선 · 2,350자 · 확장 음절 함초롬".to_owned()
            } else if let Some(status)=live::status(&face.name) {
                status
            } else if hft.outline_only() {
                format!(
                    "HFT 윤곽선 대체 · {}",
                    available.get(&k).copied().unwrap_or("자동")
                )
            } else {
                "설치됨 · HFT 비트맵".to_string()
            }
        } else if face.is_embedded && included.contains_key(&k) {
            "문서에 포함".to_string()
        } else if let Some(name) = installed.get(&k) {
            format!("설치됨 · {name}")
        } else if let Some(name) = inside.get(&k) {
            format!("문서 내 대체 · {name}")
        } else if let Some(name) = available.get(&k) {
            format!("대체 · {name}")
        } else {
            "없음 · 자동 대체".to_string()
        };
        let declared = if face.alt_type == 2 { " [HFT]" } else { "" };
        let subst = face
            .subst_font
            .as_ref()
            .map(|f| {
                format!(
                    " · 문서 지정 {}{}",
                    f.face,
                    if f.font_type == 2 { " [HFT]" } else { "" }
                )
            })
            .unwrap_or_default();
        entries.insert(format!("{}{declared}   —   {state}{subst}", face.name));
    }
    entries.into_iter().collect::<Vec<_>>().join("\n")
}

fn resolve_families(core: &Core, svg: &str, db: &usvg::fontdb::Database) -> String {
    let painted = hft::paint(svg);
    let svg = painted.as_ref();
    let names = document_families(core, db);
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    const ATTR: &str = " font-family=\"";
    while let Some((head, tail)) = rest.split_once(ATTR) {
        out.push_str(head);
        out.push_str(ATTR);
        let Some((chain, after)) = tail.split_once('"') else {
            out += tail;
            return out;
        };
        let first = chain
            .split(',')
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches("&apos;")
            .trim_end_matches("&apos;")
            .trim_matches('\'');
        if matches!(first, "바탕" | "Haansoft Batang")
            && after
                .split_once('>')
                .is_some_and(|(_, v)| v.starts_with("▴</text>") || v.starts_with("‧</text>"))
        {
            out += "&apos;Segoe UI Symbol&apos;,";
        }
        if let Some(name) = names.get(&key(first)) {
            if *name != first {
                out += "&apos;";
                out += name;
                out += "&apos;,";
            }
        }
        out += chain;
        out.push('"');
        rest = after;
    }
    out += rest;
    out
}
fn embedded(core: &Core) -> Vec<Vec<u8>> {
    let ids: std::collections::BTreeSet<_> = core
        .document()
        .doc_info
        .font_faces
        .iter()
        .flatten()
        .flat_map(|f| {
            [
                f.resolved_bin_data_id.filter(|_| f.is_embedded),
                f.subst_font
                    .as_ref()
                    .filter(|sf| sf.is_embedded)
                    .and_then(|sf| sf.resolved_bin_data_id),
            ]
            .into_iter()
            .flatten()
        })
        .collect();
    let mut budget = 64 * 1024 * 1024;
    let mut faces = vec![];
    for entry in &core.document().bin_data_content {
        if ids.contains(&entry.id) && budget > 0 {
            if let Some(bytes) = entry.data.load_limited(budget.min(32 * 1024 * 1024)) {
                budget -= bytes.len();
                faces.push(bytes.to_vec());
            }
        }
    }
    faces
}

// rHWP PDF accepts filesystem paths. Keep eligible embedded faces private
// for this export only. Neither file paths nor file names come from the input.
struct PdfFaces(std::path::PathBuf);
impl Drop for PdfFaces {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl PdfFaces {
    fn prepare(core: &Core, db: &mut Arc<usvg::fontdb::Database>) -> Result<Option<Self>> {
        use std::os::unix::fs::DirBuilderExt;
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let mut temp: Option<Self> = None;
        for (index, bytes) in embedded(core).into_iter().enumerate() {
            let count = ttf_parser::fonts_in_collection(&bytes).unwrap_or(1);
            if count == 0
                || count > 64
                || !(0..count).all(|i| {
                    ttf_parser::Face::parse(&bytes, i).is_ok_and(|f| {
                        f.permissions() != Some(ttf_parser::Permissions::Restricted)
                            && f.is_subsetting_allowed()
                            && f.is_outline_embedding_allowed()
                    })
                })
            {
                continue;
            }
            if temp.is_none() {
                let dir = std::env::temp_dir().join(format!(
                    "renku-fonts-{}-{}-{}",
                    std::process::id(),
                    chrono::Utc::now().timestamp_micros(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                fs::DirBuilder::new().mode(0o700).create(&dir)?;
                temp = Some(Self(dir));
            }
            let ext = if count > 1 {
                "ttc"
            } else if bytes.starts_with(b"OTTO") {
                "otf"
            } else {
                "ttf"
            };
            fs::write(
                temp.as_ref().unwrap().0.join(format!("face-{index}.{ext}")),
                &bytes,
            )?;
            Arc::make_mut(db).load_font_data(bytes);
        }
        Ok(temp)
    }
}

// A preview request reloads the core. Retain only the fill flags for the
// latest input per rendering thread, never the input bytes or page images.
thread_local! {
    static FILLS:std::cell::RefCell<(u64,std::collections::BTreeMap<u32,bool>)>=Default::default();
}
pub fn render_cached(core: &Core, page: u32, scale: u32, source: &[u8]) -> Result<(Vec<u8>, Run)> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut h);
    FILLS.with(|cache| {
        let mut state = cache.borrow_mut();
        if state.0 != h.finish() {
            state.0 = h.finish();
            state.1.clear();
        }
        preview(core, page, scale, &mut state.1)
    })
}
pub fn render(core: &Core, page: u32, scale: u32) -> Result<(Vec<u8>, Run)> {
    preview(core, page, scale, &mut Default::default())
}
fn preview(
    core: &Core,
    page: u32,
    scale: u32,
    fills: &mut std::collections::BTreeMap<u32, bool>,
) -> Result<(Vec<u8>, Run)> {
    let profile = rhwp::paint::RenderProfile::Print;
    let svg = core.render_page_svg_layer_with_profile_native(page, profile)?;
    live::prepare(&svg,false);
    let mut reduced = false;
    for prior in (0..page).rev() {
        if let Some(&flag) = fills.get(&prior) {
            reduced = flag;
            break;
        }
        if has_fill(&core.render_page_svg_layer_with_profile_native(prior, profile)?) {
            reduced = true;
            break;
        }
    }
    fills.insert(page, reduced || has_fill(&svg));
    let mut opt = usvg::Options::default();
    opt.fontdb = font_db();
    for bytes in embedded(core) {
        Arc::make_mut(&mut opt.fontdb).load_font_data(bytes);
    }
    let svg = rhwp::renderer::pdf::apply_pdf_font_options(
        &resolve_families(
            core,
            &grid(svg, reduced, &print_text::Hints::new(core)),
            &opt.fontdb,
        ),
        &print_options(),
    );
    // Only decode embedded picture data. Never follow document-supplied paths.
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    // Pixel snapping can discard an entire subpixel table rule when its
    // center falls between pixels. Preserve stroke coverage at display DPI.
    let svg = svg.replace(
        r#"shape-rendering="crispEdges""#,
        r#"shape-rendering="geometricPrecision""#,
    );
    let tree = usvg::Tree::from_str(&svg, &opt)?;
    let scale = scale.clamp(50, 400) as f32 / 100.;
    let w = (tree.size().width() * scale).ceil() as u32;
    let h = (tree.size().height() * scale).ceil() as u32;
    if w as u64 * h as u64 > 32_000_000 {
        return Err("지면 크기 한도 초과".into());
    }
    let mut pix = tiny_skia::Pixmap::new(w, h).ok_or("지면 크기 오류")?;
    pix.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pix.as_mut(),
    );
    for pixel in pix.data_mut().chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok((
        pix.take(),
        Run {
            offset: w,
            size: h as i32,
            face: core.page_count(),
        },
    ))
}

// Translate a print-layer point to an editable BTextView byte index, or to
// the matching cell in the section's object list.
pub fn hit(core: &Core, s: usize, page: u32, x: u32, y: u32) -> Result<Run> {
    let mut object = None;
    objects::bounds(core, s, page, |m| {
        if matches!(m.kind, 60 | 61)
            && x >= m.para
            && x - m.para <= m.cell
            && y >= m.index
            && y - m.index <= m.a
        {
            object = Some(Run {
                offset: 0,
                size: -(m.b as i32),
                face: 0,
            });
        }
    })?;
    if let Some(found) = object {
        return Ok(found);
    }
    let pos: serde_json::Value =
        serde_json::from_str(&core.hit_test_native(page, x as f64 / 100., y as f64 / 100.)?)?;
    let number = |name: &str| {
        pos[name]
            .as_u64()
            .map(|v| v as usize)
            .ok_or("본문 위치를 찾을 수 없습니다.")
    };
    let section = number("sectionIndex")?;
    if section != s {
        return Err(format!("{}구역으로 이동하세요.", section + 1).into());
    }
    let mut result = Run {
        offset: 0,
        size: 0,
        face: 0,
    };
    if let Some(ctrl) = pos["controlIndex"].as_u64() {
        let parent = number("parentParaIndex")?;
        let cell = number("cellIndex")?;
        let mut idx = 3;
        objects::list(core, s, |a, _| {
            if a.kind == 4
                && a.para as usize == parent
                && a.index as u64 == ctrl
                && a.cell as usize == cell
            {
                result.size = idx;
            }
            idx += 1;
        })?;
        result.offset = surface::byte(
            paragraphs(core, s, Some((parent, ctrl as usize, cell)))?,
            number("cellParaIndex")?,
            number("charOffset")?,
        )?;
        if result.size == 0 {
            return Err("해당 위치는 본문 셀이 아닙니다.".into());
        }
    } else {
        let paragraphs = &core.document().sections[s].paragraphs;
        let i = number("paragraphIndex")?;
        let p = paragraphs.get(i).ok_or("문단 위치 오류")?;
        let prefix: usize = paragraphs[..i].iter().map(|p| p.text.len() + 1).sum();
        result.offset = (prefix
            + p.text
                .char_indices()
                .nth(number("charOffset")?)
                .map(|(j, _)| j)
                .unwrap_or(p.text.len())) as u32;
    }
    Ok(result)
}

fn print_options() -> rhwp::renderer::pdf::PdfExportOptions {
    let mut options = rhwp::renderer::pdf::PdfExportOptions::default();
    let family = "Noto Sans CJK KR".to_string();
    options.fallback_sans = family.clone();
    options.fallback_serif = font_db()
        .family_name(&usvg::fontdb::Family::Serif)
        .to_owned();
    options.fallback_mono = "Noto Mono".into();
    options.font_paths = vec![
        "/system/data/fonts/otfonts".into(),
        "/system/data/fonts/ttfonts".into(),
        "/boot/home/config/non-packaged/data/fonts".into(),
        "/boot/home/config/data/fonts".into(),
    ];
    if let Some(path) = std::env::var_os("HWP_FONTS") {
        for dir in std::env::split_paths(&path)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if dir.is_dir() {
                options.font_paths.insert(0, dir);
            }
        }
    }
    options
}
// When building with an unmodified upstream crate (host tests), keep
// heading destinations. The release wrapper supplies the inherent method
// with a page filter so heading documents also use the native font resolver.
#[allow(dead_code)]
trait StockPdf {
    fn renku_pdf_pages(
        &self,
        pages: &[u32],
        profile: rhwp::paint::RenderProfile,
        options: &rhwp::renderer::pdf::PdfExportOptions,
        map: impl FnMut(String) -> String,
    ) -> Result<rhwp::renderer::pdf::SvgPdfExport>;
}
impl StockPdf for Core {
    fn renku_pdf_pages(
        &self,
        pages: &[u32],
        profile: rhwp::paint::RenderProfile,
        options: &rhwp::renderer::pdf::PdfExportOptions,
        _map: impl FnMut(String) -> String,
    ) -> Result<rhwp::renderer::pdf::SvgPdfExport> {
        Ok(self.render_pages_pdf_native_with_report(pages, profile, options)?)
    }
}
pub fn pdf(core: &Core) -> Result<Vec<u8>> {
    let hints = print_text::Hints::new(core);
    let mut options = print_options();
    let mut db = font_db();
    let temp = PdfFaces::prepare(core, &mut db)?;
    if let Some(dir) = &temp {
        options.font_paths.insert(0, dir.0.clone());
    }
    let pages = (0..core.page_count()).collect::<Vec<_>>();
    // Retain the engine's outline writer for documents with PDF outlines.
    let nav: serde_json::Value = serde_json::from_str(&core.get_outline_navigation_native()?)?;
    if nav["outline"].as_array().is_some_and(|v| v.is_empty()) && !pages.is_empty() {
        let mut svg = vec![];
        let mut links = vec![];
        let mut destinations = vec![];
        let profile = rhwp::paint::RenderProfile::Print;
        for &page in &pages {
            let tree = core.build_page_layer_tree_shared_with_profile(page, profile)?;
            links.push(core.pdf_links_in_layer_tree(&tree)?);
            destinations.push(core.bookmarks_in_layer_tree(&tree)?);
            let raw = core.render_page_svg_layer_with_profile_native(page, profile)?;
            live::prepare(&raw,true);
            svg.push(raw);
        }
        let pair = core.document().doc_info.print_method == Some(4)
            && links.iter().all(Vec::is_empty)
            && destinations.iter().all(Vec::is_empty)
            && svg.iter().all(|raw| two_up::a4(raw));
        let mut reduced = false;
        let count = svg.len();
        for (i, page) in svg.iter_mut().enumerate() {
            let next = has_fill(page);
            *page = device_grid(
                std::mem::take(page),
                reduced,
                &hints,
                pair.then_some(if i % 2 == 0 && i + 1 == count {
                    2
                } else {
                    i % 2
                }),
            );
            reduced |= next;
        }
        if pair {
            if let Some(sheets) = two_up::sheets(&svg) {
                svg = sheets;
                links.truncate(svg.len());
                destinations.truncate(svg.len());
            }
        }
        if links.iter().all(Vec::is_empty)
            && destinations.iter().all(Vec::is_empty)
            && (live::enabled() || hft::installed().values().any(|f| !f.contours.is_empty()))
        {
            if let Some(output) = type3::export(&svg) {
                return Ok(output);
            }
        }
        for page in &mut svg {
            *page = resolve_families(core, page, &db);
        }
        return Ok(rhwp::renderer::pdf::svgs_to_pdf_with_annotations(
            &svg,
            &links,
            &destinations,
            &options,
        )?);
    }
    let mut reduced = false;
    let export =
        core.renku_pdf_pages(&pages, rhwp::paint::RenderProfile::Print, &options, |raw| {
            let next = has_fill(&raw);
            let svg = resolve_families(core, &grid(raw, reduced, &hints), &db);
            reduced |= next;
            svg
        })?;
    Ok(export.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn printer_dot_precision() {
        let sample = r##"<svg width="793.333333333" height="1121.33333333"><rect x="0" y="0" width="793.706666667" height="1122.506666667" fill="#ffffff"/><text x="131.04" y="130.29333">글</text><rect x="23" fill="#333333"/><text x="131.04" y="130.29333">글</text><g transform="rotate(90)"><text x="131.04" y="130.29333">글</text></g></svg>"##;
        let out = printer_grid(sample.into(), false);
        assert!(has_fill(sample));
        assert!(out.contains(r#"x="130.969020""#), "{out}");
        assert!(out.contains(r#"x="131.040000""#));
        assert!(out.contains(r#"x="131.04" y="130.29333""#));
    }
    #[test]
    fn margin_and_baseline_round_separately() {
        let sample = r##"<svg width="800" height="1121.333333333"><defs><clipPath id="body-clip-3"><rect x="75.5866667" y="94.46666666666667" width="600" height="933"/></clipPath></defs><rect x="0" y="0" width="800" height="1122.48" fill="#ffffff"/><text x="75.586666667" y="170.06666666666666">가</text></svg>"##;
        let svg = printer_grid(sample.into(), false);
        let expected = format!("y=\"{:.6}\"", 1063. * 0.119869 / 0.75);
        assert!(svg.contains(&expected), "{svg}");
    }
    #[test]
    fn thin_table_rules() {
        // The fixture has a 2 x 2 table. Both the center divider and the
        // bottom rule land almost exactly on pixel boundaries at 150%.
        let doc = load(include_bytes!("../tests/inline.hwpx")).unwrap();
        let (pixels, meta) = render(&doc, 0, 150).unwrap();
        let ink = |x: usize, y: usize| pixels[4 * (y * meta.offset as usize + x)] < 235;
        for y in [236, 261, 287] {
            assert!((y - 2..=y + 2).any(|r| ink(800, r)), "missing row at {y}");
        }
        for x in [176, 595, 1014] {
            assert!(
                (x - 2..=x + 2).any(|c| ink(c, 275)),
                "missing column at {x}"
            );
        }
    }
}

// Rasterize the local toolbar once per window, in Haiku B_RGBA32 order.
#[no_mangle]
pub unsafe extern "C" fn hwp_toolbar(dest: *mut u8, len: usize, cell: u32) -> bool {
    let Ok(tree) = usvg::Tree::from_str(include_str!("toolbar.svg"), &usvg::Options::default())
    else {
        return false;
    };
    let size = tree.size().to_int_size();
    if !(16..=72).contains(&cell) || size.height() != 24 {
        return false;
    }
    let width = size.width() / 24 * cell;
    if len != (width * cell * 4) as usize || dest.is_null() {
        return false;
    }
    let Some(mut pix) = tiny_skia::Pixmap::new(width, cell) else {
        return false;
    };
    let scale = cell as f32 / 24.;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pix.as_mut());
    for (pixel, out) in pix
        .pixels()
        .iter()
        .zip(slice::from_raw_parts_mut(dest, len).chunks_exact_mut(4))
    {
        let c = pixel.demultiply();
        out.copy_from_slice(&[c.blue(), c.green(), c.red(), c.alpha()]);
    }
    true
}

#[test]
fn toolbar_cells() {
    for side in [24usize, 36, 48] {
        let stride = side * 4;
        let mut pixels = vec![0u8; 45 * stride * side];
        assert!(unsafe { hwp_toolbar(pixels.as_mut_ptr(), pixels.len(), side as u32) });
        for icon in 0..45 {
            let count = pixels
                .chunks_exact(45 * stride)
                .flat_map(|row| row[icon * stride..(icon + 1) * stride].chunks_exact(4))
                .filter(|p| p[3] > 100)
                .count();
            assert!(count > side, "icon {icon} appears empty at {side}px");
        }
    }
}

#[test]
fn hft_substitution37() -> Result<()> {
    use rhwp::model::style::{Font, SubstFont};
    let mut core = load(&[])?;
    let mut db = usvg::fontdb::Database::new();
    db.load_font_data(include_bytes!("../fonts/RenkuHanja.ttf").to_vec());
    let family = db.faces().next().unwrap().families[0].0.clone();
    let face = Font {
        name: "시험명조".into(),
        alt_type: 2,
        subst_font: Some(SubstFont {
            face: family.clone(),
            font_type: 1,
            ..Default::default()
        }),
        ..Default::default()
    };
    core.document_mut().doc_info.font_faces[0].push(face);
    let data = serialize(&core, 0, true)?;
    let core = load(&data)?;
    let original = core.document().doc_info.font_faces[0]
        .iter()
        .find(|f| f.name == "시험명조")
        .unwrap();
    assert_eq!(original.alt_type, 2);
    assert_eq!(original.subst_font.as_ref().unwrap().face, family);
    let svg = resolve_families(&core, r#"<text font-family="시험명조">字</text>"#, &db);
    assert!(svg.contains(&format!("&apos;{family}&apos;,시험명조")));
    assert!(font_report(&core).contains("시험명조 [HFT]"));
    Ok(())
}
