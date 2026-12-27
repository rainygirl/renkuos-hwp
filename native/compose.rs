//! Inline Hanword ruby and character overlap controls. The editor supplies
//! UTF-8 byte offsets, while rHWP uses character offsets within the paragraph.
use super::*;
use rhwp::document_core::ComposeHost;
use serde_json::{json, Value};

pub fn edit(c: &mut Core, s: usize, r: Region, op: Action, value: &str) -> Result<()> {
    let ps = paragraphs(c, s, r)?;
    let (i, a) = surface::locate(ps, op.a as _);
    let (j, b) = surface::locate(ps, op.b as _);
    if i != j || a > b {
        return Err("한 문단 안에서 선택하세요.".into());
    }
    let p = ps.get(i).ok_or("문단 없음")?;
    let path;
    let host = if let Some((parent_para, t, k)) = r {
        path = [(t, k, i)];
        ComposeHost::Cell {
            sec: s,
            parent_para,
            path: &path,
        }
    } else {
        ComposeHost::Body { sec: s, para: i }
    };
    let pos = p.control_text_positions();
    let mut hits = p.controls.iter().enumerate().filter(|(id, v)| {
        matches!(v, Control::Ruby(_) | Control::CharOverlap(_)) && pos.get(*id) == Some(&a)
    });
    let existing = if a == b {
        let id = hits.next().map(|x| x.0);
        if id.is_some() && hits.next().is_some() {
            return Err("같은 위치에 여러 겹침·덧말이 있습니다.".into());
        }
        id
    } else {
        None
    };
    if matches!(op.kind, 188 | 189) {
        let id = existing.ok_or("덧말 또는 겹친 글자 바로 옆에 커서를 두세요.")?;
        let old: Value = serde_json::from_str(&c.get_compose_control_at(host, id)?)?;
        let ruby = old["kind"] == "ruby";
        c.delete_compose_control_at(host, id, op.kind == 188 && ruby)?;
        if !ruby && op.kind == 188 {
            let text = old["text"].as_str().ok_or("글자 겹치기 내용 오류")?;
            if let Some((p, t, k)) = r {
                c.insert_text_in_cell_native(s, p, t, k, i, a, text)?;
            } else {
                c.insert_text_native(s, i, a, text)?;
            }
        }
        return Ok(());
    }
    let ruby = matches!(op.kind, 185 | 186);
    let mut old = Value::Null;
    let main = if let Some(id) = existing {
        old = serde_json::from_str(&c.get_compose_control_at(host, id)?)?;
        if (old["kind"] == "ruby") != ruby {
            return Err("같은 종류의 개체를 고치거나 먼저 풀어 주세요.".into());
        }
        old[if ruby { "mainText" } else { "text" }]
            .as_str()
            .ok_or("개체 내용 오류")?
            .to_owned()
    } else {
        if a == b {
            return Err("먼저 본말 또는 겹칠 글자를 선택하세요.".into());
        }
        if pos.iter().any(|&x| a < x && x < b) {
            return Err("선택 내용에 다른 개체가 들어 있습니다.".into());
        }
        p.text.chars().skip(a).take(b - a).collect()
    };
    if main.trim().is_empty() || main.contains(['\n', '\r', '\t']) {
        return Err("일반 글자를 선택하세요.".into());
    }
    let props = if ruby {
        if value.trim().is_empty() {
            return Err("덧말을 입력하세요.".into());
        }
        json!({"mainText":main,"rubyText":value,"below":op.kind==186,"styleId":old["styleId"]})
    } else {
        if main.chars().count() > 9 || main.chars().any(char::is_whitespace) {
            return Err("공백 없이 한 글자부터 아홉 글자까지 선택하세요.".into());
        }
        if op.para > 13 || op.index > 1 {
            return Err("겹치기 모양 오류".into());
        }
        let size = if value.is_empty() {
            old["innerSize"].as_i64().unwrap_or(-3)
        } else {
            let n = value.trim_end_matches('%').parse::<i32>()?;
            if !(50..=150).contains(&n) || n % 10 != 0 {
                return Err("50~150% 사이에서 10% 단위로 입력하세요.".into());
            }
            i64::from(n / 10 - 13)
        };
        json!({"text":main,"shape":op.para,"overlap":op.index==1,"innerSize":size})
    }
    .to_string();
    if let Some(id) = existing {
        c.set_compose_control_at(host, id, &props)?;
    } else {
        if let Some((p, t, k)) = r {
            c.delete_text_in_cell_native(s, p, t, k, i, a, b - a)?;
        } else {
            c.delete_text_native(s, i, a, b - a)?;
        }
        if ruby {
            c.insert_ruby_at(host, a, &props)?;
        } else {
            c.insert_char_overlap_at(host, a, &props)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_composition() -> Result<()> {
        for xml in [false, true] {
            for kind in [185, 186, 187] {
                let mut c = load(&[])?;
                c.insert_text_native(0, 0, 0, "앞韓國뒤")?;
                let op = Action {
                    kind,
                    a: 3,
                    b: 9,
                    para: 1,
                    ..Default::default()
                };
                edit(&mut c, 0, None, op, if kind == 187 { "90" } else { "한국" })?;
                let mut d = load(&serialize(&c, 0, xml)?)?;
                let p = &paragraphs(&d, 0, None)?[0];
                assert_eq!(p.text, "앞뒤");
                assert!(
                    p.controls.iter().any(|c| match c {
                        Control::Ruby(v) =>
                            v.main_text == "韓國"
                                && v.ruby_text == "한국"
                                && v.pos_type == u8::from(kind == 186),
                        Control::CharOverlap(v) => v.border_type == 1 && v.inner_char_size == -4,
                        _ => false,
                    }),
                    "xml={xml} kind={kind}"
                );
                let op = Action {
                    b: 3,
                    para: 3,
                    ..op
                };
                edit(&mut d, 0, None, op, if kind == 187 { "80" } else { "나라" })?;
                assert!(layout::pdf(&d)?.starts_with(b"%PDF"));
                edit(&mut d, 0, None, Action { kind: 188, ..op }, "")?;
                assert_eq!(paragraphs(&d, 0, None)?[0].text, "앞韓國뒤");
            }
        }
        Ok(())
    }
    #[test]
    fn compose_cell() -> Result<()> {
        for xml in [false, true] {
            let mut c = load(include_bytes!("../tests/inline.hwpx"))?;
            let mut r = None;
            objects::list(&c, 0, |op, _| {
                if op.kind == 4 && r.is_none() {
                    r = Some((op.para as _, op.index as _, op.cell as _))
                }
            })?;
            assert!(r.is_some());
            update(&mut c, 0, r, "문서", &[])?;
            edit(
                &mut c,
                0,
                r,
                Action {
                    kind: 185,
                    b: 6,
                    ..Default::default()
                },
                "文書",
            )?;
            let mut d = load(&serialize(&c, 0, xml)?)?;
            edit(
                &mut d,
                0,
                r,
                Action {
                    kind: 188,
                    ..Default::default()
                },
                "",
            )?;
            assert_eq!(paragraphs(&d, 0, r)?[0].text, "문서");
        }
        Ok(())
    }
}
