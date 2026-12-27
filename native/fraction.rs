// Semantic children in the same pre-order on the parser and print layout.
// Row wrappers, spacing and glyph substitutions are not editable nodes.
use super::objects::Action;
use rhwp::renderer::equation::{
    ast::EqNode as E,
    layout::{LayoutBox, LayoutKind as K},
    parser::parse,
    tokenizer::{tokenize, TokenType as T},
};
use rhwp::renderer::render_tree::BoundingBox;
const NUM: u32 = 63;
const DEN: u32 = 64;
const ROOT: u32 = 65;
const DEGREE: u32 = 66;
const BASE: u32 = 67;
const SUB: u32 = 68;
const SUP: u32 = 69;
const CELL: u32 = 70;
const ABOVE: u32 = 71;
const BELOW: u32 = 72;
const BODY: u32 = 73;
const ROW: u32 = 74;
fn source<'a>(e: &'a E, kind: u32, out: &mut Vec<(u32, &'a E)>) {
    if kind != 0 {
        out.push((kind, e))
    }
    let mut go = |k, v: &'a E| source(v, k, out);
    match e {
        E::Row(v) => {
            for n in v {
                go(0, n)
            }
        }
        E::Group(n) => go(0, n),
        E::Fraction { numer, denom } => {
            go(NUM, numer);
            go(DEN, denom)
        }
        E::Sqrt { index, body } => {
            if let Some(i) = index {
                go(DEGREE, i)
            }
            go(ROOT, body)
        }
        E::Superscript { base, sup } => {
            go(BASE, base);
            go(SUP, sup)
        }
        E::Subscript { base, sub } => {
            go(BASE, base);
            go(SUB, sub)
        }
        E::SubSup { base, sub, sup } => {
            go(BASE, base);
            go(SUB, sub);
            go(SUP, sup)
        }
        E::BigOp { sub, sup, .. } => {
            if let Some(v) = sub {
                go(SUB, v)
            }
            if let Some(v) = sup {
                go(SUP, v)
            }
        }
        E::Limit { sub: Some(v), .. } => go(SUB, v),
        E::Atop { top, bottom } | E::Binomial { top, bottom } => {
            go(ABOVE, top);
            go(BELOW, bottom)
        }
        E::Rel { over, under, .. } => {
            go(ABOVE, over);
            if let Some(v) = under {
                go(BELOW, v)
            }
        }
        E::Matrix { rows, .. } => {
            for v in rows.iter().flatten() {
                go(CELL, v)
            }
        }
        E::Cases { rows } | E::Pile { rows, .. } => {
            for v in rows {
                go(ROW, v)
            }
        }
        E::EqAlign { rows, .. } => {
            for (l, r) in rows {
                go(CELL, l);
                go(CELL, r)
            }
        }
        E::Color { body, .. }
        | E::FontStyle { body, .. }
        | E::Paren { body, .. }
        | E::Decoration { body, .. } => go(BODY, body),
        _ => {}
    }
}
type Rect = [f64; 4];
fn boxes(b: &LayoutBox, x: f64, y: f64, kind: u32, out: &mut Vec<(u32, Rect)>) {
    let (x, y) = (x + b.x, y + b.y);
    if kind != 0 {
        out.push((kind, [x, y, b.width, b.height]))
    }
    let mut go = |k, v: &LayoutBox| boxes(v, x, y, k, out);
    match &b.kind {
        K::Fraction {
            numer,
            denom,
            axis_height,
            ..
        } => {
            let mid = b.baseline - axis_height;
            out.push((NUM, [x, y, b.width, mid]));
            boxes(numer, x, y, 0, out);
            out.push((DEN, [x, y + mid, b.width, b.height - mid]));
            boxes(denom, x, y, 0, out);
        }
        K::Row(v) => {
            let stacked = v.len() > 1 && v.windows(2).all(|w| w[1].y >= w[0].y + w[0].height - 0.1);
            for n in v {
                go(if stacked { ROW } else { 0 }, n)
            }
        }
        K::Sqrt { index, body } => {
            if let Some(i) = index {
                go(DEGREE, i)
            }
            go(ROOT, body)
        }
        K::Superscript { base, sup } => {
            go(BASE, base);
            go(SUP, sup)
        }
        K::Subscript { base, sub } => {
            go(BASE, base);
            go(SUB, sub)
        }
        K::SubSup { base, sub, sup } => {
            go(BASE, base);
            go(SUB, sub);
            go(SUP, sup)
        }
        K::BigOp { sub, sup, .. } => {
            if let Some(v) = sub {
                go(SUB, v)
            }
            if let Some(v) = sup {
                go(SUP, v)
            }
        }
        K::Limit { sub: Some(v), .. } => go(SUB, v),
        K::Atop { top, bottom } => {
            go(ABOVE, top);
            go(BELOW, bottom)
        }
        K::Rel { over, under, .. } => {
            go(ABOVE, over);
            if let Some(v) = under {
                go(BELOW, v)
            }
        }
        K::Matrix { cells, .. } => {
            for v in cells.iter().flatten() {
                go(CELL, v)
            }
        }
        K::EqAlign { rows } => {
            for (l, r) in rows {
                go(CELL, l);
                go(CELL, r)
            }
        }
        K::Color { body, .. }
        | K::FontStyle { body, .. }
        | K::Paren { body, .. }
        | K::Decoration { body, .. } => go(BODY, body),
        _ => {}
    }
}

