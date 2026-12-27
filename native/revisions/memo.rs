// Readable Hancom MEMO fields. Only the text of a normal memo is required
// to reconnect a surviving revision to the changes it superseded.
use super::*;
use review_styles::{identity, key, keys, Edge};
use roxmltree::Node;
const TITLE: &str = "서식 변경 이력 · RenkuHWP";
const SEP: &str = " │ ";
const BAD: &str = "이전 서식 메모의 변경 대상을 확인할 수 없습니다.";
fn num(n: Node, k: &str) -> Option<u32> {
    n.attribute(k)?.parse().ok()
}
fn summary(n: Node) -> String {
    let mut s = vec![];
    if n.has_tag_name("charPr") {
        if let Some(h) = num(n, "height") {
            s.push(format!("{}pt", h as f64 / 100.))
        }
        for (tag, label) in [
            ("bold", "굵게"),
            ("italic", "기울임"),
            ("underline", "밑줄"),
            ("strikeout", "취소선"),
            ("supscript", "위 첨자"),
            ("subscript", "아래 첨자"),
        ] {
            if n.children().any(|a| {
                a.has_tag_name(tag)
                    && a.attribute("type") != Some("NONE")
                    && a.attribute("shape") != Some("NONE")
            }) {
                s.push(label.into())
            }
        }
        if let Some(v) = n.attribute("textColor") {
            s.push(v.into())
        }
    } else {
        for (tag, attr, label) in [
            ("align", "horizontal", "정렬"),
            ("intent", "value", "들여쓰기"),
            ("lineSpacing", "value", "줄 간격"),
        ] {
            if let Some(v) = n
                .descendants()
                .find(|a| a.has_tag_name(tag))
                .and_then(|a| a.attribute(attr))
            {
                let value = match v {
                    "JUSTIFY" => "양쪽".into(),
                    "LEFT" => "왼쪽".into(),
                    "RIGHT" => "오른쪽".into(),
                    "CENTER" => "가운데".into(),
                    _ if tag == "intent" => {
                        format!("{}pt", v.parse::<f64>().unwrap_or_default() / 100.)
                    }
                    _ => v.to_string(),
                };
                s.push(format!("{label} {value}"));
            }
        }
    }
    s.join(", ")
}
#[derive(Default)]
struct Catalog<'a> {
    shapes: BTreeMap<(bool, u32), Node<'a, 'a>>,
    changes: BTreeMap<u32, Node<'a, 'a>>,
    authors: BTreeMap<u32, &'a str>,
}
impl<'a> Catalog<'a> {
    fn new(d: &'a Document<'a>) -> Self {
        let mut out = Self::default();
        for n in d.descendants().filter(|n| n.is_element()) {
            let Some(id) = num(n, "id") else { continue };
            match n.tag_name().name() {
                "charPr" | "paraPr" => {
                    out.shapes.insert((n.has_tag_name("paraPr"), id), n);
                }
                "trackChange" => {
                    out.changes.insert(id, n);
                }
                "trackChangeAuthor" => {
                    out.authors.insert(id, n.attribute("name").unwrap_or(""));
                }
                _ => {}
            }
        }
        out
    }
    fn describe(&self, para: bool, shape: u32) -> String {
        let text = self
            .shapes
            .get(&(para, shape))
            .map(|n| summary(*n))
            .unwrap_or_default();
        format!("모양 {shape} ({text})")
    }
}

