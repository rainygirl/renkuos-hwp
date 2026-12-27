//! Han Unified Font File 1.0 bitmap strikes. Do not interpret opaque outline
//! streams. A component strike stores 3 x 32 variant counts and a shared
//! (initial, vowel, final) index into three variant-selection tables.
use super::*;
use std::{collections::BTreeMap, fmt::Write, fs, path::Path, sync::OnceLock};
const MAGIC: &[u8] = b"Han Unified Font File 1.0\x1a\x04\x03\x02\x01";
fn word(s: &[u8], p: usize) -> Option<usize> {
    Some(u16::from_le_bytes(s.get(p..p + 2)?.try_into().ok()?) as usize)
}
fn long(s: &[u8], p: usize) -> Option<usize> {
    Some(u32::from_le_bytes(s.get(p..p + 4)?.try_into().ok()?) as usize)
}
fn name(s: &[u8]) -> Option<String> {
    let mut out = String::new();
    let mut raw = s.get(44..108)?.iter().copied();
    while let Some(n) = raw.next() {
        if n == 0 {
            break;
        }
        let c = if n < 128 {
            n as char
        } else {
            rhwp::parser::hwp3::johab::decode_johab(u16::from_be_bytes([n, raw.next()?]))
        };
        if !c.is_alphanumeric() && !matches!(c, ' ' | '-' | '_') {
            return None;
        }
        out.push(c)
    }
    (!out.trim().is_empty()).then_some(out)
}
struct Strike {
    size: usize,
    data: Vec<u8>,
    index: Vec<u8>,
    offsets: [usize; 97],
}
impl Strike {
    fn parse(frame: &[u8]) -> Option<Self> {
        let size = word(frame, 18)?;
        if !matches!(size, 16 | 24 | 40) || word(frame, 20)? != size {
            return None;
        }
        let count = word(frame, 10)?;
        let bytes = count * size * size / 8;
        let start = frame.len().checked_sub(bytes)?;
        let table = frame.get(22..start)?;
        let mut offsets = [0; 97];
        match word(frame, 4)? {
            18 => {
                if table.len() < 300 || word(table, 0)? != table.len() {
                    return None;
                }
                for i in 0..96 {
                    offsets[i + 1] = offsets[i] + word(table, 8 + i * 2)?;
                }
                let volume = table[200..203]
                    .iter()
                    .map(|&n| n as usize)
                    .product::<usize>();
                if offsets[96] != count || volume == 0 || table.len() != 300 + 3 * volume {
                    return None;
                }
            }
            17 if count == 58 && table.len() == 120 && table.starts_with(&[120, 0, 216, 0]) => (),
            17 if count == 2350 && table == [4, 0, 255, 255] => (),
            _ => return None,
        }
        Some(Self {
            size,
            data: frame[start..].to_vec(),
            index: table.to_vec(),
            offsets,
        })
    }
    fn glyph(&self, ch: char) -> Option<[u64; 40]> {
        let mut rows = [0; 40];
        let n = self.size;
        let mut paint = |glyph: usize| -> Option<()> {
            let stride = n / 8;
            let start = glyph * n * stride;
            for (row, src) in rows.iter_mut().zip(
                self.data
                    .get(start..start + n * stride)?
                    .chunks_exact(stride),
            ) {
                *row |= src.iter().fold(0u64, |v, &b| (v << 8) | u64::from(b));
            }
            Some(())
        };
        if self.index.len() == 120 {
            // Explicit Johab keys. Only use the 19 modern initials and 21 vowels.
            let key = if let Some(i) = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ"
                .chars()
                .position(|c| c == ch)
            {
                0x8841 + i * 0x400
            } else if ('ㅏ'..='ㅣ').contains(&ch) {
                let vowel = [
                    3, 4, 5, 6, 7, 10, 11, 12, 13, 14, 15, 18, 19, 20, 21, 22, 23, 26, 27, 28, 29,
                ][ch as usize - 0x314f];
                0x8401 + vowel * 32
            } else {
                return None;
            };
            let i = self.index[4..]
                .chunks_exact(2)
                .position(|s| word(s, 0) == Some(key))?;
            paint(i)?;
        } else if !('가'..='힣').contains(&ch) {
            return None;
        } else if self.index.len() == 4 {
            let mut buf = [0; 4];
            let (encoded, _, bad) = encoding_rs::EUC_KR.encode(ch.encode_utf8(&mut buf));
            if bad
                || encoded.len() != 2
                || !(0xb0..=0xc8).contains(&encoded[0])
                || !(0xa1..=0xfe).contains(&encoded[1])
            {
                return None;
            }
            paint((encoded[0] - 0xb0) as usize * 94 + (encoded[1] - 0xa1) as usize)?;
        } else {
            let v = ch as usize - 0xac00;
            let parts = [1 + v / 588, 33 + v / 28 % 21, 64 + v % 28];
            let mut slot = 0;
            let mut volume = 1;
            for (k, &part) in parts.iter().enumerate() {
                let dim = self.index[200 + k] as usize;
                let group = self.index[204 + part] as usize;
                if group >= dim {
                    return None;
                }
                slot = slot * dim + group;
                volume *= dim;
            }
            for (k, &part) in parts.iter().enumerate() {
                if part == 64 {
                    continue;
                }
                let id = self.offsets[part] + self.index[300 + k * volume + slot] as usize;
                if id >= self.offsets[part + 1] {
                    return None;
                }
                paint(id)?;
            }
        }
        rows.iter().any(|&r| r != 0).then_some(rows)
    }
}
pub struct Face {
    pub family: String,
    strikes: Vec<Strike>,
    pub contours: BTreeMap<char, super::contour::Glyph>,
}
// Outline-only 1200-unit faces use a frame-local offset table immediately
// after the character map. Validate the entire directory before exposing a
// family. The encoded contours are not used as a TrueType font.
fn outline_directory(frame: &[u8]) -> Option<usize> {
    if word(frame, 4)? != 17 || word(frame, 18)? != 1200 || word(frame, 20)? != 1200 {
        return None;
    }
    let count = word(frame, 10)?;
    match count {
        2350 if frame.get(22..26)? == [4, 0, 255, 255] => (),
        41 if word(frame, 22)? == 86 && word(frame, 24)? == 1 => (),
        _ => return None,
    }
    let data = frame.get(22 + word(frame, 22)?..)?;
    if long(data, 0)? != count * 4 {
        return None;
    }
    for i in 0..count {
        outline_record(data, count, i)?;
    }
    Some(count)
}

