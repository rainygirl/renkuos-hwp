use super::*;
use rhwp::document_core::hyperlink::HyperlinkTarget;
use serde_json::Value;

fn label(c: &Core, name: &str) -> Result<String> {
    let bookmarks: Vec<Value> = serde_json::from_str(&c.get_bookmarks_native()?)?;
    let target = bookmarks
        .iter()
        .find(|b| b["name"] == name)
        .ok_or("책갈피를 찾을 수 없습니다.")?;
    let number = |k: &str| {
        target[k]
            .as_u64()
            .map(|v| v as usize)
            .ok_or("책갈피 위치 오류")
    };
    let rect: Value = serde_json::from_str(&c.get_cursor_rect_native(
        number("sec")?,
        number("para")?,
        number("start")?,
    )?)?;
    let index = u32::try_from(rect["pageIndex"].as_u64().ok_or("쪽 번호 오류")?)?;
    let info: Value = serde_json::from_str(&c.get_page_info_native(index)?)?;
    let display = info["pageNumber"].as_u64().ok_or("쪽 번호 오류")?;
    Ok(format!("〔{display}쪽〕"))
}
pub fn insert(c: &mut Core, s: usize, p: usize, start: usize, name: &str) -> Result<()> {
    let text = label(c, name)?;
    c.insert_text_native(s, p, start, &text)?;
    c.insert_bookmark_hyperlink_native(
        &HyperlinkTarget::body(s, p),
        start,
        start + text.chars().count(),
        name,
    )?;
    Ok(())
}
pub fn refresh(c: &mut Core) -> Result<bool> {
    let mut changed = false;
    for _ in 0..4 {
        let mut edits = vec![];
        for (s, sec) in c.document().sections.iter().enumerate() {
            for (i, p) in sec.paragraphs.iter().enumerate() {
                if !p.text.contains('〔') || p.field_ranges.is_empty() {
                    continue;
                }
                let target = HyperlinkTarget::body(s, i);
                for link in c.hyperlinks_native(&target)? {
                    let Some(name) = link.bookmark else { continue };
                    if link
                        .text
                        .strip_prefix('〔')
                        .and_then(|v| v.strip_suffix("쪽〕"))
                        .and_then(|v| v.parse::<u32>().ok())
                        .is_none()
                    {
                        continue;
                    }
                    if let Ok(value) = label(c, &name) {
                        if value != link.text {
                            edits.push((s, i, link.field_id, value));
                        }
                    }
                }
            }
        }
        if edits.is_empty() {
            return Ok(changed);
        }
        for (s, i, id, v) in edits.into_iter().rev() {
            c.replace_hyperlink_text_native(&HyperlinkTarget::body(s, i), id, &v)?;
            changed = true;
        }
    }
    Err("참조 쪽 번호가 안정되지 않았습니다. 쪽 나눔을 확인하세요.".into())
}
#[test]
fn pagination() {
    for xml in [true, false] {
        let mut c = load(&[]).unwrap();
        update(&mut c, 0, None, "first\ntarget", &[]).unwrap();
        extra::edit(
            &mut c,
            0,
            Action {
                kind: 84,
                a: 6,
                b: 12,
                ..Default::default()
            },
            b"dest",
        )
        .unwrap();
        insert(&mut c, 0, 0, 5, "dest").unwrap();
        let mut d = load(&serialize(&c, 0, xml).unwrap()).unwrap();
        assert!(body(&d, 0).unwrap().0.contains("〔1쪽〕"));
        d.document_mut().sections[0].paragraphs[1].column_type =
            rhwp::model::paragraph::ColumnBreakType::Page;
        d.refresh_section_native(0).unwrap();
        assert!(refresh(&mut d).unwrap());
        let out = load(&serialize(&d, 0, xml).unwrap()).unwrap();
        assert!(body(&out, 0).unwrap().0.contains("〔2쪽〕"));
    }
}
