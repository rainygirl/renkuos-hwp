use super::*;
type Events = BTreeMap<usize, String>;
const CONFLICT: &str = "기존 변경 범위와 겹칩니다. 기존 변경을 검토한 뒤 저장하세요.";

fn add(events: &mut Events, offset: usize, value: &str) {
    events.entry(offset).or_default().push_str(value)
}

// A story is one list of sibling paragraphs. No range may escape a
// section, table cell, note, or other owning element.
fn stories<'a, 'b>(doc: &'a Document<'b>) -> Vec<Vec<roxmltree::Node<'a, 'b>>> {
    let mut lists = vec![];
    for owner in doc.descendants().filter(|n| n.is_element()) {
        let ps: Vec<_> = owner.children().filter(|p| p.has_tag_name("p")).collect();
        if !ps.is_empty() {
            lists.push(ps)
        }
    }
    lists
}
fn edge(n: roxmltree::Node) -> Result<Option<(usize, usize, bool, bool)>> {
    let tag = n.tag_name().name();
    if !matches!(
        tag,
        "insertBegin" | "insertEnd" | "deleteBegin" | "deleteEnd"
    ) {
        return Ok(None);
    }
    let tc = n.attribute("TcId").ok_or(CONFLICT)?.parse()?;
    let id = n
        .attribute("Id")
        .unwrap_or(n.attribute("TcId").unwrap())
        .parse()?;
    Ok(Some((
        tc,
        id,
        tag.starts_with("delete"),
        tag.ends_with("Begin"),
    )))
}
fn terminal(n: roxmltree::Node) -> bool {
    matches!(n.attribute("paraend"), Some("1" | "true"))
}