fn ranges(script: &str) -> Vec<(usize, usize, bool)> {
    let tokens = tokenize(script);
    let mut offsets: Vec<_> = script.char_indices().map(|v| v.0).collect();
    offsets.push(script.len());
    let pos = |i: usize| {
        tokens
            .get(i)
            .and_then(|v| offsets.get(v.pos))
            .copied()
            .unwrap_or(script.len())
    };
    let mut groups = vec![];
    let mut result = vec![];
    let mut fields = vec![0];
    let mut bare = vec![];
    for (i, t) in tokens.iter().enumerate() {
        let a = pos(i);
        let end = script[..pos(i + 1)].trim_end().len();
        let sep = t.ty == T::Whitespace && matches!(t.value.as_str(), "#" | "&");
        if sep || t.ty == T::RBrace {
            if let Some(&start) = fields.last() {
                if start < a {
                    bare.push((start, a, false))
                }
            }
            if sep {
                *fields.last_mut().unwrap() = pos(i + 1);
            }
        }
        match t.ty {
            T::LBrace => {
                groups.push(a);
                fields.push(pos(i + 1));
            }
            T::RBrace => {
                let Some(j) = groups.pop() else { return vec![] };
                fields.pop();
                if j < a {
                    result.push((j + 1, a, true))
                }
            }
            T::Eof | T::Whitespace => {}
            _ => {
                if a < end {
                    bare.push((a, end, false));
                }
                if t.value.eq_ignore_ascii_case("over") {
                    // Compound bare operands such as x^2 OVER y.
                    for n in 2..=16 {
                        if i >= n && tokens[i - 1].ty != T::RBrace {
                            bare.push((pos(i - n), script[..a].trim_end().len(), false))
                        }
                        if i + n < tokens.len() && tokens[i + 1].ty != T::LBrace {
                            bare.push((
                                pos(i + 1),
                                script[..pos(i + n + 1)].trim_end().len(),
                                false,
                            ))
                        }
                    }
                }
            }
        }
    }
    if !groups.is_empty() {
        return vec![];
    }
    bare.sort_unstable();
    bare.dedup();
    result.extend(bare);
    result
}
pub fn parts(
    id: u32,
    script: &str,
    root: &LayoutBox,
    b: &BoundingBox,
    mut send: impl FnMut(Action, &str),
) {
    if root.width <= 0. || root.height <= 0. || script.len() > 16384 {
        return;
    }
    let mut layout = vec![];
    boxes(root, -root.x, -root.y, 0, &mut layout);
    if layout.is_empty() {
        return;
    }
    let ast = parse(script);
    let mut nodes = vec![];
    source(&ast, 0, &mut nodes);
    // Some document versions add presentation-only parentheses. Pair each
    // role independently, declining ambiguous roles instead of shifting indices.
    let mut rects = vec![None; nodes.len()];
    for role in NUM..=ROW {
        let indices: Vec<_> = nodes
            .iter()
            .enumerate()
            .filter(|(_, v)| v.0 == role)
            .map(|(i, _)| i)
            .collect();
        let rects_for_role = layout.iter().filter(|v| v.0 == role);
        if indices.len() == rects_for_role.clone().count() {
            for (i, (_, rect)) in indices.into_iter().zip(rects_for_role) {
                rects[i] = Some(*rect)
            }
        }
    }
    // rHWP does not publish AST byte spans. Probe candidate spans on temporary
    // scripts. Replacing one operand by a unique number leaves its pre-order
    // index unchanged, including repeated symbols in different matrix cells.
    let mut marker = "987654321".to_string();
    while script.contains(&marker) {
        marker.push('7')
    }
    let mut found = vec![None; nodes.len()];
    let mut probes = 0;
    let mut remaining = rects.iter().flatten().count();
    for (start, end, grouped) in ranges(script) {
        if remaining == 0 {
            break;
        }
        if start >= end || end > script.len() {
            continue;
        }
        let piece = &script[start..end];
        let candidate = parse(piece);
        if !nodes
            .iter()
            .enumerate()
            .any(|(i, (_, e))| rects[i].is_some() && found[i].is_none() && **e == candidate)
        {
            continue;
        }
        probes += 1;
        if probes > 512 {
            break;
        }
        let trial = parse(&format!(
            "{}{{{marker}}}{}",
            &script[..start],
            &script[end..]
        ));
        let mut check = vec![];
        source(&trial, 0, &mut check);
        let Some(i) = check
            .iter()
            .position(|(_, v)| matches!(v,E::Number(n) if *n==marker))
        else {
            continue;
        };
        if i < nodes.len()
            && rects[i].is_some()
            && found[i].is_none()
            && nodes[i].0 == check[i].0
            && *nodes[i].1 == candidate
        {
            remaining -= 1;
            found[i] = Some((start, end, grouped));
        }
    }
    let (sx, sy) = (b.width / root.width, b.height / root.height);
    let px = |v: f64| (100. * v).round() as u32;
    for (i, range) in found.into_iter().enumerate() {
        let (Some((start, end, grouped)), Some([x, y, w, h])) = (range, rects[i]) else {
            continue;
        };
        if w <= 0. || h <= 0. {
            continue;
        }
        let label = format!("{start} {end} {}", u8::from(grouped));
        send(
            Action {
                kind: nodes[i].0,
                para: px(b.x + x * sx),
                index: px(b.y + y * sy),
                cell: px(w * sx),
                a: px(h * sy),
                b: id,
                ..Default::default()
            },
            &label,
        );
    }
}
#[test]
fn operands() {
    use crate::{load, objects};
    for (script, want) in [
        ("{a} over {b}", vec!["a", "b"]),
        ("{x^2+1} OVER {한글}", vec!["x^2+1", "한글"]),
        ("a over b", vec!["a", "b"]),
        ("x^2 over y", vec!["x^2", "y"]),
        (
            "{{a} over {b}} over {c}",
            vec!["{a} over {b}", "a", "b", "c"],
        ),
        ("y = {x} over {z} + 1", vec!["x", "z"]),
    ] {
        let mut core = load(b"").unwrap();
        core.insert_equation_native(0, 0, 0, script, 1600, 0)
            .unwrap();
        let mut got = vec![];
        objects::geometry(&core, 0, 0, |a, label| {
            if matches!(a.kind, 63 | 64) {
                let v: Vec<usize> = label
                    .split_whitespace()
                    .map(|s| s.parse().unwrap())
                    .collect();
                got.push(&script[v[0]..v[1]]);
                assert!(a.cell > 0 && a.a > 0);
            }
        })
        .unwrap();
        assert_eq!(got, want, "{script}");
    }
}

