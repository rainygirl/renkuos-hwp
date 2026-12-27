// Keep RenkuHWP snapshots outside the editable model. An accepted revision
// must disappear from both the logical streams and the physical file.
use super::*;
use std::io::{Cursor, Read, Write};
const KEY: &str = "RenkuHWPReview";
const MAGIC: &[u8] = b"RHR1";
const LIMIT: usize = 128 * 1024 * 1024;
pub fn attach(bytes: &[u8], history: &[u8]) -> Result<Vec<u8>> {
    if !history.starts_with(MAGIC) || history.len() + bytes.len() > LIMIT {
        return Err("변경 기록을 포함하면 128 MiB를 넘습니다. 변경을 검토한 뒤 수락하세요.".into());
    }
    let out = if bytes.starts_with(b"PK") {
        let mut zip = zip::ZipWriter::new_append(Cursor::new(bytes.to_vec()))?;
        zip.start_file(
            KEY,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )?;
        zip.write_all(history)?;
        zip.finish()?.into_inner()
    } else {
        let mut c = cfb::CompoundFile::open(Cursor::new(bytes.to_vec()))?;
        c.create_new_stream(KEY)?.write_all(history)?;
        c.into_inner().into_inner()
    };
    if out.len() > LIMIT {
        return Err("변경 기록을 포함한 문서가 너무 큽니다.".into());
    }
    if extract(&out)?.as_deref() != Some(history) {
        return Err("변경 기록 검증 실패".into());
    }
    Ok(out)
}
fn extract(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let mut out = Vec::new();
    if bytes.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes))?;
        if z.index_for_name(KEY).is_none() {
            return Ok(None);
        }
        let f = z.by_name(KEY)?;
        if f.size() > LIMIT as u64 {
            return Err("변경 기록 크기 오류".into());
        }
        f.take(LIMIT as u64 + 1).read_to_end(&mut out)?;
    } else if bytes.starts_with(&[0xd0, 0xcf]) {
        let mut c = cfb::CompoundFile::open(Cursor::new(bytes))?;
        if !c.is_stream(KEY) {
            return Ok(None);
        }
        c.open_stream(KEY)?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut out)?;
    } else {
        return Ok(None);
    }
    if !out.starts_with(MAGIC) || out.len() > LIMIT {
        return Err("변경 기록 형식 오류".into());
    }
    Ok(Some(out))
}
pub fn open(bytes: &[u8], pass: &[u8], mut emit: impl FnMut(&[u8])) -> Result<Vec<u8>> {
    let history = extract(bytes)?;
    let native = if pass.is_empty() {
        revisions::projections(bytes)?
    } else {
        None
    };
    let Some(history) = history else {
        if let Some((accepted, rejected)) = native {
            emit(&rejected);
            return Ok(accepted);
        }
        return Ok(vec![]);
    };
    let xml = bytes.starts_with(b"PK");
    let decode = |b: &[u8]| -> Result<Vec<u8>> {
        if pass.is_empty() {
            Ok(b.to_vec())
        } else {
            protected::convert(b, pass, xml, true)
        }
    };
    let mut parts = &history[4..];
    let mut count = 0;
    let mut total = 0;
    while !parts.is_empty() {
        let size = u32::from_le_bytes(parts.get(..4).ok_or("변경 기록 손상")?.try_into()?) as usize;
        let part = parts.get(4..4 + size).ok_or("원문 크기 오류")?;
        count += 1;
        if count > 41 || part.is_empty() || extract(part)?.is_some() {
            return Err("잘못된 변경 기록".into());
        }
        let snap = decode(part)?;
        total += snap.len();
        if total > LIMIT {
            return Err("변경 기록 크기 오류".into());
        }
        load(&snap)?;
        emit(&snap);
        parts = &parts[4 + size..];
    }
    if let Some((accepted, _)) = native {
        return Ok(accepted);
    }
    let mut doc = load(&decode(bytes)?)?;
    let d = doc.document_mut();
    d.extra_streams
        .retain(|(k, _)| !k.trim_start_matches('/').eq_ignore_ascii_case(KEY));
    d.hwpx_aux_entries.retain(|(k, _)| k != KEY);
    let clean = serialize(&doc, 0, xml)?;
    if extract(&clean)?.is_some() {
        return Err("변경 이력 분리 실패".into());
    }
    Ok(clean)
}
#[test]
fn persisted() {
    for xml in [true, false] {
        for pass in [b"".as_slice(), b"Renku123!"] {
            let mut c = load(&[]).unwrap();
            let disk = |c: &Core| {
                let data = serialize(c, 0, xml).unwrap();
                if pass.is_empty() {
                    data
                } else {
                    protected::convert(&data, pass, xml, false).unwrap()
                }
            };
            c.insert_text_native(0, 0, 0, "before").unwrap();
            let old = disk(&c);
            c.insert_text_native(0, 0, 6, " after").unwrap();
            let mut history = MAGIC.to_vec();
            history.extend((old.len() as u32).to_le_bytes());
            history.extend(&old);
            let bytes = attach(&disk(&c), &history).unwrap();
            let mut restore = vec![];
            let clean = open(&bytes, pass, |v| restore.push(v.to_vec())).unwrap();
            assert_eq!(restore.len(), 1);
            assert_eq!(body(&load(&restore[0]).unwrap(), 0).unwrap().0, "before");
            assert_eq!(body(&load(&clean).unwrap(), 0).unwrap().0, "before after");
            assert!(extract(&clean).unwrap().is_none());
        }
    }
}