// Offsets are relative to the directory. Each record starts with a byte
// count excluding the two-byte length itself, including the final record.
fn outline_record(data: &[u8], count: usize, i: usize) -> Option<&[u8]> {
    if i >= count {
        return None;
    }
    let slot = i.checked_mul(4)?;
    let start = long(data, slot)?;
    if start < count.checked_mul(4)? {
        return None;
    }
    let end = if i + 1 == count {
        data.len()
    } else {
        long(data, slot + 4)?
    };
    let record = data.get(start..end)?;
    let size = word(record, 0)?;
    let payload = record.get(2..)?;
    (size > 0 && payload.len() == size).then_some(payload)
}

#[test]
fn outline_record_bounds() {
    let mut data = [8, 0, 0, 0, 12, 0, 0, 0, 2, 0, 1, 2, 1, 0, 3];
    assert_eq!(outline_record(&data, 2, 0), Some(&[1, 2][..]));
    assert_eq!(outline_record(&data, 2, 1), Some(&[3][..]));
    assert!(outline_record(&data, 2, 2).is_none());
    assert!(outline_record(&data[..14], 2, 1).is_none());
    data[8] = 3;
    assert!(outline_record(&data, 2, 0).is_none());
    data[4] = 7;
    assert!(outline_record(&data, 2, 0).is_none());
    assert!(outline_record(&data, 2, 1).is_none());
}

