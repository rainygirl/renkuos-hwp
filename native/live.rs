// Only explicitly configured clients send sorted KS syllables, never documents.
use crate::{contour::Glyph, hft};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

pub const NAMES: [&str; 3] = ["한양견고딕", "한양견명조", "한양중고딕"];
struct Client {
    addr: SocketAddr,
    glyphs: Vec<OnceLock<Glyph>>,
    retry: Mutex<Option<Instant>>,
    queue: Mutex<(bool, Groups)>,
}
fn client() -> Option<&'static Client> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let addr: SocketAddr = std::env::var("RENKU_HFT_LIVE").ok()?.parse().ok()?;
            if !matches!(addr.ip().to_string().as_str(), "127.0.0.1" | "10.0.2.2")
                || addr.port() != 8754
            {
                return None;
            }
            Some(Client {
                addr,
                glyphs: (0..3 * 2350).map(|_| OnceLock::new()).collect(),
                retry: Mutex::new(None),
                queue: Mutex::new(Default::default()),
            })
        })
        .as_ref()
}
pub fn enabled() -> bool {
    client().is_some()
}
fn index(c: char) -> Option<usize> {
    if !('가'..='힣').contains(&c) {
        return None;
    }
    let mut buf = [0; 4];
    let (b, _, bad) = encoding_rs::EUC_KR.encode(c.encode_utf8(&mut buf));
    if bad || b.len() != 2 || !(0xb0..=0xc8).contains(&b[0]) || !(0xa1..=0xfe).contains(&b[1]) {
        return None;
    }
    Some((b[0] - 0xb0) as usize * 94 + (b[1] - 0xa1) as usize)
}
pub fn glyph(family: &str, c: char) -> Option<&'static Glyph> {
    let db = client()?;
    let id = NAMES.iter().position(|&n| n == family)?;
    db.glyphs[id * 2350 + index(c)?].get()
}
pub fn status(family: &str) -> Option<String> {
    let db = client()?;
    let id = NAMES.iter().position(|&n| n == family)?;
    let count = db.glyphs[id * 2350..(id + 1) * 2350]
        .iter()
        .filter(|s| s.get().is_some())
        .count();
    let error = db.retry.try_lock().is_ok_and(|v| v.is_some());
    Some(format!(
        "HFT 한글 2022 · 실시간 {} · {}자 · 확장 음절 함초롬",
        if error {
            "연결 실패 · 미수신 글자 대체"
        } else if count == 0 {
            "대기"
        } else {
            "수신"
        },
        count
    ))
}
fn decode(mut data: &[u8], chars: &[char]) -> Option<Vec<(usize, Glyph)>> {
    let mut todo: BTreeSet<_> = chars.iter().copied().collect();
    let mut result = vec![];
    while !data.is_empty() {
        let header = data.get(..4)?;
        let c = char::from_u32(u16::from_le_bytes([header[0], header[1]]) as u32)?;
        let len = u16::from_le_bytes([header[2], header[3]]) as usize;
        if !todo.remove(&c) {
            return None;
        }
        result.push((index(c)?, Glyph::decode(data.get(4..4 + len)?)?));
        data = &data[4 + len..];
    }
    todo.is_empty().then_some(result)
}
fn request(db: &Client, id: usize, chars: &[char]) -> Option<()> {
    let body = format!("{id} ")
        + &chars
            .iter()
            .map(|&c| format!("{:04x}", c as u32))
            .collect::<String>();
    let mut s = TcpStream::connect_timeout(&db.addr, Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(6))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(1))).ok()?;
    write!(
        s,
        "POST /render HTTP/1.0\r\nHost: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        db.addr,
        body.len(),
        body
    )
    .ok()?;
    let mut response = vec![];
    s.take(2200000).read_to_end(&mut response).ok()?;
    if !response.starts_with(b"HTTP/1.0 200 ") {
        return None;
    }
    let start = response.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let records = decode(&response[start..], chars)?;
    for (i, g) in records {
        let _ = db.glyphs[id * 2350 + i].set(g);
    }
    Some(())
}
type Groups = [BTreeSet<char>; 3];
static REVISION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[no_mangle]
pub extern "C" fn renku_live_revision() -> u32 {
    REVISION.load(std::sync::atomic::Ordering::Acquire)
}
pub fn prepare(svg: &str, printing: bool) {
    let Some(db) = client() else { return };
    let mut groups: [BTreeSet<char>; 3] = Default::default();
    for part in svg.split("<text ").skip(1) {
        let Some((tag, body)) = part.split_once('>') else {
            continue;
        };
        let Some(face) = hft::lookup(&format!(" {tag}"), hft::installed()) else {
            continue;
        };
        let Some(id) = NAMES.iter().position(|&n| n == face.family) else {
            continue;
        };
        if !face.contours.is_empty() {
            continue;
        }
        for c in body.split('<').next().unwrap_or("").chars() {
            if index(c).is_some() && glyph(&face.family, c).is_none() {
                groups[id].insert(c);
            }
        }
    }
    if groups.iter().all(BTreeSet::is_empty) {
        return;
    }
    if printing {
        fetch(db, groups);
        return;
    }
    // The UI only merges pending characters. No I/O under the queue lock.
    let Ok(mut q) = db.queue.lock() else { return };
    for (slot, set) in q.1.iter_mut().zip(groups) {
        slot.extend(set);
    }
    if q.0 {
        return;
    }
    q.0 = true;
    drop(q);
    if std::thread::Builder::new()
        .name("HFT".into())
        .spawn(move || loop {
            let batch = {
                let Ok(mut q) = db.queue.lock() else { return };
                if q.1.iter().all(BTreeSet::is_empty) {
                    q.0 = false;
                    return;
                }
                std::mem::take(&mut q.1)
            };
            fetch(db, batch);
        })
        .is_err()
    {
        if let Ok(mut q) = db.queue.lock() {
            q.0 = false;
        }
    }
}
fn fetch(db: &Client, groups: Groups) {
    let Ok(mut retry) = db.retry.lock() else {
        return;
    };
    if retry.is_some_and(|t| Instant::now() < t) {
        return;
    }
    for (id, group) in groups.into_iter().enumerate() {
        let missing = group
            .into_iter()
            .filter(|&c| glyph(NAMES[id], c).is_none())
            .collect::<Vec<_>>();
        for chars in missing.chunks(128) {
            if request(db, id, chars).is_none() {
                *retry = Some(Instant::now() + Duration::from_secs(8));
                return;
            }
            REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
    }
    *retry = None;
}

#[test]
fn validate_live() {
    assert_eq!(
        ('가'..='힣')
            .filter_map(index)
            .collect::<BTreeSet<_>>()
            .len(),
        2350
    );
    assert!(decode(&[], &['가']).is_none());
    assert!(decode(&[0, 172, 255, 255], &['가']).is_none());
    let data = [0, 172, 11, 0, b'm', 0, 0, 0, 0, b'l', 32, 0, 32, 0, b'h'];
    assert!(decode(&data, &['가']).is_some());
    assert!(decode(&data, &['나']).is_none());
    assert!(decode(&data.repeat(2), &['가']).is_none());
}
#[test]
#[ignore = "requires running live service and Hanword sample"]
fn live_page() -> crate::Result<()> {
    let root = std::path::PathBuf::from(std::env::var("RENKU_HFT_PRINT")?);
    assert!(enabled());
    for n in NAMES {
        assert!(hft::installed()[n].contours.is_empty());
    }
    let core = crate::load(&std::fs::read(root.join("actual.HWPX"))?)?;
    crate::layout::render(&core, 0, 100)?;
    let pdf = crate::layout::pdf(&core)?;
    for name in NAMES {
        for c in "가나다한글시험".chars() {
            assert!(glyph(name, c).is_some(), "{name} {c}");
        }
    }
    assert!(pdf.windows(6).any(|v| v == b"/Type3"));
    std::fs::write(root.join("live.pdf"), pdf)?;
    Ok(())
}
