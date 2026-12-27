//! Native rHWP bridge. The caller owns its buffers for the duration of each call.
use rhwp::{model::control::Control, DocumentCore as Core};
use std::{slice, str};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    offset: u32,
    size: i32,
    face: u32,
}
type Receive = extern "C" fn(*mut u8, *const u8, usize, *const Run, usize, i32);

fn load(bytes: &[u8]) -> Result<Core> {
    let mut core = if bytes.is_empty() {
        Core::new_empty()
    } else {
        Core::from_bytes(bytes)?
    };
    if bytes.is_empty() {
        core.create_blank_document_native()?;
    }
    // HWP5 stores section writing direction in bits 16..18. The 0.9.3
    // binary reader retains the flags but only populates the HWPX field.
    if bytes.starts_with(&[0xd0, 0xcf]) {
        for i in 0..core.document().sections.len() {
            if (core.document().sections[i].section_def.flags >> 16) & 7 == 1 {
                core.document_mut().sections[i].section_def.text_direction = 1;
                core.refresh_section_native(i)?;
            }
        }
    }
    let h = &core.document().header;
    if h.distribution || h.encrypted {
        return Err("보호된 문서는 편집할 수 없습니다.".into());
    }
    Ok(core)
}

mod compose;
mod contour;
mod two_up;
mod type3;
mod find;
mod fonts;
mod format;
mod hft;
mod live;
mod hangul_fallback;
mod paper;
mod ruler;
mod surface;
mod vertical;
use surface::{paragraphs, Region};
fn body(core: &Core, section: usize) -> Result<(String, Vec<Run>, bool)> {
    contents(core, section, None)
}
fn contents(core: &Core, section: usize, region: Region) -> Result<(String, Vec<Run>, bool)> {
    let doc = core.document();
    let paras = paragraphs(core, section, region)?;
    let mut text = String::new();
    let mut runs: Vec<Run> = Vec::new();
    let mut objects = false;
    for (i, p) in paras.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        objects |= p
            .controls
            .iter()
            .any(|c| !matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)));
        for (j, ch) in p.text.chars().enumerate() {
            let id = p.char_shape_id_at(j).unwrap_or(0) as usize;
            if let Some(cs) = doc.doc_info.char_shapes.get(id) {
                let size = cs.base_size.clamp(100, 409600);
                let face = (cs.bold as u32) | ((cs.italic as u32) << 1);
                if runs.last().map(|r| (r.size, r.face)) != Some((size, face)) {
                    runs.push(Run {
                        offset: text.len() as u32,
                        size,
                        face,
                    });
                }
            }
            text.push(ch);
        }
    }
    Ok((text, runs, objects))
}

// Replace only the changed span. The model uses Unicode scalar indices, while
// BTextView uses UTF-8 offsets. Never slice either at a partial character.
fn replace(
    core: &mut Core,
    s: usize,
    region: Region,
    i: usize,
    old: &str,
    new: &str,
) -> Result<()> {
    if old == new {
        return Ok(());
    }
    let prefix = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let a = old.chars().count() - prefix;
    let b = new.chars().count() - prefix;
    let suffix = old
        .chars()
        .rev()
        .zip(new.chars().rev())
        .take(a.min(b))
        .take_while(|(a, b)| a == b)
        .count();
    if a > suffix {
        if let Some((p, c, k)) = region {
            core.delete_text_in_cell_native(s, p, c, k, i, prefix, a - suffix)?;
        } else {
            core.delete_text_native(s, i, prefix, a - suffix)?;
        }
    }
    if b > suffix {
        let add: String = new.chars().skip(prefix).take(b - suffix).collect();
        if let Some((p, c, k)) = region {
            core.insert_text_in_cell_native(s, p, c, k, i, prefix, &add)?;
        } else {
            core.insert_text_native(s, i, prefix, &add)?;
        }
    }
    Ok(())
}