fn paths(mut face: Face, mut rest: &[u8]) -> Option<Face> {
    for _ in 0..2350 {
        let ch = char::from_u32(word(rest, 0)? as u32)?;
        let size = word(rest, 2)?;
        if !('가'..='힣').contains(&ch) || face.contours.contains_key(&ch) {
            return None;
        }
        let glyph = super::contour::Glyph::decode(rest.get(4..4 + size)?)?;
        face.contours.insert(ch, glyph);
        rest = &rest[4 + size..];
    }
    rest.is_empty().then_some(face)
}
pub fn parse(s: &[u8]) -> Option<Face> {
    if s.starts_with(b"RHF1") {
        if s.len() > 16 * 1024 * 1024 {
            return None;
        }
        let end = 8 + long(s, 4)?;
        let raw = s.get(8..end)?;
        if !raw.starts_with(MAGIC) {
            return None;
        }
        let face = parse(raw)?;
        if !face.outline_only() {
            return None;
        }
        return paths(face, &s[end..]);
    }
    if !s.starts_with(MAGIC)
        || long(s, 36)? != s.len()
        || s.len() > 16 * 1024 * 1024
        || word(s, 40)? != 512
    {
        return None;
    }
    let mut family = name(s)?;
    if family == "한양중고딕 Italic" {
        family = "한양중고딕".into();
    }
    let mut strikes = vec![];
    let mut outline = [false; 2];
    let mut at = long(s, 430)?;
    if at < 512 {
        return None;
    }
    for _ in 0..32 {
        if at == s.len() {
            break;
        }
        let span = long(s, at)?;
        let layer = s.get(at..at + span)?;
        let mut p = long(layer, 10)?;
        if p < 14 || word(layer, 8)? > 64 {
            return None;
        }
        if matches!(word(layer, 4)?, 17 | 25 | 42 | 1200) {
            for _ in 0..word(layer, 8)? {
                let len = long(layer, p)?;
                if len < 22 {
                    return None;
                }
                let frame = layer.get(p..p + len)?;
                if word(layer, 4)? == 1200 {
                    if let Some(n) = outline_directory(frame) {
                        outline[usize::from(n == 41)] = true;
                    }
                } else if let Some(strike) = Strike::parse(frame) {
                    strikes.push(strike)
                }
                p += len;
            }
        }
        at += span;
    }
    if at != s.len() || (strikes.is_empty() && outline != [true, true]) {
        return None;
    }
    strikes.sort_by_key(|s| s.size);
    let face = Face {
        family,
        strikes,
        contours: BTreeMap::new(),
    };
    Some(face)
}
pub fn installed() -> &'static BTreeMap<String, Face> {
    static DB: OnceLock<BTreeMap<String, Face>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut out = BTreeMap::new();
        let paths = std::env::var_os("HWP_FONTS").unwrap_or_default();
        let dirs = std::env::split_paths(&paths)
            .filter(|d| !d.as_os_str().is_empty())
            .chain([Path::new("/boot/home/config/non-packaged/data/fonts/ttfonts").to_owned()]);
        for dir in dirs {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = entry.path();
                if !p
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("hft") || e.eq_ignore_ascii_case("rhf"))
                    || !entry
                        .metadata()
                        .is_ok_and(|m| m.is_file() && m.len() <= 16 * 1024 * 1024)
                {
                    continue;
                }
                if let Some(f) = fs::read(p).ok().and_then(|b| parse(&b)) {
                    if !f.contours.is_empty() || !out.contains_key(&f.family) {
                        out.insert(f.family.clone(), f);
                    }
                }
                if out.len() >= 32 {
                    return out;
                }
            }
        }
        if super::live::enabled() {
            for name in super::live::NAMES {
                out.entry(name.to_owned()).or_insert_with(|| Face {
                    family: name.into(),
                    strikes: vec![],
                    contours: BTreeMap::new(),
                });
            }
        }
        out
    })
}
impl Face {
    pub fn glyph(&self, c: char) -> Option<&super::contour::Glyph> {
        self.contours
            .get(&c)
            .or_else(|| super::live::glyph(&self.family, c))
            .or_else(|| super::hangul_fallback::get(&self.family, c))
    }
    pub fn outline_only(&self) -> bool {
        self.strikes.is_empty()
    }
    pub fn substitutes(&self) -> &'static [&'static str] {
        match self.family.as_str() {
            "한양견고딕" => &[
                "HY견고딕",
                "HYgtrE",
                "함초롬돋움",
                "HCR Dotum",
                "Noto Sans CJK KR",
            ],
            "한양견명조" => &[
                "HY견명조",
                "HYmjrE",
                "함초롬바탕",
                "HCR Batang",
                "NanumMyeongjo",
            ],
            "한양중고딕" => &[
                "HY중고딕",
                "HY중고딕체",
                "함초롬돋움",
                "HCR Dotum",
                "Noto Sans CJK KR",
            ],
            _ => &[],
        }
    }
    fn select(&self, size: usize, ch: char) -> Option<&Strike> {
        self.strikes
            .iter()
            .filter(|s| (s.index.len() == 120) == ('ㄱ'..='ㅣ').contains(&ch))
            .min_by_key(|strike| strike.size.abs_diff(size))
    }
}
#[no_mangle]
pub unsafe extern "C" fn renku_has_hft(f: *const u8, fl: usize) -> bool {
    !f.is_null()
        && fl > 0
        && fl <= 256
        && str::from_utf8(slice::from_raw_parts(f, fl))
            .is_ok_and(|name| installed().contains_key(name))
}
#[no_mangle]
pub unsafe extern "C" fn renku_preview(
    f: *const u8,
    fl: usize,
    t: *const u8,
    tl: usize,
    pixels: i32,
    out: *mut u8,
    capacity: usize,
) -> i32 {
    if f.is_null() || t.is_null() || out.is_null() || tl != 3 || fl > 256 {
        return 0;
    }
    let Ok(family) = str::from_utf8(slice::from_raw_parts(f, fl)) else {
        return 0;
    };
    let Some(face) = installed().get(family) else {
        return 0;
    };
    let Some(ch) = str::from_utf8(slice::from_raw_parts(t, tl))
        .ok()
        .and_then(|s| s.chars().next())
    else {
        return 0;
    };
    if let Some(g) = face.glyph(ch) {
        if !(1..=128).contains(&pixels) || capacity < (pixels * pixels) as usize {
            return 0;
        }
        if let Some(alpha) = g.coverage(pixels as usize) {
            std::ptr::copy_nonoverlapping(alpha.as_ptr(), out, alpha.len());
            return pixels;
        }
        return 0;
    }
    let Some(strike) = face.select(pixels.max(0) as usize, ch) else {
        return 0;
    };
    let Some(rows) = strike.glyph(ch) else {
        return 0;
    };
    let n = strike.size;
    if capacity < n * n {
        return 0;
    }
    for (y, row) in rows.iter().take(n).enumerate() {
        for x in 0..n {
            *out.add(y * n + x) = if row & (1 << (n - 1 - x)) != 0 {
                255
            } else {
                0
            };
        }
    }
    strike.size as i32
}

fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    tag.split_once(key)?.1.split_once('"').map(|x| x.0)
}
pub(crate) fn lookup<'a>(tag: &str, db: &'a BTreeMap<String, Face>) -> Option<&'a Face> {
    let family = attr(tag, " font-family=\"")?
        .split(',')
        .next()?
        .trim()
        .trim_start_matches("&apos;")
        .trim_end_matches("&apos;")
        .trim_matches('\'');
    db.get(
        family
            .strip_suffix(" Italic")
            .filter(|s| *s == "한양중고딕")
            .unwrap_or(family),
    )
}
pub fn uses_contour(tag: &str) -> bool {
    lookup(tag, installed()).is_some_and(|f| {
        !f.contours.is_empty()
            || (super::live::enabled() && super::live::NAMES.contains(&f.family.as_str()))
    })
}
fn draw(tag: &str, content: &str, db: &BTreeMap<String, Face>) -> Option<String> {
    let face = lookup(tag, db)?;
    let num = |key| {
        attr(tag, key)?
            .trim_end_matches("px")
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
    };
    let size = num(" font-size=\"")?;
    let x = num(" x=\"")?;
    let y = num(" y=\"")?;
    if !(1.0..=10000.0).contains(&size) {
        return None;
    }
    if content.len() > 3
        && (!face.contours.is_empty() || super::live::enabled())
        && content.len() <= 3 * 1024
        && ![
            "letter-spacing=",
            "textLength=",
            "text-anchor=",
            " dx=",
            " dy=",
            "rotate=",
            "writing-mode=",
            "style=",
        ]
        .iter()
        .any(|key| tag.contains(key))
        && content.chars().all(|c| face.glyph(c).is_some())
    {
        let scale = size / 1000.;
        let mut out =
            format!(r#"<g{tag}><g transform="translate({x} {y}) scale({scale} -{scale})">"#);
        for (i, c) in content.chars().enumerate() {
            write!(
                out,
                r#"<path transform="translate({} 0)" d="{}"/>"#,
                i * 1000,
                face.glyph(c)?.path
            )
            .ok()?;
        }
        out.push_str("</g></g>");
        return Some(out);
    }
    if content.len() != 3 {
        return None;
    }
    let ch = content.chars().next()?;
    if let Some(g) = face.glyph(ch) {
        let scale = size / 1000.;
        return Some(format!(
            r#"<g{tag}><path transform="translate({x} {y}) scale({scale} -{scale})" d="{}"/></g>"#,
            g.path
        ));
    }
    let strike = face.select(size.round() as usize, ch)?;
    let rows = strike.glyph(ch)?;
    let n = strike.size;
    let scale = size / n as f64;
    let mut out = format!(
        "<g{tag}><path transform=\"translate({x} {}) scale({scale})\" d=\"",
        y - size * 0.87
    );
    for (row, &bits) in rows[..n].iter().enumerate() {
        let mut at = 0;
        while at < n {
            if bits & (1 << (n - 1 - at)) == 0 {
                at += 1;
                continue;
            }
            let start = at;
            while at < n && bits & (1 << (n - 1 - at)) != 0 {
                at += 1;
            }
            write!(out, "M{start} {row}h{}v1H{start}Z", at - start).ok()?;
        }
    }
    out.push_str("\"/></g>");
    Some(out)
}
// rHWP's print SVG emits independently positioned Hangul syllables. Keep
// complex runs, unsupported glyphs and original group transforms intact.
pub fn paint(svg: &str) -> std::borrow::Cow<'_, str> {
    let db = installed();
    if db.is_empty() {
        return svg.into();
    }
    let mut out = String::new();
    let mut rest = svg;
    while let Some((head, tail)) = rest.split_once("<text ") {
        let Some((node, after)) = tail.split_once("</text>") else {
            break;
        };
        out.push_str(head);
        let replaced = node
            .split_once('>')
            .and_then(|(tag, value)| draw(&format!(" {tag}"), value, db));
        if let Some(path) = replaced {
            out.push_str(&path)
        } else {
            out.push_str("<text ");
            out.push_str(node);
            out.push_str("</text>")
        }
        rest = after;
    }
    out.push_str(rest);
    out.into()
}

