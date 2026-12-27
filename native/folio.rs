use super::band::content;
use super::*;
use serde_json::Value;
fn number(core: &Core, s: usize) -> Result<[u8; 3]> {
    let n: Value = serde_json::from_str(&core.get_page_number_position_native(s)?)?;
    Ok([
        n["position"].as_u64().unwrap_or(0) as u8,
        n["format"].as_u64().unwrap_or(0) as u8,
        n["dash"].as_bool().unwrap_or(false) as u8,
    ])
}
pub fn run(mut core: Core, s: usize, op: Action, input: &[u8], xml: bool) -> Result<Vec<u8>> {
    let head = op.a != 0;
    let scope = op.b;
    match op.kind {
        28 => {
            let target: Value =
                serde_json::from_str(&core.get_header_footer_edit_target_native(op.para, head)?)?;
            let current = if target["sectionIndex"].as_u64() == Some(s as u64) {
                target["applyTo"].as_u64().unwrap_or(0).min(2) as u32
            } else {
                0
            };
            let scope = if op.index == 1 { current } else { scope };
            let text = content(&core, s, head, scope)?;
            let mut output = vec![current as u8, u8::from(text.is_some())];
            output.extend(text.unwrap_or_default().into_bytes());
            return Ok(output);
        }
        30 => return Ok(number(&core, s)?.to_vec()),
        31 => {
            if op.a > 10 || op.b > 16 {
                return Err("쪽 번호 설정 오류".into());
            }
            core.set_page_number_position_native(s, op.a as u8, op.b as u8, op.index != 0)?;
            let out = serialize(&core, s, xml)?;
            if number(&load(&out)?, s)? != number(&core, s)? {
                return Err("쪽 번호 저장 검증 실패".into());
            }
            return Ok(out);
        }
        _ => {}
    }
    let old = content(&core, s, head, scope)?;
    let text = str::from_utf8(input)?
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let expected = if op.index != 0 {
        core.delete_header_footer_native(s, head, scope as u8)?;
        None
    } else {
        if old.is_none() {
            core.create_header_footer_native(s, head, scope as u8)?;
        }
        let before = old.unwrap_or_default();
        // Limit the replacement to the changed range so outer runs keep their formatting.
        let prefix = before
            .chars()
            .zip(text.chars())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let suffix = before[prefix..]
            .chars()
            .rev()
            .zip(text[prefix..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum::<usize>();
        let at = |i| {
            let p = &before[..i];
            (
                p.matches('\n').count(),
                p.rsplit('\n').next().unwrap().chars().count(),
            )
        };
        let (p, a) = at(prefix);
        let (q, b) = at(before.len() - suffix);
        core.replace_range_in_header_footer_native(
            s,
            head,
            scope as u8,
            p,
            a,
            q,
            b,
            &text[prefix..text.len() - suffix],
        )?;
        Some(text)
    };
    let out = serialize(&core, s, xml)?;
    if content(&load(&out)?, s, head, scope)? != expected {
        return Err("머리말·꼬리말 저장 검증 실패".into());
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        for xml in [true, false] {
            let text = (1..=90)
                .map(|i| format!("{i}번째 문단   RenkuHWP 편집 문서"))
                .collect::<Vec<_>>()
                .join("\n");
            let mut data = save(load(&[]).unwrap(), 0, &text, &[], xml).unwrap();
            for (a, b, t) in [
                (1, 0, "한글 문서"),
                (0, 0, "꼬리말"),
                (1, 0, "한글 보고서\n둘째 줄"),
                (1, 1, "짝수"),
                (1, 2, "홀수"),
            ] {
                data = run(
                    load(&data).unwrap(),
                    0,
                    Action {
                        kind: 29,
                        a,
                        b,
                        ..Default::default()
                    },
                    t.as_bytes(),
                    xml,
                )
                .unwrap();
            }
            for a in [5, 8, 0] {
                data = run(
                    load(&data).unwrap(),
                    0,
                    Action {
                        kind: 31,
                        a,
                        b: 2,
                        index: 1,
                        ..Default::default()
                    },
                    &[],
                    xml,
                )
                .unwrap();
            }
            let core = load(&data).unwrap();
            assert_eq!(
                content(&core, 0, true, 0).unwrap().unwrap(),
                "한글 보고서\n둘째 줄"
            );
            assert_eq!(content(&core, 0, false, 0).unwrap().unwrap(), "꼬리말");
            run(
                core,
                0,
                Action {
                    kind: 29,
                    a: 1,
                    b: 1,
                    index: 1,
                    ..Default::default()
                },
                &[],
                xml,
            )
            .unwrap();
        }
    }

    #[test]
    fn guest_pages() {
        let doc = load(include_bytes!("../tests/folio.hwpx")).unwrap();
        assert_eq!(doc.page_count(), 3);
        assert_eq!(
            content(&doc, 0, true, 0).unwrap().as_deref(),
            Some("RenkuHWP   편집 문서")
        );
        assert_eq!(
            content(&doc, 0, false, 0).unwrap().as_deref(),
            Some("RenkuOS  /  2026")
        );
        assert_eq!(number(&doc, 0).unwrap(), [5, 0, 1]);
        for xml in [false, true] {
            let reopened = load(&serialize(&doc, 0, xml).unwrap()).unwrap();
            assert_eq!(number(&reopened, 0).unwrap(), [5, 0, 1]);
            for head in [true, false] {
                assert_eq!(
                    content(&doc, 0, head, 0).unwrap(),
                    content(&reopened, 0, head, 0).unwrap()
                );
            }
        }
    }
    #[test]
    fn mixed_content() {
        for xml in [false, true] {
            let mut data = include_bytes!("../tests/RenkuHWP.hwpx").to_vec();
            for (kind, a) in [(29, 1), (29, 0), (31, 6)] {
                data = run(
                    load(&data).unwrap(),
                    0,
                    Action {
                        kind,
                        a,
                        ..Default::default()
                    },
                    "문서".as_bytes(),
                    xml,
                )
                .unwrap();
            }
            let doc = load(&data).unwrap();
            for head in [true, false] {
                assert_eq!(content(&doc, 0, head, 0).unwrap().as_deref(), Some("문서"));
            }
        }
    }
}
