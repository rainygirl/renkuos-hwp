use super::*;
use chrono::{Datelike, Timelike};
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use rhwp::{
    model::{
        document::RawRecord,
        paragraph::{Paragraph, RangeTag},
    },
    parser::{record::Record, tags::HWPTAG_TRACK_CHANGE as CHANGE},
};
fn entry(delete: bool) -> RawRecord {
    let date = chrono::Utc::now();
    let mut data = vec![0u8; 26];
    data[0] = if delete { 17 } else { 16 };
    for (i, n) in [
        date.year() as u32,
        date.month(),
        date.day(),
        date.hour(),
        date.minute(),
    ]
    .iter()
    .enumerate()
    {
        data[4 + i * 2..6 + i * 2].copy_from_slice(&(*n as u16).to_le_bytes());
    }
    data[14] = 1;
    data[22] = delete as u8;
    RawRecord {
        tag_id: CHANGE,
        level: 1,
        data,
    }
}
// Coordinates in HWP RangeTag are UTF-16 offsets including control slots.
// Work in scalar offsets only after both endpoints have been validated.
const NAMES: &str = "RenkuHWPAuthors";
const BAD: &str = "변경 범위와 문단 구조가 맞지 않습니다.";
type Names = BTreeMap<u32, String>;
const AUTHOR: u16 = CHANGE + 1;
// Hancom uses one-based ordinals in the author table. Its length counts
// UTF-16 code units, followed by a 32-bit mark and a reserved word.
fn native_name(data: &[u8]) -> Option<String> {
    let units = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    if !(1..=4096).contains(&units) || data.len() != 12 + units * 2 {
        return None;
    }
    let s = String::from_utf16(
        &data[4..4 + units * 2]
            .chunks_exact(2)
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect::<Vec<_>>(),
    )
    .ok()?;
    (!s.trim().is_empty() && !s.chars().any(char::is_control)).then_some(s)
}
fn author_record(name: &str) -> RawRecord {
    let mut data = (name.encode_utf16().count() as u32).to_le_bytes().to_vec();
    data.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
    data.extend(1u32.to_le_bytes());
    data.extend(0u32.to_le_bytes());
    RawRecord {
        tag_id: AUTHOR,
        level: 1,
        data,
    }
}
pub fn names(bytes: &[u8]) -> Result<Names> {
    let mut f = cfb::CompoundFile::open(Cursor::new(bytes))?;
    let mut result = Names::new();
    if f.is_stream(NAMES) {
        let mut data = vec![];
        f.open_stream(NAMES)?.take(1 << 20).read_to_end(&mut data)?;
        result = serde_json::from_slice(&data)?;
    }
    if let Some((records, _)) = read_info(bytes)? {
        for (index, r) in records.iter().filter(|r| r.tag_id == AUTHOR).enumerate() {
            if let Some(name) = native_name(&r.data) {
                result.insert(index as u32 + 1, name);
            }
        }
    }
    Ok(result)
}
fn owner(r: &RawRecord) -> u16 {
    u16::from_le_bytes([r.data[14], r.data[15]])
}
fn tracked(tag: u32) -> bool {
    matches!(tag >> 24, 16..=19)
}
type Span = (usize, usize, usize);
fn spans(p: &Paragraph, records: &[RawRecord]) -> Result<Vec<Span>> {
    let mut out = vec![];
    let chars: Vec<_> = p.text.chars().collect();
    for t in p.range_tags.iter().filter(|t| tracked(t.tag)) {
        let i = (t.tag & 0xffffff) as usize;
        if i == 0 || i > records.len() || records[i - 1].data[0] as u32 != t.tag >> 24 {
            return Err(BAD.into());
        }
        let a = if t.start.checked_add(1) == Some(p.char_count) {
            chars.len()
        } else {
            p.char_offsets.binary_search(&t.start).map_err(|_| BAD)?
        };
        let b = if t.end == p.char_count {
            chars.len() + 1
        } else {
            let b = p.char_offsets.partition_point(|&v| v < t.end);
            if b == 0
                || b > chars.len()
                || p.char_offsets[b - 1] + chars[b - 1].len_utf16() as u32 != t.end
            {
                return Err(BAD.into());
            }
            b
        };
        if b <= a {
            return Err(BAD.into());
        }
        out.push((a, b, i - 1));
    }
    Ok(out)
}
fn put(p: &mut Paragraph, rs: &[RawRecord], ranges: &[Span]) -> Result<()> {
    p.range_tags.retain(|t| !tracked(t.tag));
    let chars: Vec<_> = p.text.chars().collect();
    for &(a, b, i) in ranges {
        if i >= 0xffffff || b <= a || b > chars.len() + 1 {
            return Err(BAD.into());
        }
        p.range_tags.push(RangeTag {
            start: if a == chars.len() {
                p.char_count.checked_sub(1).ok_or(BAD)?
            } else {
                *p.char_offsets.get(a).ok_or(BAD)?
            },
            end: if b == chars.len() + 1 {
                p.char_count
            } else {
                *p.char_offsets.get(b - 1).ok_or(BAD)? + chars[b - 1].len_utf16() as u32
            },
            tag: ((rs[i].data[0] as u32) << 24) | (i + 1) as u32,
        });
    }
    p.invalidate_layout_inputs();
    Ok(())
}
use flow::mask;
// Compare positions in the same text. Style IDs refer to the document's
// existing shape tables, which the editor extends when applying a style.
fn slots(p: &Paragraph) -> Vec<u32> {
    let mut at = 0;
    let mut slots = vec![];
    let mut chars = p.text.chars();
    for offset in p
        .char_offsets
        .iter()
        .copied()
        .chain([p.char_count.saturating_sub(1)])
    {
        while at + 8 <= offset && slots.len() < p.controls.len() {
            slots.push(at);
            at += 8;
        }
        if let Some(c) = chars.next() {
            at = offset + if c == '\t' { 8 } else { c.len_utf16() as u32 };
        }
    }
    slots
}
fn object_marks(a: &Paragraph, b: &mut Paragraph, rs: &mut Vec<RawRecord>, who: u16) -> Result<()> {
    let object = |c: &Control| {
        matches!(
            c,
            Control::Equation(_) | Control::Picture(_) | Control::Table(_)
        )
    };
    if !a.controls.iter().chain(&b.controls).any(object) {
        return Ok(());
    }
    let geometry = |c: &rhwp::model::shape::CommonObjAttr| {
        (
            c.horizontal_offset,
            c.vertical_offset,
            c.width,
            c.height,
            c.z_order,
            c.treat_as_char,
        )
    };
    let same = |x: &Control, y: &Control| match (x, y) {
        (Control::Equation(x), Control::Equation(y)) => {
            x.script == y.script
                && x.font_size == y.font_size
                && geometry(&x.common) == geometry(&y.common)
        }
        (Control::Picture(x), Control::Picture(y)) => {
            x.image_attr.bin_data_id == y.image_attr.bin_data_id
                && geometry(&x.common) == geometry(&y.common)
        }
        (Control::Table(x), Control::Table(y)) => {
            geometry(&x.common) == geometry(&y.common)
                && x.row_count == y.row_count
                && x.col_count == y.col_count
        }
        _ => std::mem::discriminant(x) == std::mem::discriminant(y),
    };
    // Compare control slots on the text axis, excluding earlier eight-unit controls.
    let anchors = |p: &Paragraph| -> Result<Vec<u32>> {
        let v = slots(p);
        if v.len() != p.controls.len() {
            return Err(BAD.into());
        }
        Ok(v.into_iter()
            .enumerate()
            .map(|(i, x)| x - i as u32 * 8)
            .collect())
    };
    let old = anchors(a)?;
    let new = anchors(b)?;
    let mut mark = |delete: bool, start: u32| {
        let mut rec = entry(delete);
        rec.data[14..16].copy_from_slice(&who.to_le_bytes());
        rs.push(rec);
        RangeTag {
            start,
            end: start + 8,
            tag: ((if delete { 17 } else { 16 }) << 24) | rs.len() as u32,
        }
    };
    let (mut i, mut j, mut k) = (0, 0, 0);
    while i < old.len() || j < new.len() {
        let x = old.get(i).copied().unwrap_or(u32::MAX);
        let y = new.get(j).copied().unwrap_or(u32::MAX);
        if x == y && same(&a.controls[i], &b.controls[k]) {
            i += 1;
            j += 1;
            k += 1;
            continue;
        }
        let pos = x.min(y) + 8 * k as u32;
        if y < x || (y == x && !object(&a.controls[i])) {
            if object(&b.controls[k]) {
                b.range_tags.push(mark(false, pos))
            }
            j += 1;
            k += 1;
            continue;
        }
        if !object(&a.controls[i]) {
            i += 1;
            continue;
        }
        b.controls.insert(k, a.controls[i].clone());
        b.ctrl_data_records.resize(b.controls.len() - 1, None);
        b.ctrl_data_records
            .insert(k, a.ctrl_data_records.get(i).cloned().flatten());
        b.control_mask |= a.control_mask;
        b.char_count += 8;
        b.has_para_text = true;
        for x in &mut b.char_offsets {
            if *x >= pos {
                *x += 8
            }
        }
        for x in &mut b.char_shapes {
            if x.start_pos > pos {
                x.start_pos += 8
            }
        }
        for x in &mut b.range_tags {
            if x.start >= pos {
                x.start += 8
            }
            if x.end > pos {
                x.end += 8
            }
        }
        b.range_tags.push(mark(true, pos));
        i += 1;
        k += 1;
    }
    Ok(())
}
fn mark_changes(a: &Paragraph, b: &mut Paragraph, rs: &mut Vec<RawRecord>, who: u16) -> Result<()> {
    let mut ranges = vec![];
    let mut mark = |kind: u8, old: u32, start: u32, end: u32| {
        let mut rec = entry(kind == 17);
        rec.data[14..16].copy_from_slice(&who.to_le_bytes());
        if kind >= 18 {
            rec.data[0] = kind;
            rec.data[18] = 4;
            rec.data[22..26].copy_from_slice(&old.to_le_bytes());
            rec.data.extend([0; 4]);
        }
        rs.push(rec);
        ranges.push(RangeTag {
            start,
            end,
            tag: ((kind as u32) << 24) | rs.len() as u32,
        });
    };
    if a.para_shape_id != b.para_shape_id {
        mark(19, a.para_shape_id as u32 + 1, 0, b.char_count);
    }
    let mut span = None;
    for (i, c) in b.text.chars().enumerate() {
        let old = a.char_shape_id_at(i).unwrap_or(0);
        let new = b.char_shape_id_at(i).unwrap_or(0);
        let start = *b.char_offsets.get(i).ok_or(BAD)?;
        let end = start + c.len_utf16() as u32;
        if let Some((id, l, r)) = span {
            if old == id && old != new && start == r {
                span = Some((id, l, end));
                continue;
            }
            mark(18, id, l, r);
        }
        span = (old != new).then_some((old, start, end));
    }
    if let Some((id, l, r)) = span {
        mark(18, id, l, r);
    }
    // Split both generations at every boundary. Each new interval carries
    // an independent undo shape even if the editor coalesced adjacent runs.
    let cuts: std::collections::BTreeSet<_> = b
        .range_tags
        .iter()
        .chain(&ranges)
        .filter(|r| r.tag >> 24 == 18)
        .flat_map(|r| [r.start, r.end])
        .collect();
    let old_len = b.range_tags.len();
    let mut budget = 65535usize;
    for (index, r) in std::mem::take(&mut b.range_tags)
        .into_iter()
        .chain(ranges)
        .enumerate()
    {
        if r.tag >> 24 != 18 || r.start >= r.end {
            b.range_tags.push(r);
            continue;
        }
        let mut start = r.start;
        for &end in cuts.range((start + 1)..=r.end) {
            budget = budget.checked_sub(1).ok_or(BAD)?;
            let mut part = RangeTag {
                start,
                end,
                tag: r.tag,
            };
            if index >= old_len && start != r.start {
                let orig = (r.tag & 0xffffff) as usize;
                rs.push(rs[orig - 1].clone());
                part.tag = (18 << 24) | rs.len() as u32;
            }
            b.range_tags.push(part);
            start = end;
        }
    }
    object_marks(a, b, rs, who)?;
    b.invalidate_layout_inputs();
    Ok(())
}
fn restore(
    old: &[Paragraph],
    new: &mut Vec<Paragraph>,
    rs: &mut Vec<RawRecord>,
    who: u16,
    found: &mut [bool],
) -> Result<()> {
    if old.len() == new.len() {
        for (a, b) in old.iter().zip(new.iter_mut()) {
            for (x, y) in a.controls.iter().zip(&mut b.controls) {
                if let (Control::Table(t), Control::Table(u)) = (x, y) {
                    if t.cells.len() != u.cells.len() {
                        return Err(BAD.into());
                    }
                    for (l, r) in t.cells.iter().zip(&mut u.cells) {
                        restore(&l.paragraphs, &mut r.paragraphs, rs, who, found)?;
                        r.dirty_flag = true;
                    }
                }
            }
        }
    }
    if old.len() == new.len()
        && !old.iter().any(|p| {
            p.range_tags
                .iter()
                .any(|r| matches!(r.tag >> 24, 16 | 17) && r.end == p.char_count)
        })
    {
        for (a, b) in old.iter().zip(new.iter_mut()) {
            if a.text == b.text && !a.range_tags.iter().any(|t| matches!(t.tag >> 24, 16 | 17)) {
                for t in a
                    .range_tags
                    .iter()
                    .filter(|t| matches!(t.tag >> 24, 18 | 19))
                {
                    let id = (t.tag & 0xffffff).checked_sub(1).ok_or(BAD)? as usize;
                    *found.get_mut(id).ok_or(BAD)? = true;
                    b.range_tags.push(t.clone());
                }
                mark_changes(a, b, rs, who)?;
                continue;
            }
            let mut src = a.clone();
            let mut para = vec![];
            src.range_tags.retain(|t| {
                if t.tag >> 24 == 19 {
                    para.push(t.clone());
                    false
                } else {
                    true
                }
            });
            let mut one = vec![std::mem::take(b)];
            restore_story(std::slice::from_ref(&src), &mut one, rs, who, found)?;
            if one.len() != 1 {
                return Err(BAD.into());
            }
            *b = one.pop().ok_or(BAD)?;
            for mut t in para {
                let id = (t.tag & 0xffffff).checked_sub(1).ok_or(BAD)? as usize;
                *found.get_mut(id).ok_or(BAD)? = true;
                t.end = b.char_count;
                b.range_tags.push(t);
            }
        }
        return Ok(());
    }
    restore_story(old, new, rs, who, found)
}
fn restore_story(
    old: &[Paragraph],
    new: &mut Vec<Paragraph>,
    rs: &mut Vec<RawRecord>,
    who: u16,
    found: &mut [bool],
) -> Result<()> {
    let mut chars = vec![];
    let mut ranges = vec![];
    for (i, p) in old.iter().enumerate() {
        if i > 0 {
            chars.push('\n')
        }
        let offset = chars.len();
        if !found.is_empty() {
            for (a, b, id) in spans(p, &rs[..found.len()])? {
                found[id] = true;
                ranges.push((offset + a, offset + b, id));
            }
        }
        chars.extend(p.text.chars());
    }
    if ranges.iter().any(|r| r.1 > chars.len()) {
        return Err(BAD.into());
    }
    let hidden = mask(chars.len(), &ranges, |i| rs[i].data[0] == 17);
    let target = new
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let edit = flow::edit(chars, ranges, hidden, &target, |del| {
        let mut rec = entry(del);
        rec.data[14..16].copy_from_slice(&who.to_le_bytes());
        rs.push(rec);
        rs.len() - 1
    });
    let mut chunks: Vec<(usize, usize, String)> = vec![];
    let (mut row, mut col) = (0, 0);
    for (&ch, &hidden) in edit.text.iter().zip(&edit.hidden) {
        if hidden {
            if chunks.last().map(|t| (t.0, t.1)) != Some((row, col)) {
                chunks.push((row, col, String::new()))
            }
            chunks.last_mut().unwrap().2.push(ch);
        } else if ch == '\n' {
            row += 1;
            col = 0
        } else {
            col += 1
        }
    }
    for (row, col, chunk) in chunks.into_iter().rev() {
        let p = new.get_mut(row).ok_or(BAD)?;
        if !chunk.contains('\n') {
            p.insert_text_at(col, &chunk);
            continue;
        }
        let mut tail = p.split_at(col);
        let mut lines = chunk.split('\n');
        p.insert_text_at(col, lines.next().unwrap());
        let mut extra = vec![];
        for line in lines {
            let next = tail.split_at(0);
            tail.insert_text_at(0, line);
            extra.push(tail);
            tail = next;
        }
        extra.last_mut().ok_or(BAD)?.merge_from(&tail);
        new.splice(row + 1..row + 1, extra);
    }
    let pieces = edit.pieces()?;
    if pieces.len() != new.len() {
        return Err(BAD.into());
    }
    for (p, tags) in new.iter_mut().zip(pieces) {
        put(p, rs, &tags)?
    }
    Ok(())
}
fn unfiltered(bytes: &[u8]) -> Result<Core> {
    let (mut records, compressed) = read_info(bytes)?.ok_or(BAD)?;
    for r in &mut records {
        if r.tag_id == CHANGE {
            if r.data.len() < 26 || !matches!(r.data[0], 16..=19) {
                return Err("서식 변경이 포함된 HWP입니다.".into());
            }
            if r.data[0] <= 17 {
                r.data[22..26].fill(0);
            }
        }
    }
    load(&with_info(bytes, &records, compressed)?)
}
fn records(c: &Core) -> Vec<RawRecord> {
    c.document()
        .doc_info
        .extra_records
        .iter()
        .filter(|r| r.tag_id == CHANGE)
        .cloned()
        .collect()
}
fn finish(c: &mut Core, rs: Vec<RawRecord>, names: &Names) -> Result<Vec<u8>> {
    let d = c.document_mut();
    for s in &mut d.sections {
        s.raw_stream = None
    }
    d.doc_info.raw_stream = None;
    d.doc_info.extra_records.retain(|r| r.tag_id != CHANGE);
    let empty = rs.is_empty();
    let mut next = d
        .doc_info
        .extra_records
        .iter()
        .filter(|r| r.tag_id == AUTHOR)
        .count() as u32
        + 1;
    while let Some(name) = names.get(&next) {
        d.doc_info.extra_records.push(author_record(name));
        next += 1;
    }
    d.doc_info.extra_records.extend(rs);
    d.extra_streams
        .retain(|(k, _)| k.trim_start_matches('/') != NAMES);
    if empty {
        d.doc_info.extra_records.retain(|r| r.tag_id != CHANGE + 1);
        return serialize(c, 0, false);
    }
    let marked = c.export_hwp_with_adapter()?;
    let check = load(&marked)?;
    let out = check.export_hwp_with_adapter()?;
    verify(&check, &load(&out)?, 0)?;
    let mut f = cfb::CompoundFile::open(Cursor::new(out))?;
    if !names.is_empty() {
        f.create_stream(NAMES)?
            .write_all(&serde_json::to_vec(names)?)?
    }
    Ok(f.into_inner().into_inner())
}
fn preserve_pictures(old: &mut Core, current: &mut Core) -> Result<()> {
    let target = current.document_mut();
    let source = old.document_mut();
    let mut ids = BTreeMap::new();
    for sec in &mut source.sections {
        for p in &mut sec.paragraphs {
            for ctrl in &mut p.controls {
                let Control::Picture(pic) = ctrl else {
                    continue;
                };
                let id = pic.image_attr.bin_data_id;
                if id == 0 {
                    continue;
                }
                if let Some(next) = ids.get(&id) {
                    pic.image_attr.bin_data_id = *next;
                    continue;
                }
                let k = id as usize - 1;
                let Some(item) = source.bin_data_content.get(k) else {
                    continue;
                };
                if target
                    .bin_data_content
                    .get(k)
                    .is_some_and(|v| v.data.load_shared() == item.data.load_shared())
                {
                    continue;
                }
                let mut info = source.doc_info.bin_data_list.get(k).ok_or(BAD)?.clone();
                let storage = target
                    .doc_info
                    .bin_data_list
                    .iter()
                    .map(|i| i.storage_id)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or(BAD)?;
                info.storage_id = storage;
                info.raw_data = None;
                let mut data = item.clone();
                data.id = storage;
                target.doc_info.bin_data_list.push(info);
                target.bin_data_content.push(data);
                let next = u16::try_from(target.doc_info.bin_data_list.len())?;
                ids.insert(id, next);
                pic.image_attr.bin_data_id = next;
            }
        }
    }
    Ok(())
}
pub fn save(bytes: &[u8], base: &[u8], previous: &[u8], name: &str) -> Result<Vec<u8>> {
    let prior = previous.starts_with(&[0xd0, 0xcf]) && read_info(previous)?.is_some();
    if prior {
        if let Some((clean, _)) = projections(previous)? {
            if clean == bytes {
                let mut f = cfb::CompoundFile::open(Cursor::new(previous.to_vec()))?;
                if f.is_stream("RenkuHWPReview") {
                    f.remove_stream("RenkuHWPReview")?
                }
                return Ok(f.into_inner().into_inner());
            }
        }
    }
    let mut old = if prior {
        unfiltered(previous)?
    } else {
        load(base)?
    };
    let mut names = if prior {
        names(previous)?
    } else {
        Names::new()
    };
    let mut rs = if prior {
        records(&load(previous)?)
    } else {
        vec![]
    };
    let last = rs
        .iter()
        .map(|r| owner(r) as u32)
        .chain(names.keys().copied())
        .max()
        .unwrap_or(0);
    let last = last.max(if prior {
        old.document()
            .doc_info
            .extra_records
            .iter()
            .filter(|r| r.tag_id == AUTHOR)
            .count() as u32
    } else {
        0
    });
    let who = match names.iter().find(|(_, n)| n.as_str() == name) {
        Some((&i, _)) => i,
        None => last.checked_add(1).ok_or(BAD)?,
    };
    let id = u16::try_from(who)?;
    let mut c = load(bytes)?;
    preserve_pictures(&mut old, &mut c)?;
    if prior {
        let info = &mut c.document_mut().doc_info;
        info.extra_records.retain(|r| r.tag_id != CHANGE + 1);
        info.extra_records.extend(
            old.document()
                .doc_info
                .extra_records
                .iter()
                .filter(|r| r.tag_id == CHANGE + 1)
                .cloned(),
        );
    }
    let count = rs.len();
    let mut found = vec![false; count];
    if prior && old.document().sections.len() != c.document().sections.len() {
        return Err(BAD.into());
    }
    for (a, b) in old
        .document()
        .sections
        .iter()
        .zip(&mut c.document_mut().sections)
    {
        restore(&a.paragraphs, &mut b.paragraphs, &mut rs, id, &mut found)?;
    }
    if found.contains(&false) {
        return Err(BAD.into());
    }
    if rs.is_empty() {
        return Ok(bytes.to_vec());
    }
    if rs.len() > count {
        names.insert(who, name.to_string());
    }
    let out = finish(&mut c, rs, &names)?;
    let (yes, no) = projections(&out)?.ok_or(BAD)?;
    verify(&load(bytes)?, &load(&yes)?, 0)?;
    if prior {
        verify(
            &load(&projections(previous)?.ok_or(BAD)?.1)?,
            &load(&no)?,
            0,
        )?
    }
    Ok(out)
}
#[path = "view.rs"]
mod view;