#[test]
fn guest_review() {
    let mut snapshots = vec![];
    let doc = open(include_bytes!("../tests/tracked.hwpx"), b"", |v| {
        snapshots.push(v.to_vec())
    })
    .unwrap();
    let series = |data: &[u8]| {
        let c = load(data).unwrap();
        let chart: serde_json::Value =
            serde_json::from_str(&c.get_chart_data_by_index_native(0).unwrap()).unwrap();
        chart["series"][0]["values"][1].as_str().unwrap().to_owned()
    };
    assert_eq!(series(&snapshots[0]), "3");
    assert_eq!(series(&doc), "18");
    let table = load(include_bytes!("../tests/vertical-table.hwpx")).unwrap();
    assert!(body(&table, 0).unwrap().0.contains("세로문장7"));
    assert!(signature(&table, 0).unwrap().iter().any(|x| x.3 == "21"));
    let flow = vertical::Flow::new(&table).unwrap().unwrap();
    assert_eq!(flow.print.page_count(), 2);
    assert!(flow.glyphs(0).unwrap().iter().any(|g| g.page == 1));
}

// The password-protected path contains only encrypted snapshots. Never
// project plaintext revisions into the unencrypted package metadata.
#[cfg(test)]
pub fn save(bytes: &[u8], history: &[u8], protected: bool) -> Result<Vec<u8>> {
    save_as(bytes, history, protected, &[], "RenkuHWP")
}
pub fn save_as(
    bytes: &[u8],
    history: &[u8],
    protected: bool,
    previous: &[u8],
    name: &str,
) -> Result<Vec<u8>> {
    if !protected && history == MAGIC && bytes.starts_with(b"PK") && previous.starts_with(b"PK") {
        if let Some((current, _)) = revisions::projections(previous)? {
            if current == bytes {
                return attach(&revisions::rewrite(previous, &Default::default())?, history);
            }
        }
    }
    if protected || history.len() <= 4 {
        return attach(bytes, history);
    }
    let size = u32::from_le_bytes(history.get(4..8).ok_or("원문 크기 오류")?.try_into()?) as usize;
    let base = history.get(8..8 + size).ok_or("원문 위치 오류")?;
    if name.len() > 256 || name.chars().any(char::is_control) {
        return Err("작성자 이름을 확인하세요.".into());
    }
    let name = if name.trim().is_empty() {
        "RenkuHWP"
    } else {
        name.trim()
    };
    if previous.starts_with(&[0xd0, 0xcf])
        && bytes.starts_with(b"PK")
        && revisions::projections(previous)?.is_some()
    {
        return Err("작성자 이력을 유지하려면 HWP로 저장하세요.".into());
    }
    let out = if bytes.starts_with(b"PK") {
        revisions::authors::save(bytes, base, previous, name)?
    } else {
        if !previous.is_empty()
            && previous.starts_with(b"PK")
            && revisions::projections(previous)?.is_some()
        {
            return Err("작성자 이력을 유지하려면 HWPX로 저장하세요.".into());
        }
        revisions::binary::save(bytes, base, previous, name)?
    };
    attach(&out, history)
}
