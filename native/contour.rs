// Validated Type 3 path commands in 1000-em, y-up coordinates.
use resvg::tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Transform};
use std::fmt::Write;
pub struct Glyph {
    pub path: String,
    curve: Path,
    pub pdf: String,
}
impl Glyph {
    pub fn decode(mut b: &[u8]) -> Option<Self> {
        if b.first() != Some(&b'm') || b.len() > 16384 {
            return None;
        }
        let mut path = String::new();
        let mut pdf = String::from("1000 0 0 -200 1000 1000 d1\n");
        let mut builder = PathBuilder::new();
        while let Some((&op, rest)) = b.split_first() {
            b = rest;
            let n = match op {
                b'm' | b'l' => 2,
                b'c' => 6,
                b'h' => 0,
                _ => return None,
            };
            let mut p = [0f32; 6];
            path.push(if op == b'h' {
                'Z'
            } else {
                (op as char).to_ascii_uppercase()
            });
            for v in &mut p[..n] {
                let num = i16::from_le_bytes(b.get(..2)?.try_into().ok()?);
                if !(-2000..=2000).contains(&num) {
                    return None;
                }
                b = &b[2..];
                *v = num as f32;
                write!(path, "{num} ").ok()?;
                write!(pdf, "{num} ").ok()?;
            }
            writeln!(pdf, "{}", op as char).ok()?;
            match op {
                b'm' => builder.move_to(p[0], p[1]),
                b'l' => builder.line_to(p[0], p[1]),
                b'c' => builder.cubic_to(p[0], p[1], p[2], p[3], p[4], p[5]),
                _ => builder.close(),
            }
        }
        pdf.push_str("f\n");
        Some(Self {
            path,
            pdf,
            curve: builder.finish()?,
        })
    }
    pub fn coverage(&self, n: usize) -> Option<Vec<u8>> {
        if !(1..=128).contains(&n) {
            return None;
        }
        let mut image = Pixmap::new(n as u32, n as u32)?;

        let s = n as f32 / 1000.;
        image.fill_path(
            &self.curve,
            &Paint::default(),
            FillRule::Winding,
            Transform::from_row(s, 0., 0., -s, 0., n as f32 * 0.86),
            None,
        );
        Some(image.pixels().iter().map(|p| p.alpha()).collect())
    }
}

#[test]
fn smooth_preview() {
    let g = Glyph::decode(&[
        b'm', 0, 0, 0, 0, b'l', 232, 3, 0, 0, b'l', 0, 0, 32, 3, b'h',
    ])
    .unwrap();
    for n in [16, 56, 128] {
        let a = g.coverage(n).unwrap();
        assert_eq!(a.len(), n * n);
        assert!(a.contains(&255) && a.contains(&0) && a.iter().any(|v| (1..255).contains(v)));
    }
    assert!(g.coverage(0).is_none() && g.coverage(129).is_none());
}
