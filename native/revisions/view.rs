//! Adapted from rHWP 0.9.3 parser/tracked_viewtext.rs (MIT, see ../rhwp.LICENSE).
//! Project HWP5 change-tracking visibility before parsing the layout model.
//!
//! ViewText stores review history, including text and control slots hidden by
//! DocInfo TRACK_CHANGE records. A hidden paragraph terminator joins paragraphs;
//! an ordinary empty paragraph still owns its line. The original stream remains
//! the section's round-trip source; only the input to the visible IR is projected.

use rhwp::model::paragraph::LineSeg;
use rhwp::parser::{body_text::BodyTextError, record::Record, tags};
use std::collections::BTreeMap;

const INSERT: u32 = 0x10;
const DELETE: u32 = 0x11;

fn invalid(message: &str) -> BodyTextError {
    BodyTextError::ChangeTrackingStructure(message.into())
}

fn word(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()))
}

/// Record IDs are one-based in the ordered DocInfo TRACK_CHANGE table. The
/// insertion/deletion payload is kind(4), date(10), author(2), reserved(2),
/// properties(4), hide(4). Formatting changes have an additional shape ID.
/// This interpretation was cross-checked against independent Hancom HWPX
/// trackChange IDs/types/hide values, including nested insert/delete ranges.
struct Visibility {
    hide: Vec<bool>,
    restore: Vec<Option<u32>>,
    tags: Vec<Option<u32>>,
}

impl Visibility {
    fn index(&self, tag: u32) -> Result<usize, BodyTextError> {
        let i = (tag & 0xffffff).wrapping_sub(1) as usize;
        if i >= self.tags.len() {
            return Err(invalid("invalid review id"));
        }
        Ok(i)
    }
    fn hidden(&self, tag: u32) -> bool {
        matches!(tag >> 24, INSERT | DELETE) && self.index(tag).is_ok_and(|i| self.hide[i])
    }
}

fn restore_shapes(node: &mut Node, vis: &Visibility) -> Result<(), BodyTextError> {
    let mut spans = vec![];
    for child in &node.children {
        if child.record.tag_id != tags::HWPTAG_PARA_RANGE_TAG {
            continue;
        }
        for r in child.record.data.chunks_exact(12) {
            let tag = word(r, 8).unwrap();
            if !matches!(tag >> 24, 18 | 19) {
                continue;
            }
            if let Some(shape) = vis.restore[vis.index(tag)?] {
                if tag >> 24 == 19 {
                    node.record
                        .data
                        .get_mut(8..10)
                        .ok_or_else(|| invalid("paragraph header"))?
                        .copy_from_slice(
                            &u16::try_from(shape)
                                .map_err(|_| invalid("paragraph shape"))?
                                .to_le_bytes(),
                        );
                } else {
                    spans.push((word(r, 0).unwrap(), word(r, 4).unwrap(), shape))
                }
            }
        }
    }
    if spans.is_empty() {
        return Ok(());
    }
    let runs = &mut node
        .children
        .iter_mut()
        .find(|n| n.record.tag_id == tags::HWPTAG_PARA_CHAR_SHAPE)
        .ok_or_else(|| invalid("missing character shapes"))?
        .record
        .data;
    let mut styles: BTreeMap<_, _> = runs
        .chunks_exact(8)
        .map(|p| (word(p, 0).unwrap(), word(p, 4).unwrap()))
        .collect();
    for (a, b, shape) in spans {
        if a >= b {
            continue;
        }
        let after = styles.range(..=b).next_back().map(|(_, s)| *s);
        let tail = styles.split_off(&b);
        drop(styles.split_off(&a));
        styles.insert(a, shape);
        if b < word(&node.record.data, 0).unwrap() & 0x7fffffff {
            if let Some(x) = after {
                styles.insert(b, x);
            }
        }
        styles.extend(tail);
    }
    *runs = styles
        .into_iter()
        .flat_map(|(a, b)| a.to_le_bytes().into_iter().chain(b.to_le_bytes()))
        .collect();
    Ok(())
}

