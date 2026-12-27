// Hancom OWPML: mapping table entries live in header.xml, paired ranges
// inside hp:t. Never match a table's text against its containing paragraph.
use super::*;
use roxmltree::Document;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
type Parts = BTreeMap<String, String>;
const HEADER: &str = "Contents/header.xml";
mod history;
mod memo;
mod portable;
mod review_styles;
mod roundtrip;
fn parts(bytes: &[u8]) -> Result<Parts> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut map = Parts::new();
    let mut limit = 96u64 << 20;
    for i in 0..z.len() {
        let f = z.by_index(i)?;
        let name = f.name()?.into_owned();
        if name != HEADER && !(name.starts_with("Contents/section") && name.ends_with(".xml")) {
            continue;
        }
        limit = limit.checked_sub(f.size()).ok_or("검토 XML 크기 초과")?;
        let mut xml = String::new();
        let n = f.size();
        f.take(n + 1).read_to_string(&mut xml)?;
        if xml.len() as u64 != n {
            return Err("검토 XML 크기 오류".into());
        }

        map.insert(name, xml);
    }
    if let Some(h) = map.remove(HEADER) {
        let rows = memo::take(&mut map)?;
        let restored = history::restore(&mut z, &h, &map, rows)?;
        map.insert(HEADER.into(), restored);
    }
    Ok(map)
}
pub(super) fn rewrite(bytes: &[u8], updates: &Parts) -> Result<Vec<u8>> {
    rewrite_assets(bytes, updates, &BTreeMap::new())
}
fn rewrite_assets(
    bytes: &[u8],
    updates: &Parts,
    assets: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<u8>> {
    let merged;
    let updates = if !updates.contains_key(HEADER) {
        let mut complete = parts(bytes)?;
        complete.extend(updates.clone());
        merged = complete;
        &merged
    } else {
        updates
    };
    let mut src = zip::ZipArchive::new(Cursor::new(bytes))?;
    let (extra, history) = history::prepare(&mut src, updates)?;
    let mut dst = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let f = src.by_index_raw(i)?;
        if matches!(f.name()?.as_ref(), "RenkuHWPReview" | history::FILE) {
            continue;
        }
        if let Some(xml) = extra
            .get(f.name()?.as_ref())
            .or(updates.get(f.name()?.as_ref()))
        {
            dst.start_file(
                f.name()?,
                zip::write::SimpleFileOptions::default().compression_method(f.compression()),
            )?;
            dst.write_all(xml.as_bytes())?;
        } else {
            dst.raw_copy_file(f)?;
        }
    }
    if let Some(data) = history {
        dst.start_file(history::FILE, zip::write::SimpleFileOptions::default())?;
        dst.write_all(data.as_bytes())?;
    }
    for (name, data) in assets {
        dst.start_file(name.clone(), zip::write::SimpleFileOptions::default())?;
        dst.write_all(data)?;
    }
    Ok(dst.finish()?.into_inner())
}
fn replace(xml: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> Result<String> {
    edits.sort_by_key(|e| e.0.start);
    let mut out = String::new();
    let mut pos = 0;
    for (range, text) in edits {
        out.push_str(xml.get(pos..range.start).ok_or("겹치는 변경 범위")?);
        out.push_str(&text);
        pos = range.end;
    }
    out.push_str(&xml[pos..]);
    Ok(out)
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn diff(a: &str, b: &str) -> (usize, usize, String) {
    let head = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let (l, r) = (a.chars().count() - head, b.chars().count() - head);
    let tail = a
        .chars()
        .rev()
        .zip(b.chars().rev())
        .take(l.min(r))
        .take_while(|(a, b)| a == b)
        .count();
    (
        head,
        head + r - tail,
        a.chars().skip(head).take(l - tail).collect(),
    )
}
fn runs<'a, 'b>(p: roxmltree::Node<'a, 'b>) -> Vec<roxmltree::Node<'a, 'b>> {
    p.children()
        .filter(|n| n.has_tag_name("run"))
        .flat_map(|r| r.children().filter(|t| t.has_tag_name("t")))
        .collect()
}
fn plain(p: roxmltree::Node) -> String {
    runs(p)
        .iter()
        .flat_map(|t| {
            t.children()
                .filter(|v| v.is_text())
                .filter_map(|v| v.text())
        })
        .collect()
}
#[derive(Default)]
struct Changes {
    author: u32,
    count: usize,
    entries: String,
}
impl Changes {
    fn pair(&mut self, delete: bool) {
        let author = self.author;
        self.count += 1;
        let n = self.count;
        let (kind, hide) = if delete { ("Delete", 1) } else { ("Insert", 0) };
        let date = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        self.entries += &format!(
            r#"<hh:trackChange type="{kind}" date="{date}" authorID="{author}" hide="{hide}" id="{n}"/>"#
        );
    }
}
#[cfg(test)]
pub fn annotate(bytes: &[u8], base: &[u8]) -> Result<Vec<u8>> {
    if !bytes.starts_with(b"PK") {
        return binary::save(bytes, base, &[], "RenkuHWP");
    }
    authors::save(bytes, base, &[], "RenkuHWP")
}
pub mod authors;
mod flow;
// Ask rHWP to project the accepted and rejected document independently.
// This also handles nested ranges and hidden paragraph terminators.
pub fn projections(bytes: &[u8]) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
    if !bytes.starts_with(b"PK") {
        return binary::projections(bytes);
    }
    let map = parts(bytes)?;
    let Some(h) = map.get(HEADER) else {
        return Ok(None);
    };
    if !h.contains("trackChange") {
        return Ok(None);
    }
    let doc = Document::parse(h)?;
    if !doc.descendants().any(|n| n.has_tag_name("trackChange")) {
        return Ok(None);
    }
    Ok(Some((
        authors::resolve(bytes, None, true)?,
        authors::resolve(bytes, None, false)?,
    )))
}
pub mod binary;
#[test]
fn tracked_text() {
    for xml in [true, false] {
        let mut c = load(&[]).unwrap();
        update(&mut c, 0, None, "첫째 원문 & 글\n삭제함\n끝", &[]).unwrap();
        let base = serialize(&c, 0, xml).unwrap();
        update(&mut c, 0, None, "첫째 수정 & 글\n삭제\n끝 추가", &[]).unwrap();
        let now = serialize(&c, 0, xml).unwrap();
        let marked = annotate(&now, &base).unwrap();
        let (yes, no) = projections(&marked).unwrap().unwrap();
        assert_eq!(
            body(&load(&yes).unwrap(), 0).unwrap().0,
            body(&c, 0).unwrap().0
        );
        assert_eq!(
            body(&load(&no).unwrap(), 0).unwrap().0,
            body(&load(&base).unwrap(), 0).unwrap().0
        );
        assert!(projections(&yes).unwrap().is_none());
    }
}
