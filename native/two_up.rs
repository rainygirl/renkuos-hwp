// Hanword 2022 PrintMethod 4 sends two logical pages to a landscape
// Letter sheet. A trailing unpaired page retains the portrait device.
use std::fmt::Write;

pub fn sheets(pages: &[String]) -> Option<Vec<String>> {
    let mut sheets = Vec::new();
    for pair in pages.chunks(2) {
        let (width, height) = if pair.len() == 2 {
            (792., 611.)
        } else {
            (612., 790.)
        };
        let mut sheet = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="0 0 {} {}">"#,
            width / 0.75,
            height / 0.75,
            width / 0.75,
            height / 0.75
        );
        for (slot, page) in pair.iter().enumerate() {
            let (root, body) = page.split_once('>')?;
            let dim = |attr: &str| {
                root.split_once(attr)?
                    .1
                    .split_once('"')?
                    .0
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.)
            };
            let w = dim(" width=\"")?;
            let h = dim(" height=\"")?;
            let scale = ((528. / w).min(816. / h) * 100.).round() / 100.;
            if scale <= 0. {
                return None;
            }
            // Isolate repeated definition names on the two logical pages.
            let content = body
                .trim_end()
                .strip_suffix("</svg>")?
                .replace(" id=\"", &format!(" id=\"s{slot}-"))
                .replace("url(#", &format!("url(#s{slot}-"))
                .replace("href=\"#", &format!("href=\"#s{slot}-"));
            // The right slot starts at printer dot 3300, before rounding to points.
            let x = slot as f64 * 3300. * 0.120004 / 0.75 + 0.16;
            write!(sheet,r#"<defs><clipPath id="paper{slot}"><rect width="{w}" height="{h}"/></clipPath></defs><g transform="translate({x} 0) scale({scale})" clip-path="url(#paper{slot})">{content}</g>"#).ok()?;
        }
        sheet.push_str("</svg>");
        sheets.push(sheet);
    }
    Some(sheets)
}

#[test]
fn pair_and_tail() {
    let page =
        r##"<svg width="793" height="1121"><defs><path id="a"/></defs><use href="#a"/></svg>"##;
    let out = sheets(&vec![page.into(); 5]).unwrap();
    assert_eq!(out.len(), 3);
    assert!(out[0].contains("width=\"1056\""));
    assert!(out[0].contains("id=\"s1-a\""));
    assert!(out[0].contains("href=\"#s1-a\""));
    assert!(out[2].contains("width=\"816\""));
    assert!(!out[2].contains("s1-a"));
    for page in out {
        roxmltree::Document::parse(&page).unwrap();
    }
}

pub fn a4(page: &str) -> bool {
    let Some((root, _)) = page.split_once('>') else {
        return false;
    };
    let dim = |key: &str| {
        root.split_once(key)?
            .1
            .split_once('"')?
            .0
            .parse::<f64>()
            .ok()
    };
    dim(" width=\"").is_some_and(|w| (w * 0.75 - 595.).abs() < 1.)
        && dim(" height=\"").is_some_and(|h| (h * 0.75 - 842.).abs() < 1.1)
}