struct Node {
    record: Record,
    children: Vec<Node>,
}

fn read_nodes(
    records: &mut std::iter::Peekable<std::vec::IntoIter<Record>>,
    parent: Option<u16>,
    depth: usize,
) -> Result<Vec<Node>, BodyTextError> {
    // A paragraph nesting step includes its control/list wrappers as well as
    // the paragraph itself. Bound record recursion without changing that limit.
    if depth > 256 {
        return Err(invalid("change-tracking record nesting limit"));
    }
    let mut nodes = Vec::new();
    while records
        .peek()
        .is_some_and(|r| parent.is_none_or(|level| r.level > level))
    {
        let record = records.next().unwrap();
        let children = read_nodes(records, Some(record.level), depth + 1)?;
        nodes.push(Node { record, children });
    }
    Ok(nodes)
}

fn text_child(node: &Node) -> Option<usize> {
    node.children
        .iter()
        .position(|child| child.record.tag_id == tags::HWPTAG_PARA_TEXT)
}

fn update_header(node: &mut Node) -> Result<(), BodyTextError> {
    if node.record.data.len() < 18 {
        return Err(invalid("short tracked paragraph header"));
    }
    let units = text_child(node)
        .map(|i| node.children[i].record.data.len() / 2)
        .unwrap_or(1);
    let last = word(&node.record.data, 0).unwrap() & 0x8000_0000;
    node.record.data[..4].copy_from_slice(&(last | units as u32).to_le_bytes());
    for (offset, tag, width) in [
        (12, tags::HWPTAG_PARA_CHAR_SHAPE, 8),
        (14, tags::HWPTAG_PARA_RANGE_TAG, 12),
        (16, tags::HWPTAG_PARA_LINE_SEG, 36),
    ] {
        let count: usize = node
            .children
            .iter()
            .filter(|c| c.record.tag_id == tag)
            .map(|c| c.record.data.len() / width)
            .sum();
        let count =
            u16::try_from(count).map_err(|_| invalid("tracked paragraph item count overflow"))?;
        node.record.data[offset..offset + 2].copy_from_slice(&count.to_le_bytes());
    }
    Ok(())
}

fn extended_slot(unit: u16) -> bool {
    matches!(unit, 1..=9 | 11..=12 | 14..=23)
}

fn source_token_width(units: &[u16], position: usize) -> usize {
    let unit = units[position];
    if extended_slot(unit) {
        8
    } else if (0xd800..=0xdbff).contains(&unit)
        && units
            .get(position + 1)
            .is_some_and(|u| (0xdc00..=0xdfff).contains(u))
    {
        2
    } else {
        1
    }
}

fn owned_slot(unit: u16) -> bool {
    matches!(unit, 1..=3 | 11..=12 | 14..=18 | 21..=23)
}

/// Hancom can store the rows of a hidden-terminator group on its first
/// paragraph, with offsets into the concatenated source (including hidden CRs).
/// Remap those offsets without changing the saved geometry.
struct JoinedRows {
    record: Record,
    source_units: usize,
    visible_units: u32,
    next_row: usize,
    previous_start: u32,
}

impl JoinedRows {
    const ROW_SIZE: usize = 36;