// Resolve successive formatting records covering exactly the same interval.
// Rejecting an earlier change updates the undo value of its successor.
// Apply only properties changed by the later author to the earlier base.
fn combine_char(styles: &mut Vec<Vec<u8>>, base: u32, middle: u32, current: u32) -> Result<u32> {
    let get = |i: u32| styles.get(i as usize).ok_or(BAD);
    let (a, b, c) = (get(base)?, get(middle)?, get(current)?);
    if a.len() != b.len() || b.len() != c.len() || c.len() < 50 {
        return Ok(current);
    }
    let mut out = a.clone();
    let mut i = 0;
    while i < c.len() {
        let size = match i {
            0..=13 | 68 | 74 => 2,
            42 | 46 | 52 | 56 | 60 | 64 | 70 => 4,
            _ => 1,
        };
        let end = (i + size).min(c.len());
        if i == 46 {
            let word = |s: &[u8]| u32::from_le_bytes(s[46..50].try_into().unwrap());
            let mut flags = word(a);
            for mask in [
                1, 2, 12, 0xf0, 0x300, 0x1c00, 0x2000, 0x4000, 0x38000, 0x40000, 0x80000, 0x700000,
                0x800000, 0xf000000, 0x10000000, 0x20000000, 0xc0000000, 0x1000,
            ] {
                if (word(b) ^ word(c)) & mask != 0 {
                    flags = (flags & !mask) | (word(c) & mask)
                }
            }
            out[i..end].copy_from_slice(&flags.to_le_bytes());
        } else if b[i..end] != c[i..end] {
            out[i..end].copy_from_slice(&c[i..end]);
        }
        i = end;
    }
    if let Some(k) = styles.iter().position(|x| *x == out) {
        return Ok(k as u32);
    }
    if styles.len() >= 65535 {
        return Err(BAD.into());
    }
    styles.push(out);
    Ok(styles.len() as u32 - 1)
}
fn update_runs(
    data: &mut Vec<u8>,
    styles: &mut Vec<Vec<u8>>,
    start: u32,
    end: u32,
    base: u32,
    middle: u32,
) -> Result<()> {
    let mut runs: BTreeMap<u32, u32> = data
        .chunks_exact(8)
        .map(|v| {
            (
                u32::from_le_bytes(v[..4].try_into().unwrap()),
                u32::from_le_bytes(v[4..].try_into().unwrap()),
            )
        })
        .collect();
    if start >= end {
        return Err(BAD.into());
    }
    for at in [start, end] {
        let id = *runs.range(..=at).next_back().ok_or(BAD)?.1;
        runs.insert(at, id);
    }
    for (_, style) in runs.range_mut(start..end) {
        *style = combine_char(styles, base, middle, *style)?;
    }
    *data = runs
        .into_iter()
        .flat_map(|(p, v)| p.to_le_bytes().into_iter().chain(v.to_le_bytes()))
        .collect();
    Ok(())
}
fn resolve_styles(
    styles: &mut Vec<Vec<u8>>,
    data: &[u8],
    info: &[Record],
    who: Option<u32>,
    accept: bool,
    remaining: &mut [Record],
) -> Result<Vec<u8>> {
    let changes: Vec<_> = info.iter().filter(|r| r.tag_id == CHANGE).collect();
    let mut survivors = remaining.iter_mut().filter(|r| r.tag_id == CHANGE);
    let mut next = vec![];
    for r in &changes {
        if r.data.len() < 26 {
            return Err(BAD.into());
        }
        let author = u16::from_le_bytes(r.data[14..16].try_into()?) as u32;
        next.push(if who.is_some_and(|w| w != author) {
            Some(survivors.next().ok_or(BAD)?)
        } else {
            None
        });
    }
    let mut records = Record::read_all(data)?;
    let mut dirty = false;
    let mut runs = None;
    for r in &mut records {
        match r.tag_id {
            66 => {
                runs = None;
                continue;
            }
            68 => {
                runs = Some(&mut r.data);
                continue;
            }
            70 => (),
            _ => continue,
        }
        let mut groups = BTreeMap::new();
        for (index, t) in r.data.chunks_exact(12).enumerate() {
            if matches!(t[11], 18 | 19) {
                let id = (u32::from_le_bytes(t[8..].try_into()?) & 0xffffff)
                    .checked_sub(1)
                    .ok_or(BAD)? as usize;
                if id >= changes.len() {
                    return Err(BAD.into());
                }
                groups
                    .entry((t[..8].to_vec(), t[11]))
                    .or_insert_with(Vec::new)
                    .push((id, index));
            }
        }
        let mut drop = std::collections::BTreeSet::new();
        for group in groups.values_mut().filter(|v| v.len() > 1) {
            group.sort_unstable();
            let mut newer: Option<usize> = None;
            let mut committed = false;
            let mut restore = None;
            for &(id, index) in group.iter().rev() {
                if committed {
                    drop.insert(index);
                    continue;
                }
                if next[id].is_some() {
                    newer = Some(id);
                    continue;
                }
                if accept {
                    committed = true;
                    continue;
                }
                if let Some(j) = newer {
                    if changes[id].data[0] == 18 {
                        let t = &r.data[index * 12..index * 12 + 12];
                        let shape = |id: usize| {
                            u32::from_le_bytes(changes[id].data[22..26].try_into().unwrap())
                        };
                        update_runs(
                            runs.as_deref_mut().ok_or(BAD)?,
                            styles,
                            u32::from_le_bytes(t[..4].try_into()?),
                            u32::from_le_bytes(t[4..8].try_into()?),
                            shape(id),
                            shape(j),
                        )?;
                    }
                    next[j].as_mut().ok_or(BAD)?.data[22..26]
                        .copy_from_slice(&changes[id].data[22..26]);
                    drop.insert(index);
                } else if let Some(last) = restore.replace(index) {
                    drop.insert(last);
                }
            }
        }
        if !drop.is_empty() {
            dirty = true;
            r.data = r
                .data
                .chunks_exact(12)
                .enumerate()
                .filter(|(i, _)| !drop.contains(i))
                .flat_map(|(_, v)| v.iter().copied())
                .collect();
        }
    }
    Ok(if dirty { pack(&records) } else { data.to_vec() })
}
fn transform(
    bytes: &[u8],
    records: &[Record],
    compressed: bool,
    who: Option<u32>,
    accept: bool,
) -> Result<Vec<u8>> {
    let mut styles: Vec<_> = records
        .iter()
        .filter(|r| r.tag_id == 21)
        .map(|r| r.data.clone())
        .collect();
    let initial = styles.len();
    let mut remaining = records.to_vec();
    remaining.retain(|r| {
        r.tag_id != CHANGE
            || (r.data.len() >= 26
                && who.is_some_and(|w| w != u16::from_le_bytes([r.data[14], r.data[15]]) as u32))
    });
    if who.is_some() && remaining.len() == records.len() {
        return Err("해당 작성자의 변경이 없습니다.".into());
    }
    let mut f = cfb::CompoundFile::open(Cursor::new(bytes.to_vec()))?;
    let mut sections = vec![];
    let mut used = std::collections::BTreeSet::new();
    let encode = |v: Vec<u8>| -> Result<Vec<u8>> {
        if !compressed {
            return Ok(v);
        }
        let mut enc = DeflateEncoder::new(vec![], Compression::default());
        enc.write_all(&v)?;
        Ok(enc.finish()?)
    };
    let mut limit = 256u64 << 20;
    for i in 0.. {
        let body = format!("/BodyText/Section{i}");
        let view = format!("/ViewText/Section{i}");
        let has = f.is_stream(&view);
        if !has && !f.is_stream(&body) {
            if i == 0 {
                return Err(BAD.into());
            }
            break;
        }
        let stream = f.open_stream(if has { &view } else { &body })?;
        let mut data = vec![];
        if compressed {
            DeflateDecoder::new(stream)
                .take(limit)
                .read_to_end(&mut data)?;
        } else {
            stream.take(limit).read_to_end(&mut data)?;
        }
        limit -= data.len() as u64;
        if limit == 0 {
            return Err(BAD.into());
        }
        let styled = resolve_styles(&mut styles, &data, records, who, accept, &mut remaining)?;
        let changed = view::transform(&styled, records, who, accept)?;
        if who.is_some() {
            for r in Record::read_all(&changed)?
                .iter()
                .filter(|r| r.tag_id == 70)
            {
                for t in r.data.chunks_exact(12) {
                    let tag = u32::from_le_bytes(t[8..].try_into()?);
                    if tracked(tag) {
                        used.insert(tag & 0xffffff);
                    }
                }
            }
        }
        sections.push((body, view, has, changed != data, changed));
    }
    if styles.len() > initial {
        let count = styles.len() as u32;
        remaining
            .iter_mut()
            .find(|r| r.tag_id == 17)
            .ok_or(BAD)?
            .data
            .get_mut(36..40)
            .ok_or(BAD)?
            .copy_from_slice(&count.to_le_bytes());
        let k = remaining.iter().rposition(|r| r.tag_id == 21).ok_or(BAD)?;
        let level = remaining[k].level;
        remaining.splice(
            k + 1..k + 1,
            styles.into_iter().skip(initial).map(|data| Record {
                tag_id: 21,
                level,
                size: data.len() as u32,
                data,
            }),
        );
    }
    let mut ids = vec![0u32];
    let mut next = 0;
    remaining.retain(|r| {
        if r.tag_id != CHANGE {
            return true;
        }
        let keep = used.contains(&(ids.len() as u32));
        if keep {
            next += 1
        }
        ids.push(next);
        keep
    });
    let history = next != 0;
    if !history {
        remaining.retain(|r| r.tag_id != AUTHOR)
    }
    let mut f = cfb::CompoundFile::open(Cursor::new(with_info(bytes, &remaining, compressed)?))?;
    for (body, view, has, mut dirty, mut changed) in sections {
        if history && ids.len() != next as usize + 1 {
            let mut records = Record::read_all(&changed)?;
            for r in records.iter_mut().filter(|r| r.tag_id == 70) {
                for t in r.data.chunks_exact_mut(12) {
                    let tag = u32::from_le_bytes(t[8..].try_into()?);
                    if tracked(tag) {
                        let new =
                            tag & 0xff000000 | *ids.get((tag & 0xffffff) as usize).ok_or(BAD)?;
                        t[8..].copy_from_slice(&new.to_le_bytes());
                    }
                }
            }
            changed = pack(&records);
            dirty = true;
        }
        let visible = if history {
            if !f.is_storage("/ViewText") {
                f.create_storage("/ViewText")?
            }
            let visible = view::transform(&changed, &remaining, None, true)?;
            if !has || dirty {
                f.create_stream(&view)?.write_all(&encode(changed)?)?;
            }
            visible
        } else {
            if has {
                f.remove_stream(&view)?;
            }
            changed
        };
        f.create_stream(&body)?.write_all(&encode(visible)?)?;
    }
    if history {
        let names = names(bytes)?;
        if !names.is_empty() {
            f.create_stream(NAMES)?
                .write_all(&serde_json::to_vec(&names)?)?;
        }
    }
    for k in ["PrvText", "PrvImage"] {
        if f.is_stream(k) {
            f.remove_stream(k)?;
        }
    }
    Ok(f.into_inner().into_inner())
}
pub fn decide(bytes: &[u8], who: u32, accept: bool) -> Result<Vec<u8>> {
    let (records, z) = read_info(bytes)?.ok_or(BAD)?;
    let out = transform(bytes, &records, z, Some(who), accept)?;
    load(&out)?;
    Ok(out)
}
fn pack(records: &[Record]) -> Vec<u8> {
    let mut info = vec![];
    for r in records {
        let size = r.data.len() as u32;
        info.extend_from_slice(
            &(r.tag_id as u32 | ((r.level as u32) << 10) | (size.min(4095) << 20)).to_le_bytes(),
        );
        if size >= 4095 {
            info.extend_from_slice(&size.to_le_bytes())
        }
        let data = r.data.clone();
        info.extend_from_slice(&data);
    }
    info
}
fn with_info(bytes: &[u8], records: &[Record], compressed: bool) -> Result<Vec<u8>> {
    let mut info = pack(records);
    if compressed {
        let mut e = DeflateEncoder::new(vec![], Compression::default());
        e.write_all(&info)?;
        info = e.finish()?;
    }
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes.to_vec()))?;
    file.create_stream("/DocInfo")?.write_all(&info)?;
    if file.is_stream("RenkuHWPReview") {
        file.remove_stream("RenkuHWPReview")?
    }
    if file.is_stream(NAMES) {
        file.remove_stream(NAMES)?
    }
    Ok(file.into_inner().into_inner())
}
fn read_info(bytes: &[u8]) -> Result<Option<(Vec<Record>, bool)>> {
    if !bytes.starts_with(&[0xd0, 0xcf]) {
        return Ok(None);
    }
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes))?;
    let mut header = [0; 40];
    file.open_stream("/FileHeader")?.read_exact(&mut header)?;
    if header[36] & 6 != 0 {
        return Ok(None);
    }
    let compressed = header[36] & 1 != 0;
    let data = file.open_stream("/DocInfo")?;
    let mut info = vec![];
    const CAP: u64 = 64 << 20;
    if compressed {
        DeflateDecoder::new(data).take(CAP).read_to_end(&mut info)?;
    } else {
        data.take(CAP).read_to_end(&mut info)?;
    }
    if info.len() as u64 == CAP {
        return Err("문서 정보 크기 초과".into());
    }
    let records = Record::read_all(&info)?;
    if !records
        .iter()
        .any(|r| r.tag_id == CHANGE && r.data.len() >= 26 && matches!(r.data[0], 16..=19))
    {
        return Ok(None);
    }
    Ok(Some((records, compressed)))
}
pub fn projections(bytes: &[u8]) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
    let Some((records, compressed)) = read_info(bytes)? else {
        return Ok(None);
    };
    Ok(Some((
        transform(bytes, &records, compressed, None, true)?,
        transform(bytes, &records, compressed, None, false)?,
    )))
}

