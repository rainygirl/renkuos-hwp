// The picker keeps the source code alongside its Unicode scalar. Distinct
// HNC codes can select the same glyph and must not be reverse mapped.
#[no_mangle]
pub extern "C" fn renku_character(table: u32, code: u32) -> u32 {
    let Ok(n) = u16::try_from(code) else { return 0 };
    if (32..=126).contains(&n) {
        return code;
    }
    match table {
        2 => {
            // Complete contiguous runs anchored by rHWP's HWP3 samples.
            match n {
                0x2c40..=0x2c4d => return 0x3260 + code - 0x2c40,
                0x2e01..=0x2e09 => return 0x2460 + code - 0x2e01,
                0x2e0a..=0x2e12 => return 0xf0289 + code - 0x2e0a,
                _ => {}
            }
            // Values above D3BD in rHWP's Johab symbol fallback can also
            // denote legacy non-HNC encoded hanja. Only accept modern
            // syllables or isolated jamo in the high-bit region.
            let mut c = rhwp::parser::hwp3::johab::decode_johab(n);
            if n >= 0x8000 && !matches!(c,'가'..='힣'|'ㄱ'..='ㆎ') {
                c = match n {
                    0x87c1 => 'ᆞ',
                    _ => return 0,
                };
            }
            if c == '?' || c.is_control() || c == '\u{fffd}' {
                0
            } else {
                c as u32
            }
        }
        3 => {
            if n == 0xa2e8 {
                return 0x327e;
            } // KS X 1001:2002 postal mark
            let bytes = n.to_be_bytes();
            if !bytes.iter().all(|b| (0xa1..=0xfe).contains(b)) {
                return 0;
            }
            let Some(s) =
                encoding_rs::EUC_KR.decode_without_bom_handling_and_without_replacement(&bytes)
            else {
                return 0;
            };
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => c as u32,
                _ => 0,
            }
        }
        _ => 0,
    }
}

#[test]
fn character_codes() {
    for (table, n, c) in [
        (2, 0x37c0, '\u{f03ef}'),
        (2, 0x36e7, '①'),
        (2, 0x3013, '\u{f0806}'),
        (2, 0x8861, '가'),
        (2, 0x3446, '→'),
        (3, 0xb0a1, '가'),
        (3, 0xcaa1, '伽'),
        (3, 0xa8e7, '①'),
    ] {
        assert_eq!(renku_character(table, n), c as u32, "{table} {n:x}");
    }
    assert_eq!(renku_character(3, 0xffff), 0);
    for table in [2, 3] {
        let v: Vec<_> = (0x80..=0xffff)
            .filter_map(|n| char::from_u32(renku_character(table, n)).filter(|&c| c != '\0'))
            .collect();
        if table == 3 {
            assert_eq!(v.len(), 8227);
        }
        assert_eq!(
            v.iter().filter(|&&c| ('가'..='힣').contains(&c)).count(),
            if table == 2 { 11172 } else { 2350 }
        );
    }
}
#[test]
fn private_symbols_roundtrip() -> super::Result<()> {
    let mut doc = super::load(&[])?;
    let s = "가\u{f0000}\u{f0288}\u{f03ef}\u{f0806}\u{f0855}①伽";
    doc.insert_text_native(0, 0, 0, s)?;
    for xml in [true, false] {
        let read = super::load(&super::serialize(&doc, 0, xml)?)?;
        assert_eq!(read.document().sections[0].paragraphs[0].text, s);
    }
    Ok(())
}

#[test]
fn compatibility_catalog() -> super::Result<()> {
    use std::collections::BTreeSet;
    let mut catalog = BTreeSet::new();
    for line in include_str!("Characters.h")
        .lines()
        .filter(|l| l.contains("Range(\"한글 호환 ·"))
    {
        let mut hex = line
            .split("0x")
            .skip(1)
            .map(|x| u32::from_str_radix(&x[..5], 16).unwrap());
        for n in hex.next().unwrap()..=hex.next().unwrap() {
            assert!(catalog.insert(n), "duplicate U+{n:X}");
        }
    }
    assert_eq!(catalog.len(), 1742);
    for family in ["HANBatang", "HANDotum"] {
        let Ok(bytes) = std::fs::read(format!("fonts/hcr/{family}.ttf")) else {
            continue;
        };
        let face = ttf_parser::Face::parse(&bytes, 0)?;
        for n in 0xf0000..=0xffffd {
            assert_eq!(
                face.glyph_index(char::from_u32(n).unwrap()).is_some(),
                catalog.contains(&n),
                "{family} U+{n:X}"
            );
        }
    }
    let symbols: String = catalog.into_iter().filter_map(char::from_u32).collect();
    let mut doc = super::load(&[])?;
    doc.insert_text_native(0, 0, 0, &symbols)?;
    for xml in [true, false] {
        let read = super::load(&super::serialize(&doc, 0, xml)?)?;
        assert_eq!(read.document().sections[0].paragraphs[0].text, symbols);
    }
    assert_eq!(renku_character(2, 0x343a), '★' as u32);
    assert_eq!(renku_character(3, 0xa1de), '◇' as u32);
    Ok(())
}