#[test]
fn malformed_hft() {
    for n in [0, 16, 32, 512, 514, 1024] {
        let mut bytes = vec![0; n];
        if n >= 512 {
            bytes[..MAGIC.len()].copy_from_slice(MAGIC);
            bytes[36..40].copy_from_slice(&(n as u32).to_le_bytes());
            bytes[40] = 0;
            bytes[41] = 2;
            bytes[44] = 65;
        }
        assert!(parse(&bytes).is_none());
    }
}
#[test]
#[ignore = "requires licensed HFT files in HWP_FONTS"]
fn local_bitmaps() -> Result<()> {
    for (name, count) in [("명조", 11172), ("고딕", 11172), ("한양신명조", 2350)] {
        let db = installed();
        let face = db
            .get(name)
            .unwrap_or_else(|| panic!("missing {name} {:?}", db.keys()));
        if name == "한양신명조" {
            assert_eq!(
                ('ㄱ'..='ㅣ')
                    .filter(|&c| face.select(16, c).and_then(|s| s.glyph(c)).is_some())
                    .count(),
                40
            );
        }
        for strike in &face.strikes {
            if strike.index.len() == 120 {
                continue;
            }
            let total = ('가'..='힣')
                .filter(|&ch| strike.glyph(ch).is_some())
                .count();
            assert_eq!(total, count, "{name} {}", strike.size);
        }
        let mut c = load(&[])?;
        c.insert_text_native(0, 0, 0, "한글")?;
        let id = format::families().iter().position(|v| v == name).unwrap();
        format::edit(
            &mut c,
            0,
            None,
            Action {
                a: 16,
                b: id as u32,
                index: 6,
                ..Default::default()
            },
        )?;
        let c = load(&serialize(&c, 0, true)?)?;
        assert!(c
            .document()
            .doc_info
            .font_faces
            .iter()
            .flatten()
            .any(|f| f.name == name && f.alt_type == 2));
        let svg =
            c.render_page_svg_layer_with_profile_native(0, rhwp::paint::RenderProfile::Print)?;
        let out = paint(&svg);
        assert_eq!(
            out.matches("<path transform=\"translate(").count(),
            2,
            "{name}"
        );
        roxmltree::Document::parse(&out)?;
        let (pixels, _) = layout::render(&c, 0, 100)?;
        assert!(!pixels.is_empty());
        assert!(layout::pdf(&c)?.starts_with(b"%PDF"));
    }
    Ok(())
}

