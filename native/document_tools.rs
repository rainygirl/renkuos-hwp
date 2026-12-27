use super::*;
use rhwp::model::paragraph::Paragraph;

#[derive(Default)]
struct Counts {
    letters: usize,
    ink: usize,
    words: usize,
    paragraphs: usize,
    tables: usize,
    cells: usize,
    images: usize,
    equations: usize,
    shapes: usize,
}
impl Counts {
    fn text(&mut self, text: &str) {
        self.letters += text.chars().filter(|c| !matches!(c, '\r' | '\n')).count();
        self.ink += text.chars().filter(|c| !c.is_whitespace()).count();
        self.words += text.split_whitespace().count();
    }
    fn walk(&mut self, ps: &[Paragraph]) {
        let mut stack = vec![ps];
        while let Some(group) = stack.pop() {
            self.paragraphs += group.len();
            for p in group {
                self.text(&p.text);
                for c in &p.controls {
                    match c {
                        Control::Table(t) => {
                            self.tables += 1;
                            self.cells += t.cells.len();
                            for cell in &t.cells {
                                stack.push(&cell.paragraphs);
                            }
                            if let Some(c) = &t.caption {
                                stack.push(&c.paragraphs);
                            }
                        }
                        Control::Picture(pic) => {
                            self.images += 1;
                            if let Some(c) = &pic.caption {
                                stack.push(&c.paragraphs);
                            }
                        }
                        Control::Equation(e) => {
                            self.equations += 1;
                            if let Some(c) = &e.caption {
                                stack.push(&c.paragraphs);
                            }
                        }
                        Control::Shape(_) => self.shapes += 1,
                        Control::Footnote(n) => stack.push(&n.paragraphs),
                        Control::Endnote(n) => stack.push(&n.paragraphs),
                        _ => {}
                    }
                }
            }
        }
    }
    fn summary(&self) -> String {
        format!(
            "글자 수   공백 포함 {}자 · 제외 {}자\n어절 {}개 · 문단 {}개",
            self.letters, self.ink, self.words, self.paragraphs
        )
    }
}
pub fn report(c: &Core, selection: &str) -> String {
    let mut count = Counts::default();
    for sec in &c.document().sections {
        count.walk(&sec.paragraphs);
    }
    let mut out = format!(
        "문서 통계\n\n{}쪽 · {}구역\n{}\n표 {}개 · 셀 {}개\n그림 {}개 · 수식 {}개 · 도형 {}개",
        c.page_count(),
        c.document().sections.len(),
        count.summary(),
        count.tables,
        count.cells,
        count.images,
        count.equations,
        count.shapes
    );
    if !selection.is_empty() {
        let mut selected = Counts::default();
        selected.text(selection);
        selected.paragraphs = selection.split_terminator('\n').count();
        out.push_str(&format!("\n\n선택한 글\n{}", selected.summary()));
    }
    out.push_str("\n\n본문·표·캡션·각주·미주 기준");
    out
}

pub fn cleanup(c: &mut Core, section: usize, a: Action, mode: &str) -> Result<()> {
    if a.a >= a.b {
        return Err("정리할 글을 선택하세요.".into());
    }
    let ps = &mut c
        .document_mut()
        .sections
        .get_mut(section)
        .ok_or("구역 오류")?
        .paragraphs;
    let ps = if let Some(index) = a.cell.checked_sub(1) {
        let Some(Control::Table(t)) = ps
            .get_mut(a.para as usize)
            .and_then(|p| p.controls.get_mut(a.index as usize))
        else {
            return Err("표 오류".into());
        };
        let cell = t.cells.get_mut(index as usize).ok_or("셀 오류")?;
        if cell.cell_protect() {
            return Err("보호된 셀입니다.".into());
        }
        cell.dirty_flag = true;
        &mut cell.paragraphs
    } else {
        ps
    };
    let (start, begin) = surface::locate(ps, a.a as usize);
    let (last, end) = surface::locate(ps, a.b as usize);
    let mut edits = vec![];
    for (i, p) in ps.iter().enumerate().take(last + 1).skip(start) {
        let chars: Vec<_> = p.text.chars().collect();
        let lo = if i == start { begin } else { 0 };
        let hi = if i == last { end } else { chars.len() };
        if hi <= lo {
            continue;
        }
        let mut j = 0;
        while j < chars.len() {
            if chars[j] != ' ' {
                j += 1;
                continue;
            }
            let first = j;
            while j < chars.len() && chars[j] == ' ' {
                j += 1;
            }
            let from = match mode {
                "trim" if first == 0 || j == chars.len() => first,
                "fold" => first + 1,
                "remove" => first,
                "trim" => continue,
                _ => return Err("공백 정리 방식 오류".into()),
            };
            let l = from.max(lo);
            let h = j.min(hi);
            if l < h {
                if !p.range_tags.is_empty()
                    || !p.field_ranges.is_empty()
                    || p.controls
                        .iter()
                        .any(|v| !matches!(v, Control::SectionDef(_) | Control::ColumnDef(_)))
                {
                    return Err("필드나 개체가 없는 텍스트를 선택하세요.".into());
                }
                edits.push((i, l, h - l));
            }
        }
    }
    if edits.is_empty() {
        return Err("정리할 공백이 없습니다.".into());
    }
    for (i, l, n) in edits.into_iter().rev() {
        ps[i].delete_text_at(l, n);
        ps[i].invalidate_layout_inputs();
    }
    c.refresh_section_native(section)?;
    Ok(())
}
#[test]
fn spacing_and_counts() -> Result<()> {
    for xml in [true, false] {
        let mut c = load(&[])?;
        let text = "  한글   두  칸  \n  다음   줄  ";
        update(&mut c, 0, None, text, &[])?;
        let op = Action {
            kind: 207,
            b: text.len() as u32,
            ..Default::default()
        };
        cleanup(&mut c, 0, op, "trim")?;
        cleanup(&mut c, 0, op, "fold")?;
        let doc = load(&serialize(&c, 0, xml)?)?;
        let ps = paragraphs(&doc, 0, None)?;
        assert_eq!(ps[0].text, "한글 두 칸");
        assert_eq!(ps[1].text, "다음 줄");
        let report = report(&doc, "한글 두 칸");
        assert!(report.contains("제외 7자") && report.contains("제외 4자"));
        cleanup(&mut c, 0, Action { a: 6, b: 7, ..op }, "remove")?;
        assert_eq!(paragraphs(&c, 0, None)?[0].text, "한글두 칸");
    }
    Ok(())
}
