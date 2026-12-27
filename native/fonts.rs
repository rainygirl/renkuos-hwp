use super::*;
use std::{fs, io::Write, path::Path};

pub fn install(data: &[u8], dir: &Path) -> Result<String> {
    if data.len() > 64 * 1024 * 1024 {
        return Err("글꼴은 64 MiB까지 추가할 수 있습니다.".into());
    }
    if data.starts_with(b"RHF1") {
        let face = hft::parse(data).ok_or("잘못된 HFT 윤곽선 자료입니다.")?;
        return save(
            data,
            dir,
            "rhf",
            &format!("{} (한글 윤곽선 2,350자)", face.family),
        );
    }
    if data.starts_with(b"Han Unified Font File") {
        let face = hft::parse(data).ok_or("지원하지 않거나 손상된 HFT 글꼴입니다.")?;
        let mode = if face.outline_only() {
            "HFT 윤곽선 · 대체 글꼴로 표시"
        } else {
            "HFT 비트맵"
        };
        return save(data, dir, "hft", &format!("{} ({mode})", face.family));
    }
    let count = ttf_parser::fonts_in_collection(data).unwrap_or(1);
    if !(1..=256).contains(&count) {
        return Err("지원하지 않는 글꼴 모음입니다.".into());
    }
    for i in 0..count {
        let face = ttf_parser::Face::parse(data, i).map_err(|_| "글꼴 형식을 확인하세요.")?;
        if face.tables().cmap.is_none()
            || !face.names().into_iter().any(|n| {
                matches!(n.name_id, 1 | 16) && n.to_string().is_some_and(|s| !s.trim().is_empty())
            })
        {
            return Err("글꼴의 이름이나 문자표를 읽을 수 없습니다.".into());
        }
    }
    let ext = if data.starts_with(b"ttcf") {
        "ttc"
    } else if data.starts_with(b"OTTO") {
        "otf"
    } else {
        "ttf"
    };
    save(data, dir, ext, &format!("글꼴 {count}개"))
}
fn save(data: &[u8], dir: &Path, ext: &str, title: &str) -> Result<String> {
    let target = dir.join(format!("RenkuHWP-{}.{ext}", blake3::hash(data)));
    fs::create_dir_all(dir)?;
    if target.exists() {
        if fs::read(&target)? == data {
            return Ok("이미 추가한 글꼴입니다.".into());
        }
        return Err("같은 이름의 다른 파일이 있습니다.".into());
    }
    let temp = target.with_extension(format!("{}.part", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result?;
    Ok(format!(
        "{title} 추가 완료. RenkuHWP를 다시 실행하면 글꼴 목록에 반영됩니다."
    ))
}

#[test]
fn font_install36() {
    let dir = std::env::temp_dir().join(format!("renku-test-font-{}", std::process::id()));
    assert!(install(b"invalid", &dir).is_err());
    let face = include_bytes!("../fonts/RenkuHanja.ttf");
    assert!(install(face, &dir).unwrap().contains("1개"));
    assert!(install(face, &dir).unwrap().contains("이미"));
    let path = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read(&path).unwrap(), face);
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}
