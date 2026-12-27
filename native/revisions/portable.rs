// A typed RDF resource in the package graph. The data URI is self-contained:
// readers never dereference a URL. Keep unrelated triples byte-for-byte.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use review_styles::Edge;
pub(super) const RDF: &str = "META-INF/container.rdf";
pub(super) const META: &str = "RenkuHWP.FormatHistory.v3";
const NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const TYPE: &str = "urn:renkuhwp:FormatHistory:v3";
const URI: &str = "data:application/vnd.renkuhwp.format-history+zlib;base64,";
const LIMIT: usize = 16 << 20;
const ERROR: &str = "변경 이력 데이터가 손상되었거나 너무 큽니다.";

pub(super) fn pack(edges: &[Edge]) -> Result<String> {
    let data = serde_json::to_vec(edges)?;
    if data.len() > LIMIT {
        return Err(ERROR.into());
    }
    let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
    z.write_all(blake3::hash(&data).as_bytes())?;
    z.write_all(&data)?;
    Ok(STANDARD.encode(z.finish()?))
}
pub(super) fn unpack(text: &str) -> Result<Vec<Edge>> {
    let bytes = STANDARD.decode(text.trim())?;
    let mut raw = Vec::new();
    ZlibDecoder::new(bytes.as_slice())
        .take((LIMIT + 33) as u64)
        .read_to_end(&mut raw)?;
    if raw.len() <= 32
        || raw.len() > LIMIT + 32
        || raw[..32] != *blake3::hash(&raw[32..]).as_bytes()
    {
        return Err(ERROR.into());
    }
    let rows: Vec<Edge> = serde_json::from_slice(&raw[32..])?;
    if rows.iter().any(|(a, b, name, _, _, _)| {
        !(16..=48).contains(&a.len())
            || !(16..=48).contains(&b.len())
            || name.chars().any(char::is_control)
    }) {
        return Err(ERROR.into());
    }
    Ok(rows)
}
fn ours(n: roxmltree::Node) -> bool {
    n.has_tag_name((NS, "Description"))
        && n.attribute((NS, "about"))
            .is_some_and(|s| s.starts_with(URI))
        && n.children()
            .any(|c| c.has_tag_name((NS, "type")) && c.attribute((NS, "resource")) == Some(TYPE))
}
pub(super) fn values(xml: &str) -> Result<Vec<String>> {
    if !xml.contains(TYPE) {
        return Ok(vec![]);
    }
    let d = Document::parse(xml)?;
    Ok(d.root_element()
        .children()
        .filter(|n| ours(*n))
        .filter_map(|n| {
            n.attribute((NS, "about"))?
                .strip_prefix(URI)
                .map(str::to_owned)
        })
        .collect())
}
pub(super) fn update(xml: &str, value: Option<&str>) -> Result<String> {
    let d = Document::parse(xml)?;
    let root = d.root_element();
    let mut edits = root
        .children()
        .filter(|n| ours(*n))
        .map(|n| (n.range(), String::new()))
        .collect::<Vec<_>>();
    if let Some(v) = value {
        let tag = format!(
            r#"<rdf:Description xmlns:rdf="{NS}" rdf:about="{URI}{v}"><rdf:type rdf:resource="{TYPE}"/></rdf:Description>"#
        );
        let range = root.range();
        if let Some(i) = xml[range.clone()].rfind("</") {
            let pos = range.start + i;
            edits.push((pos..pos, tag));
        } else if xml[range.clone()].ends_with("/>") {
            let name = xml[range.clone()]
                .trim_start_matches('<')
                .split([' ', '/', '\t', '\n', '\r'])
                .next()
                .ok_or(ERROR)?;
            edits.push((range.end - 2..range.end, format!(">{tag}</{name}>")));
        }
    }
    replace(xml, edits)
}