    fn capture(node: &Node, first_units: usize) -> Option<Self> {
        let mut children = node
            .children
            .iter()
            .filter(|child| child.record.tag_id == tags::HWPTAG_PARA_LINE_SEG);
        let child = children.next()?;
        let data = &child.record.data;
        if children.next().is_some()
            || !child.children.is_empty()
            || data.len() < Self::ROW_SIZE * 2
            || !data.len().is_multiple_of(Self::ROW_SIZE)
            || data.len() / Self::ROW_SIZE > usize::from(u16::MAX)
            || word(data, 0) != Some(0)
        {
            return None;
        }
        let first_x = word(data, 24).unwrap();
        let first_width = word(data, 28).unwrap() as i32;
        let mut previous = None;
        for row in data.chunks_exact(Self::ROW_SIZE) {
            let start = word(row, 0).unwrap();
            let y = word(row, 4).unwrap() as i32;
            let flags = word(row, 32).unwrap();
            let frame_start = LineSeg::TAG_FIRST_LINE_OF_PAGE | LineSeg::TAG_FIRST_LINE_OF_COLUMN;
            if word(row, 8).unwrap() as i32 <= 0
                || first_width <= 0
                || word(row, 24) != Some(first_x)
                || word(row, 28).unwrap() as i32 != first_width
                || flags & LineSeg::TAG_SINGLE_SEGMENT_LINE != LineSeg::TAG_SINGLE_SEGMENT_LINE
                || flags & LineSeg::TAG_EMPTY_SEGMENT != 0
                || (previous.is_some() && flags & frame_start != 0)
                || previous.is_some_and(|(prev_start, prev_y)| start <= prev_start || y <= prev_y)
            {
                return None;
            }
            previous = Some((start, y));
        }
        // A row owned by the first paragraph must actually reach a later
        // paragraph. Its ordinary local rows cannot establish a shared axis.
        if (previous?.0 as usize) < first_units {
            return None;
        }
        Some(Self {
            record: child.record.clone(),
            source_units: 0,
            visible_units: 0,
            next_row: 0,
            previous_start: 0,
        })
    }

    fn project_part(&mut self, units: &[u16], hidden: &[bool], mapping: &[u32]) -> Option<()> {
        let mut token = 0;
        for row in self
            .record
            .data
            .chunks_exact_mut(Self::ROW_SIZE)
            .skip(self.next_row)
        {
            let start = (word(row, 0).unwrap() as usize).checked_sub(self.source_units)?;
            if start >= units.len() {
                break;
            }
            while token < start {
                token += source_token_width(units, token);
            }
            if token != start || (self.next_row != 0 && (hidden[start] || units[start] == 13)) {
                return None;
            }
            let start = self.visible_units.checked_add(mapping[start])?;
            if self.next_row != 0 && start <= self.previous_start {
                return None;
            }
            row[..4].copy_from_slice(&start.to_le_bytes());
            self.next_row += 1;
            self.previous_start = start;
        }
        self.source_units = self.source_units.checked_add(units.len())?;
        self.visible_units = self.visible_units.checked_add(*mapping.last()?)?;
        Some(())
    }

    fn attach(self, node: &mut Node) -> Result<(), BodyTextError> {
        let text_units = text_child(node).map(|index| node.children[index].record.data.len() / 2);
        if self.next_row == self.record.data.len() / Self::ROW_SIZE
            && text_units == Some(self.visible_units as usize)
            && node.record.level.checked_add(1) == Some(self.record.level)
        {
            node.children.push(Node {
                record: self.record,
                children: Vec::new(),
            });
            update_header(node)?;
        }
        Ok(())
    }
}

fn retain_visible_control_bits(node: &mut Node) {
    let mut present = 0u32;
    if let Some(index) = text_child(node) {
        let bytes = &node.children[index].record.data;
        let mut offset = 0;
        while offset + 2 <= bytes.len() {
            let unit = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
            if unit < 32 {
                present |= 1u32 << unit;
            }
            offset += if extended_slot(unit) { 16 } else { 2 };
        }
    }
    // A hidden control must not leave its source presence bit in visible IR.
    // Preserve the original mask convention for every surviving control.
    if let Some(mask) = word(&node.record.data, 4) {
        node.record.data[4..8].copy_from_slice(&(mask & present).to_le_bytes());
    }
}

fn hidden_units(
    node: &Node,
    units: &[u16],
    visibility: &Visibility,
) -> Result<Vec<bool>, BodyTextError> {
    let mut hidden = vec![false; units.len()];
    for child in &node.children {
        if child.record.tag_id != tags::HWPTAG_PARA_RANGE_TAG {
            continue;
        }
        for range in child.record.data.chunks_exact(12) {
            if !visibility.hidden(word(range, 8).unwrap()) {
                continue;
            }
            let start = word(range, 0).unwrap() as usize;
            let end = word(range, 4).unwrap() as usize;
            let span = hidden
                .get_mut(start..end)
                .ok_or_else(|| invalid("hidden range outside paragraph source axis"))?;
            span.fill(true);
        }
    }
    Ok(hidden)
}