#[test]
#[ignore = "requires licensed HFT files in HWP_FONTS"]
fn outline_indexes() -> Result<()> {
    for name in ["한양견고딕", "한양견명조", "한양중고딕"] {
        let face = &installed()[name];
        assert!(face.outline_only());
        assert!(face.select(16, '가').is_none());
        let mut c = load(&[])?;
        c.insert_text_native(0, 0, 0, "한글")?;
        let id = format::families().iter().position(|f| f == name).unwrap();
        format::edit(
            &mut c,
            0,
            None,
            Action {
                a: 16,
                b: id as u32,
                index: 6,
                ..Default::default()
            },
        )?;
        for xml in [false, true] {
            let reopened = load(&serialize(&c, 0, xml)?)?;
            let report = layout::font_report(&reopened);
            assert!(report.contains(&format!("{name} [HFT]")), "{report}");
            if face.contours.is_empty() {
                assert!(report.contains("윤곽선 대체"), "{report}");
            } else {
                assert_eq!(face.contours.len(), 2350);
                let tag = format!(r#" font-family="{name}" font-size="16" x="4" y="20""#);
                let run = draw(&tag, "한글", installed()).unwrap();
                assert!(
                    run.contains("translate(1000 0)") && run.contains(&face.contours[&'글'].path)
                );
                assert!(draw(&tag, "한A", installed()).is_none());
                let mut alpha = [0; 56 * 56];
                let render = |p, cap| unsafe {
                    renku_preview(name.as_ptr(), name.len(), "한".as_ptr(), 3, 56, p, cap)
                };
                assert_eq!(render(alpha.as_mut_ptr(), 10), 0);
                assert_eq!(render(alpha.as_mut_ptr(), alpha.len()), 56);
                assert!(alpha.iter().any(|a| (1..255).contains(a)));
                let path = paint(&reopened.render_page_svg_native(0)?).into_owned();
                assert!(path.contains(&face.contours[&'한'].path), "{name}");
                assert!(face.contours[&'한']
                    .coverage(30)
                    .unwrap()
                    .iter()
                    .any(|v| *v != 0));
            }
            assert!(layout::pdf(&reopened)?.starts_with(b"%PDF"));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires local Hanword contour samples"]
fn hanword_outline_print() -> Result<()> {
    let root = std::path::PathBuf::from(std::env::var("RENKU_HFT_PRINT")?);
    let doc = load(&fs::read(root.join("actual.HWPX"))?)?;
    let svg =
        doc.render_page_svg_layer_with_profile_native(0, rhwp::paint::RenderProfile::Print)?;
    fs::write(root.join("actual.svg"), &svg)?;
    let pdf = layout::pdf(&doc)?;
    assert!(pdf.windows(6).any(|s| s == b"/Type3"));
    assert!(pdf.windows(10).any(|s| s == b"/ToUnicode"));
    fs::write(root.join("rendered.pdf"), pdf)?;
    let mixed = svg.replace("</svg>", r#"<image x="4" y="8"/></svg>"#);
    assert!(type3::export(&[mixed]).is_none());
    let result = paint(&svg);
    for key in ["한양견고딕", "한양견명조", "한양중고딕"] {
        let face = &installed()[key];
        for c in "가나다한글시험".chars() {
            assert!(result.contains(&face.contours[&c].path), "{key} {c}");
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires original HFT in HWP_FONTS"]
fn raw_outline_has_no_external_paths() -> Result<()> {
    for base in ["HGGGT", "HGGMJ", "HGJGT"] {
        let raw = std::env::split_paths(&std::env::var_os("HWP_FONTS").unwrap())
            .find_map(|p| fs::read(p.join(format!("{base}.HFT"))).ok())
            .ok_or("missing original")?;
        let face = parse(&raw).unwrap();
        assert!(face.outline_only() && face.contours.is_empty());
    }
    Ok(())
}