#[test]
fn native_id_without_private_data() {
    let data = include_bytes!("../../tests/nested-review.hwp");
    let mut file = cfb::CompoundFile::open(Cursor::new(data.to_vec())).unwrap();
    for key in [NAMES, "RenkuHWPReview"] {
        file.remove_stream(key).unwrap();
    }
    let original = file.into_inner().into_inner();
    let (mut info, zip) = read_info(&original).unwrap().unwrap();
    for r in &mut info {
        if r.tag_id == CHANGE && r.data[14] == 2 {
            r.data[14..16].copy_from_slice(&537u16.to_le_bytes())
        }
    }
    let native = with_info(&original, &info, zip).unwrap();
    let after = decide(&native, 537, false).unwrap();
    let (yes, no) = projections(&after).unwrap().unwrap();
    assert_eq!(body(&load(&yes).unwrap(), 0).unwrap().0, "첫하나둘끝");
    assert_eq!(body(&load(&no).unwrap(), 0).unwrap().0, "첫끝");
    assert_eq!(records(&load(&after).unwrap()).len(), 1);
}

#[test]
#[ignore = "requires RENKU_EXTERNAL_REVIEW directory with review.hwp and review.hwpx"]
fn external_review() {
    let dir = std::path::PathBuf::from(std::env::var_os("RENKU_EXTERNAL_REVIEW").unwrap());
    let bytes = std::fs::read(dir.join("review.hwp")).unwrap();
    let xml = std::fs::read(dir.join("review.hwpx")).unwrap();
    let m = parts(&xml).unwrap();
    let doc = Document::parse(&m[HEADER]).unwrap();
    let expected: Names = doc
        .descendants()
        .filter(|n| n.has_tag_name("trackChangeAuthor"))
        .map(|n| {
            (
                n.attribute("id").unwrap().parse().unwrap(),
                n.attribute("name").unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(expected.len(), 4);
    assert_eq!(names(&bytes).unwrap(), expected);
    for file in [&bytes, &xml] {
        for accept in [true, false] {
            let mixed = authors::decide(file, 3, accept).unwrap();
            if !file.starts_with(b"PK") {
                audit_view(file, &mixed, accept);
            }
            let rows = String::from_utf8(authors::list(&mixed).unwrap()).unwrap();
            assert!(!rows.contains("[3] ") && rows.contains("[4] "));
            let (a, b) = super::projections(&mixed).unwrap().unwrap();
            load(&a).unwrap();
            load(&b).unwrap();
            if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
                std::fs::write(
                    format!(
                        "{dir}/mixed-{accept}.{}",
                        if file.starts_with(b"PK") {
                            "hwpx"
                        } else {
                            "hwp"
                        }
                    ),
                    mixed,
                )
                .unwrap();
            }
        }
        let mut snaps = vec![];
        let clean = review::open(file, b"", |v| snaps.push(v.to_vec())).unwrap();
        assert!(!clean.is_empty() && !snaps.is_empty());
        let accepted = authors::decide(file, 2, true).unwrap();
        let accepted_rows = String::from_utf8(authors::list(&accepted).unwrap()).unwrap();
        assert!(!accepted_rows.contains("[2] ") && accepted_rows.contains("[4] "));
        if file.starts_with(&[0xd0, 0xcf]) {
            assert_eq!(names(&accepted).unwrap(), expected)
        }
        let rejected = authors::decide(file, 2, false).unwrap();
        assert!(String::from_utf8(authors::list(&rejected).unwrap())
            .unwrap()
            .contains("[4]"));
    }
}
#[test]
fn paragraph_breaks() {
    let doc = |s: &str| {
        let mut c = load(&[]).unwrap();
        update(&mut c, 0, None, s, &[]).unwrap();
        serialize(&c, 0, false).unwrap()
    };
    let text = |d: &[u8]| body(&load(d).unwrap(), 0).unwrap().0;
    for (before, after) in [
        ("가나다라", "가나\n다라"),
        ("첫\n중간\n끝", "첫끝"),
        ("가\n나", "가\n셋\n나"),
    ] {
        let b = save(&doc(after), &doc(before), &[], "홍길동").unwrap();
        let (y, n) = projections(&b).unwrap().unwrap();
        assert_eq!(text(&y), after);
        assert_eq!(text(&n), before);
        assert_eq!(text(&decide(&b, 1, true).unwrap()), after);
        assert_eq!(text(&decide(&b, 1, false).unwrap()), before);
    }
}

#[test]
fn boundary_records() {
    let marked = include_bytes!("../../tests/boundaries23.hwpx");
    let (full, _) = super::projections(marked).unwrap().unwrap();
    let mut c = load(&full).unwrap();
    for (s, sec) in c.document_mut().sections.iter_mut().enumerate() {
        for p in &mut sec.paragraphs {
            if p.text.contains("부분") {
                p.range_tags.push(RangeTag {
                    start: p.char_offsets[if s == 0 { 1 } else { 0 }],
                    end: if s == 0 {
                        p.char_count
                    } else {
                        p.char_offsets[1]
                    },
                    tag: 0x10000001,
                });
            }
            for ctrl in &mut p.controls {
                if let Control::Table(t) = ctrl {
                    for cell in &mut t.cells {
                        let p = &mut cell.paragraphs[0];
                        p.range_tags.push(RangeTag {
                            start: 0,
                            end: p.char_count,
                            tag: 0x10000002,
                        });
                        cell.dirty_flag = true;
                    }
                }
            }
        }
    }
    let mut second = entry(false);
    second.data[14] = 2;
    let bytes = finish(
        &mut c,
        vec![entry(false), second],
        &Names::from([(1, "가".into()), (2, "나".into())]),
    )
    .unwrap();
    let step = decide(&bytes, 1, false).unwrap();
    let out = decide(&step, 2, false).unwrap();
    let d = load(&out).unwrap();
    assert_eq!(body(&d, 0).unwrap().0.replace('\n', ""), "표첫");
    assert_eq!(body(&d, 1).unwrap().0, "부분");
    let cells: Vec<_> = signature(&d, 0)
        .unwrap()
        .into_iter()
        .filter(|x| x.0 == 4)
        .map(|x| x.3)
        .collect();
    assert_eq!(cells, ["", ""]);
    if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
        std::fs::write(format!("{dir}/boundaries23.hwp"), bytes).unwrap();
    }
}
#[cfg(test)]
fn audit_view(original: &[u8], output: &[u8], accept: bool) {
    let non_review = |data: &[u8]| {
        let (mut rs, _) = read_info(data).unwrap().unwrap();
        rs.retain(|r| r.tag_id != CHANGE);
        pack(&rs)
    };
    assert_eq!(non_review(original), non_review(output));
    let metadata = |data: &[u8]| {
        let mut f = cfb::CompoundFile::open(Cursor::new(data)).unwrap();
        let mut raw = vec![];
        DeflateDecoder::new(f.open_stream("/ViewText/Section0").unwrap())
            .read_to_end(&mut raw)
            .unwrap();
        let mut result = vec![];
        for r in Record::read_all(&raw).unwrap() {
            match r.tag_id {
                66 => result.push((66, r.data[18..].to_vec())),
                67..=70 => (),
                72 => {
                    assert_ne!(&r.data[..2], &[0, 0]);
                    result.push((72, r.data[2..].to_vec()))
                }
                tag => result.push((tag, r.data)),
            }
        }
        result
    };
    let old = metadata(original);
    let new = metadata(output);
    for r in new {
        assert!(old.contains(&r));
    }
    let original = records(&load(original).unwrap());
    let remaining = records(&load(output).unwrap());
    assert_eq!(remaining.len(), if accept { 47 } else { 26 });
    for r in remaining {
        assert!(original.iter().any(|old| old.data == r.data));
    }
}

#[test]
fn tables_binary24() {
    let xml = include_bytes!("../../tests/tables24.hwpx");
    let (yes, no) = super::projections(xml).unwrap().unwrap();
    let mut c = load(&no).unwrap();
    for p in &mut c.document_mut().sections[0].paragraphs {
        for ctrl in &mut p.controls {
            if let Control::Table(tbl) = ctrl {
                let cell = &mut tbl.cells[0];
                let p = &mut cell.paragraphs[0];
                let start = if p.text == "가나다" { 1 } else { 0 };
                p.range_tags.push(RangeTag {
                    start,
                    end: start + 2,
                    tag: 0x11000001,
                });
                cell.dirty_flag = true;
            }
        }
    }
    let bytes = finish(&mut c, vec![entry(true)], &Names::from([(1, "가".into())])).unwrap();
    for (accept, want) in [(true, yes), (false, no)] {
        verify(
            &load(&want).unwrap(),
            &load(&decide(&bytes, 1, accept).unwrap()).unwrap(),
            0,
        )
        .unwrap();
    }
    if let Ok(dir) = std::env::var("RENKU_WRITE_FIXTURES") {
        std::fs::write(format!("{dir}/tables24.hwp"), bytes).unwrap();
    }
}