/// Carry a hidden terminator and wholly hidden content separately. A deleted
/// paragraph can still supply the paragraph format when its end joins the next.
fn project_paragraph(
    mut node: Node,
    visibility: &Visibility,
    joining: bool,
    joined_rows: &mut Option<JoinedRows>,
    last: bool,
) -> Result<(Node, bool, bool), BodyTextError> {
    let text_index = text_child(&node);
    let units = match text_index {
        Some(index) => {
            let bytes = &node.children[index].record.data;
            if !bytes.len().is_multiple_of(2) {
                return Err(invalid("odd tracked UTF-16 byte count"));
            }
            bytes
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>()
        }
        // Empty paragraphs can have an implicit CR, with no PARA_TEXT record.
        None if word(&node.record.data, 0).map(|n| n & 0x7fff_ffff) == Some(1) => vec![13],
        None => {
            *joined_rows = None;
            return Ok((node, false, false));
        }
    };
    if !node.children.iter().any(|c| {
        c.record.tag_id == tags::HWPTAG_PARA_RANGE_TAG
            && c.record
                .data
                .chunks_exact(12)
                .any(|r| matches!(r[11], 16..=19))
    }) {
        return Ok((node, false, false));
    }
    restore_shapes(&mut node, visibility)?;
    let mut hidden = hidden_units(&node, &units, visibility)?;
    if last && units.last() == Some(&13) {
        *hidden.last_mut().unwrap() = false
    }
    if !hidden.contains(&true) {
        for child in &mut node.children {
            if child.record.tag_id != tags::HWPTAG_PARA_RANGE_TAG {
                continue;
            }
            let mut ranges = vec![];
            for r in child.record.data.chunks_exact(12) {
                let tag = word(r, 8).unwrap();
                if matches!(tag >> 24, 16..=19) {
                    if let Some(next) = visibility.tags[visibility.index(tag)?] {
                        ranges.extend_from_slice(&r[..8]);
                        ranges.extend(next.to_le_bytes());
                    }
                } else {
                    ranges.extend_from_slice(r)
                }
            }
            child.record.data = ranges;
        }
        node.children.retain(|c| {
            c.record.tag_id != tags::HWPTAG_PARA_RANGE_TAG || !c.record.data.is_empty()
        });
        update_header(&mut node)?;
        return Ok((node, false, false));
    }
    let join = units.last() == Some(&13) && hidden.last() == Some(&true);
    let source_changed = hidden.iter().any(|&hide| hide);
    let terminal_only = join && hidden[..hidden.len() - 1].iter().all(|&hide| !hide);
    let mut removed_controls = Vec::new();
    let mut position = 0;
    while position < units.len() {
        let unit = units[position];
        let width = source_token_width(&units, position);
        let flags = hidden
            .get(position..position + width)
            .ok_or_else(|| invalid("incomplete tracked source token"))?;
        if flags.iter().any(|&h| h != flags[0]) {
            return Err(invalid("hidden range splits a source token"));
        }
        if owned_slot(unit) {
            removed_controls.push(flags[0]);
        }
        position += width;
    }
    let mut mapping = Vec::with_capacity(units.len() + 1);
    mapping.push(0u32);
    let mut visible = Vec::new();
    for (&unit, &hide) in units.iter().zip(&hidden) {
        if !hide {
            visible.push(unit);
        }
        mapping.push(visible.len() as u32);
    }
    if !joining && join {
        *joined_rows = JoinedRows::capture(&node, units.len());
    }
    if let Some(rows) = joined_rows {
        let has_competing_rows = joining
            && node
                .children
                .iter()
                .any(|child| child.record.tag_id == tags::HWPTAG_PARA_LINE_SEG);
        let has_controls = !removed_controls.is_empty()
            || node
                .children
                .iter()
                .any(|child| child.record.tag_id == tags::HWPTAG_CTRL_HEADER);
        if has_competing_rows
            || has_controls
            || units.last() != Some(&13)
            || rows.project_part(&units, &hidden, &mapping).is_none()
        {
            *joined_rows = None;
        }
    }
    let fully_hidden = visible.is_empty() && join;
    if join {
        visible.push(13);
    }
    let mut control = 0;
    let mut children = Vec::new();
    for mut child in node.children {
        match child.record.tag_id {
            tags::HWPTAG_CTRL_HEADER => {
                let remove = removed_controls.get(control).copied().unwrap_or(false);
                control += 1;
                if remove {
                    continue;
                }
            }
            tags::HWPTAG_PARA_TEXT => {
                child.record.data = visible.iter().flat_map(|u| u.to_le_bytes()).collect();
            }
            // Only changed source axes invalidate saved rows. ViewText can
            // contain valid final-mode rows in an unchanged visible paragraph;
            // discarding those rows would lose the author's saved line breaks.
            tags::HWPTAG_PARA_LINE_SEG
                if source_changed
                    && (!terminal_only
                        || child
                            .record
                            .data
                            .chunks_exact(36)
                            .any(|row| word(row, 0).unwrap() as usize >= units.len())) =>
            {
                continue
            }
            tags::HWPTAG_PARA_CHAR_SHAPE => {
                let mut shapes: Vec<(u32, u32)> = Vec::new();
                for pair in child.record.data.chunks_exact(8) {
                    let old = word(pair, 0).unwrap() as usize;
                    let Some(&start) = mapping.get(old) else {
                        return Err(invalid("shape boundary outside tracked source axis"));
                    };
                    let shape = word(pair, 4).unwrap();
                    if let Some(last) = shapes.last_mut().filter(|last| last.0 == start) {
                        last.1 = shape;
                    } else {
                        shapes.push((start, shape));
                    }
                }
                child.record.data = shapes
                    .iter()
                    .flat_map(|(start, shape)| {
                        start.to_le_bytes().into_iter().chain(shape.to_le_bytes())
                    })
                    .collect();
            }
            tags::HWPTAG_PARA_RANGE_TAG => {
                let mut ranges = Vec::new();
                for range in child.record.data.chunks_exact(12) {
                    let tag = word(range, 8).unwrap();
                    let start = word(range, 0).unwrap() as usize;
                    let end = word(range, 4).unwrap() as usize;
                    let tag = if matches!(tag >> 24, 16..=19) {
                        let Some(tag) = visibility.tags[visibility.index(tag)?] else {
                            continue;
                        };
                        tag
                    } else {
                        tag
                    };
                    let (Some(&start), Some(&end)) = (mapping.get(start), mapping.get(end)) else {
                        return Err(invalid("range outside tracked source axis"));
                    };
                    if start < end {
                        ranges.extend(start.to_le_bytes());
                        ranges.extend(end.to_le_bytes());
                        ranges.extend(tag.to_le_bytes());
                    }
                }
                if ranges.is_empty() {
                    continue;
                }
                child.record.data = ranges;
            }
            _ => {}
        }
        children.push(child);
    }
    node.children = children;
    if source_changed {
        retain_visible_control_bits(&mut node);
    }
    let fully_hidden = fully_hidden
        && !node
            .children
            .iter()
            .any(|c| c.record.tag_id == tags::HWPTAG_CTRL_HEADER);
    update_header(&mut node)?;
    Ok((node, join, fully_hidden))
}

