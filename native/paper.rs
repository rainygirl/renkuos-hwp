//! PageSetup exchanges display dimensions and margins in HWPUNIT.
// Keep the original integer values unless the respective field was edited.
use super::*;
use rhwp::model::page::BindingMethod;
use serde_json::json;
type Settings = [u32; 11];

pub fn read(core: &Core, s: usize) -> Result<Settings> {
    let def = &core
        .document()
        .sections
        .get(s)
        .ok_or("구역 오류")?
        .section_def
        .page_def;
    let (w, h) = def.layout_paper_size();
    let binding = match def.binding {
        BindingMethod::SingleSided => 0,
        BindingMethod::DuplexSided => 1,
        BindingMethod::TopFlip => 2,
    };
    Ok([
        w,
        h,
        def.margin_left,
        def.margin_right,
        def.margin_top,
        def.margin_bottom,
        def.margin_header,
        def.margin_footer,
        def.margin_gutter,
        def.landscape as u32,
        binding,
    ])
}
pub fn change(
    mut core: Core,
    s: usize,
    all: bool,
    settings: Settings,
    hwpx: bool,
) -> Result<Vec<u8>> {
    let [w, h, l, r, t, b, head, foot, gutter, land, binding] = settings;
    if land > 1 || binding > 2 || w > 2_000_000 || h > 2_000_000 {
        return Err("용지 설정값을 확인하세요.".into());
    }
    if l as u64 + r as u64 + gutter as u64 + 2835 > w as u64
        || t as u64 + b as u64 + head as u64 + foot as u64 + 2835 > h as u64
    {
        return Err("본문의 폭과 높이를 각각 10 mm 이상 남겨 주세요.".into());
    }
    // 144 dpi canvas allocation is bounded by the same budget as layout::render.
    if (w as u64).div_ceil(50) * (h as u64).div_ceil(50) > 32_000_000 {
        return Err("용지가 화면 렌더링 한도를 초과합니다.".into());
    }
    let (width, height) = if land == 1 { (h, w) } else { (w, h) };
    let data = json!({"width":width,"height":height,"landscape":land!=0,"binding":binding,
 "marginLeft":l,"marginRight":r,"marginTop":t,"marginBottom":b,
 "marginHeader":head,"marginFooter":foot,"marginGutter":gutter})
    .to_string();
    let n = core.document().sections.len();
    if s >= n {
        return Err("구역 오류".into());
    }
    let range = if all { 0..n } else { s..s + 1 };
    for i in range.clone() {
        core.set_page_def_native(i, &data)?;
    }
    let out = serialize(&core, s, hwpx)?;
    let check = load(&out)?;
    for i in range {
        if read(&check, i)? != settings {
            return Err(format!("{}구역 용지 설정이 저장 후 달라졌습니다.", i + 1).into());
        }
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dimensions() {
        for xml in [false, true] {
            let core = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
            let original = read(&core, 0).unwrap();
            let mut cfg = [84188, 59528, 4252, 5669, 3543, 4252, 2835, 2835, 1417, 1, 1];
            let out = change(core, 0, false, cfg, xml).unwrap();
            let doc = load(&out).unwrap();
            assert_eq!(read(&doc, 0).unwrap(), cfg);
            let (_, image) = layout::render(&doc, 0, 100).unwrap();
            assert!(image.offset > image.size as u32);
            let reset = change(doc, 0, true, original, xml).unwrap();
            assert_eq!(read(&load(&reset).unwrap(), 0).unwrap(), original);
            cfg[2] = cfg[0];
            assert!(change(load(&reset).unwrap(), 0, false, cfg, xml).is_err());
        }
    }

    #[test]
    fn scope() {
        for xml in [false, true] {
            let mut core = load(&[]).unwrap();
            core.insert_text_native(0, 0, 0, "one two").unwrap();
            core.split_section_native(0, 0, 3).unwrap();
            let initial = read(&core, 0).unwrap();
            let mut cfg = initial;
            cfg[2] = 5000;
            let local = load(&change(core, 1, false, cfg, xml).unwrap()).unwrap();
            assert_eq!(read(&local, 0).unwrap(), initial);
            assert_eq!(read(&local, 1).unwrap(), cfg);
            let all = load(&change(local, 1, true, cfg, xml).unwrap()).unwrap();
            for i in 0..2 {
                assert_eq!(read(&all, i).unwrap(), cfg);
            }
        }
    }

    #[test]
    fn guest_landscape() {
        let guest = load(include_bytes!("../tests/landscape.hwpx")).unwrap();
        let original = load(include_bytes!("../tests/RenkuHWP.hwpx")).unwrap();
        let mut expected = read(&original, 0).unwrap();
        expected.swap(0, 1);
        expected[9] = 1;
        expected[2] = 5669;
        expected[3] = 5669;
        assert_eq!(read(&guest, 0).unwrap(), expected);
    }
}
