// OWPML's charTcId and paraTcId each identify one revision. Only the
// additional predecessor edges belong in the package metadata.
use super::*;
const PACKAGE: &str = "Contents/content.hpf";
const PORTABLE: &str = "RenkuHWP.FormatHistory.v2";
const META: &str = "RenkuHWP.FormatHistory.v1";
pub(super) const FILE: &str = "META-INF/renku-format-history.json";
const ERROR: &str = "서식 변경 연결을 검증할 수 없습니다. 원본 파일을 확인하세요.";
type Links = BTreeMap<u32, u32>;
type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

fn read(z: &mut Archive<'_>, name: &str) -> Result<Option<String>> {
    if z.index_for_name(name).is_none() {
        return Ok(None);
    }
    let f = z.by_name(name)?;
    let size = f.size();
    if size > (if name == HEADER { 96 } else { 16 }) << 20 {
        return Err(ERROR.into());
    }
    let mut s = String::new();
    f.take(size + 1).read_to_string(&mut s)?;
    if s.len() as u64 != size {
        return Err(ERROR.into());
    }
    Ok(Some(s))
}

fn meta(n: roxmltree::Node<'_, '_>) -> bool {
    n.has_tag_name("meta")
        && matches!(n.attribute("name"), Some(META | PORTABLE | portable::META))
        && n.parent_element()
            .is_some_and(|p| p.has_tag_name("metadata"))
}

// Bind edges to the actual revisions, independent of XML prefixes,
// comments, attribute order and whitespace.
fn stamp(doc: &Document, links: &Links) -> Result<String> {
    let mut nodes = BTreeMap::new();
    for n in doc.descendants().filter(|n| n.has_tag_name("trackChange")) {
        let id = n.attribute("id").ok_or(ERROR)?.parse::<u32>()?;
        if nodes.insert(id, n).is_some() {
            return Err(ERROR.into());
        }
    }
    let mut checked = std::collections::BTreeSet::new();
    for &start in links.keys() {
        let mut path = std::collections::BTreeSet::new();
        let mut id = start;
        while let Some(&next) = links.get(&id) {
            if checked.contains(&id) {
                break;
            }
            if !path.insert(id) {
                return Err(ERROR.into());
            }
            id = next;
        }
        checked.extend(path);
    }
    let mut hash = blake3::Hasher::new();
    for (&id, &old) in links {
        let kind = nodes
            .get(&id)
            .and_then(|n| n.attribute("type"))
            .ok_or(ERROR)?;
        let shape = match kind {
            "CharShape" => "charshapeID",
            "ParaShape" => "parashapeID",
            _ => return Err(ERROR.into()),
        };
        for key in [id, old] {
            let n = nodes.get(&key).ok_or(ERROR)?;
            if n.attribute("type") != Some(kind) {
                return Err(ERROR.into());
            }
            for attr in ["id", "type", "authorID", "date", shape] {
                hash.update(n.attribute(attr).ok_or(ERROR)?.as_bytes());
                hash.update(&[0]);
            }
        }
    }
    Ok(hash.finalize().to_hex().to_string())
}