fn merge_paragraphs(first: &mut Node, mut next: Node) -> Result<(), BodyTextError> {
    // Local rows no longer describe the joined paragraph. Shared rows are
    // attached only after the whole source group has been projected.
    // A deleted CR followed only by a replacement terminator has not
    // changed the preceding paragraph's visible source axis. Its local
    // rows, including the stored table frame, still belong to that axis.
    let next_is_terminator = text_child(&next).map_or_else(
        || word(&next.record.data, 0).map(|n| n & 0x7fff_ffff) == Some(1),
        |index| next.children[index].record.data == [13, 0],
    ) && !next
        .children
        .iter()
        .any(|child| child.record.tag_id == tags::HWPTAG_CTRL_HEADER);
    if !next_is_terminator {
        first
            .children
            .retain(|c| c.record.tag_id != tags::HWPTAG_PARA_LINE_SEG);
    }
    next.children
        .retain(|c| c.record.tag_id != tags::HWPTAG_PARA_LINE_SEG);
    fn ensure_text(node: &mut Node) -> usize {
        if let Some(index) = text_child(node) {
            return index;
        }
        node.children.insert(
            0,
            Node {
                record: Record {
                    tag_id: tags::HWPTAG_PARA_TEXT,
                    level: node.record.level + 1,
                    size: 2,
                    data: vec![13, 0],
                },
                children: Vec::new(),
            },
        );
        0
    }
    let first_text = ensure_text(first);
    let next_text = ensure_text(&mut next);
    let offset = first.children[first_text]
        .record
        .data
        .len()
        .checked_sub(2)
        .ok_or_else(|| invalid("missing paragraph terminator during join"))?;
    first.children[first_text].record.data.truncate(offset);
    first.children[first_text]
        .record
        .data
        .extend_from_slice(&next.children[next_text].record.data);
    let offset = (offset / 2) as u32;
    for mut child in next.children {
        match child.record.tag_id {
            tags::HWPTAG_PARA_TEXT => continue,
            tags::HWPTAG_PARA_CHAR_SHAPE => {
                for shape in child.record.data.chunks_exact_mut(8) {
                    let start = word(shape, 0).unwrap() + offset;
                    shape[..4].copy_from_slice(&start.to_le_bytes());
                }
                if let Some(target) = first
                    .children
                    .iter_mut()
                    .find(|c| c.record.tag_id == tags::HWPTAG_PARA_CHAR_SHAPE)
                {
                    target.record.data.extend(child.record.data);
                    continue;
                }
            }
            tags::HWPTAG_PARA_RANGE_TAG => {
                for range in child.record.data.chunks_exact_mut(12) {
                    for pos in [0, 4] {
                        let start = word(range, pos).unwrap() + offset;
                        range[pos..pos + 4].copy_from_slice(&start.to_le_bytes());
                    }
                }
                if let Some(target) = first
                    .children
                    .iter_mut()
                    .find(|c| c.record.tag_id == tags::HWPTAG_PARA_RANGE_TAG)
                {
                    target.record.data.extend(child.record.data);
                    continue;
                }
            }
            _ => {}
        }
        first.children.push(child);
    }
    // The final paragraph owns the list-end flag after the hidden boundary.
    first.record.data[3] = (first.record.data[3] & 0x7f) | (next.record.data[3] & 0x80);
    let mask = word(&first.record.data, 4).unwrap() | word(&next.record.data, 4).unwrap();
    first.record.data[4..8].copy_from_slice(&mask.to_le_bytes());
    retain_visible_control_bits(first);
    update_header(first)
}

