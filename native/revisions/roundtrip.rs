// A file round trip may renumber every local ID and truncate seconds.
// Identify format changes by their author, minute, old style and text
// intervals. Never guess between indistinguishable changes.
use super::*;

pub(super) type Links = BTreeMap<u32, u32>;
pub(super) struct Index {
    key: String,
    ids: Vec<u32>,
}
fn add(h: &mut blake3::Hasher, v: &str) {
    h.update(v.as_bytes());
    h.update(&[0]);
}

pub(super) fn style(n: roxmltree::Node) -> String {
    let mut h = blake3::Hasher::new();
    for child in n.descendants().filter(|v| v.is_element()) {
        add(&mut h, child.tag_name().name());
        let mut attrs = child
            .attributes()
            .filter(|a| a.name() != "id")
            .map(|a| (a.name(), a.value()))
            .collect::<Vec<_>>();
        attrs.sort_unstable();
        for (k, v) in attrs {
            add(&mut h, k);
            add(&mut h, v)
        }
    }
    h.finalize().to_hex().to_string()
}

pub(super) fn index(header: &Document, parts: &Parts) -> Option<Index> {
    let mut names = BTreeMap::new();
    let mut shapes = BTreeMap::new();
    let mut rows = BTreeMap::new();
    for n in header.descendants().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "trackChangeAuthor" => {
                names.insert(n.attribute("id")?, n.attribute("name")?);
            }
            "charPr" | "paraPr" => {
                shapes.insert((n.has_tag_name("paraPr"), n.attribute("id")?), style(n));
            }
            _ => {}
        }
    }
    for n in header
        .descendants()
        .filter(|n| n.has_tag_name("trackChange"))
    {
        let para = match n.attribute("type")? {
            "CharShape" => false,
            "ParaShape" => true,
            _ => continue,
        };
        let id = n.attribute("id")?.parse::<u32>().ok()?;
        let old = n.attribute(if para { "parashapeID" } else { "charshapeID" })?;
        let mut h = blake3::Hasher::new();
        for value in [
            n.attribute("type")?,
            *names.get(n.attribute("authorID")?)?,
            n.attribute("date")?.get(..16)?,
            shapes.get(&(para, old))?.as_str(),
        ] {
            add(&mut h, value)
        }
        if rows.insert(id, h).is_some() {
            return None;
        }
    }
    if rows.len() < 2 {
        return None;
    }
    let mut body = locations(parts, &mut rows)?;
    let mut sorted = BTreeMap::new();
    for (id, h) in rows {
        if sorted.insert(*h.finalize().as_bytes(), id).is_some() {
            return None;
        }
    }
    for k in sorted.keys() {
        body.update(k);
    }
    Some(Index {
        key: body.finalize().to_hex().to_string(),
        ids: sorted.into_values().collect(),
    })
}

pub(super) fn locations(
    parts: &Parts,
    rows: &mut BTreeMap<u32, blake3::Hasher>,
) -> Option<blake3::Hasher> {
    let mut body = blake3::Hasher::new();
    let mut sections = 0;
    for (path, xml) in parts
        .iter()
        .filter(|(k, _)| k.starts_with("Contents/section"))
    {
        sections += 1;
        add(&mut body, path);
        let doc = Document::parse(xml).ok()?;
        let mut pos = 0u64;
        let mut spans: BTreeMap<u32, Vec<(u64, u64)>> = BTreeMap::new();
        for n in doc.descendants() {
            if n.has_tag_name("p") {
                body.update(&[0]);
                pos += 1;
            }
            if !n.is_text() || !n.parent_element()?.has_tag_name("t") {
                continue;
            }
            let text = n.text()?;
            body.update(text.as_bytes());
            if text.is_empty() {
                continue;
            }
            for (tag, attr) in [("p", "paraTcId"), ("run", "charTcId")] {
                if let Some(raw) = n
                    .ancestors()
                    .find(|p| p.has_tag_name(tag))
                    .and_then(|p| p.attribute(attr))
                {
                    let intervals = spans.entry(raw.parse().ok()?).or_default();
                    if let Some(last) = intervals.last_mut().filter(|r| r.1 == pos) {
                        last.1 += text.len() as u64;
                    } else {
                        intervals.push((pos, pos + text.len() as u64));
                    }
                }
            }
            pos += text.len() as u64;
        }
        for (id, intervals) in spans {
            let h = rows.get_mut(&id)?;
            add(h, path);
            for (start, end) in intervals {
                h.update(&start.to_le_bytes());
                h.update(&end.to_le_bytes());
            }
        }
    }
    if sections == 0 {
        return None;
    }
    Some(body)
}

impl Index {
    pub(super) fn encode(&self, links: &Links) -> Option<String> {
        let ranks: BTreeMap<_, _> = self
            .ids
            .iter()
            .enumerate()
            .map(|(i, k)| (*k, i as u32))
            .collect();
        let mut edges = Links::new();
        for (id, old) in links {
            edges.insert(*ranks.get(id)?, *ranks.get(old)?);
        }
        serde_json::to_string(&(self.checksum(&edges), edges)).ok()
    }
    fn checksum(&self, edges: &Links) -> String {
        let mut h = blake3::Hasher::new();
        h.update(self.key.as_bytes());
        for (id, old) in edges {
            h.update(&id.to_le_bytes());
            h.update(&old.to_le_bytes());
        }
        format!("v2-{}", h.finalize().to_hex())
    }
    pub(super) fn decode(&self, data: &str) -> Option<Links> {
        let (key, edges) = serde_json::from_str::<(String, Links)>(data).ok()?;
        if key != self.checksum(&edges) || edges.is_empty() {
            return None;
        }
        let mut out = Links::new();
        for (id, old) in edges {
            out.insert(*self.ids.get(id as usize)?, *self.ids.get(old as usize)?);
        }
        Some(out)
    }
}
