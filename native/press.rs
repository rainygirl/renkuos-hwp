// Optional external corpus. No downloaded files enter the distribution.
use super::*;
#[test]
#[ignore = "requires RENKU_PRESS"]
fn public_documents() {
    let root = std::env::var_os("RENKU_PRESS").unwrap();
    let path = std::path::Path::new(&root);
    let mut documents = 0;
    for f in std::fs::read_dir(path).unwrap().flatten() {
        let file = f.path();
        if !matches!(
            file.extension().and_then(|v| v.to_str()),
            Some("hwpx" | "hwp")
        ) {
            continue;
        }
        if !file.with_extension("pdf").is_file() {
            continue;
        }
        documents += 1;
        let input = std::fs::read(&file).unwrap();
        let c = load(&input).unwrap();
        let bytes = vertical::pdf(&c).unwrap();
        std::fs::write(file.with_extension("render.pdf"), bytes).unwrap();
        eprintln!("{} : {} pages", file.display(), c.page_count());
        let output = serialize(&c, 0, input.starts_with(b"PK")).unwrap();
        let d = load(&output).unwrap();
        assert_eq!(c.page_count(), d.page_count(), "{file:?}");
    }
    assert!(documents > 0, "no matching input and PDF pairs");
}

#[test]
#[ignore = "requires RENKU_REVIEW_PRESS"]
fn review_public() {
    let root = std::env::var_os("RENKU_REVIEW_PRESS").unwrap();
    let bytes = std::fs::read(&root).unwrap();
    let mut doc = load(&bytes).unwrap();
    let (i, p) = paragraphs(&doc, 0, None)
        .unwrap()
        .iter()
        .enumerate()
        .find(|(_, p)| p.text.chars().count() > 15 && p.controls.is_empty())
        .unwrap();
    let n = p.text.chars().count();
    let start = body(&doc, 0).unwrap().0;
    proof::insert(&mut doc, 0, i, 1, 3, "교체 → 수정").unwrap();
    doc.insert_text_native(0, i, n, " 검토").unwrap();
    let after = body(&doc, 0).unwrap().0;
    let out = serialize(&doc, 0, true).unwrap();
    let mut records = b"RHR1".to_vec();
    records.extend((bytes.len() as u32).to_le_bytes());
    records.extend(&bytes);
    let saved = review::save(&out, &records, false).unwrap();
    std::fs::write(
        std::path::Path::new(&root).with_extension("review.hwpx"),
        &saved,
    )
    .unwrap();
    let (yes, no) = revisions::projections(&saved).unwrap().unwrap();
    assert_eq!(body(&load(&no).unwrap(), 0).unwrap().0, start);
    let accepted = load(&yes).unwrap();
    assert_eq!(body(&accepted, 0).unwrap().0, after);
    assert!(!proof::fields(&accepted, 0).unwrap().is_empty());
    let mut snapshots = vec![];
    let clean = review::open(&saved, b"", |v| snapshots.push(v.to_vec())).unwrap();
    assert_eq!(snapshots[0], bytes);
    assert_eq!(body(&load(&clean).unwrap(), 0).unwrap().0, after);
}