fn field(id: u32, number: u32, lines: &[String]) -> (String, String) {
    let date = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    let mut text = String::new();
    for line in std::iter::once(TITLE).chain(lines.iter().map(String::as_str)) {
        text += &format!(
            r#"<hp:p id="0" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"><hp:t>{}</hp:t></hp:run></hp:p>"#,
            escape(line)
        );
    }
    let begin = format!(
        r#"<hp:ctrl><hp:fieldBegin id="{id}" type="MEMO" name="" editable="1" dirty="1"><hp:parameters cnt="7" name=""><hp:integerParam name="Prop">0</hp:integerParam><hp:stringParam name="Command">MEMO/65535/{number}/0/0/RenkuHWP/\;;</hp:stringParam><hp:stringParam name="ID">memo{number}</hp:stringParam><hp:integerParam name="Number">{number}</hp:integerParam><hp:stringParam name="Author">RenkuHWP</hp:stringParam><hp:stringParam name="MemoShapeIDRef">65535</hp:stringParam><hp:stringParam name="CreateDateTime">{date}</hp:stringParam></hp:parameters><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">{text}</hp:subList></hp:fieldBegin></hp:ctrl>"#
    );
    (
        begin,
        format!(r#"<hp:ctrl><hp:fieldEnd beginIDRef="{id}"/></hp:ctrl>"#),
    )
}

fn spans<'a>(p: Node<'a, 'a>) -> Vec<(Node<'a, 'a>, usize, usize)> {
    let mut pos = 1;
    let mut out = vec![];
    for run in p.children().filter(|v| v.has_tag_name("run")) {
        let start = pos;
        for t in run.children().filter(|v| v.has_tag_name("t")) {
            pos += t
                .children()
                .filter(|v| v.is_text())
                .filter_map(|v| v.text())
                .map(|v| v.chars().count())
                .sum::<usize>();
        }
        if pos > start {
            out.push((run, start, pos - 1));
        }
    }
    out
}
pub(super) fn write(
    d: &Document,
    parts: &Parts,
    out: &mut Parts,
    links: &roundtrip::Links,
) -> Result<()> {
    let c = Catalog::new(d);
    let mut serial = 0u32;
    let mut used = std::collections::BTreeSet::new();
    for (_, xml) in parts
        .iter()
        .filter(|(k, _)| k.starts_with("Contents/section"))
    {
        for n in Document::parse(xml)?.descendants() {
            if n.has_tag_name("fieldBegin") {
                used.extend(num(n, "id"));
            }
            if n.attribute("name") == Some("Number") {
                serial = serial.max(n.text().and_then(|s| s.parse().ok()).unwrap_or(0));
            }
        }
    }
    let mut id = 1u32;
    for (path, xml) in parts
        .iter()
        .filter(|(k, _)| k.starts_with("Contents/section"))
    {
        let doc = Document::parse(xml)?;
        let mut edits = vec![];
        for p in doc
            .descendants()
            .filter(|n| n.has_tag_name("p") && !n.ancestors().any(|a| a.has_tag_name("fieldBegin")))
        {
            let spans = spans(p);
            let mut lines = vec![];
            let mut left = usize::MAX;
            let mut right = 0;
            for (i, (run, start, end)) in spans.iter().enumerate() {
                for para in [true, false] {
                    if para && i > 0 {
                        continue;
                    }
                    let n = if para { p } else { *run };
                    let Some(mut current) = num(n, if para { "paraTcId" } else { "charTcId" })
                    else {
                        continue;
                    };
                    if !links.contains_key(&current) {
                        continue;
                    }
                    let mut after =
                        num(n, if para { "paraPrIDRef" } else { "charPrIDRef" }).ok_or(BAD)?;
                    let mut label = if para {
                        "문단 전체".to_owned()
                    } else {
                        format!("글자 {start}~{end}")
                    };
                    let mut depth = 0;
                    loop {
                        depth += 1;
                        if depth > 1024 {
                            return Err(BAD.into());
                        }
                        let record = *c.changes.get(&current).ok_or(BAD)?;
                        let before = num(record, if para { "parashapeID" } else { "charshapeID" })
                            .ok_or(BAD)?;
                        let name = c
                            .authors
                            .get(&num(record, "authorID").ok_or(BAD)?)
                            .ok_or(BAD)?
                            .replace(SEP, " ｜ ");
                        let date = record.attribute("date").ok_or(BAD)?;
                        lines.push(
                            [
                                label,
                                format!("변경 {current}"),
                                name,
                                date.into(),
                                format!(
                                    "{} → {}",
                                    c.describe(para, before),
                                    c.describe(para, after)
                                ),
                            ]
                            .join(SEP),
                        );
                        let Some(old) = links.get(&current) else {
                            break;
                        };
                        after = before;
                        current = *old;
                        label = "이전 변경".into();
                    }
                    left = left.min(run.range().start);
                    right = right.max(if para {
                        spans.last().unwrap().0.range().end
                    } else {
                        run.range().end
                    });
                }
            }
            if !lines.is_empty() {
                while used.contains(&id) {
                    id = id.checked_add(1).ok_or(BAD)?
                }
                used.insert(id);
                serial = serial.checked_add(1).ok_or(BAD)?;
                let (begin, end) = field(id, serial, &lines);
                let a = left + xml[left..right].find('>').ok_or(BAD)? + 1;
                let b = left + xml[left..right].rfind("</").ok_or(BAD)?;
                edits.push((a..a, begin));
                edits.push((b..b, end));
            }
        }
        if !edits.is_empty() {
            out.insert(path.clone(), replace(xml, edits)?);
        }
    }
    Ok(())
}
pub(super) struct Row {
    anchor: Option<(u32, bool)>,
    number: u32,
    author: String,
    date: String,
    before: String,
}
fn parse_note(field: Node) -> Option<Vec<Row>> {
    if field.attribute("type") != Some("MEMO")
        || !field
            .descendants()
            .any(|n| n.attribute("name") == Some("Author") && n.text() == Some("RenkuHWP"))
    {
        return None;
    }
    let mut lines = field
        .descendants()
        .filter(|n| n.has_tag_name("p"))
        .map(|p| {
            p.descendants()
                .filter(|n| n.has_tag_name("t"))
                .filter_map(|n| n.text())
                .collect::<String>()
        });
    if lines.next()? != TITLE {
        return None;
    }
    let p = field.ancestors().find(|n| n.has_tag_name("p"))?;
    let ranges = spans(p);
    let mut rows = vec![];
    for line in lines {
        let parts = line.split(SEP).collect::<Vec<_>>();
        let [label, number, author, date, change] = parts.as_slice() else {
            return None;
        };
        let anchor = match *label {
            "문단 전체" => Some((num(p, "paraTcId")?, true)),
            "이전 변경" if !rows.is_empty() => None,
            _ => {
                let start = label
                    .strip_prefix("글자 ")?
                    .split_once('~')?
                    .0
                    .parse::<usize>()
                    .ok()?;
                let run = ranges
                    .iter()
                    .find(|(_, l, r)| *l <= start && start <= *r)?
                    .0;
                Some((num(run, "charTcId")?, false))
            }
        };
        let number = number.strip_prefix("변경 ")?.parse().ok()?;
        let (before, _) = change.split_once(" → ")?;
        rows.push(Row {
            anchor,
            number,
            author: author.to_string(),
            date: date.to_string(),
            before: before.to_string(),
        });
    }
    (rows.len() >= 2).then_some(rows)
}
// Remove generated pairs only from the working projection. User comments
// and incomplete/edited fields must not be consumed as history.
pub(super) fn take(parts: &mut Parts) -> Result<Vec<Row>> {
    let mut rows = vec![];
    for xml in parts.values_mut() {
        if !xml.contains(TITLE) {
            continue;
        }
        let d = Document::parse(xml)?;
        let ends = d
            .descendants()
            .filter(|n| n.has_tag_name("fieldEnd"))
            .filter_map(|n| Some((num(n, "beginIDRef")?, n)))
            .collect::<BTreeMap<_, _>>();
        let mut edits = vec![];
        for f in d.descendants().filter(|n| n.has_tag_name("fieldBegin")) {
            let Some(parsed) = parse_note(f) else {
                continue;
            };
            let Some(end) = num(f, "id").and_then(|i| ends.get(&i)) else {
                continue;
            };
            for n in [f, *end] {
                let ctrl = n.parent_element().ok_or(BAD)?;
                let remove = if ctrl.has_tag_name("ctrl")
                    && ctrl.children().filter(|c| c.is_element()).count() == 1
                {
                    ctrl
                } else {
                    n
                };
                edits.push((remove.range(), String::new()));
            }
            rows.extend(parsed);
        }
        if !edits.is_empty() {
            *xml = replace(xml, edits)?;
        }
    }
    Ok(rows)
}
pub(super) fn restore(header: &str, parts: &Parts, rows: Vec<Row>) -> Result<Vec<Edge>> {
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let d = Document::parse(header)?;
    let c = Catalog::new(&d);
    let ids = keys(&d, parts, false).ok_or(BAD)?;
    let mut result = BTreeMap::new();
    let mut known = BTreeMap::new();
    let mut parent = String::new();
    let mut para = false;
    for row in rows {
        if let Some((i, is_para)) = row.anchor {
            para = is_para;
            let n = *c.changes.get(&i).ok_or(BAD)?;
            if c.authors.get(&num(n, "authorID").ok_or(BAD)?).copied() != Some(&row.author)
                || n.attribute("date").and_then(|s| s.get(..16)) != row.date.get(..16)
            {
                return Err(BAD.into());
            }
            parent = ids.get(&i).ok_or(BAD)?.clone();
            continue;
        }
        let kind = if para { "ParaShape" } else { "CharShape" };
        let mut shape = row
            .before
            .strip_prefix("모양 ")
            .and_then(|s| s.split_once(' '))
            .and_then(|(s, _)| s.parse::<u32>().ok())
            .ok_or(BAD)?;
        if c.describe(para, shape) != row.before {
            let label = row.before.split_once(" (").ok_or(BAD)?.1;
            let mut choices = c.shapes.keys().filter(|(p, n)| {
                *p == para
                    && c.describe(para, *n)
                        .split_once(" (")
                        .is_some_and(|(_, s)| s == label)
            });
            shape = choices.next().ok_or(BAD)?.1;
            if choices.next().is_some() {
                return Err(BAD.into());
            }
        }
        let hash = roundtrip::style(*c.shapes.get(&(para, shape)).ok_or(BAD)?);
        let time = chrono::NaiveDateTime::parse_from_str(&row.date, "%Y-%m-%dT%H:%M:%SZ")?
            .format("%Y%m%d%H%M%S")
            .to_string();
        let old = if let Some(k) = known.get(&row.number) {
            String::clone(k)
        } else {
            let candidates = c
                .changes
                .iter()
                .filter(|(_, n)| {
                    n.attribute("type") == Some(kind)
                        && num(**n, if para { "parashapeID" } else { "charshapeID" }) == Some(shape)
                        && n.attribute("date").and_then(|s| s.get(..16)) == row.date.get(..16)
                        && num(**n, "authorID")
                            .and_then(|a| c.authors.get(&a))
                            .copied()
                            == Some(row.author.as_str())
                })
                .map(|(i, _)| *i)
                .collect::<Vec<_>>();
            let k = if !candidates.is_empty() {
                let i = if candidates.len() == 1 {
                    candidates[0]
                } else if candidates.contains(&row.number) {
                    row.number
                } else {
                    return Err(BAD.into());
                };
                ids.get(&i).ok_or(BAD)?.clone()
            } else {
                format!(
                    "{}:{}:{}",
                    key(&identity(kind, &row.author, &row.date).ok_or(BAD)?),
                    &hash[..16],
                    row.number
                )
            };
            known.insert(row.number, k.clone());
            k
        };
        let edge = (parent.clone(), old.clone(), row.author, time, para, hash);
        if result
            .insert(parent, edge.clone())
            .is_some_and(|v| v != edge)
        {
            return Err(BAD.into());
        }
        parent = old;
    }
    Ok(result.into_values().collect())
}