fn save(mut core: Core, s: usize, text: &str, runs: &[Run], hwpx: bool) -> Result<Vec<u8>> {
    update(&mut core, s, None, text, runs)?;
    serialize(&core, s, hwpx)
}
fn update(core: &mut Core, s: usize, region: Region, text: &str, runs: &[Run]) -> Result<()> {
    let (before, _, objects) = contents(core, s, region)?;
    let old: Vec<_> = before.split('\n').collect();
    let new: Vec<_> = text.split('\n').collect();
    core.begin_batch_native()?;
    if old.len() != new.len() {
        let first = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let at = first.min(old.len() - 1).min(new.len() - 1);
        if objects
            && old.len() > new.len()
            && paragraphs(core, s, region)?[at..=at + old.len() - new.len()]
                .iter()
                .any(|p| {
                    p.controls.iter().any(|c| {
                        matches!(
                            c,
                            Control::Table(_) | Control::Equation(_) | Control::Picture(_)
                        )
                    })
                })
        {
            return Err("개체가 있는 문단을 합치기 전에 개체를 옮기거나 삭제하세요.".into());
        }
        if new.len() > old.len() {
            let pos = old[at].chars().count();
            if let Some((p, c, k)) = region {
                core.split_paragraph_in_cell_native(s, p, c, k, at, pos, None)?;
            } else {
                core.split_paragraph_native(s, at, pos, None)?;
            }
            for _ in 1..new.len() - old.len() {
                if let Some((p, c, k)) = region {
                    core.split_paragraph_in_cell_native(s, p, c, k, at + 1, 0, None)?;
                } else {
                    core.split_paragraph_native(s, at + 1, 0, None)?;
                }
            }
        } else {
            for _ in 0..old.len() - new.len() {
                if let Some((p, c, k)) = region {
                    core.merge_paragraph_in_cell_native(s, p, c, k, at + 1)?;
                } else {
                    core.merge_paragraph_native(s, at + 1)?;
                }
            }
        }
    }
    let mut base = 0;
    for (i, line) in new.iter().enumerate() {
        let original = paragraphs(core, s, region)?
            .get(i)
            .ok_or("문단 구조 오류")?
            .text
            .clone();
        replace(core, s, region, i, &original, line)?;
        let mut start = 0;
        let mut k = runs
            .partition_point(|r| r.offset as usize <= base)
            .saturating_sub(1);
        for (j, (byte, ch)) in line.char_indices().enumerate() {
            while k + 1 < runs.len() && runs[k + 1].offset as usize <= base + byte {
                k += 1;
            }
            let Some(run) = runs.get(k) else { break };
            let end = byte + ch.len_utf8();
            if end < line.len()
                && runs
                    .get(k + 1)
                    .is_none_or(|next| next.offset as usize > base + end)
            {
                continue;
            }
            let doc = core.document();
            let p = &paragraphs(core, s, region)?[i];
            let differs = (start..=j).any(|n| {
                let Some(cs) = doc
                    .doc_info
                    .char_shapes
                    .get(p.char_shape_id_at(n).unwrap_or(0) as usize)
                else {
                    return true;
                };
                cs.base_size.clamp(100, 409600) != run.size
                    || cs.bold != (run.face & 1 != 0)
                    || cs.italic != (run.face & 2 != 0)
            });
            if differs {
                let props = format!(
                    r#"{{"fontSize":{},"bold":{},"italic":{}}}"#,
                    run.size,
                    run.face & 1 != 0,
                    run.face & 2 != 0
                );
                if let Some((p, c, k)) = region {
                    core.apply_char_format_in_cell_native(s, p, c, k, i, start, j + 1, &props)?;
                } else {
                    core.apply_char_format_native(s, i, start, j + 1, &props)?;
                }
            }
            start = j + 1;
        }
        base += line.len() + 1;
    }
    core.end_batch_native()?;
    if contents(core, s, region)?.0 != text {
        return Err("본문 편집 검증 실패".into());
    }
    Ok(())
}