fn project_nodes(nodes: Vec<Node>, visibility: &Visibility) -> Result<Vec<Node>, BodyTextError> {
    let mut output: Vec<Node> = Vec::new();
    let mut join = false;
    let mut pending: Option<Node> = None;
    let mut joined_rows = None;
    let mut iter = nodes.into_iter().peekable();
    while let Some(mut node) = iter.next() {
        let last = iter
            .peek()
            .is_none_or(|n| n.record.tag_id != tags::HWPTAG_PARA_HEADER);
        node.children = project_nodes(node.children, visibility)?;
        if node.record.tag_id != tags::HWPTAG_PARA_HEADER {
            // A separate list/control is an ownership boundary for paragraph joins.
            join = false;
            pending = None;
            joined_rows = None;
            output.push(node);
            continue;
        }
        let joining = join || pending.is_some();
        let (mut node, hidden_end, fully_hidden) =
            project_paragraph(node, visibility, joining, &mut joined_rows, last)?;
        if join
            && output
                .last()
                .is_some_and(|n| n.record.tag_id == tags::HWPTAG_PARA_HEADER)
        {
            merge_paragraphs(output.last_mut().unwrap(), node)?;
        } else if fully_hidden {
            // No visible line is emitted. Retain the first paragraph's format
            // until a visible sibling supplies content across the deleted CR.
            if pending.is_none() {
                pending = Some(node);
            }
            continue;
        } else {
            if let Some(mut first) = pending.take() {
                merge_paragraphs(&mut first, node)?;
                node = first;
            }
            output.push(node);
        }
        if !hidden_end {
            if let (Some(rows), Some(paragraph)) = (joined_rows.take(), output.last_mut()) {
                rows.attach(paragraph)?;
            }
        }
        join = hidden_end;
    }
    // In Hancom files paragraphs may follow LIST_HEADER at the same
    // level. Count only this owner's paragraphs, never the next cell.
    let mut siblings = 0usize;
    for n in output.iter_mut().rev() {
        if n.record.tag_id == tags::HWPTAG_PARA_HEADER {
            siblings += 1;
            continue;
        }
        if n.record.tag_id == tags::HWPTAG_LIST_HEADER && n.record.data.len() >= 2 {
            let children = n
                .children
                .iter()
                .filter(|p| p.record.tag_id == tags::HWPTAG_PARA_HEADER)
                .count();
            let count = if children == 0 { siblings } else { children };
            if count > 0 {
                n.record.data[..2].copy_from_slice(
                    &u16::try_from(count)
                        .map_err(|_| invalid("tracked list count overflow"))?
                        .to_le_bytes(),
                );
            }
        }
        siblings = 0;
    }
    Ok(output)
}