// Canonicalize a producer that opens a marker in one paragraph and closes
// it in another. rHWP expects a separate pair for each paragraph.
pub(super) fn normalize(map: &mut Parts) -> Result<()> {
    // Continue the same interval across successive body sections or table cells.
    // Never join paragraphs across owners, even when an interval covers the CR.
    let mut keys: Vec<_> = map
        .keys()
        .filter(|k| k.as_str() != HEADER)
        .cloned()
        .collect();
    keys.sort_by_key(|k| {
        k.trim_start_matches("Contents/section")
            .trim_end_matches(".xml")
            .parse::<u32>()
            .unwrap_or(u32::MAX)
    });
    let mut body = std::collections::BTreeSet::new();
    let mut budget = 8usize << 20;
    let mut cells = std::collections::BTreeSet::new();
    for key in keys {
        let v = map.get_mut(&key).unwrap();
        let d = Document::parse(v)?;
        let mut edits = vec![];

        for ps in stories(&d) {
            let owner = ps[0].parent_element().ok_or(CONFLICT)?;
            let mut local = std::collections::BTreeSet::new();
            let open = if owner == d.root_element() {
                &mut body
            } else if owner.ancestors().any(|n| n.has_tag_name("tc")) {
                &mut cells
            } else {
                &mut local
            };
            let count = ps.len();
            for (index, p) in ps.into_iter().enumerate() {
                let tags = |open: &std::collections::BTreeSet<(usize, usize, bool)>,
                            start: bool,
                            budget: &mut usize|
                 -> Result<String> {
                    let mut s = String::new();
                    for &(tc, id, del) in open {
                        let k = if del { "delete" } else { "insert" };
                        let end = if start { "Begin" } else { "End" };
                        let attr = if start || index + 1 == count {
                            ""
                        } else {
                            " paraend=\"1\""
                        };
                        let tag = format!(r#"<hp:{k}{end} Id="{id}" TcId="{tc}"{attr}/>"#);
                        *budget = budget.checked_sub(tag.len()).ok_or(CONFLICT)?;
                        s += &tag;
                    }
                    Ok(s)
                };
                let begin = tags(&open, true, &mut budget)?;
                for t in runs(p) {
                    for n in t.children() {
                        if let Some((tc, id, del, start)) = edge(n)? {
                            if start {
                                if !open.insert((tc, id, del)) {
                                    return Err(CONFLICT.into());
                                }
                            } else {
                                open.remove(&(tc, id, del));
                            }
                        }
                    }
                }
                let end = tags(&open, false, &mut budget)?;
                if v[p.range()].ends_with("/>") && (!begin.is_empty() || !end.is_empty()) {
                    let i = p.range().end - 2;
                    edits.push((
                        i..i + 2,
                        format!(
                            r#"><hp:run charPrIDRef="0"><hp:t>{begin}{end}</hp:t></hp:run></hp:p>"#
                        ),
                    ));
                    continue;
                }
                if begin.is_empty() && end.is_empty() {
                    continue;
                }
                let wrap =
                    |s: String| format!(r#"<hp:run charPrIDRef="0"><hp:t>{s}</hp:t></hp:run>"#);
                if !begin.is_empty() {
                    let i = p.range().start + v[p.range()].find('>').ok_or(CONFLICT)? + 1;
                    edits.push((i..i, wrap(begin)));
                }
                if !end.is_empty() {
                    let i = p
                        .children()
                        .find(|c| c.has_tag_name("linesegarray"))
                        .map(|c| c.range().start)
                        .or_else(|| v[p.range()].rfind("</").map(|x| p.range().start + x))
                        .ok_or(CONFLICT)?;
                    edits.push((i..i, wrap(end)));
                }
            }
            if !local.is_empty() {
                return Err(CONFLICT.into());
            }
        }
        if !edits.is_empty() {
            *v = replace(v, edits)?
        }
    }
    if !body.is_empty() || !cells.is_empty() {
        return Err(CONFLICT.into());
    }
    Ok(())
}

fn object_nodes<'a, 'b>(p: roxmltree::Node<'a, 'b>) -> Vec<roxmltree::Node<'a, 'b>> {
    p.children()
        .filter(|n| n.has_tag_name("run"))
        .flat_map(|r| r.children())
        .filter(|n| matches!(n.tag_name().name(), "pic" | "equation" | "tbl"))
        .collect()
}
fn object_anchors(p: roxmltree::Node) -> Vec<usize> {
    let mut result = vec![];
    let mut offset = 0;
    for child in p
        .children()
        .filter(|n| n.has_tag_name("run"))
        .flat_map(|n| n.children())
    {
        if child.has_tag_name("t") {
            offset += child
                .children()
                .filter(|n| n.is_text())
                .map(|n| n.text().unwrap_or("").chars().count())
                .sum::<usize>()
        } else if matches!(child.tag_name().name(), "pic" | "equation" | "tbl") {
            result.push(offset)
        }
    }
    result
}
fn object_key(n: roxmltree::Node) -> String {
    let mut key = n.tag_name().name().to_string();
    for v in n.descendants().filter(|v| v.is_element()) {
        if v != n
            && v.ancestors()
                .skip(1)
                .find(|x| matches!(x.tag_name().name(), "tbl" | "pic" | "equation"))
                != Some(n)
        {
            continue;
        }
        if v.has_tag_name("script") {
            key.push_str(v.text().unwrap_or(""))
        }
        if matches!(
            v.tag_name().name(),
            "sz" | "pos" | "img" | "offset" | "curSz"
        ) {
            for a in v.attributes() {
                key.push_str(&format!("|{}={}", a.name(), a.value()))
            }
        }
    }
    key
}
fn object_marks(
    a: roxmltree::Node,
    b: roxmltree::Node,
    changes: &mut Changes,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> Result<()> {
    let old = object_nodes(a);
    let new = object_nodes(b);
    let x = object_anchors(a);
    let y = object_anchors(b);
    if old
        .iter()
        .zip(&new)
        .all(|(l, r)| object_key(*l) == object_key(*r))
        && x == y
    {
        return Ok(());
    }
    let mut wrap = |n: roxmltree::Node, delete: bool| {
        changes.pair(delete);
        let id = changes.count;
        let k = if delete { "delete" } else { "insert" };
        let xml = &n.document().input_text()[n.range()];
        format!(
            r#"<hp:t><hp:{k}Begin Id="{id}" TcId="{id}"/></hp:t>{xml}<hp:t><hp:{k}End Id="{id}" TcId="{id}" paraend="0"/></hp:t>"#
        )
    };
    let mut displaced = Events::new();
    for (i, n) in old.iter().enumerate() {
        if y.get(i) == Some(&x[i]) && object_key(*n) == object_key(new[i]) {
            continue;
        }
        if y.get(i) != Some(&x[i]) {
            add(&mut displaced, x[i], &wrap(*n, true));
        }
    }
    for (i, n) in new.iter().enumerate() {
        let mut xml = String::new();
        if x.get(i) == Some(&y[i]) {
            if object_key(old[i]) == object_key(*n) {
                continue;
            }
            xml += &wrap(old[i], true);
        }
        xml += &wrap(*n, false);
        edits.push((n.range(), xml));
    }
    let mut pos = 0;
    for text in runs(b)
        .into_iter()
        .flat_map(|t| t.children())
        .filter(|n| n.is_text())
    {
        let s = text.text().unwrap_or("");
        let end = pos + s.chars().count();
        if displaced.range(pos..=end).next().is_some() {
            let mut xml = String::new();
            for ch in s.chars() {
                if let Some(o) = displaced.remove(&pos) {
                    xml += &format!("</hp:t>{o}<hp:t>")
                }
                xml += &escape(&ch.to_string());
                pos += 1;
            }
            if let Some(o) = displaced.remove(&pos) {
                xml += &format!("</hp:t>{o}<hp:t>")
            }
            edits.push((text.range(), xml));
        }
        pos = end;
    }
    if !displaced.is_empty() {
        let end = b
            .children()
            .filter(|n| n.has_tag_name("run"))
            .last()
            .ok_or(CONFLICT)?
            .range()
            .end;
        let xml = displaced.into_values().collect::<String>();
        edits.push((
            end..end,
            format!(r#"<hp:run charPrIDRef="0">{xml}</hp:run>"#),
        ));
    }
    Ok(())
}
fn style_marks(
    a: roxmltree::Node,
    b: roxmltree::Node,
    changes: &mut Changes,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> Result<()> {
    let mut mark = |node: roxmltree::Node,
                    para: bool,
                    old: u32,
                    prior: Option<u32>|
     -> Result<()> {
        let (kind, attr, key, style) = if para {
            ("ParaShape", "parashapeID", "paraTcId", "paraPrIDRef")
        } else {
            ("CharShape", "charshapeID", "charTcId", "charPrIDRef")
        };
        let Some(current) = node.attribute_node(style) else {
            return Ok(());
        };
        if old == current.value().parse::<u32>()? {
            if let Some(tc) = prior {
                let pos = current.range().start;
                edits.push((pos..pos, format!(r#"{key}="{tc}" "#)));
            }
            return Ok(());
        }
        let link = prior
            .map(|i| format!(r#" renkuPrevious="{i}""#))
            .unwrap_or_default();
        changes.count += 1;
        let i = changes.count;
        let date = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let who = changes.author;
        changes.entries += &format!(
            r#"<hh:trackChange type="{kind}" date="{date}" authorID="{who}" hide="0" id="{i}" {attr}="{old}"{link}/>"#
        );
        let pos = current.range().start;
        edits.push((pos..pos, format!(r#"{key}="{i}" "#)));
        Ok(())
    };
    mark(
        b,
        true,
        a.attribute("paraPrIDRef").unwrap_or("0").parse()?,
        a.attribute("paraTcId").map(str::parse).transpose()?,
    )?;
    let mut styles = vec![];
    for t in runs(a) {
        let id = t
            .parent_element()
            .unwrap()
            .attribute("charPrIDRef")
            .unwrap_or("0")
            .parse::<u32>()?;
        for n in t.children().filter(|n| n.is_text()) {
            let prior = t
                .parent_element()
                .unwrap()
                .attribute("charTcId")
                .map(str::parse::<u32>)
                .transpose()?;
            styles.extend(n.text().unwrap_or("").chars().map(|_| (id, prior)))
        }
    }
    let (head, end, deleted) = diff(&plain(a), &plain(b));
    let stop = head + deleted.chars().count();
    let fill = styles
        .get(head)
        .or_else(|| styles.last())
        .copied()
        .unwrap_or((0, None));
    styles.splice(head..stop, std::iter::repeat_n(fill, end - head));
    let mut start = 0;
    for run in b.children().filter(|n| n.has_tag_name("run")) {
        let len: usize = run
            .children()
            .filter(|t| t.has_tag_name("t"))
            .flat_map(|t| t.children())
            .filter(|n| n.is_text())
            .map(|n| n.text().unwrap_or("").chars().count())
            .sum();
        if len > 0 {
            let ids = styles.get(start..start + len).ok_or(CONFLICT)?;
            if ids.iter().all(|v| *v == ids[0]) {
                mark(run, false, ids[0].0, ids[0].1)?;
            }
            start += len;
        }
    }
    Ok(())
}
// Re-establish old formatting boundaries before assigning one charTcId per run.
// Only split text nodes. Controls stay in the original run in document order.
fn split_runs(original: &str, current: &str) -> Result<String> {
    let old = Document::parse(original)?;
    let new = Document::parse(current)?;
    let mut edits = vec![];
    let mut limit = 32usize << 20;
    for (before, after) in stories(&old).into_iter().zip(stories(&new)) {
        if before.len() != after.len() {
            continue;
        }
        for (a, b) in before.into_iter().zip(after) {
            if plain(a) != plain(b) {
                continue;
            }
            let mut ends = std::collections::BTreeSet::new();
            let mut pos = 0;
            for t in runs(a) {
                for n in t.children().filter(|n| n.is_text()) {
                    pos += n.text().unwrap_or("").chars().count()
                }
                ends.insert(pos);
            }
            pos = 0;
            for run in b.children().filter(|n| n.has_tag_name("run")) {
                let start = pos;
                let mut cuts = vec![];
                for t in run.children().filter(|t| t.has_tag_name("t")) {
                    for n in t.children().filter(|n| n.is_text()) {
                        let text = n.text().unwrap_or("");
                        let end = pos + text.chars().count();
                        if ends
                            .range(pos.max(start + 1)..end.max(start + 1))
                            .next()
                            .is_some()
                        {
                            let mut out = String::new();
                            let shape =
                                run.attribute("charPrIDRef").unwrap_or("0").parse::<u32>()?;
                            for c in text.chars() {
                                if pos > start && ends.contains(&pos) {
                                    out += &format!(
                                        r#"</hp:t></hp:run><hp:run charPrIDRef="{shape}"><hp:t>"#
                                    );
                                }
                                match c {
                                    '&' => out += "&amp;",
                                    '<' => out += "&lt;",
                                    '>' => out += "&gt;",
                                    _ => out.push(c),
                                }
                                pos += 1;
                            }
                            limit = limit.checked_sub(out.len()).ok_or(CONFLICT)?;
                            cuts.push((n.range(), out));
                        }
                        pos = end;
                    }
                }
                edits.extend(cuts);
            }
        }
    }
    replace(current, edits)
}
fn restore_section(original: &str, current: &str, changes: &mut Changes) -> Result<String> {
    let split = split_runs(original, current)?;
    let current = split.as_str();
    let old = Document::parse(original)?;
    let new = Document::parse(current)?;
    let left = stories(&old);
    let right = stories(&new);
    if left.len() != right.len() {
        return Err(CONFLICT.into());
    }
    let mut edits = vec![];
    let mut serial = changes.count;
    for (prev, now) in left.into_iter().zip(right) {
        let same = prev.len() == now.len() && !prev.iter().any(|p| p.descendants().any(terminal));
        let groups = if same { prev.len() } else { 1 };
        for g in 0..groups {
            let a = if same { &prev[g..g + 1] } else { &prev[..] };
            let b = if same { &now[g..g + 1] } else { &now[..] };
            if same
                && (plain(a[0]) == plain(b[0])
                    || a[0]
                        .descendants()
                        .any(|n| n.has_attribute("charTcId") || n.has_attribute("paraTcId")))
            {
                style_marks(a[0], b[0], changes, &mut edits)?;
            }
            if same && plain(a[0]) == plain(b[0]) {
                object_marks(a[0], b[0], changes, &mut edits)?;
            }
            let mut active = BTreeMap::new();
            let mut chars = vec![];
            let mut ranges = vec![];
            let mut kinds = BTreeMap::new();
            for (i, p) in a.iter().enumerate() {
                if i > 0 {
                    chars.push('\n')
                }
                for t in runs(*p) {
                    for n in t.children() {
                        if n.is_text() {
                            chars.extend(n.text().unwrap_or("").chars());
                            continue;
                        }
                        let Some((tc, id, del, start)) = edge(n)? else {
                            continue;
                        };
                        kinds.insert(tc, del);
                        let key = (tc, id, del);
                        if start {
                            if active.insert(key, chars.len()).is_some() {
                                return Err(CONFLICT.into());
                            }
                        } else {
                            let from = active.remove(&key).ok_or(CONFLICT)?;
                            let to = chars.len() + usize::from(terminal(n));
                            if from < to {
                                ranges.push((from, to, tc))
                            }
                        }
                    }
                }
            }
            if !active.is_empty() || ranges.iter().any(|r| r.1 > chars.len()) {
                return Err(CONFLICT.into());
            }
            let hidden = flow::mask(chars.len(), &ranges, |i| kinds[&i]);
            let after = b.iter().map(|p| plain(*p)).collect::<Vec<_>>().join("\n");
            let edit = flow::edit(chars, ranges, hidden, &after, |del| {
                changes.pair(del);
                kinds.insert(changes.count, del);
                changes.count
            });
            let mut row = 0;
            let mut col = 0;
            let mut marks = vec![Events::new(); b.len()];
            let mut offset = 0;
            for spans in edit.pieces()? {
                let mut events = Events::new();
                let len = edit.text[offset..]
                    .iter()
                    .take_while(|&&c| c != '\n')
                    .count();
                for (l, r, tc) in spans {
                    serial += 1;
                    let tag = if kinds[&tc] { "delete" } else { "insert" };
                    let end = usize::from(r > len);
                    add(
                        &mut events,
                        l,
                        &format!(r#"<hp:{tag}Begin Id="{serial}" TcId="{tc}"/>"#),
                    );
                    add(
                        &mut events,
                        r.min(len),
                        &format!(r#"<hp:{tag}End Id="{serial}" TcId="{tc}" paraend="{end}"/>"#),
                    );
                }
                for idx in 0..=len {
                    if let Some(s) = events.remove(&idx) {
                        add(marks.get_mut(row).ok_or(CONFLICT)?, col, &s)
                    }
                    if offset >= edit.text.len() {
                        break;
                    }
                    let ch = edit.text[offset];
                    if edit.hidden[offset] {
                        let value = if ch == '\n' {
                            let p = b.get(row).ok_or(CONFLICT)?;
                            let props = p.attribute("paraPrIDRef").unwrap_or("0").parse::<u32>()?;
                            let style = p.attribute("styleIDRef").unwrap_or("0").parse::<u32>()?;
                            format!(
                                r#"</hp:t></hp:run></hp:p><hp:p id="0" paraPrIDRef="{props}" styleIDRef="{style}" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"><hp:t>"#
                            )
                        } else {
                            escape(&ch.to_string())
                        };
                        add(marks.get_mut(row).ok_or(CONFLICT)?, col, &value)
                    } else if ch == '\n' {
                        row += 1;
                        col = 0
                    } else {
                        col += 1
                    }
                    offset += 1;
                }
            }
            for (&now, mut marks) in b.iter().zip(marks) {
                if marks.is_empty() {
                    continue;
                }
                let mut pos = 0;
                for t in runs(now) {
                    for node in t.children().filter(|n| n.is_text()) {
                        let s = node.text().unwrap_or_default();
                        let len = s.chars().count();
                        if marks.range(pos..=pos + len).next().is_some() {
                            let mut out = String::new();
                            for (i, c) in s.chars().enumerate() {
                                if let Some(v) = marks.remove(&(pos + i)) {
                                    out += &v
                                }
                                match c {
                                    '&' => out += "&amp;",
                                    '<' => out += "&lt;",
                                    '>' => out += "&gt;",
                                    _ => out.push(c),
                                }
                            }
                            if let Some(v) = marks.remove(&(pos + len)) {
                                out += &v
                            }
                            edits.push((node.range(), out));
                        }
                        pos += len;
                    }
                }
                if pos == 0 {
                    if let Some(v) = marks.remove(&0) {
                        if let Some(t) = runs(now)
                            .into_iter()
                            .find(|t| t.children().next().is_none())
                        {
                            edits.push((t.range(), format!("<hp:t>{v}</hp:t>")));
                        } else {
                            let i = now
                                .children()
                                .find(|x| x.has_tag_name("linesegarray"))
                                .map(|x| x.range().start)
                                .or_else(|| {
                                    current[now.range()]
                                        .rfind("</hp:p>")
                                        .map(|x| now.range().start + x)
                                })
                                .ok_or(CONFLICT)?;
                            edits.push((
                                i..i,
                                format!(r#"<hp:run charPrIDRef="0"><hp:t>{v}</hp:t></hp:run>"#),
                            ));
                        }
                    }
                }
                if !marks.is_empty() {
                    return Err(CONFLICT.into());
                }
            }
        }
    }
    replace(current, edits)
}

fn id(n: roxmltree::Node) -> Result<u32> {
    Ok(n.attribute("id").ok_or("이력 ID 누락")?.parse()?)
}

// Assign retained image bytes a separate manifest id when a writer has
// recycled an image number for a replacement.
fn image_history(
    old: &mut Parts,
    original: &[u8],
    current: &[u8],
    map: &mut Parts,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut assets = BTreeMap::new();
    if !original.starts_with(b"PK") || !old.values().any(|s| s.contains("<hp:pic")) {
        return Ok(assets);
    }
    let mut src = zip::ZipArchive::new(Cursor::new(original))?;
    let mut dst = zip::ZipArchive::new(Cursor::new(current))?;
    let mut limit = 128u64 << 20;
    let mut read = |z: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str| -> Result<Vec<u8>> {
        let f = z.by_name(name)?;
        let n = f.size();
        limit = limit.checked_sub(n).ok_or(CONFLICT)?;
        let mut out = Vec::new();
        f.take(n + 1).read_to_end(&mut out)?;
        if n != out.len() as u64 {
            return Err(CONFLICT.into());
        }
        Ok(out)
    };
    let path = "Contents/content.hpf";
    let before = String::from_utf8(read(&mut src, path)?)?;
    let mut after = String::from_utf8(read(&mut dst, path)?)?;
    let manifest = Document::parse(&after)?;
    let files: BTreeMap<_, _> = manifest
        .descendants()
        .filter_map(|n| {
            Some((
                n.attribute("id")?.to_owned(),
                n.attribute("href")?.to_owned(),
            ))
        })
        .collect();
    let mut extra = String::new();
    for n in Document::parse(&before)?
        .descendants()
        .filter(|n| n.has_tag_name("item"))
    {
        let (Some(id), Some(href), Some(mime)) = (
            n.attribute("id"),
            n.attribute("href"),
            n.attribute("media-type"),
        ) else {
            continue;
        };
        if !href.starts_with("BinData/") || !mime.starts_with("image/") {
            continue;
        }
        let attr = format!(r#"binaryItemIDRef="{id}""#);
        if !old.values().any(|v| v.contains(&attr)) {
            continue;
        }
        let data = read(&mut src, href)?;
        if let Some(file) = files.get(id) {
            if file.starts_with("BinData/") && read(&mut dst, file)? == data {
                continue;
            }
        }
        let ext = href
            .rsplit('.')
            .next()
            .filter(|v| v.len() <= 12 && v.chars().all(|c| c.is_ascii_alphanumeric()))
            .ok_or(CONFLICT)?;
        let mut index = assets.len() + 1;
        while files.contains_key(&format!("reviewImage{index}"))
            || assets.contains_key(&format!("BinData/reviewImage{index}.{ext}"))
        {
            index += 1;
        }
        let next = format!("reviewImage{index}");
        let name = format!("BinData/{next}.{ext}");
        let mime = escape(mime).replace('"', "&quot;");
        extra +=
            &format!(r#"<opf:item id="{next}" href="{name}" media-type="{mime}" isEmbeded="1"/>"#);
        assets.insert(name, data);
        for v in old.values_mut() {
            *v = v.replace(&attr, &format!(r#"binaryItemIDRef="{next}""#));
        }
    }
    if !extra.is_empty() {
        let pos = after.find("</opf:manifest>").ok_or(CONFLICT)?;
        after.insert_str(pos, &extra);
        map.insert(path.into(), after);
    }
    Ok(assets)
}
pub fn save(bytes: &[u8], base: &[u8], previous: &[u8], name: &str) -> Result<Vec<u8>> {
    let mut old = if previous.starts_with(b"PK") {
        parts(previous)?
    } else {
        Parts::new()
    };
    let mut authors = String::new();
    let mut count = 0;
    let mut max = 0u32;
    let mut changes = Changes::default();
    let mut found = None;
    let mut entries = 0;
    if let Some(header) = old.get(HEADER) {
        let d = Document::parse(header)?;
        for n in d.descendants().filter(|n| n.is_element()) {
            match n.tag_name().name() {
                "trackChangeAuthor" => {
                    let i = id(n)?;
                    if n.attribute("name") == Some(name) {
                        found = Some(i)
                    }
                    max = max.max(i);
                    authors += &header[n.range()];
                    count += 1;
                }
                "trackChange" => {
                    changes.count = changes.count.max(id(n)? as usize);
                    changes.entries += &header[n.range()];
                    entries += 1;
                }
                _ => {}
            }
        }
    }
    let prior = entries > 0;
    if prior {
        if let Some((clean, _)) = projections(previous)? {
            if clean == bytes {
                return rewrite(previous, &Parts::new());
            }
        }
        normalize(&mut old)?;
    }
    if !prior {
        old = parts(&load(base)?.export_hwpx_native()?)?
    }
    changes.author = match found {
        Some(i) => i,
        None => max.checked_add(1).ok_or("작성자 ID 초과")?,
    };
    if prior {
        for (key, xml) in &old {
            if key == HEADER {
                continue;
            }
            for n in Document::parse(xml)?
                .descendants()
                .filter(|n| n.is_element())
            {
                if matches!(n.tag_name().name(), "insertBegin" | "deleteBegin") {
                    if let Some(raw) = n.attribute("Id") {
                        changes.count = changes.count.max(raw.parse::<u32>()? as usize);
                    }
                }
            }
        }
    }
    let initial = changes.count;
    let mut map = parts(bytes)?;
    let images = image_history(
        &mut old,
        if prior { previous } else { base },
        bytes,
        &mut map,
    )?;
    for (k, v) in &mut map {
        if k == HEADER || k == "Contents/content.hpf" {
            continue;
        }
        if let Some(src) = old.get(k) {
            *v = restore_section(src, v, &mut changes)?;
        } else if prior {
            return Err(CONFLICT.into());
        }
    }
    if prior && old.keys().any(|k| !map.contains_key(k)) {
        return Err(CONFLICT.into());
    }
    if changes.count > u32::MAX as usize {
        return Err("변경 ID 초과".into());
    }
    if changes.entries.is_empty() {
        return Ok(bytes.to_vec());
    }
    if changes.count != initial && found.is_none() {
        let name = escape(name).replace('"', "&quot;");
        authors += &format!(
            r#"<hh:trackChangeAuthor name="{name}" mark="1" id="{}"/>"#,
            changes.author
        );
        count += 1;
    }
    let header = map.get_mut(HEADER).ok_or("머리 정보 누락")?;
    if header.contains(":trackChanges") {
        return Err(CONFLICT.into());
    }
    let pos = header.find("</hh:refList>").ok_or("참조 목록 누락")?;
    header.insert_str(pos,&format!(r#"<hh:trackChanges itemCnt="{}">{}</hh:trackChanges><hh:trackChangeAuthors itemCnt="{count}">{authors}</hh:trackChangeAuthors>"#,entries+changes.count-initial,changes.entries));
    let out = rewrite_assets(bytes, &map, &images)?;
    let (yes, no) = projections(&out)?.ok_or(CONFLICT)?;
    verify(&load(bytes)?, &load(&yes)?, 0)?;
    if prior {
        let (_, prior_no) = projections(previous)?.ok_or(CONFLICT)?;
        verify(&load(&prior_no)?, &load(&no)?, 0)?;
    }
    Ok(out)
}

pub fn list(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut names = BTreeMap::new();
    let mut rows = vec![];
    if bytes.starts_with(b"PK") {
        let m = parts(bytes)?;
        let h = Document::parse(m.get(HEADER).ok_or("머리 정보 누락")?)?;
        for n in h.descendants().filter(|n| n.is_element()) {
            if n.has_tag_name("trackChangeAuthor") {
                names.insert(id(n)?, n.attribute("name").unwrap_or("?").to_owned());
            } else if n.has_tag_name("trackChange") {
                rows.push((
                    n.attribute("authorID").unwrap_or("0").parse::<u32>()?,
                    n.attribute("type").unwrap_or("?").to_string(),
                    n.attribute("date").unwrap_or("").to_owned(),
                    id(n)?,
                ));
            }
        }
    } else if !bytes.is_empty() {
        names = binary::names(bytes)?;
        for r in &load(bytes)?.document().doc_info.extra_records {
            if r.tag_id == rhwp::parser::tags::HWPTAG_TRACK_CHANGE && r.data.len() >= 26 {
                let n = |i| u16::from_le_bytes([r.data[i], r.data[i + 1]]);
                let date = format!("{}-{:02}-{:02}T{:02}:{:02}", n(4), n(6), n(8), n(10), n(12));
                let kind = match r.data[0] {
                    16 => "Insert",
                    17 => "Delete",
                    18 => "CharShape",
                    19 => "ParaShape",
                    _ => "서식",
                };
                rows.push((n(14) as u32, kind.to_owned(), date, rows.len() as u32 + 1));
            }
        }
    }
    rows.sort_by_key(|r| r.0);
    let mut out = String::new();
    if rows.len() > 12 {
        let mut totals = BTreeMap::new();
        for (who, _, _, _) in &rows {
            *totals.entry(*who).or_insert(0usize) += 1
        }
        for (who, n) in totals {
            let name = names.get(&who).map_or("작성자", String::as_str);
            out += &format!("[{who}] {name}  ·  {n}건\n");
        }
        out += "\n";
    }
    for (who, kind, date, i) in rows {
        let label = match kind.as_str() {
            "Insert" => "삽입",
            "Delete" => "삭제",
            "CharShape" => "글자 모양",
            "ParaShape" => "문단 모양",
            v => v,
        };
        let name = names.get(&who).map_or("작성자", String::as_str);
        out += &format!("[{who}] {name}  ·  {label} #{i}  {date}\n");
        if out.len() > 2_000_000 {
            out += "…";
            break;
        }
    }
    if out.is_empty() {
        out += "저장된 변경 이력이 없습니다."
    }
    Ok(out.into_bytes())
}

pub fn decide(bytes: &[u8], who: u32, accept: bool) -> Result<Vec<u8>> {
    if !bytes.starts_with(b"PK") {
        return binary::decide(bytes, who, accept);
    }
    let out = resolve(bytes, Some(who), accept)?;
    load(&out)?;
    Ok(out)
}

fn combine_xml(
    h: &str,
    base: u32,
    middle: u32,
    current: u32,
    extra: &mut Vec<String>,
) -> Result<u32> {
    let d = Document::parse(h)?;
    let shapes: Vec<_> = d
        .descendants()
        .filter(|n| n.has_tag_name("charPr"))
        .collect();
    let get = |i: u32| {
        shapes
            .iter()
            .copied()
            .find(|n| n.attribute("id").and_then(|v| v.parse::<u32>().ok()) == Some(i))
            .ok_or(CONFLICT)
    };
    let (a, b, c) = (get(base)?, get(middle)?, get(current)?);
    let mut out = h[c.range()].to_string();
    let mut edits = vec![];
    let start = c.range().start;
    let local = |r: std::ops::Range<usize>| r.start - start..r.end - start;
    for attr in c.attributes() {
        if attr.name() == "id" {
            continue;
        }
        if b.attribute(attr.name()) == Some(attr.value()) {
            if let Some(old) = a.attribute(attr.name()) {
                edits.push((
                    local(attr.range_value()),
                    escape(old).replace('"', "&quot;"),
                ));
            }
        }
    }
    let mut missing = String::new();
    for name in [
        "bold",
        "italic",
        "underline",
        "strikeout",
        "outline",
        "shadow",
        "fontRef",
        "ratio",
        "spacing",
        "relSz",
        "offset",
        "supscript",
        "subscript",
        "emboss",
        "engrave",
    ] {
        let child = |n: roxmltree::Node| {
            n.children()
                .find(|v| v.has_tag_name(name))
                .map(|v| v.range())
        };
        let (x, y, z) = (child(a), child(b), child(c));
        if y.map(|r| &h[r]) != z.clone().map(|r| &h[r]) {
            continue;
        }
        let original = x.map(|r| &h[r]).unwrap_or("");
        if let Some(r) = z {
            edits.push((local(r), original.to_string()));
        } else {
            missing += original;
        }
    }
    let id = shapes.len() + extra.len();
    edits.push((
        local(c.attribute_node("id").ok_or(CONFLICT)?.range_value()),
        id.to_string(),
    ));
    if !missing.is_empty() {
        let pos = out.rfind("</").ok_or(CONFLICT)?;
        edits.push((pos..pos, missing));
    }
    out = replace(&out, edits)?;
    if extra.len() >= 4096 {
        return Err(CONFLICT.into());
    }
    extra.push(out);
    Ok(id as u32)
}
pub(super) fn resolve(bytes: &[u8], who: Option<u32>, accept: bool) -> Result<Vec<u8>> {
    let mut m = parts(bytes)?;
    normalize(&mut m)?;
    let h = m.get(HEADER).ok_or("머리 정보 누락")?.clone();
    let d = Document::parse(&h)?;
    let mut previous = BTreeMap::new();
    let mut links = BTreeMap::new();
    let mut rebase = BTreeMap::new();
    let mut extra_styles = vec![];
    let mut originals = BTreeMap::new();
    let mut records = BTreeMap::new();
    let mut next_id = 0;
    let mut split = String::new();
    let mut copies = BTreeMap::new();
    for n in d.descendants().filter(|n| n.has_tag_name("trackChange")) {
        next_id = next_id.max(id(n)?);
        records.insert(id(n)?, n);
        if let Some(v) = n.attribute("charshapeID") {
            originals.insert(id(n)?, v.parse::<u32>()?);
        }
        if let Some(raw) = n.attribute("renkuPrevious") {
            previous.insert(id(n)?, raw.parse::<u32>()?);
        }
    }
    let mut formats = BTreeMap::new();
    let mut selected = BTreeMap::new();
    let mut edits = vec![];
    let mut remaining = 0;
    for n in d.descendants().filter(|n| n.has_tag_name("trackChange")) {
        if who.is_some() && n.attribute("authorID").and_then(|s| s.parse().ok()) != who {
            remaining += 1;
            continue;
        }
        let delete = match n.attribute("type") {
            Some("Delete") => true,
            Some("Insert") => false,
            Some(kind @ ("ParaShape" | "CharShape")) => {
                let para = kind == "ParaShape";
                let old = n
                    .attribute(if para { "parashapeID" } else { "charshapeID" })
                    .ok_or(CONFLICT)?
                    .parse::<u32>()?;
                formats.insert(id(n)?, (para, old));
                edits.push((n.range(), String::new()));
                continue;
            }
            _ => return Err(CONFLICT.into()),
        };
        selected.insert(id(n)?, delete == accept);
        edits.push((n.range(), String::new()));
    }
    if selected.is_empty() && formats.is_empty() {
        return Err("이 번호로 저장된 작성자의 변경이 없습니다.".into());
    }

    let mut retained = std::collections::BTreeSet::new();
    let mut seen = std::collections::BTreeSet::new();

    for (k, v) in &mut m {
        if k == HEADER {
            continue;
        }
        let doc = Document::parse(v)?;
        let mut edits = vec![];
        for n in doc.descendants().filter(|n| n.is_element()) {
            for (key, style, para) in [
                ("charTcId", "charPrIDRef", false),
                ("paraTcId", "paraPrIDRef", true),
            ] {
                if let Some(attr) = n.attribute_node(key) {
                    // A run exposes a single OWPML reference. Follow the earlier references
                    // retained on edits created by this editor, newest first.
                    let mut stack = vec![];
                    let mut cursor = Some(attr.value().parse::<u32>()?);
                    while let Some(id) = cursor {
                        if stack.len() >= 1024 || stack.contains(&id) {
                            return Err(CONFLICT.into());
                        }
                        stack.push(id);
                        cursor = previous.get(&id).copied();
                    }
                    if stack.iter().any(|i| formats.contains_key(i)) {
                        seen.extend(stack.iter().copied());
                        let mut kept: Vec<u32> = vec![];
                        // A prior revision may also cover adjacent runs. Split it
                        // here so rejecting that author later keeps the accepted
                        // properties only on this interval.
                        if accept
                            && !para
                            && who.is_some()
                            && stack.len() == 2
                            && formats.contains_key(&stack[0])
                            && !formats.contains_key(&stack[1])
                        {
                            let prior = stack[1];
                            let current = n.attribute(style).ok_or(CONFLICT)?.parse::<u32>()?;
                            let key = (prior, stack[0], current);
                            let clone = if let Some(&copy) = copies.get(&key) {
                                copy
                            } else {
                                let base = *originals.get(&prior).ok_or(CONFLICT)?;
                                let shape = combine_xml(
                                    &h,
                                    base,
                                    formats[&stack[0]].1,
                                    current,
                                    &mut extra_styles,
                                )?;
                                next_id = next_id.checked_add(1).ok_or(CONFLICT)?;
                                let node = records.get(&prior).ok_or(CONFLICT)?;
                                let raw = &h[node.range()];
                                let field = |s: &str| -> Result<_> {
                                    let r = node.attribute_node(s).ok_or(CONFLICT)?.range_value();
                                    let start = node.range().start;
                                    Ok(r.start - start..r.end - start)
                                };
                                split += &replace(
                                    raw,
                                    vec![
                                        (field("id")?, next_id.to_string()),
                                        (field("charshapeID")?, shape.to_string()),
                                    ],
                                )?;
                                remaining += 1;
                                copies.insert(key, next_id);
                                next_id
                            };
                            kept.push(clone);
                        }
                        let mut restore = None;
                        for i in stack {
                            if let Some(&(is_para, old)) = formats.get(&i) {
                                if para != is_para {
                                    return Err(CONFLICT.into());
                                }
                                if accept {
                                    break;
                                }
                                if let Some(&next) = kept.last() {
                                    if !para && kept.len() == 1 {
                                        let current =
                                            n.attribute(style).ok_or(CONFLICT)?.parse::<u32>()?;
                                        restore = Some(combine_xml(
                                            &h,
                                            old,
                                            *originals.get(&next).ok_or(CONFLICT)?,
                                            current,
                                            &mut extra_styles,
                                        )?);
                                    }
                                    rebase.insert(next, old);
                                } else {
                                    restore = Some(old);
                                }
                            } else {
                                kept.push(i)
                            }
                        }
                        if let Some(old) = restore {
                            edits.push((
                                n.attribute_node(style).ok_or(CONFLICT)?.range_value(),
                                old.to_string(),
                            ));
                        }
                        if let Some(i) = kept.first() {
                            edits.push((attr.range_value(), i.to_string()));
                        } else {
                            edits.push((attr.range(), String::new()));
                        }
                        for (index, &i) in kept.iter().enumerate() {
                            retained.insert(i);
                            links.insert(i, kept.get(index + 1).copied());
                        }
                    } else {
                        retained.extend(stack);
                    }
                }
            }
        }
        let mut removed = vec![];
        for ps in stories(&doc) {
            let mut active = BTreeMap::new();
            let mut visible = 0usize;
            let mut hidden = 0usize;
            for (index, p) in ps.iter().enumerate() {
                let ends = |n: roxmltree::Node| {
                    terminal(n)
                        && n.attribute("TcId")
                            .and_then(|s| s.parse::<u32>().ok())
                            .is_some_and(|id| selected.get(&id) == Some(&true))
                };
                let join = index + 1 < ps.len() && runs(*p).iter().any(|t| t.children().any(ends));
                for run in p.children().filter(|n| n.has_tag_name("run")) {
                    for t in run.children().filter(|n| n.is_element()) {
                        if !t.has_tag_name("t") {
                            if hidden > 0
                                && matches!(
                                    t.tag_name().name(),
                                    "pic"
                                        | "tbl"
                                        | "equation"
                                        | "rect"
                                        | "ellipse"
                                        | "line"
                                        | "arc"
                                        | "polygon"
                                        | "curve"
                                        | "container"
                                        | "connectLine"
                                        | "textart"
                                )
                            {
                                removed.push(t.range());
                                continue;
                            }
                            visible += 1;
                            continue;
                        }
                        for n in t.children() {
                            let Some((tc, id, delete, start)) = edge(n)? else {
                                if hidden > 0 {
                                    if !n.is_text()
                                        && !matches!(
                                            n.tag_name().name(),
                                            "tab" | "lineBreak" | "hyphen" | "nbSpace" | "fwSpace"
                                        )
                                    {
                                        return Err(CONFLICT.into());
                                    }
                                    edits.push((n.range(), String::new()))
                                } else {
                                    visible += 1
                                }
                                continue;
                            };
                            let i = u32::try_from(tc)?;
                            let erase = selected.get(&i) == Some(&true);
                            let key = (tc, id, delete);
                            if start {
                                seen.insert(i);
                                if active.insert(key, (n.range(), visible)).is_some() {
                                    return Err(CONFLICT.into());
                                }
                                if erase {
                                    hidden += 1
                                }
                            } else {
                                let (begin, pos) = active.remove(&key).ok_or(CONFLICT)?;
                                if erase {
                                    hidden -= 1
                                }
                                let keep_end = terminal(n) && !join;
                                if selected.contains_key(&i) || (visible == pos && !keep_end) {
                                    edits.push((begin, String::new()));
                                    edits.push((n.range(), String::new()));
                                } else {
                                    if terminal(n) && join {
                                        edits.push((
                                            n.attribute_node("paraend").unwrap().range_value(),
                                            "0".into(),
                                        ))
                                    }
                                }
                            }
                        }
                    }
                }
                if join {
                    let next = ps.get(index + 1).ok_or(CONFLICT)?;
                    if p.next_sibling_element() != Some(*next) {
                        return Err(CONFLICT.into());
                    }
                    let end = p.range().start + v[p.range()].rfind("</").ok_or(CONFLICT)?;
                    let start = next.range().start + v[next.range()].find('>').ok_or(CONFLICT)? + 1;
                    removed.push(end..start);
                } else {
                    visible += 1
                }
                if join || index > 0 && runs(ps[index - 1]).iter().any(|t| t.children().any(ends)) {
                    for line in p.children().filter(|x| x.has_tag_name("linesegarray")) {
                        edits.push((line.range(), String::new()));
                    }
                }
            }
            if !active.is_empty() {
                return Err(CONFLICT.into());
            }
        }
        for r in removed {
            edits.retain(|(a, _)| a.start < r.start || a.start >= r.end);
            edits.push((r, String::new()));
        }
        *v = replace(v, edits)?;
        for n in Document::parse(v)?.descendants().filter(|n| n.is_element()) {
            for attr in ["TcId", "charTcId", "paraTcId"] {
                if let Some(id) = n.attribute(attr) {
                    retained.insert(id.parse::<u32>()?);
                }
            }
        }
    }
    if seen.is_empty() {
        return Err(CONFLICT.into());
    }
    if !extra_styles.is_empty() {
        let list = d
            .descendants()
            .find(|n| n.has_tag_name("charProperties"))
            .ok_or(CONFLICT)?;
        let pos = list.range().start + h[list.range()].rfind("</").ok_or(CONFLICT)?;
        let count =
            list.children().filter(|n| n.has_tag_name("charPr")).count() + extra_styles.len();
        edits.push((pos..pos, extra_styles.concat()));
        edits.push((
            list.attribute_node("itemCnt")
                .ok_or(CONFLICT)?
                .range_value(),
            count.to_string(),
        ));
    }
    for n in d.descendants().filter(|n| n.has_tag_name("trackChange")) {
        let i = id(n)?;
        if let Some(v) = rebase.get(&i) {
            edits.push((
                n.attribute_node("charshapeID")
                    .or_else(|| n.attribute_node("parashapeID"))
                    .ok_or(CONFLICT)?
                    .range_value(),
                v.to_string(),
            ));
        }
        if let (Some(attr), Some(link)) = (n.attribute_node("renkuPrevious"), links.get(&i)) {
            if let Some(v) = link {
                edits.push((attr.range_value(), v.to_string()));
            } else {
                edits.push((attr.range(), String::new()));
            }
        }
        if seen.contains(&i)
            && !retained.contains(&i)
            && !selected.contains_key(&i)
            && !formats.contains_key(&i)
        {
            edits.push((n.range(), String::new()));
            remaining -= 1;
        }
    }
    if let Some(list) = d.descendants().find(|n| n.has_tag_name("trackChanges")) {
        if !split.is_empty() {
            let r = list.range();
            let pos = r.start + h[r].rfind("</").ok_or(CONFLICT)?;
            edits.push((pos..pos, split));
        }
        if let Some(a) = list.attribute_node("itemCnt") {
            edits.push((a.range_value(), remaining.to_string()))
        }
    }
    m.insert(HEADER.into(), replace(&h, edits)?);
    let output = rewrite(bytes, &m)?;
    if remaining == 0 {
        return serialize(&load(&output)?, 0, true);
    }
    Ok(output)
}

#[test]
fn two_authors() {
    let doc = |s: &str| {
        let mut c = load(&[]).unwrap();
        update(&mut c, 0, None, s, &[]).unwrap();
        serialize(&c, 0, true).unwrap()
    };
    let text = |d: &[u8]| body(&load(d).unwrap(), 0).unwrap().0;
    let base = doc("한글 본문");
    let a = save(&doc("한글 첫 본문"), &base, &[], "김 & 박").unwrap();
    let b = save(&doc("한글 첫 글"), &base, &a, "이\"름").unwrap();
    let report = String::from_utf8(list(&b).unwrap()).unwrap();
    assert!(report.contains("[1] 김 & 박") && report.contains("[2] 이\"름"));
    let partial = decide(&b, 1, false).unwrap();
    let (yes, no) = projections(&partial).unwrap().unwrap();
    assert_eq!(text(&yes), "한글 글");
    assert_eq!(text(&no), "한글 본문");
    assert_eq!(text(&decide(&partial, 2, true).unwrap()), "한글 글");
    let partial = decide(&b, 2, true).unwrap();
    assert_eq!(text(&decide(&partial, 1, true).unwrap()), "한글 첫 글");
    let b2 = save(&doc("한글 첫 글"), &base, &b, "다른 이름").unwrap();
    assert_eq!(list(&b2).unwrap(), list(&b).unwrap());
    assert!(!parts(&b2).unwrap()[HEADER].contains("다른 이름"));
    assert!(decide(&b2, 999, false).is_err());
    let first = save(&doc("새 한글 첫 본문"), &base, &a, "앞").unwrap();
    let accepted = projections(&first).unwrap().unwrap().0;
    assert_eq!(text(&accepted), "새 한글 첫 본문");
    assert!(save(&doc("한글 첫째 본문"), &base, &a, "중첩").is_ok());
}

#[test]
fn nested_authors() {
    for xml in [false, true] {
        let doc = |s: &str| {
            let mut c = load(&[]).unwrap();
            update(&mut c, 0, None, s, &[]).unwrap();
            serialize(&c, 0, xml).unwrap()
        };
        let base = doc("첫끝");
        let track = |prev: &[u8], text: &str, who: &str| {
            let mut history = b"RHR1".to_vec();
            history.extend((base.len() as u32).to_le_bytes());
            history.extend(&base);
            review::save_as(&doc(text), &history, false, prev, who).unwrap()
        };
        let text = |bytes: &[u8]| {
            let mut d = review::open(bytes, b"", |_| {}).unwrap();
            if d.is_empty() {
                d = bytes.to_vec()
            }
            body(&load(&d).unwrap(), 0).unwrap().0
        };
        let a = track(&[], "첫하나둘끝", "김편집");
        let b = track(&a, "첫하😀나둘끝", "이검토");
        let c = track(&b, "첫하😀나셋끝", "박교정");
        if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
            std::fs::write(
                format!("{dir}/nested-review.{}", if xml { "hwpx" } else { "hwp" }),
                &b,
            )
            .unwrap();
        }
        assert!(String::from_utf8(list(&c).unwrap())
            .unwrap()
            .contains("이검토"));
        let child = decide(&b, 2, false).unwrap();
        assert_eq!(text(&child), "첫하나둘끝");
        assert_eq!(text(&decide(&child, 1, true).unwrap()), "첫하나둘끝");
        let parent = decide(&b, 1, false).unwrap();
        assert_eq!(text(&parent), "첫끝");
        assert!(projections(&parent).unwrap().is_none());
        let keep = decide(&b, 1, true).unwrap();
        assert_eq!(text(&decide(&keep, 2, true).unwrap()), "첫하😀나둘끝");
        assert_eq!(text(&decide(&c, 3, false).unwrap()), "첫하😀나둘끝");
        assert_eq!(text(&decide(&c, 1, false).unwrap()), "첫끝");
    }
}

#[test]
fn guest_nested_review() {
    let first = include_bytes!("../../tests/nested-review-child-rejected.hwp");
    let (yes, no) = projections(first).unwrap().unwrap();
    let text = |bytes: &[u8]| body(&load(bytes).unwrap(), 0).unwrap().0;
    assert_eq!(text(&yes), "첫하나둘끝");
    assert_eq!(text(&no), "첫끝");
    let final_doc = include_bytes!("../../tests/nested-review-complete.hwp");
    assert!(projections(final_doc).unwrap().is_none());
    assert_eq!(text(final_doc), "첫하나둘끝");
    let removed = include_bytes!("../../tests/nested-review-parent-rejected.hwpx");
    assert!(projections(removed).unwrap().is_none());
    assert_eq!(text(removed), "첫끝");
}

#[test]
fn multi_and_crossing() {
    for xml in [true, false] {
        let doc = |s: &str| {
            let mut c = load(&[]).unwrap();
            update(&mut c, 0, None, s, &[]).unwrap();
            serialize(&c, 0, xml).unwrap()
        };
        let text = |d: &[u8]| body(&load(d).unwrap(), 0).unwrap().0;
        for (before, after) in [
            ("가나다라", "가나\n다라"),
            ("첫\n중간\n끝", "첫끝"),
            ("가\n나", "가\n셋\n나"),
            ("처음끝", "처음시작\n둘째\n마지막끝"),
        ] {
            let b = annotate(&doc(after), &doc(before)).unwrap();
            let (y, n) = projections(&b).unwrap().unwrap();
            assert_eq!(text(&y), after);
            assert_eq!(text(&n), before);
            assert_eq!(text(&decide(&b, 1, true).unwrap()), after);
            assert_eq!(text(&decide(&b, 1, false).unwrap()), before);
        }
        for (mid, final_text, without_a) in [
            ("가나다라마", "가나마", "가마"),
            ("가나\n다라마", "가나마", "가마"),
        ] {
            let base = doc("가라마");
            let track = |prev: &[u8], s: &str, name: &str| {
                let mut h = b"RHR1".to_vec();
                h.extend((base.len() as u32).to_le_bytes());
                h.extend(&base);
                review::save_as(&doc(s), &h, false, prev, name).unwrap()
            };
            let a = track(&[], mid, "첫작성자");
            let b = track(&a, final_text, "두번째");
            let (yes, no) = projections(&b).unwrap().unwrap();
            assert_eq!(text(&yes), final_text);
            assert_eq!(text(&no), "가라마");
            let reject_a = decide(&b, 1, false).unwrap();
            let (yes, no) = projections(&reject_a).unwrap().unwrap();
            assert_eq!(text(&yes), without_a);
            assert_eq!(text(&no), "가라마");
            assert_eq!(text(&decide(&reject_a, 2, true).unwrap()), without_a);
            assert_eq!(text(&decide(&b, 2, false).unwrap()), mid);
            if mid.contains('\n') {
                if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
                    std::fs::write(
                        format!("{dir}/cross-review.{}", if xml { "hwpx" } else { "hwp" }),
                        &b,
                    )
                    .unwrap();
                }
            }
        }
    }
}

#[test]
fn long_marker_pair() {
    let mut c = load(&[]).unwrap();
    update(&mut c, 0, None, "가나다\n라마바", &[]).unwrap();
    let input = serialize(&c, 0, true).unwrap();
    let mut m = parts(&input).unwrap();
    let h = m.get_mut(HEADER).unwrap();
    *h=h.replace("</hh:refList>",r#"<hh:trackChanges itemCnt="1"><hh:trackChange type="Insert" date="2022-01-01T00:00:00Z" authorID="1" hide="0" id="23"/></hh:trackChanges><hh:trackChangeAuthors itemCnt="1"><hh:trackChangeAuthor name="가" mark="1" id="1"/></hh:trackChangeAuthors></hh:refList>"#);
    let s = m.get_mut("Contents/section0.xml").unwrap();
    *s = s
        .replace("가나다", r#"가<hp:insertBegin Id="8" TcId="23"/>나다"#)
        .replace(
            "라마바",
            r#"라마<hp:insertEnd Id="8" TcId="23" paraend="0"/>바"#,
        );
    let marked = rewrite(&input, &m).unwrap();
    let (y, n) = projections(&marked).unwrap().unwrap();
    let text = |d: &[u8]| body(&load(d).unwrap(), 0).unwrap().0;
    assert_eq!(text(&y), "가나다\n라마바");
    assert_eq!(text(&n), "가바");
    assert_eq!(text(&decide(&marked, 1, false).unwrap()), "가바");
}

#[test]
fn guest_crossings() {
    let text = |d: &[u8]| body(&load(d).unwrap(), 0).unwrap().0;
    for (bytes, expected) in [
        (
            include_bytes!("../../tests/cross-review-first-rejected.hwp").as_slice(),
            "가마",
        ),
        (
            include_bytes!("../../tests/cross-review-second-rejected.hwpx").as_slice(),
            "가나\n다라마",
        ),
    ] {
        let (y, n) = projections(bytes).unwrap().unwrap();
        assert_eq!(text(&y), expected);
        assert_eq!(text(&n), "가라마");
    }
}

#[test]
fn shape_review() {
    for xml in [false, true] {
        let mut c = load(&[]).unwrap();
        update(&mut c, 0, None, "가나다", &[]).unwrap();
        let base = serialize(&c, 0, xml).unwrap();
        c.apply_char_format_native(0, 0, 0, 2, r#"{"bold":true}"#)
            .unwrap();
        c.apply_para_format_native(0, 0, r#"{"indent":1400}"#)
            .unwrap();
        let now = serialize(&c, 0, xml).unwrap();
        let tracked = annotate(&now, &base).unwrap();
        let shape = |v: &[u8]| {
            let d = load(v).unwrap();
            let p = &d.document().sections[0].paragraphs[0];
            (
                p.para_shape_id,
                p.char_shape_id_at(0),
                p.char_shape_id_at(2),
            )
        };
        assert_ne!(shape(&base).0, shape(&now).0);
        assert_ne!(shape(&base).1, shape(&now).1);
        assert_eq!(shape(&decide(&tracked, 1, false).unwrap()), shape(&base));
        assert_eq!(shape(&decide(&tracked, 1, true).unwrap()), shape(&now));
    }
}
#[test]
fn equation_review() {
    for xml in [false, true] {
        let mut c = load(&[]).unwrap();
        let base = serialize(&c, 0, xml).unwrap();
        c.insert_equation_native(0, 0, 0, "x over y", 1600, 0)
            .unwrap();
        let now = serialize(&c, 0, xml).unwrap();
        for (prev, next) in [(&base, &now), (&now, &base)] {
            let tracked = annotate(next, prev).unwrap();
            for (accept, expected) in [(false, prev), (true, next)] {
                let actual = decide(&tracked, 1, accept).unwrap();
                verify(&load(expected).unwrap(), &load(&actual).unwrap(), 0).unwrap();
            }
        }
    }
}

#[test]
fn across_cells_and_sections() {
    let mut c = load(&[]).unwrap();
    update(&mut c, 0, None, "표\n첫부분", &[]).unwrap();
    c.create_table_native(0, 0, 0, 1, 2).unwrap();
    let (para, j) = c.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(i, p)| {
            p.controls
                .iter()
                .position(|n| matches!(n, Control::Table(_)))
                .map(|j| (i, j))
        })
        .unwrap();
    for (k, s) in ["가나다", "라마바"].iter().enumerate() {
        c.insert_text_in_cell_native(0, para, j, k, 0, 0, s)
            .unwrap();
    }
    let mut second = load(&[]).unwrap();
    update(&mut second, 0, None, "끝부분", &[]).unwrap();
    c.document_mut()
        .sections
        .push(second.document().sections[0].clone());
    let input = serialize(&c, 0, true).unwrap();
    let mut m = parts(&input).unwrap();
    let h = m.get_mut(HEADER).unwrap();
    *h=h.replace("</hh:refList>",r#"<hh:trackChanges itemCnt="2"><hh:trackChange type="Insert" date="2022-01-01T00:00:00Z" authorID="1" hide="0" id="23"/><hh:trackChange type="Delete" date="2022-01-01T00:00:00Z" authorID="2" hide="1" id="24"/></hh:trackChanges><hh:trackChangeAuthors itemCnt="2"><hh:trackChangeAuthor name="가" mark="1" id="1"/><hh:trackChangeAuthor name="나" mark="2" id="2"/></hh:trackChangeAuthors></hh:refList>"#);
    for s in m.values_mut() {
        *s = s
            .replace("첫부분", r#"첫<hp:insertBegin Id="8" TcId="23"/>부분"#)
            .replace(
                "끝부분",
                r#"끝<hp:insertEnd Id="8" TcId="23" paraend="0"/>부분"#,
            )
            .replace("가나다", r#"가<hp:deleteBegin Id="9" TcId="24"/>나다"#)
            .replace(
                "라마바",
                r#"라마<hp:deleteEnd Id="9" TcId="24" paraend="0"/>바"#,
            );
    }
    let marked = rewrite(&input, &m).unwrap();
    let partial = decide(&marked, 1, false).unwrap();
    let final_doc = decide(&partial, 2, true).unwrap();
    let d = load(&final_doc).unwrap();
    assert_eq!(body(&d, 0).unwrap().0.replace("\n", ""), "표첫");
    assert_eq!(body(&d, 1).unwrap().0, "부분");
    let cells: Vec<_> = signature(&d, 0)
        .unwrap()
        .into_iter()
        .filter(|x| x.0 == 4)
        .map(|x| x.3)
        .collect();
    assert_eq!(cells, ["가", "바"]);
    if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
        std::fs::write(format!("{dir}/boundaries23.hwpx"), marked).unwrap();
    }
}

#[cfg(test)]
fn example24(bytes: &[u8], name: &str) {
    if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
        std::fs::write(
            format!(
                "{dir}/{name}24.{}",
                if bytes.starts_with(b"PK") {
                    "hwpx"
                } else {
                    "hwp"
                }
            ),
            bytes,
        )
        .unwrap();
    }
}
#[test]
fn objects24() {
    for xml in [false, true] {
        let doc = |items: &[(usize, &str)]| {
            let mut c = load(&[]).unwrap();
            update(&mut c, 0, None, "가나다라마바", &[]).unwrap();
            for &(at, s) in items.iter().rev() {
                c.insert_equation_native(0, 0, at, s, 1600, 0).unwrap();
            }
            serialize(&c, 0, xml).unwrap()
        };
        let before = doc(&[(1, "a"), (3, "b"), (5, "c")]);
        let after = doc(&[(0, "x"), (2, "c"), (4, "z")]);
        let marked = annotate(&after, &before).unwrap();
        example24(&marked, "objects");
        let anchors = |bytes: &[u8]| {
            let c = load(bytes).unwrap();
            let p = &c.document().sections[0].paragraphs[0];
            p.controls
                .iter()
                .zip(p.control_text_positions())
                .filter_map(|(c, n)| {
                    if let Control::Equation(e) = c {
                        Some((n, e.script.clone()))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(anchors(&before).len(), 3);
        for (yes, want) in [(true, &after), (false, &before)] {
            let out = decide(&marked, 1, yes).unwrap();
            assert_eq!(anchors(&out), anchors(want), "xml={xml} accept={yes}");
        }
    }
}
#[test]
fn formats24() {
    let save = |bytes: &[u8], base: &[u8], prev: &[u8], who: &str| {
        if bytes.starts_with(b"PK") {
            save(bytes, base, prev, who)
        } else {
            binary::save(bytes, base, prev, who)
        }
    };
    for xml in [false, true] {
        let mut c = load(&[]).unwrap();
        update(&mut c, 0, None, "가나다라마바", &[]).unwrap();
        let base = serialize(&c, 0, xml).unwrap();
        c.apply_char_format_native(0, 0, 0, 2, r#"{"bold":true}"#)
            .unwrap();
        c.apply_para_format_native(0, 0, r#"{"indent":1400}"#)
            .unwrap();
        let mid = serialize(&c, 0, xml).unwrap();
        let one = save(&mid, &base, &[], "김편집").unwrap();
        for mode in 0..3 {
            let text = mode == 1;
            let mut c = load(&projections(&one).unwrap().unwrap().0).unwrap();
            if mode == 2 {
                c.apply_char_format_native(0, 0, 0, 2, r#"{"italic":true}"#)
                    .unwrap();
                c.apply_para_format_native(0, 0, r#"{"indent":2100}"#)
                    .unwrap();
            } else if text {
                c.insert_text_native(0, 0, 4, "추가").unwrap();
            } else {
                c.apply_char_format_native(0, 0, 3, 5, r#"{"italic":true}"#)
                    .unwrap();
            }
            let after = serialize(&c, 0, xml).unwrap();
            let two = save(&after, &base, &one, "박교정").unwrap();
            if mode == 2 {
                example24(&two, "stacked");
            } else if !text {
                example24(&two, "formats")
            }
            let state = |bytes: &[u8]| {
                let c = load(bytes).unwrap();
                let p = &c.document().sections[0].paragraphs[0];
                (
                    p.text.clone(),
                    p.para_shape_id,
                    p.char_shape_id_at(0),
                    p.char_shape_id_at(3),
                )
            };
            let (y, n) = projections(&two).unwrap().unwrap();
            assert_eq!(state(&y), state(&after));
            assert_eq!(state(&n), state(&base));
            let no = decide(&two, 2, false).unwrap();
            assert_eq!(state(&decide(&no, 1, true).unwrap()), state(&mid));
            let first = decide(&two, 1, false).unwrap();
            assert_eq!(state(&decide(&first, 2, false).unwrap()), state(&base));
        }
    }
}
#[test]
fn tables24() {
    let mut c = load(&[]).unwrap();
    update(&mut c, 0, None, "시작\n중간\n끝", &[]).unwrap();
    for at in [2, 0] {
        c.create_table_native(0, at, 0, 1, 1).unwrap();
    }
    let targets: Vec<_> = c.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .filter_map(|(p, a)| {
            a.controls
                .iter()
                .position(|t| matches!(t, Control::Table(_)))
                .map(|i| (p, i))
        })
        .collect();
    assert_eq!(targets.len(), 2);
    for ((p, i), s) in targets.into_iter().zip(["가나다", "라마바"]) {
        c.insert_text_in_cell_native(0, p, i, 0, 0, 0, s).unwrap();
    }
    let input = serialize(&c, 0, true).unwrap();
    let mut m = parts(&input).unwrap();
    let h = m.get_mut(HEADER).unwrap();
    *h=h.replace("</hh:refList>",r#"<hh:trackChanges itemCnt="1"><hh:trackChange type="Delete" date="2022-01-01T00:00:00Z" authorID="1" hide="1" id="24"/></hh:trackChanges><hh:trackChangeAuthors itemCnt="1"><hh:trackChangeAuthor name="가" mark="1" id="1"/></hh:trackChangeAuthors></hh:refList>"#);
    let s = m.get_mut("Contents/section0.xml").unwrap();
    *s = s
        .replace("가나다", r#"가<hp:deleteBegin Id="9" TcId="24"/>나다"#)
        .replace(
            "라마바",
            r#"라마<hp:deleteEnd Id="9" TcId="24" paraend="0"/>바"#,
        );
    let marked = rewrite(&input, &m).unwrap();
    example24(&marked, "tables");
    let y = load(&decide(&marked, 1, true).unwrap()).unwrap();
    let n = load(&decide(&marked, 1, false).unwrap()).unwrap();
    verify(&c, &n, 0).unwrap();
    assert!(body(&y, 0).unwrap().0.contains("중간"));
    let cells: Vec<_> = signature(&y, 0)
        .unwrap()
        .into_iter()
        .filter(|x| x.0 == 4)
        .map(|x| x.3)
        .collect();
    assert_eq!(cells, ["가", "바"]);
}

#[test]
fn overlap25() {
    for xml in [false, true] {
        let save_doc = |bytes: &[u8], base: &[u8], prev: &[u8], who: &str| {
            if xml {
                save(bytes, base, prev, who)
            } else {
                binary::save(bytes, base, prev, who)
            }
        };
        let mut c = load(&[]).unwrap();
        update(&mut c, 0, None, "가나다라마바사아", &[]).unwrap();
        let base = serialize(&c, 0, xml).unwrap();
        c.apply_char_format_native(0, 0, 0, 5, r#"{"bold":true,"fontSize":1600}"#)
            .unwrap();
        let a = serialize(&c, 0, xml).unwrap();
        let prev = save_doc(&a, &base, &[], "김편집").unwrap();
        c.apply_char_format_native(0, 0, 3, 7, r#"{"italic":true,"fontSize":2100}"#)
            .unwrap();
        let b = serialize(&c, 0, xml).unwrap();
        let out = save_doc(&b, &base, &prev, "박교정").unwrap();
        if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
            std::fs::write(
                format!("{dir}/overlap25.{}", if xml { "hwpx" } else { "hwp" }),
                &out,
            )
            .unwrap();
        }
        let state = |bytes: &[u8]| {
            let c = load(bytes).unwrap();
            let d = c.document();
            let p = &d.sections[0].paragraphs[0];
            (0..8)
                .map(|i| {
                    let cs = &d.doc_info.char_shapes[p.char_shape_id_at(i).unwrap() as usize];
                    (cs.bold, cs.italic, cs.base_size)
                })
                .collect::<Vec<_>>()
        };
        let (yes, no) = projections(&out).unwrap().unwrap();
        assert_eq!(state(&yes), state(&b));
        assert_eq!(state(&no), state(&base));
        for first in [1, 2] {
            for accept in [false, true] {
                let partial = decide(&out, first, accept).unwrap();
                let (y, n) = projections(&partial).unwrap().unwrap();
                if xml && first == 2 && accept {
                    assert_eq!(state(&n)[3], (false, true, 2100));
                    assert_eq!(state(&n)[1], state(&base)[1]);
                }
                if first == 1 && !accept {
                    assert_eq!(state(&y)[3], (false, true, 2100));
                }
                if !accept {
                    assert_eq!(state(&n), state(&base));
                } else {
                    assert_eq!(state(&y), state(&b));
                }
                if first == 2 && !accept || first == 1 && accept {
                    assert_eq!(state(if first == 2 { &y } else { &n }), state(&a));
                }
            }
        }
        if xml {
            let mut z = zip::ZipArchive::new(Cursor::new(&out)).unwrap();
            let mut raw = String::new();
            z.by_name(HEADER).unwrap().read_to_string(&mut raw).unwrap();
            assert!(!raw.contains("renkuPrevious="));
        }
    }
}