#[path = "hnc_data.rs"]
mod data;

// Indexes in the character picker have a separate space for sequences.
// Only Unicode scalars cross the document boundary.
fn old_jamo(n: u16) -> Option<[u16; 3]> {
    use data::*;
    if n < 0x8000 {
        return None;
    }
    let l = ((n >> 10) & 31) as usize;
    let v = ((n >> 5) & 31) as usize;
    let t = (n & 31) as usize;
    if v == 0 {
        let i = l * 32 + t;
        if let Some(&a) = JAMO.get(i) {
            return Some([a, 0, 0]);
        }
        return COMPOUND.get(i - JAMO.len()).copied();
    }
    if v == 1 {
        return None;
    }
    let (a, b, c) = (LEAD[l], VOWEL[v], TAIL[t]);
    if v == 2 {
        return match (a, c) {
            (0, 0) => None,
            (0, z) => Some([z, 0, 0]),
            (x, 0) => Some([x, 0, 0]),
            _ => None,
        };
    }
    if b == 0 {
        return None;
    }
    if a == 0 && c == 0 {
        return Some([b, 0, 0]);
    }
    Some([if a == 0 { 0x115f } else { a }, b, c])
}

fn hanyang(code: u32) -> Option<[u16; 3]> {
    // rHWP 0.9.3 also parsed the obsolete values after KTUG's %%% comments.
    match code {
        0xe230 => return Some([0x1102, 0x117a, 0]),
        0xe231 => return Some([0x1102, 0x117a, 0x11a8]),
        0xe232 => return Some([0x1102, 0x117a, 0x11c2]),
        0xe95c => return Some([0x1109, 0x1173, 0x11f2]),
        0xf4c7 => return Some([0x1112, 0x117c, 0x11f9]),
        _ => {}
    }
    let chars = rhwp::renderer::pua_oldhangul::map_pua_old_hangul(char::from_u32(code)?)?;
    if chars.len() > 3 {
        return None;
    }
    let mut a = [0; 3];
    for (x, c) in a.iter_mut().zip(chars) {
        *x = *c as u16
    }
    Some(a)
}
#[no_mangle]
pub extern "C" fn renku_jamo(id: u32) -> u64 {
    let seq = match id >> 16 {
        0x11 => hanyang(id & 65535),
        0x12 => old_jamo(id as u16),
        _ => None,
    };
    seq.map_or(0, |[a, b, c]| {
        a as u64 | ((b as u64) << 16) | ((c as u64) << 32)
    })
}

#[test]
fn old_hangul_catalog() -> super::Result<()> {
    assert_eq!(old_jamo(0xd3c5), Some([0x1112, 0x119e, 0x11ab]));
    assert_eq!(renku_jamo(0x12d3c5), renku_jamo(0x11f53a));
    assert_eq!(old_jamo(0x87c1), Some([0x119e, 0, 0]));
    assert_eq!(old_jamo(0x8000), Some([0x3131, 0, 0]));
    assert_eq!(old_jamo(0xa414), Some([0x1100, 0x1161, 0x11e7]));
    assert_eq!(old_jamo(0x8020), None);
    for line in include_str!("../tests/hypua2jamocomposed.txt")
        .lines()
        .filter(|s| s.starts_with("U+"))
    {
        let mut parts = line
            .split('%')
            .next()
            .unwrap()
            .split_whitespace()
            .filter_map(|s| u16::from_str_radix(s.strip_prefix("U+")?, 16).ok());
        let key = parts.next().unwrap();
        let mut expected = [0; 3];
        for (i, n) in parts.enumerate() {
            expected[i] = n;
        }
        assert_eq!(
            hanyang(key as u32).unwrap_or_default(),
            expected,
            "U+{key:04X}"
        );
    }
    let mut rows = vec![];
    for n in 0xe000..=0xf8ff {
        if let Some(a) = hanyang(n) {
            rows.push(
                a.into_iter()
                    .filter(|&v| v != 0)
                    .map(|v| char::from_u32(v as u32).unwrap())
                    .collect::<String>(),
            );
        }
    }
    assert_eq!(rows.len(), 5660);
    let mut doc = super::load(&[])?;
    let lines: Vec<_> = rows.chunks(120).map(|r| r.join(" ")).collect();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            doc.split_paragraph_native(0, i - 1, lines[i - 1].chars().count(), None)?;
        }
        doc.insert_text_native(0, i, 0, line)?;
    }
    for xml in [false, true] {
        let data = super::serialize(&doc, 0, xml)?;
        if let Some(dir) = std::env::var_os("RENKU_JAMO_FIXTURES") {
            std::fs::write(
                std::path::PathBuf::from(dir).join(if xml { "jamo32.hwpx" } else { "jamo32.hwp" }),
                &data,
            )?;
        }
        let read = super::load(&data)?;
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(read.document().sections[0].paragraphs[i].text, *line);
        }
    }
    Ok(())
}