fn write_nodes(nodes: &[Node], bytes: &mut Vec<u8>) {
    for node in nodes {
        let record = &node.record;
        let size = record.data.len() as u32;
        bytes.extend(
            (record.tag_id as u32 | (record.level as u32) << 10 | size.min(0xfff) << 20)
                .to_le_bytes(),
        );
        if size >= 0xfff {
            bytes.extend(size.to_le_bytes());
        }
        bytes.extend_from_slice(&record.data);
        write_nodes(&node.children, bytes);
    }
}

pub(super) fn transform(
    data: &[u8],
    records: &[Record],
    who: Option<u32>,
    accept: bool,
) -> super::Result<Vec<u8>> {
    let mut v = Visibility {
        hide: vec![],
        restore: vec![],
        tags: vec![],
    };
    let mut next = 0u32;
    for r in records
        .iter()
        .filter(|r| r.tag_id == tags::HWPTAG_TRACK_CHANGE)
    {
        let kind = word(&r.data, 0).ok_or(super::BAD)?;
        if !(16..=19).contains(&kind) || r.data.len() < 26 {
            return Err(super::BAD.into());
        }
        let selected = who.is_none_or(|w| w == u16::from_le_bytes([r.data[14], r.data[15]]) as u32);
        v.hide
            .push(selected && kind <= 17 && (kind == DELETE) == accept);
        v.restore.push(if selected && !accept && kind >= 18 {
            let id = word(&r.data, 22).ok_or(super::BAD)?;
            Some(if kind == 19 {
                id.checked_sub(1).ok_or(super::BAD)?
            } else {
                id
            })
        } else {
            None
        });
        v.tags.push(if selected {
            None
        } else {
            next += 1;
            Some((kind << 24) | next)
        });
    }
    let mut input = Record::read_all(data)?.into_iter().peekable();
    let nodes = project_nodes(read_nodes(&mut input, None, 0)?, &v)?;
    let mut bytes = vec![];
    write_nodes(&nodes, &mut bytes);
    Ok(bytes)
}