#[no_mangle]
pub unsafe extern "C" fn hwp_process(
    data: *const u8,
    len: usize,
    sec: usize,
    txt: *const u8,
    n: usize,
    styles: *const Run,
    count: usize,
    hwpx: bool,
    ctx: *mut u8,
    receive: Receive,
) {
    let job = || -> Result<()> {
        let core = load(if len == 0 {
            &[]
        } else {
            slice::from_raw_parts(data, len)
        })?;
        if txt.is_null() {
            let (text, runs, objects) = body(&core, sec)?;
            let sections = core.document().sections.len() as i32;
            receive(
                ctx,
                text.as_ptr(),
                text.len(),
                runs.as_ptr(),
                runs.len(),
                if objects { -sections } else { sections },
            );
        } else {
            let text = str::from_utf8(slice::from_raw_parts(txt, n))?;
            let runs = if count == 0 {
                &[]
            } else {
                slice::from_raw_parts(styles, count)
            };
            let out = save(core, sec, text, runs, hwpx)?;
            receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
        }
        Ok(())
    };
    if let Err(e) = job() {
        let msg = e.to_string();
        receive(ctx, msg.as_ptr(), msg.len(), std::ptr::null(), 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qemu_files() {
        for data in [
            include_bytes!("../tests/native.hwp").as_slice(),
            include_bytes!("../tests/native.hwpx").as_slice(),
        ] {
            let core = load(data).unwrap();
            let (text, styles, _) = body(&core, 0).unwrap();
            assert_eq!(
                text,
                "RenkuOS HWP\n한글 문서 편집기 - QEMU\n한글 입력 검사 2026"
            );
            assert_eq!(styles[0].face & 1, 1);
            assert!(styles[0].size > styles.last().unwrap().size);
        }
    }
    #[test]
    fn invalid_input() {
        assert!(load(b"broken document").is_err());
    }
    #[test]
    fn roundtrip() {
        let runs = [
            Run {
                offset: 0,
                size: 1600,
                face: 1,
            },
            Run {
                offset: 6,
                size: 1100,
                face: 0,
            },
        ];
        for hwpx in [false, true] {
            let data = save(load(&[]).unwrap(), 0, "한글 문서\nabc", &runs, hwpx).unwrap();
            let core = load(&data).unwrap();
            assert_eq!(body(&core, 0).unwrap().1[0], runs[0]);
            save(core, 0, "한글 수정", &runs, hwpx).unwrap();
        }
    }
}

mod band;
mod band_canvas;
mod commands;
mod extra;
mod folio;
mod fraction;
mod layout;
mod print_text;
mod grid_edit;
mod document_tools;
mod objects;
mod protected;
mod references;
use objects::Action;

fn changed(
    mut core: Core,
    s: usize,
    op: Action,
    value: &[u8],
    hwpx: bool,
) -> Result<(Vec<u8>, Option<u32>)> {
    let id = if op.kind >= 70 {
        extra::edit(&mut core, s, op, value)?;
        None
    } else {
        objects::modify(&mut core, s, op, value)?
    };
    let s = s.min(core.document().sections.len() - 1);
    if matches!(op.kind,4|7..=10|37..=39|44..=46|48|49|55|56|70|71|77|82|204|205|207) {
        extra::recalc(&mut core, s)?;
    }
    Ok((serialize(&core, s, hwpx)?, id))
}
fn signature(core: &Core, s: usize) -> Result<Vec<(u32, u32, u32, String)>> {
    let mut entries = vec![];
    objects::list(core, s, |a, v| {
        entries.push((a.kind, a.a, a.b, v.to_string()))
    })?;
    Ok(entries)
}
fn serialize(core: &Core, s: usize, hwpx: bool) -> Result<Vec<u8>> {
    let data = if hwpx {
        core.export_hwpx_native()?
    } else {
        core.export_hwp_with_adapter()?
    };
    let check = load(&data)?;
    verify(core, &check, s)?;
    Ok(data)
}
fn verify(core: &Core, check: &Core, s: usize) -> Result<()> {
    if check.document().sections.len() != core.document().sections.len() {
        return Err("저장한 구역 수가 다릅니다.".into());
    }
    for n in 0..core.document().sections.len() {
        let same = core.document().sections[n]
            .paragraphs
            .iter()
            .map(|p| &p.text)
            .eq(check.document().sections[n]
                .paragraphs
                .iter()
                .map(|p| &p.text));
        if !same || signature(core, n)? != signature(check, n)? {
            return Err(format!(
                "{}구역 본문 또는 개체 저장 검증 실패 (편집 구역 {}).",
                n + 1,
                s + 1
            )
            .into());
        }
    }
    Ok(())
}
#[no_mangle]
pub unsafe extern "C" fn hwp_action(
    data: *const u8,
    len: usize,
    sec: usize,
    action: *const Action,
    hwpx: bool,
    ctx: *mut u8,
    receive: Receive,
    emit: objects::List,
) {
    let job = || -> Result<()> {
        let op = *action;
        if op.kind == 161 && len > 0 {
            let output = fonts::install(
                slice::from_raw_parts(data, len),
                std::path::Path::new("/boot/home/config/non-packaged/data/fonts/ttfonts"),
            )?;
            receive(ctx, output.as_ptr(), output.len(), std::ptr::null(), 0, 1);
            return Ok(());
        }
        if matches!(op.kind, 122 | 123 | 150 | 151) {
            let input = if len == 0 {
                &[][..]
            } else {
                slice::from_raw_parts(data, len)
            };
            let value = if op.len == 0 {
                &[][..]
            } else {
                slice::from_raw_parts(op.value, op.len)
            };
            let out = if op.kind == 150 {
                revisions::authors::list(input)?
            } else if op.kind == 151 {
                revisions::authors::decide(input, op.a, op.b != 0)?
            } else if op.kind == 123 {
                let i = op.para as usize;
                let j = i + op.index as usize;
                let name = str::from_utf8(value.get(..i).ok_or("작성자 길이 오류")?)?;
                let previous = value.get(i..j).ok_or("이력 길이 오류")?;
                review::save_as(input, &value[j..], op.a != 0, previous, name)?
            } else {
                review::open(input, value, |snap| {
                    emit(
                        ctx,
                        &Action {
                            value: snap.as_ptr(),
                            len: snap.len(),
                            ..Default::default()
                        },
                    )
                })?
            };
            receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
            return Ok(());
        }
        if matches!(op.kind, 120 | 121) {
            if op.value.is_null() || op.len == 0 || (len == 0 && op.kind == 120) {
                return Err("문서와 암호를 확인하세요.".into());
            }
            let result = protected::convert(
                slice::from_raw_parts(data, len),
                slice::from_raw_parts(op.value, op.len),
                hwpx,
                op.kind == 120,
            )?;
            receive(ctx, result.as_ptr(), result.len(), std::ptr::null(), 0, 1);
            return Ok(());
        }
        let core = load(if len == 0 {
            &[]
        } else {
            slice::from_raw_parts(data, len)
        })?;
        match op.kind {
            160 => {
                let out = layout::font_report(&core);
                receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
            }
            124 => {
                let mut c = core;
                let out = if crossref::refresh(&mut c)? {
                    serialize(&c, sec, hwpx)?
                } else {
                    vec![]
                };
                receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
            }
            61 | 100..=108 | 127 | 190 | 206 => {
                let data = if op.len == 0 {
                    &[][..]
                } else {
                    slice::from_raw_parts(op.value, op.len)
                };
                let kind = if op.kind == 61 { 107 } else { op.kind };
                extra::query(&core, sec, Action { kind, ..op }, data, |mut a, v| {
                    a.value = v.as_ptr();
                    a.len = v.len();
                    emit(ctx, &a)
                })?;
                receive(ctx, b"".as_ptr(), 0, std::ptr::null(), 0, 1);
            }
            40 | 54 => {
                if op.kind == 40 {
                    commands::grid(&core, sec, |mut a, label| {
                        a.value = label.as_ptr();
                        a.len = label.len();
                        emit(ctx, &a)
                    })?;
                } else {
                    if op.len == 0 || op.value.is_null() {
                        return Err("찾을 내용을 입력하세요.".into());
                    }
                    commands::find(
                        &core,
                        sec,
                        str::from_utf8(slice::from_raw_parts(op.value, op.len))?,
                        op.a != 0,
                        |a| emit(ctx, &a),
                    )?;
                }
                receive(ctx, b"".as_ptr(), 0, std::ptr::null(), 0, 1);
            }
            34 => {
                if op.len == 0 || op.value.is_null() {
                    return Err("편집 지면 오류".into());
                }
                let input = slice::from_raw_parts(op.value, op.len);
                let (pixels, meta, items) = band_canvas::render(core, sec, op, input, hwpx)?;
                for mut item in items {
                    item.value = b"".as_ptr();
                    emit(ctx, &item);
                }
                receive(ctx, pixels.as_ptr(), pixels.len(), &meta, 1, 1);
            }
            28..=33 => {
                let input = if op.len == 0 {
                    &[]
                } else {
                    slice::from_raw_parts(op.value, op.len)
                };
                let out = if op.kind == 33 {
                    band::rename(core, sec, str::from_utf8(input)?, hwpx)?
                } else if op.kind == 32 {
                    band::change(core, sec, op, input, hwpx)?
                } else {
                    folio::run(core, sec, op, input, hwpx)?
                };
                receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
            }
            26 => {
                let settings = paper::read(&core, sec)?;
                receive(
                    ctx,
                    settings.as_ptr().cast(),
                    std::mem::size_of_val(&settings),
                    std::ptr::null(),
                    0,
                    1,
                );
            }
            27 => {
                if op.len != 44 || op.value.is_null() {
                    return Err("용지 설정 오류".into());
                }
                let settings = op.value.cast::<[u32; 11]>().read_unaligned();
                let out = paper::change(core, sec, op.a != 0, settings, hwpx)?;
                receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
            }
            20..=25 => surface::request(core, sec, op, hwpx, ctx, receive, emit)?,
            1 => {
                let mut core = core;
                crossref::refresh(&mut core)?;
                let (pixels, meta) = vertical::render(&core, op.a, op.b, if len==0 {&[]} else {slice::from_raw_parts(data,len)})?;
                receive(ctx, pixels.as_ptr(), pixels.len(), &meta, 1, 1);
            }
            13 => {
                let mut core = core;
                crossref::refresh(&mut core)?;
                let pdf = vertical::pdf(&core)?;
                receive(ctx, pdf.as_ptr(), pdf.len(), std::ptr::null(), 0, 1);
            }
            12 => {
                let hit = layout::hit(&core, sec, op.a, op.para, op.index)?;
                receive(ctx, b"".as_ptr(), 0, &hit, 1, 1);
            }
            2 => {
                objects::list(&core, sec, |mut item, text| {
                    item.value = text.as_ptr();
                    item.len = text.len();
                    emit(ctx, &item);
                })?;
                receive(ctx, b"".as_ptr(), 0, std::ptr::null(), 0, 1);
            }
            _ => {
                let input = if op.len == 0 {
                    &[]
                } else {
                    slice::from_raw_parts(op.value, op.len)
                };
                let (out, id) = changed(core, sec, op, input, hwpx)?;
                if let Some(id) = id {
                    emit(
                        ctx,
                        &Action {
                            kind: op.kind,
                            b: id,
                            value: b"".as_ptr(),
                            ..Default::default()
                        },
                    );
                }
                receive(ctx, out.as_ptr(), out.len(), std::ptr::null(), 0, 1);
            }
        }
        Ok(())
    };
    if let Err(e) = job() {
        let msg = e.to_string();
        receive(ctx, msg.as_ptr(), msg.len(), std::ptr::null(), 0, 0);
    }
}
#[cfg(test)]
mod object_tests {
    use super::*;
    #[test]
    fn multipage() {
        let text = (1..=110)
            .map(|i| format!("{}번째 문단", i))
            .collect::<Vec<_>>()
            .join("\n");
        let data = save(load(&[]).unwrap(), 0, &text, &[], false).unwrap();
        let core = load(&data).unwrap();
        assert!(core.page_count() > 1);
        let saved = serialize(&core, 0, false).unwrap();
        let after = load(&saved).unwrap();
        assert_eq!(core.page_count(), after.page_count());
        for i in 0..core.page_count() {
            let a = layout::render(&core, i, 80).unwrap();
            let b = layout::render(&after, i, 80).unwrap();
            assert!(a == b, "page {} changed", i + 1);
        }
    }
    #[test]
    fn edit_and_print() {
        for hwpx in [false, true] {
            let mut data = save(load(&[]).unwrap(), 0, "RenkuOS HWP\n\n\n", &[], hwpx).unwrap();
            let mut png = Vec::new();
            image::RgbImage::from_pixel(100, 55, image::Rgb([12, 111, 182]))
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            let mut replacement = Vec::new();
            image::RgbImage::from_fn(200, 110, |x, y| {
                let colors = [
                    [14, 65, 112],
                    [11, 113, 186],
                    [28, 173, 173],
                    [248, 168, 57],
                ];
                let i = (x / 50) as usize;
                image::Rgb(if y >= 80 - 20 * i as u32 && x % 50 > 5 {
                    colors[i]
                } else {
                    [236, 242, 249]
                })
            })
            .write_to(
                &mut std::io::Cursor::new(&mut replacement),
                image::ImageFormat::Png,
            )
            .unwrap();
            for (kind, para, a, b, input) in [
                (3, 1, 2, 2, &b""[..]),
                (4, 1, 0, 0, "한글".as_bytes()),
                (7, 1, 1, 1, b""),
                (8, 1, 1, 1, b""),
                (9, 1, 2, 1, b""),
                (10, 1, 1, 2, b""),
                (5, 2, 1800, 0, b"x^2"),
                (15, 2, 1600, 0, b"{a} over {b}"),
                (6, 3, 11000, 0, png.as_slice()),
                (16, 3, 0, 0, &replacement),
                (17, 3, 12000, 6600, b""),
            ] {
                let core = load(&data).unwrap();
                let mut index = 0;
                objects::list(&core, 0, |obj, _| {
                    if obj.para == para {
                        index = obj.index
                    }
                })
                .unwrap();
                let (updated, created) = changed(
                    core,
                    0,
                    Action {
                        kind,
                        para,
                        index,
                        a,
                        b,
                        ..Default::default()
                    },
                    input,
                    hwpx,
                )
                .unwrap_or_else(|e| panic!("op={kind}, hwpx={hwpx}: {e}"));
                assert_eq!(created.is_some(), matches!(kind, 3 | 5 | 6));
                data = updated;
            }
            let core = load(&data).unwrap();
            let sig = signature(&core, 0).unwrap();
            let cursor: serde_json::Value =
                serde_json::from_str(&core.get_cursor_rect_native(0, 0, 2).unwrap()).unwrap();
            let hit = layout::hit(
                &core,
                0,
                0,
                (cursor["x"].as_f64().unwrap() * 100.) as u32,
                ((cursor["y"].as_f64().unwrap() + 2.) * 100.) as u32,
            )
            .unwrap();
            assert_eq!(hit.offset, 2);
            assert_eq!(sig[1].3, "한글");
            assert_eq!(sig[5].3, "{a} over {b}");
            let (pixels, meta) = layout::render(&core, 0, 100).unwrap();
            assert!(meta.offset > 500 && pixels.chunks_exact(4).any(|p| p[0] > 145 && p[2] < 45));
            assert!(
                pixels.chunks_exact(4).any(|p| p[2] > 220 && p[0] < 80),
                "replacement picture missing"
            );
            if let Ok(dir) = std::env::var("HWP_FIXTURES") {
                let pdf = vertical::pdf(&core).unwrap();
                assert!(pdf.starts_with(b"%PDF"));
                std::fs::write(format!("{dir}/objects.pdf"), pdf).unwrap();
                std::fs::write(format!("{dir}/picture.png"), &replacement).unwrap();
                std::fs::write(
                    format!("{dir}/objects.hwp{}", if hwpx { "x" } else { "" }),
                    &data,
                )
                .unwrap();
            }
            let saved = serialize(&core, 0, hwpx).unwrap();
            let (after, _) = layout::render(&load(&saved).unwrap(), 0, 100).unwrap();
            assert!(pixels == after, "render differs");
        }
    }
}
mod characters;
mod chart;
mod compare;
mod crossref;
#[cfg(test)]
mod press;
mod proof;
mod review;
mod revisions;
