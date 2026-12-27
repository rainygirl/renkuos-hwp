#!/usr/bin/env python3
"""Compile a private copy of the pinned rHWP with supplementary CJK widths."""
import os
from pathlib import Path
import shutil
import sys

args = sys.argv[1:]
if '--crate-name' in args and args[args.index('--crate-name')+1] == 'rhwp':
    if 'cdylib' in args:
        idx = args.index('cdylib')
        assert args[idx-1] == '--crate-type' and 'rlib' in args
        del args[idx-1:idx+1]
    src = Path(os.environ['CARGO_MANIFEST_DIR'])
    dest = Path(args[args.index('--out-dir')+1]).resolve().parent/'rhwp-cjk'
    dest.mkdir(exist_ok=True)
    for item in src.iterdir():
        if item.name != 'src' and not (dest/item.name).exists():
            (dest/item.name).symlink_to(item)
    shutil.copytree(src/'src', dest/'src', dirs_exist_ok=True)
    file = dest/'src/renderer/layout/text_measurement.rs'
    data = file.read_text()
    anchor = "    } else if c.is_ascii_digit() && style.latin_decimal_halfwidth {"
    assert data.count(anchor) == 1
    # Use the advance from the fallback font before the half-em missing
    # glyph metric. The common path still applies tracking and font ratio.
    file.write_text(data.replace(anchor, """
    } else if matches!(c as u32, 0x20000..=0x2A6DF | 0x2A700..=0x2EE5F |
                                 0x2F800..=0x2FA1F | 0x30000..=0x3347F) {
        em_exact = Some(1.0);
        (quantize_hwp_px(font_size), "supplementaryCjk", None, "exact")
""" + anchor))
    import rhwp_patch
    rhwp_patch.apply(dest)
    # The web renderer maps HFT faces to unrelated TTF aliases. Keep the
    # exact family when the native renderer has a readable HFT bitmap.
    resolver = dest/'src/renderer/style_resolver.rs'
    data = resolver.read_text()
    anchor = "    // HWP3 원본/일부 한컴 재저장본은 HCI 영문 폰트를"
    assert data.count(anchor) == 1
    resolver.write_text(data.replace(anchor, """
    if alt_type == 2 {
        unsafe extern "C" {
            fn renku_has_hft(name: *const u8, size: usize) -> bool;
        }
        if unsafe { renku_has_hft(name.as_ptr(), name.len()) } {
            return None;
        }
    }
""" + anchor))
    # Preserve links and heading bookmarks when applying the native print
    # renderer to each SVG page. Leave the upstream export method intact.
    rendering = dest/'src/document_core/queries/rendering.rs'
    data = rendering.read_text()
    start = data.index('    fn render_pages_pdf_native_with_fontdb(')
    end = data.index('\n    }', start)+6
    method = data[start:end]
    assert method.count('svg_pages.push(self.render_layer_tree_svg(&tree)?);') == 1
    method = method.replace('fn render_pages_pdf_native_with_fontdb(', 'pub fn renku_pdf_pages(')
    method = method.replace('fontdb: Option<&std::sync::Arc<usvg::fontdb::Database>>,',
                            'mut map: impl FnMut(String) -> String,')
    method = method.replace('svg_pages.push(self.render_layer_tree_svg(&tree)?);',
                            'svg_pages.push(map(self.render_layer_tree_svg(&tree)?));')
    method = method.replace('            fontdb,', '            None,')
    assert 'fontdb' not in method
    rendering.write_text(data[:end]+'\n\n    #[cfg(not(target_arch = "wasm32"))]\n'+method+data[end:])
    idx = next(i for i, arg in enumerate(args) if arg.endswith('src/lib.rs'))
    args[idx] = str(dest/'src/lib.rs')
os.execvp(args[0], args)