#[test]
fn hnc_extensions() {
    let mut counts = [0; 3];
    for n in 0x8000..=0xffff {
        if renku_character(2, n) != 0 {
            continue;
        }
        let seq = renku_jamo(0x120000 + n);
        if seq == 0 {
            continue;
        }
        let k = if seq <= 65535 {
            0
        } else if (seq >> 16) & 65535 == 0x119e {
            1
        } else {
            2
        };
        counts[k] += 1;
        for u in [seq & 65535, (seq >> 16) & 65535, (seq >> 32) & 65535] {
            assert!(
                matches!(u,0|0x1100..=0x11ff|0x3130..=0x318f|0xa960..=0xa97f|0xd7b0..=0xd7ff),
                "{n:x} {u:x}"
            );
        }
    }
    assert_eq!(counts, [328, 1047, 14718]);
    assert_eq!(renku_character(2, 0x2c4d), '㉭' as u32);
    assert_eq!(renku_character(2, 0x2e09), '⑨' as u32);
    assert_eq!(renku_character(2, 0x2e0c), 0xf028b);
}

#[test]
fn desktop_probes() -> super::Result<()> {
    let mut count = 0;
    for entry in std::fs::read_dir("desktop/probes")? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("hwp") {
            continue;
        }
        let doc = rhwp::parser::hwp3::parse_hwp3(&std::fs::read(&path)?)?;
        let p = &doc.sections[0].paragraphs;
        assert!(
            p[0].text.starts_with("#343A[★] #4000[伽] #8861[가]"),
            "{:?} {:?}",
            path,
            p[0].text
        );
        let expected = match path.file_stem().unwrap().to_str().unwrap() {
            "basic-5000" => 0x318,
            "letters-0080" => 0xf80,
            "hanja-7318" => 0xce8,
            "basic-4000" | "symbols-3000" | "syllables-8000" => 4095,
            _ => 4096,
        };
        assert_eq!(p.len(), (expected + 3usize).div_ceil(4), "{path:?}");
        count += 1;
    }
    assert_eq!(count, 17);
    Ok(())
}

#[no_mangle]
pub extern "C" fn renku_catalog_2022() -> *const std::ffi::c_char {
    concat!(include_str!("Hanword2022.tsv"), "\0")
        .as_ptr()
        .cast()
}

#[test]
fn hanword_2022_conversion_table() {
    let mut rows = include_str!("Hanword2022.tsv").split_terminator('\n');
    assert_eq!(rows.next(), Some("Hanword2022/1"));
    let mut map = std::collections::BTreeMap::new();
    for row in rows {
        let (key, text) = row.split_once('\t').unwrap();
        let code = u16::from_str_radix(key, 16).unwrap();
        assert!(code >= 128 && (1..=3).contains(&text.chars().count()));
        assert!(!text.chars().any(char::is_control));
        assert!(map.insert(code, text).is_none());
    }
    assert_eq!(map.len(), 52083);
    assert_eq!(map.range(0x5318..0x8000).count(), 11139);
    assert_eq!(map[&0x5318], "仮");
    assert_eq!(map[&0x5591], "⺕");
    assert_eq!(map[&0x8861], "가");
    assert_eq!(map[&0xffff], "ᅘᆡᇰ");
    assert!(!map.contains_key(&0x7d98));
}

#[test]
fn supplementary_hanja_beside_old_hangul() -> super::Result<()> {
    let mut core = super::load(&[])?;
    let s = "𠡐ᄒᆞᆫ仮";
    core.insert_text_native(0, 0, 0, s)?;
    for xml in [true, false] {
        let data = super::serialize(&core, 0, xml)?;
        let read = super::load(&data)?;
        assert_eq!(read.document().sections[0].paragraphs[0].text, s);
    }
    Ok(())
}

// Run with native/test-width.sh so the host uses the ARM64 width adjustment.
#[test]
#[ignore = "requires the RenkuHWP rHWP build wrapper"]
fn supplementary_hanja_advance() -> super::Result<()> {
    if std::env::var_os("RENKU_TEST_CJK_WIDTH").is_none() {
        return Ok(());
    }
    let mut core = super::load(&[])?;
    core.insert_text_native(0, 0, 0, "𠡐ᄒᆞᆫ仮")?;
    let svg = core.render_page_svg_native(0)?;
    let tree = roxmltree::Document::parse(&svg)?;
    let positions: Vec<_> = tree
        .descendants()
        .filter(|node| node.has_tag_name("text"))
        .map(|node| node.attribute("x").unwrap().parse::<f64>().unwrap())
        .collect();
    assert_eq!(positions.len(), 3);
    assert!(
        (positions[1] - positions[0] - 40.0 / 3.0).abs() < 0.2,
        "{positions:?}"
    );
    Ok(())
}
