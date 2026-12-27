// HFT extension and immediate preview. Keep outlines in memory only.
use crate::{contour::Glyph, layout};
use std::sync::OnceLock;
use ttf_parser::{Face, OutlineBuilder};

const FONTS: [&str; 3] = ["HCRDotum-Bold", "HCRBatang-Bold", "HCRDotum"];
const COUNT: usize = 11172;
struct Builder {
    data: Vec<u8>,
    pos: (f32, f32),
    scale: f32,
}
impl Builder {
    fn point(&mut self, x: f32, y: f32) {
        for v in [x, y] {
            self.data
                .extend_from_slice(&((v * self.scale).round() as i16).to_le_bytes());
        }
        self.pos = (x, y);
    }
}
impl OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.data.push(b'm');
        self.point(x, y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.data.push(b'l');
        self.point(x, y)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let (u, v) = self.pos;
        self.curve_to(
            (u + 2. * a) / 3.,
            (v + 2. * b) / 3.,
            (x + 2. * a) / 3.,
            (y + 2. * b) / 3.,
            x,
            y,
        );
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.data.push(b'c');
        self.point(a, b);
        self.point(c, d);
        self.point(x, y)
    }
    fn close(&mut self) {
        self.data.push(b'h')
    }
}
fn build(face: &Face<'_>, c: char) -> Option<Glyph> {
    let mut path = Builder {
        data: vec![],
        pos: (0., 0.),
        scale: 1000. / f32::from(face.units_per_em()),
    };
    face.outline_glyph(face.glyph_index(c)?, &mut path)?;
    Glyph::decode(&path.data)
}
pub fn get(name: &str, c: char) -> Option<&'static Glyph> {
    if !('가'..='힣').contains(&c) {
        return None;
    }
    let id = crate::live::NAMES.iter().position(|n| *n == name)?;
    static CACHE: OnceLock<Vec<OnceLock<Option<Glyph>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| (0..3 * COUNT).map(|_| OnceLock::new()).collect());
    cache[id * COUNT + (c as usize - 0xac00)]
        .get_or_init(|| {
            let db = layout::font_db();
            let font = db.faces().find(|f| f.post_script_name == FONTS[id])?;
            db.with_face_data(font.id, |data, i| build(&Face::parse(data, i).ok()?, c))?
        })
        .as_ref()
}

#[test]
#[ignore = "requires HCR fonts in HWP_FONTS"]
fn modern_syllables() {
    let db = layout::font_db();
    for name in FONTS {
        let font = db.faces().find(|f| f.post_script_name == name).unwrap();
        db.with_face_data(font.id, |data, i| {
            let f = Face::parse(data, i).unwrap();
            for ch in '가'..='힣' {
                let g = build(&f, ch).unwrap_or_else(|| panic!("{name} {ch}"));
                assert!(
                    g.coverage(24).unwrap().iter().any(|&a| a > 0),
                    "{name} {ch}"
                );
            }
        })
        .unwrap();
    }
}
