// Read legacy 0.28 styles, and share predecessor recovery with v3.
use super::*;
use roundtrip::Links;
use std::collections::BTreeSet;
const PREFIX: &str = "RH28_";
const BAD: &str = "이전 서식과 변경 내역이 일치하지 않습니다.";
pub(super) fn identity(kind: &str, author: &str, date: &str) -> Option<blake3::Hasher> {
    let mut h = blake3::Hasher::new();
    for s in [kind, author, date.get(..16)?] {
        h.update(s.as_bytes());
        h.update(&[0]);
    }
    Some(h)
}
pub(super) fn key(h: &blake3::Hasher) -> String {
    h.finalize().to_hex()[..16].to_string()
}
pub(super) fn keys(d: &Document, parts: &Parts, legacy: bool) -> Option<BTreeMap<u32, String>> {
    let mut authors = BTreeMap::new();
    for n in d
        .descendants()
        .filter(|n| n.has_tag_name("trackChangeAuthor"))
    {
        authors.insert(n.attribute("id")?, n.attribute("name")?);
    }
    let mut base = BTreeMap::new();
    let mut shapes = BTreeMap::new();
    for n in d
        .descendants()
        .filter(|n| n.has_tag_name("charPr") || n.has_tag_name("paraPr"))
    {
        shapes.insert(
            (n.has_tag_name("paraPr"), n.attribute("id")?),
            roundtrip::style(n),
        );
    }
    let mut rows = BTreeMap::new();
    for n in d.descendants().filter(|n| n.has_tag_name("trackChange")) {
        let kind = n.attribute("type")?;
        if !matches!(kind, "ParaShape" | "CharShape") {
            continue;
        }
        let name = authors.get(n.attribute("authorID")?)?;
        let id = n.attribute("id")?.parse().ok()?;
        let h = identity(kind, name, n.attribute("date")?)?;
        let para = kind == "ParaShape";
        let shape = n.attribute(if para { "parashapeID" } else { "charshapeID" })?;
        base.insert(id, (key(&h), shapes.get(&(para, shape))?));
        rows.insert(id, h);
    }
    roundtrip::locations(parts, &mut rows)?;
    let mut seen = BTreeSet::new();
    let mut out = BTreeMap::new();
    let mut ranks = BTreeMap::new();
    for (id, h) in rows {
        let mut k = key(&h);
        // Predecessors without a live text range may have identical timestamps.
        // Distinguish them by original properties and occurrence within that group.
        let (plain, hash) = base.get(&id)?;
        if !legacy && plain == &k {
            let rank = ranks.entry((plain, hash)).or_insert(0usize);
            k = format!("{}:{}:{}", k, &hash[..16], rank);
            *rank += 1;
        }
        if !seen.insert(k.clone()) {
            return None;
        }
        out.insert(id, k);
    }
    Some(out)
}
fn append(
    xml: &str,
    list: roxmltree::Node,
    delta: i32,
    items: String,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> Result<()> {
    let count = list.children().filter(|n| n.is_element()).count() as i32 + delta;
    edits.push((
        list.attribute_node("itemCnt").ok_or(BAD)?.range_value(),
        count.to_string(),
    ));
    if !items.is_empty() {
        let pos = list.range().start + xml[list.range()].rfind("</").ok_or(BAD)?;
        edits.push((pos..pos, items));
    }
    Ok(())
}
pub(super) fn recover(xml: &str, parts: &Parts, backup: &[Edge]) -> Result<(String, Links)> {
    let d = Document::parse(xml)?;
    let mut links = Links::new();
    let list = d
        .descendants()
        .find(|n| n.has_tag_name("styles"))
        .unwrap_or(d.root_element());
    let mut styles = vec![];
    let mut suffix = true;
    for n in list.children().filter(|n| n.is_element()).rev() {
        let Some(code) = n.attribute("engName").and_then(|s| s.strip_prefix(PREFIX)) else {
            if styles.is_empty() && backup.is_empty() {
                suffix = false;
            }
            continue;
        };
        let Some((number, name)) = n
            .attribute("name")
            .and_then(|s| s.strip_prefix("검토 "))
            .and_then(|s| s.split_once(' '))
        else {
            break;
        };
        if number.parse::<u32>().is_err() {
            break;
        }
        styles.push((n, code, name));
    }
    if styles.is_empty() && backup.is_empty() {
        return Ok((xml.into(), links));
    }
    // Do not remove user-applied definitions or shift existing style indices.
    let reserved: BTreeSet<_> = styles
        .iter()
        .filter_map(|(n, _, _)| n.attribute("id"))
        .collect();
    let first = list.children().filter(|n| n.is_element()).count() - styles.len();
    suffix &= styles.iter().enumerate().all(|(i, (n, _, _))| {
        n.attribute("id").and_then(|a| a.parse::<usize>().ok())
            == Some(first + styles.len() - 1 - i)
    });
    suffix &= !list.children().any(|n| {
        n.attribute("nextStyleIDRef")
            .is_some_and(|a| reserved.contains(a))
            && !n.attribute("id").is_some_and(|a| reserved.contains(a))
    });
    for (k, v) in parts.iter().filter(|_| !styles.is_empty()) {
        if !k.starts_with("Contents/section") {
            continue;
        }
        if Document::parse(v)?.descendants().any(|n| {
            n.attribute("styleIDRef")
                .is_some_and(|s| reserved.contains(s))
        }) {
            suffix = false;
        }
    }
    let Some(ids) = keys(&d, parts, !styles.is_empty()) else {
        return Ok((xml.into(), links));
    };
    let mut reverse: BTreeMap<_, _> = ids.into_iter().map(|(id, k)| (k, id)).collect();
    let mut authors = BTreeMap::new();
    let mut last_author = 0u32;
    let mut last = 0u32;
    let mut edits = vec![];
    for n in d.descendants() {
        if n.has_tag_name("trackChangeAuthor") {
            let i = n.attribute("id").ok_or(BAD)?.parse::<u32>()?;
            last_author = last_author.max(i);
            authors.insert(n.attribute("name").unwrap_or_default(), i);
        }
        if n.has_tag_name("trackChange") {
            last = last.max(n.attribute("id").ok_or(BAD)?.parse()?);
        }
    }
    let mut records = String::new();
    let mut people = String::new();
    let (mut added, mut new_authors) = (0, 0);
    let mut pending = vec![];
    for (n, code, name) in &styles {
        let fields: Vec<_> = code.split('_').collect();
        let [target, old, time] = fields.as_slice() else {
            return Err(BAD.into());
        };
        let para = n.attribute("type") == Some("PARA");
        let shape = n
            .attribute(if para { "paraPrIDRef" } else { "charPrIDRef" })
            .ok_or(BAD)?
            .parse::<u32>()?;
        pending.push((para, Some(shape), *name, *target, *old, *time));
        if suffix {
            edits.push((n.range(), String::new()));
        } else {
            let a = n.attribute_node("engName").ok_or(BAD)?;
            edits.push((
                a.range_value(),
                format!(
                    "Review style {}",
                    n.attribute("id").ok_or(BAD)?.parse::<u32>()?
                ),
            ));
        }
    }
    if styles.is_empty() {
        let mut shapes = BTreeMap::new();
        for n in d
            .descendants()
            .filter(|n| n.has_tag_name("charPr") || n.has_tag_name("paraPr"))
        {
            let id = n.attribute("id").ok_or(BAD)?.parse::<u32>()?;
            shapes.insert((n.has_tag_name("paraPr"), roundtrip::style(n)), id);
        }
        for (target, old, name, time, para, hash) in backup {
            pending.push((
                *para,
                shapes.get(&(*para, hash.clone())).copied(),
                name.as_str(),
                target.as_str(),
                old.as_str(),
                time.as_str(),
            ));
        }
    }
    // Only restore an unreferenced predecessor if its successor still exists.
    let mut by_target = BTreeMap::new();
    for row in pending {
        if by_target.insert(row.3, row).is_some() {
            return Err(BAD.into());
        }
    }
    let mut ready = reverse
        .keys()
        .filter_map(|k| by_target.remove(k.as_str()))
        .collect::<Vec<_>>();
    while let Some((para, shape, name, target, old, time)) = ready.pop() {
        let id = reverse[target];
        let prior = if let Some(i) = reverse.get(old) {
            *i
        } else {
            let (kind, attr, element) = if para {
                ("ParaShape", "parashapeID", "paraPr")
            } else {
                ("CharShape", "charshapeID", "charPr")
            };
            let date = chrono::NaiveDateTime::parse_from_str(time, "%Y%m%d%H%M%S")?
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string();
            if key(&identity(kind, name, &date).ok_or(BAD)?) != old.split(':').next().ok_or(BAD)? {
                return Err(BAD.into());
            }
            let shape = shape.ok_or(BAD)?;
            if !d.descendants().any(|v| {
                v.has_tag_name(element)
                    && v.attribute("id").and_then(|s| s.parse().ok()) == Some(shape)
            }) {
                return Err(BAD.into());
            }
            let author = if let Some(a) = authors.get(name) {
                *a
            } else {
                last_author = last_author.checked_add(1).ok_or(BAD)?;
                authors.insert(name, last_author);
                new_authors += 1;
                let safe = escape(name).replace('"', "&quot;");
                people += &format!(
                    r#"<hh:trackChangeAuthor name="{safe}" mark="1" id="{last_author}"/>"#
                );
                last_author
            };
            last = last.checked_add(1).ok_or(BAD)?;
            added += 1;
            records += &format!(
                r#"<hh:trackChange type="{kind}" date="{date}" authorID="{author}" hide="0" id="{last}" {attr}="{shape}"/>"#
            );
            reverse.insert(old.to_owned(), last);
            if let Some(row) = by_target.remove(old) {
                ready.push(row);
            }
            last
        };
        if links.insert(id, prior).is_some() {
            return Err(BAD.into());
        }
    }
    if suffix && !styles.is_empty() {
        append(xml, list, -(styles.len() as i32), String::new(), &mut edits)?;
    }
    for (tag, count, items) in [
        ("trackChanges", added, records),
        ("trackChangeAuthors", new_authors, people),
    ] {
        if count > 0 {
            append(
                xml,
                d.descendants().find(|v| v.has_tag_name(tag)).ok_or(BAD)?,
                count,
                items,
                &mut edits,
            )?;
        }
    }
    Ok((replace(xml, edits)?, links))
}

// Successor and predecessor keys, reviewer, timestamp, paragraph flag,
// and a fingerprint of the old properties independent of their numeric ID.
pub(super) type Edge = (String, String, String, String, bool, String);
pub(super) fn backup(d: &Document, parts: &Parts, links: &Links) -> Option<Vec<Edge>> {
    let ids = keys(d, parts, false)?;
    let mut authors = BTreeMap::new();
    let mut shapes = BTreeMap::new();
    let mut changes = BTreeMap::new();
    for n in d.descendants().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "trackChangeAuthor" => {
                authors.insert(n.attribute("id")?, n.attribute("name")?);
            }
            "trackChange" => {
                changes.insert(n.attribute("id")?.parse::<u32>().ok()?, n);
            }
            "charPr" | "paraPr" => {
                shapes.insert(
                    (n.has_tag_name("paraPr"), n.attribute("id")?),
                    roundtrip::style(n),
                );
            }
            _ => {}
        }
    }
    let mut out = vec![];
    for (to, from) in links {
        let n = changes.get(from)?;
        let para = n.attribute("type") == Some("ParaShape");
        let name = authors.get(n.attribute("authorID")?)?;
        let shape = n.attribute(if para { "parashapeID" } else { "charshapeID" })?;
        let date =
            chrono::NaiveDateTime::parse_from_str(n.attribute("date")?, "%Y-%m-%dT%H:%M:%SZ")
                .ok()?;
        out.push((
            ids.get(to)?.clone(),
            ids.get(from)?.clone(),
            name.to_string(),
            date.format("%Y%m%d%H%M%S").to_string(),
            para,
            shapes.get(&(para, shape))?.clone(),
        ));
    }
    Some(out)
}