pub(super) fn restore(
    z: &mut Archive<'_>,
    xml: &str,
    parts: &Parts,
    rows: Vec<memo::Row>,
) -> Result<String> {
    let file = read(z, FILE)?;
    let package = read(z, PACKAGE)?.unwrap_or_default();
    let mut sources = Vec::from_iter(file);
    let mut backups = portable::values(&read(z, portable::RDF)?.unwrap_or_default())?;
    if package.contains(META) || package.contains(PORTABLE) || package.contains(portable::META) {
        let doc = Document::parse(&package)?;
        for m in doc.descendants().filter(|n| meta(*n)) {
            let text = m.text().unwrap_or_default().to_owned();
            if m.attribute("name") == Some(portable::META) {
                backups.push(text)
            } else {
                sources.push(text)
            }
        }
    }
    let legacy = xml.contains("RenkuHWP-prev ") || xml.contains("renkuPrevious");
    let mut edges = Vec::new();
    for value in &backups {
        let Ok(rows) = portable::unpack(value) else {
            continue;
        };
        if !edges.is_empty() && edges != rows {
            return Err(ERROR.into());
        }
        edges = rows;
    }
    if edges.is_empty() && !rows.is_empty() {
        edges = memo::restore(xml, parts, rows)?;
    }
    if !backups.is_empty() && edges.is_empty() && sources.is_empty() {
        return Err(ERROR.into());
    }
    let recovered;
    let (xml, mut links) = if xml.contains("RH28_") || !edges.is_empty() {
        let (clean, links) = review_styles::recover(xml, parts, &edges)?;
        recovered = clean;
        (recovered.as_str(), links)
    } else {
        (xml, Links::new())
    };
    if sources.is_empty() && !legacy && links.is_empty() {
        return Ok(xml.to_owned());
    }
    let d = Document::parse(xml)?;
    let idx = roundtrip::index(&d, parts);
    for data in &sources {
        if let Some(found) = idx.as_ref().and_then(|i| i.decode(data)) {
            if !links.is_empty() && links != found {
                return Err(ERROR.into());
            }
            links = found;
            continue;
        }
        let Ok((digest, map)) = serde_json::from_str::<(String, Links)>(data) else {
            continue;
        };
        if map.is_empty() || stamp(&d, &map).ok().as_ref() != Some(&digest) {
            continue;
        }
        if !links.is_empty() && links != map {
            return Err(ERROR.into());
        }
        links = map;
    }
    if !sources.is_empty() && links.is_empty() {
        return Err(ERROR.into());
    }
    let mut edits = vec![];
    for n in d.descendants().filter(|n| n.has_tag_name("trackChange")) {
        let attr = n.attribute_node("id").ok_or(ERROR)?;
        let key = attr.value().parse::<u32>()?;
        let comment = n
            .prev_siblings()
            .skip(1)
            .find(|v| !v.is_text() || !v.text().unwrap_or("").trim().is_empty())
            .filter(|v| v.is_comment());
        let mut prior = links.get(&key).copied();
        for raw in [
            n.attribute("renkuPrevious"),
            comment.and_then(|c| c.text()?.strip_prefix("RenkuHWP-prev ")),
        ]
        .into_iter()
        .flatten()
        {
            let old = raw.trim().parse::<u32>()?;
            if prior.is_some_and(|p| p != old) {
                return Err(ERROR.into());
            }
            prior = Some(old);
            links.insert(key, old);
        }
        if let Some(old) = prior {
            if let Some(c) =
                comment.filter(|c| c.text().unwrap_or("").starts_with("RenkuHWP-prev "))
            {
                edits.push((c.range(), String::new()))
            }
            if !n.has_attribute("renkuPrevious") {
                let pos = attr.range().start;
                edits.push((pos..pos, format!(r#"renkuPrevious="{old}" "#)));
            }
        }
    }
    stamp(&d, &links)?;
    replace(xml, edits)
}

pub(super) fn prepare(z: &mut Archive<'_>, updates: &Parts) -> Result<(Parts, Option<String>)> {
    let mut out = Parts::new();
    let header = match updates.get(HEADER) {
        Some(h) => h,
        None => {
            let raw = read(z, HEADER)?.ok_or(ERROR)?;
            &restore(z, &raw, updates, vec![])?
        }
    };
    let mut data = None;
    let mut portable = None;
    let mut backup = None;
    if header.contains("renkuPrevious") {
        let d = Document::parse(header)?;
        let mut edits = vec![];
        let mut links = Links::new();
        for n in d.descendants().filter(|n| n.has_tag_name("trackChange")) {
            if let Some(a) = n.attribute_node("renkuPrevious") {
                links.insert(n.attribute("id").ok_or(ERROR)?.parse()?, a.value().parse()?);
                edits.push((a.range(), String::new()));
            }
        }
        if !links.is_empty() {
            portable = roundtrip::index(&d, updates).and_then(|idx| idx.encode(&links));
            data = Some(serde_json::to_string(&(stamp(&d, &links)?, &links))?);
            if let Some(edges) = review_styles::backup(&d, updates, &links) {
                backup = Some(portable::pack(&edges)?);
            }
            memo::write(&d, updates, &mut out, &links)?;
            out.insert(HEADER.into(), replace(header, edits)?);
        }
    }
    if let Some(xml) = read(z, portable::RDF)? {
        if backup.is_some() || !portable::values(&xml)?.is_empty() {
            out.insert(
                portable::RDF.into(),
                portable::update(&xml, backup.as_deref())?,
            );
        }
    }
    let package = match updates.get(PACKAGE) {
        Some(s) => s.clone(),
        None => read(z, PACKAGE)?.unwrap_or_default(),
    };
    if !package.is_empty()
        && (package.contains(META)
            || package.contains(PORTABLE)
            || package.contains(portable::META)
            || data.is_some())
    {
        let doc = Document::parse(&package)?;
        let mut edits = doc
            .descendants()
            .filter(|n| meta(*n))
            .map(|n| (n.range(), String::new()))
            .collect::<Vec<_>>();
        if let Some(value) = &data {
            if let Some(m) = doc
                .root_element()
                .children()
                .find(|n| n.has_tag_name("metadata"))
            {
                let prefix = m
                    .tag_name()
                    .namespace()
                    .and_then(|ns| m.lookup_prefix(ns))
                    .map(|p| format!("{p}:"))
                    .unwrap_or_default();
                let mut tag = format!(
                    r#"<{prefix}meta name="{META}" content="text">{}</{prefix}meta>"#,
                    escape(value)
                );
                if let Some(v) = &portable {
                    tag += &format!(
                        r#"<{prefix}meta name="{PORTABLE}" content="text">{}</{prefix}meta>"#,
                        escape(v)
                    );
                }
                if let Some(v) = &backup {
                    tag += &format!(
                        r#"<{prefix}meta name="{}" content="text">{v}</{prefix}meta>"#,
                        portable::META
                    );
                }
                let span = m.range();
                if let Some(i) = package[span.clone()].rfind("</") {
                    let pos = span.start + i;
                    edits.push((pos..pos, tag));
                } else if package[span.clone()].ends_with("/>") {
                    edits.push((span.end - 2..span.end, format!(">{tag}</{prefix}metadata>")));
                }
            }
        }
        out.insert(PACKAGE.into(), replace(&package, edits)?);
    }
    Ok((out, portable.or(data)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn strip(bytes: &[u8], drop_file: bool, drop_meta: bool) -> Result<Vec<u8>> {
        let mut src = zip::ZipArchive::new(Cursor::new(bytes))?;
        let mut dst = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..src.len() {
            let mut f = src.by_index(i)?;
            let name = f.name()?.into_owned();
            if name == "RenkuHWPReview" || (drop_file && name == FILE) {
                continue;
            }
            dst.start_file(
                name.clone(),
                zip::write::SimpleFileOptions::default().compression_method(f.compression()),
            )?;
            if name.ends_with(".xml") || name.ends_with(".hpf") {
                let mut xml = String::new();
                f.read_to_string(&mut xml)?;
                let d = Document::parse(&xml)?;
                let edits = d
                    .descendants()
                    .filter(|n| n.is_comment() || (drop_meta && meta(*n)))
                    .map(|n| (n.range(), String::new()))
                    .collect();
                dst.write_all(replace(&xml, edits)?.as_bytes())?;
            } else {
                std::io::copy(&mut f, &mut dst)?;
            }
        }
        Ok(dst.finish()?.into_inner())
    }

    #[test]
    fn stripped26() -> Result<()> {
        for fixture in ["overlap25", "stacked24"] {
            let old = std::fs::read(format!("tests/{fixture}.hwpx"))?;
            let new = rewrite(&old, &Parts::new())?;
            let mut z = zip::ZipArchive::new(Cursor::new(new.as_slice()))?;
            let h = read(&mut z, HEADER)?.unwrap();
            assert!(!h.contains("renkuPrevious") && !h.contains("RenkuHWP-prev"));
            assert_eq!(read(&mut z, PACKAGE)?.unwrap().matches(META).count(), 1);
            assert!(read(&mut z, FILE)?.is_some());
            let original = projections(&old)?.unwrap();
            let attached = review::save_as(&original.0, b"RHR1", false, &old, "검토")?;
            assert!(projections(&attached)?.is_some());
            for (drop_file, drop_meta) in [(false, false), (true, false), (false, true)] {
                let stripped = strip(&attached, drop_file, drop_meta)?;
                if fixture == "overlap25" && drop_file {
                    if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
                        std::fs::write(format!("{dir}/clean26.hwpx"), &stripped)?;
                    }
                }
                let saved = rewrite(&stripped, &Parts::new())?;
                assert_eq!(projections(&saved)?.unwrap(), original);
                for id in [1, 2] {
                    for accept in [true, false] {
                        let partial = authors::decide(&stripped, id, accept)?;
                        let mut z = zip::ZipArchive::new(Cursor::new(partial.as_slice()))?;
                        assert!(read(&mut z, FILE)?.is_none());
                        assert!(!read(&mut z, PACKAGE)?.unwrap().contains(META));
                        let expected = authors::decide(&old, id, accept)?;
                        assert_eq!(projections(&partial)?, projections(&expected)?);
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn stale26() -> Result<()> {
        let old = std::fs::read("tests/stacked24.hwpx")?;
        let data = rewrite(&old, &Parts::new())?;
        let mut z = zip::ZipArchive::new(Cursor::new(data.as_slice()))?;
        let h = read(&mut z, HEADER)?.unwrap();
        assert!(restore(
            &mut z,
            &h.replace("authorID=\"1\"", "authorID=\"7\""),
            &Parts::new(),
            vec![]
        )
        .is_err());
        let d = Document::parse(&h)?;
        assert!(stamp(&d, &Links::from([(1, 3), (3, 1)])).is_err());
        for pair in [(4, 4), (3, 2), (7, 1)] {
            assert!(stamp(&d, &Links::from([pair])).is_err());
        }
        Ok(())
    }
}

#[cfg(test)]
mod resave_tests {
    use super::*;
    fn resave(input: &[u8], remove: bool, prune: bool) -> Result<Vec<u8>> {
        let mut src = zip::ZipArchive::new(Cursor::new(input))?;
        let mut dst = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..src.len() {
            let mut f = src.by_index(i)?;
            let name = f.name()?.into_owned();
            if name == "RenkuHWPReview" || name == FILE || name.starts_with("META-INF/rhwp-") {
                continue;
            }
            dst.start_file(
                name.clone(),
                zip::write::SimpleFileOptions::default().compression_method(f.compression()),
            )?;
            if name == portable::RDF && remove {
                let mut xml = String::new();
                f.read_to_string(&mut xml)?;
                dst.write_all(portable::update(&xml, None)?.as_bytes())?;
            } else if name == HEADER || name == PACKAGE || name == "Contents/section0.xml" {
                let mut xml = String::new();
                f.read_to_string(&mut xml)?;
                let d = Document::parse(&xml)?;
                let mut edits = vec![];
                for n in d.descendants() {
                    if prune
                        && (n.has_tag_name("trackChange") && n.attribute("authorID") == Some("1")
                            || n.has_tag_name("trackChangeAuthor")
                                && n.attribute("id") == Some("1"))
                    {
                        edits.push((n.range(), String::new()));
                        continue;
                    }
                    if n.is_comment() || remove && meta(n) {
                        edits.push((n.range(), String::new()));
                        continue;
                    }
                    for a in n.attributes() {
                        let value = match a.name() {
                            "itemCnt" if prune && n.has_tag_name("trackChanges") => n
                                .children()
                                .filter(|c| {
                                    c.has_tag_name("trackChange")
                                        && c.attribute("authorID") != Some("1")
                                })
                                .count()
                                .to_string(),
                            "itemCnt" if prune && n.has_tag_name("trackChangeAuthors") => {
                                "1".into()
                            }
                            "date" if n.has_tag_name("trackChange") => {
                                format!("{}:00Z", &a.value()[..16])
                            }
                            "id" if n.has_tag_name("trackChange") => {
                                (1000 - a.value().parse::<u32>()?).to_string()
                            }
                            "charTcId" | "paraTcId" => {
                                (1000 - a.value().parse::<u32>()?).to_string()
                            }
                            "id" if n.has_tag_name("trackChangeAuthor") => {
                                (7 + a.value().parse::<u32>()?).to_string()
                            }
                            "authorID" => (7 + a.value().parse::<u32>()?).to_string(),
                            _ => continue,
                        };
                        edits.push((a.range_value(), value));
                    }
                }
                dst.write_all(replace(&xml, edits)?.as_bytes())?;
            } else {
                std::io::copy(&mut f, &mut dst)?;
            }
        }
        Ok(dst.finish()?.into_inner())
    }

    fn states(bytes: &[u8]) -> Result<Vec<String>> {
        let (yes, no) = projections(bytes)?.ok_or(ERROR)?;
        let mut out = vec![];
        for doc in [yes, no] {
            let c = load(&doc)?;
            let d = c.document();
            let p = &d.sections[0].paragraphs[0];
            out.push(format!(
                "{} {:?}",
                p.text, d.doc_info.para_shapes[p.para_shape_id as usize].indent
            ));
            for i in 0..p.text.chars().count() {
                let cs = &d.doc_info.char_shapes[p.char_shape_id_at(i).ok_or(ERROR)? as usize];
                out.push(format!("{:?}", (cs.bold, cs.italic, cs.base_size)));
            }
        }
        Ok(out)
    }
    #[test]
    fn memo30() -> Result<()> {
        for (file, prune) in [("overlap25", false), ("stacked24", true)] {
            let input = std::fs::read(format!("tests/{file}.hwpx"))?;
            let export = rewrite(&input, &Parts::new())?;
            let clean = resave(&export, true, prune)?;
            if let Ok(root) = std::env::var("RENKU_WRITE_FIXTURES") {
                std::fs::write(format!("{root}/{file}-memo30.hwpx"), &clean)?;
            }
            let mut z = zip::ZipArchive::new(Cursor::new(clean.as_slice()))?;
            assert!(portable::values(&read(&mut z, portable::RDF)?.unwrap())?.is_empty());
            assert!(z.index_for_name(FILE).is_none());
            assert!(!read(&mut z, PACKAGE)?.unwrap().contains("RenkuHWP"));
            let text = load(&clean)?.get_memo_list_json();

            assert!(text.contains("김편집") && text.contains("박교정"));
            assert_eq!(states(&input)?, states(&clean)?);
            let saved = rewrite(&clean, &Parts::new())?;
            let mut z = zip::ZipArchive::new(Cursor::new(saved.as_slice()))?;
            assert_eq!(
                read(&mut z, "Contents/section0.xml")?
                    .unwrap()
                    .matches("서식 변경 이력 · RenkuHWP")
                    .count(),
                1
            );
            let after = authors::decide(&clean, 9, false)?;
            assert!(!load(&after)?
                .get_memo_list_json()
                .contains("서식 변경 이력"));
        }
        Ok(())
    }
    #[test]
    fn migrate28() -> Result<()> {
        for fixture in ["pruned28", "source28", "stripped28"] {
            let input = std::fs::read(format!("tests/{fixture}.hwpx"))?;
            let saved = rewrite(&input, &Parts::new())?;
            let mut z = zip::ZipArchive::new(Cursor::new(saved.as_slice()))?;
            assert!(!read(&mut z, HEADER)?.unwrap().contains("RH28_"));
            assert_eq!(states(&input)?, states(&saved)?);
            assert_eq!(
                portable::values(&read(&mut z, portable::RDF)?.unwrap())?.len(),
                1
            );
        }
        Ok(())
    }

    #[test]
    fn full_styles29() -> Result<()> {
        let bytes = std::fs::read("tests/overlap25.hwpx")?;
        let mut m = parts(&bytes)?;
        let h = m.get_mut(HEADER).unwrap();
        let mut styles = String::new();
        for i in 22..160 {
            styles += &format!(
                r#"<hh:style id="{i}" name="User{i}" type="CHAR" charPrIDRef="0" paraPrIDRef="0" nextStyleIDRef="{i}" engName="User{i}" langID="1042" lockForm="0"/>"#
            );
        }
        *h = h
            .replace("</hh:styles>", &format!("{styles}</hh:styles>"))
            .replace(r#"<hh:styles itemCnt="22""#, r#"<hh:styles itemCnt="160""#);
        let mut records = String::from(r#"<hh:trackChanges itemCnt="400">"#);
        let mut runs = String::new();
        for i in 1..=200 {
            let id = i + 200;
            records += &format!(
                r#"<hh:trackChange type="CharShape" date="2026-12-20T11:00:09Z" authorID="1" hide="0" id="{i}" charshapeID="0"/><hh:trackChange type="CharShape" date="2026-12-20T11:01:09Z" authorID="2" hide="0" id="{id}" charshapeID="7" renkuPrevious="{i}"/>"#
            );
            runs += &format!(r#"<hp:run charTcId="{id}" charPrIDRef="8"><hp:t>가</hp:t></hp:run>"#);
        }
        h.replace_range(
            h.find("<hh:trackChanges ").unwrap()..h.find("</hh:trackChanges>").unwrap(),
            &records,
        );
        let expected =
            h[h.find("<hh:styles ").unwrap()..h.find("</hh:styles>").unwrap()].to_string();
        let body = m.get_mut("Contents/section0.xml").unwrap();
        body.replace_range(
            body.find("<hp:run charTcId=").unwrap()..body.find("<hp:linesegarray>").unwrap(),
            &runs,
        );
        let source = rewrite(&bytes, &m)?;
        let stripped = resave(&source, true, true)?;
        if let Ok(root) = std::env::var("RENKU_WRITE_FIXTURES") {
            std::fs::write(format!("{root}/full29.hwpx"), &source)?;
            std::fs::write(format!("{root}/portable29.hwpx"), &stripped)?;
        }
        for file in [&source, &stripped] {
            let h = &parts(file)?[HEADER];
            assert!(h.contains(&expected));
            assert_eq!(h.matches("renkuPrevious=").count(), 200);
            assert!(!h.contains("RH28_"));
        }
        let mut z = zip::ZipArchive::new(Cursor::new(stripped.as_slice()))?;
        let raw = read(&mut z, HEADER)?.unwrap();
        assert!(!raw.contains("김편집") && !raw.contains("renkuPrevious"));
        assert!(z.index_for_name(FILE).is_none());
        assert!(!read(&mut z, PACKAGE)?.unwrap().contains("RenkuHWP."));
        let rejected = authors::decide(&stripped, 9, false)?;
        let mut z = zip::ZipArchive::new(Cursor::new(rejected.as_slice()))?;
        assert!(portable::values(&read(&mut z, portable::RDF)?.unwrap())?.is_empty());
        let h = read(&mut z, HEADER)?.unwrap();
        assert!(h.contains(&expected));
        assert_eq!(h.matches("<hh:trackChange ").count(), 200);
        assert!(h.contains("김편집"));
        let restored = states(&rejected)?;
        assert_eq!(restored[1], "(true, false, 1600)");
        assert_eq!(restored[202], "(false, false, 1000)");
        Ok(())
    }
    #[test]
    fn pruned29() -> Result<()> {
        let prev = std::fs::read("tests/stacked24.hwpx")?;
        let exported = rewrite(&prev, &Parts::new())?;
        let clean = resave(&exported, true, true)?;
        if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
            std::fs::write(format!("{dir}/pruned29.hwpx"), &clean)?;
        }
        let m = parts(&clean)?;
        let d = Document::parse(&m[HEADER])?;
        assert_eq!(
            d.descendants()
                .filter(|n| n.has_tag_name("trackChange"))
                .count(),
            4
        );
        assert_eq!(
            d.descendants()
                .filter(|n| n.has_attribute("renkuPrevious"))
                .count(),
            2
        );
        let id = d
            .descendants()
            .find(|n| n.has_tag_name("trackChangeAuthor") && n.attribute("name") == Some("김편집"))
            .ok_or(ERROR)?
            .attribute("id")
            .ok_or(ERROR)?
            .parse()?;
        assert_eq!(states(&prev)?, states(&clean)?);
        for yes in [false, true] {
            let decided = authors::decide(&clean, id, yes)?;
            assert_eq!(states(&decided)?, states(&authors::decide(&prev, 1, yes)?)?);
            let mut z = zip::ZipArchive::new(Cursor::new(decided.as_slice()))?;
            assert!(!read(&mut z, HEADER)?.unwrap().contains("RH28_"));
        }
        Ok(())
    }

    #[test]
    fn remapped29() -> Result<()> {
        for fixture in ["overlap25", "stacked24"] {
            let prev = std::fs::read(format!("tests/{fixture}.hwpx"))?;
            let outgoing = rewrite(&prev, &Parts::new())?;

            let mapped = resave(&outgoing, false, false)?;
            let stripped = resave(&outgoing, true, false)?;
            if fixture == "overlap25" {
                if let Ok(root) = std::env::var("RENKU_WRITE_FIXTURES") {
                    for (name, data) in [
                        ("source29", &outgoing),
                        ("mapped29", &mapped),
                        ("stripped29", &stripped),
                    ] {
                        std::fs::write(format!("{root}/{name}.hwpx"), data)?;
                    }
                }
            }
            let m = parts(&stripped)?;
            assert!(m[HEADER].contains("renkuPrevious"));
            assert!(!m[HEADER].contains("RH28_"));
            assert_eq!(parts(&mapped)?[HEADER], m[HEADER]);
            let out = rewrite(&stripped, &m)?;
            assert_eq!(states(&out)?, states(&prev)?);
            for id in [1, 2] {
                for yes in [true, false] {
                    let expected = authors::decide(&prev, id, yes)?;
                    let actual = authors::decide(&out, id + 7, yes)?;
                    assert_eq!(states(&actual)?, states(&expected)?);
                }
            }
        }

        Ok(())
    }
}