#[test]
fn nested() {
    use crate::{load, objects};
    for script in [
        "sqrt {{x_{i}^{2}} over {y+1}}",
        "pmatrix {{a} over {b} & {x^2} # {sqrt {x}} & {a} over {a}}",
        "sum_{i=1}^{n} {{1} over {i^2}}",
        "cases {{a} over {b} # {c} over {d}}",
    ] {
        let mut core = load(b"").unwrap();
        core.insert_equation_native(0, 0, 0, script, 1800, 0)
            .unwrap();
        let mut got = vec![];
        objects::geometry(&core, 0, 0, |a, label| {
            if a.kind >= 63 {
                let v: Vec<usize> = label
                    .split_whitespace()
                    .map(|s| s.parse().unwrap())
                    .collect();
                got.push((a.kind, &script[v[0]..v[1]]));
            }
        })
        .unwrap();
        match script.split_whitespace().next().unwrap() {
            "sqrt" => assert_eq!(
                got,
                [
                    (ROOT, "{x_{i}^{2}} over {y+1}"),
                    (NUM, "x_{i}^{2}"),
                    (BASE, "x"),
                    (SUB, "i"),
                    (SUP, "2"),
                    (DEN, "y+1")
                ]
            ),
            "pmatrix" => {
                assert_eq!(got.iter().filter(|(k, _)| *k == CELL).count(), 4);
                assert_eq!(got.iter().filter(|(_, v)| *v == "a").count(), 3)
            }
            "cases" => assert_eq!(got.iter().filter(|(k, _)| *k == ROW).count(), 2),
            _ => {
                assert!(got.contains(&(SUB, "i=1")));
                assert!(got.contains(&(SUP, "n")));
                assert!(got.contains(&(SUP, "2")));
            }
        }
    }
}
#[test]
fn guest_nested() {
    let core = crate::load(include_bytes!("../tests/structure.hwpx")).unwrap();
    let mut marks = vec![];
    crate::objects::geometry(&core, 0, 0, |a, label| {
        if a.kind >= 63 {
            marks.push((a, label.to_owned()));
        }
    })
    .unwrap();
    let exp = marks.iter().find(|(a, _)| a.kind == SUP).unwrap();
    assert_eq!(exp.1, "14 15 1");
    assert!(exp.0.para > 16500 && exp.0.index < 21667);
    assert_eq!(marks.len(), 6);
}
