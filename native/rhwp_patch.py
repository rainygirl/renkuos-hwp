def apply(dest):
    para = dest/'src/model/paragraph.rs'
    old = 'pub(crate) fn remove_control(&mut self, control_idx: usize)'
    data = para.read_text()
    assert data.count(old) == 1
    para.write_text(data.replace(old, old.replace('pub(crate)', 'pub')))
    # Use the engine traversal order for both passes, skipping every paragraph
    # before the target in the table anchor (including any caption).
    file = dest/'src/document_core/commands/numbering_restart.rs'
    data = file.read_text()
    start = data.index('    pub fn set_numbering_restart_native(')
    end = data.index('\n    }',start)+6
    method = data[start:end].replace('set_numbering_restart_native(', 'renku_cell_restart(')
    method = method.replace('mode: u8,','control: usize, cell: usize, inner: usize, mode: u8,')
    anchor = '        let Some(head) = self.list_head(section, paragraph)'
    method = method.replace(anchor, """
        let root = paragraph;
        let paragraph = match root.controls.get(control) {
            Some(crate::model::control::Control::Table(t)) =>
                t.cells.get(cell).and_then(|c| c.paragraphs.get(inner)),
            _ => None,
        }.ok_or_else(|| HwpError::RenderError("셀 문단 위치 오류".into()))?;
        let mut earlier = Vec::new();
        let mut prefix = 0usize;
        let mut found = false;
        numbering_flow::walk(root, &mut |p| {
            if std::ptr::eq(p, paragraph) {found = true;}
            if !found {
                prefix += 1;
                if let Some(h) = self.counted_head(section,p) {earlier.push(h.id);}
            }
        });
        if !found {return Err(HwpError::RenderError("셀 목록 위치 오류".into()));}
        let previous_ids = || earlier.iter().copied().rev()
            .chain(self.preceding_list_ids(section_idx, para_idx));
""" + anchor)
    method = method.replace('self\n                .preceding_list_ids(section_idx, para_idx)', 'previous_ids()')
    method = method.replace('let mut ids = self.preceding_list_ids(section_idx, para_idx);', 'let mut ids = previous_ids();')
    method = method.replace('let mut pending = 0;', """let skip = if si==section_idx && pi==para_idx {prefix} else {0};
                let mut remaining = skip;
                let mut pending = 0;""")
    method = method.replace('if stop {\n                        return;', """if remaining > 0 {remaining -= 1;return;}
                    if stop {
                        return;""")
    method = method.replace('edits.push((si, pi, pending))','edits.push((si, pi, pending, skip))')
    method = method.replace('for (si, pi, mut pending)', 'for (si, pi, mut pending, mut skip)')
    method = method.replace('if pending == 0 ||', 'if skip>0 {skip-=1;return;} if pending == 0 ||')
    assert method.count('previous_ids()') == 2 and 'remaining -= 1' in method
    file.write_text(data[:end]+'\n'+method+data[end:])
    # Both HWP and HWPX pass through this layout. Parse our unsupported plots
    # as lines for their data only, keeping the document bytes untouched.
    file = dest/'src/renderer/layout/shape_layout.rs'
    data = file.read_text()
    for src in ('&ole_bytes', 'ooxml_bytes'):
        anchor = 'crate::ooxml_chart::OoxmlChart::parse('+src+')'
        assert data.count(anchor) == 1
        data = data.replace(anchor,'renku_plot('+src+')')
    anchor = 'crate::ole_chart::render_ooxml_chart('
    assert data.count(anchor) == 2
    for src in ('&ole_bytes','ooxml_bytes'):
        data = data.replace(anchor,'renku_draw_plot('+src+',',1)
    file.write_text(data+r"""
fn renku_plot(bytes:&[u8])->Option<crate::ooxml_chart::OoxmlChart>{
    let s=std::str::from_utf8(bytes).unwrap_or_default();
    for tag in ["areaChart","doughnutChart"] {
        if s.contains(&format!("<c:{tag}>")) {
            let xml=s.replace(&format!("<c:{tag}>"),"<c:lineChart>")
                     .replace(&format!("</c:{tag}>"),"</c:lineChart>");
            return crate::ooxml_chart::OoxmlChart::parse(xml.as_bytes());
        }
    }
    crate::ooxml_chart::OoxmlChart::parse(bytes)
}
fn renku_draw_plot(bytes:&[u8],chart:&crate::ooxml_chart::OoxmlChart,rect:[f64;4])->String{
    use std::fmt::Write;
    let s=std::str::from_utf8(bytes).unwrap_or_default();
    let area=s.contains("<c:areaChart>");
    let ring=s.contains("<c:doughnutChart>");
    let fallback=||crate::ole_chart::render_ooxml_chart(chart,rect);
    let Some(first)=chart.series.first() else{return fallback()};
    let v=&first.values;
    if v.is_empty() || chart.series.len()!=1 || !(area || ring || (s.contains("<c:pieChart>") && v.iter().filter(|x|**x!=0.).count()<=1)) {return fallback()}
    let [x,y,w,h]=rect;
    let mut out=format!(r#"<g class="renku-plot" transform="translate({x} {y})"><rect width="{w}" height="{h}" fill="white"/>"#);
    let esc=|a:&str|a.replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;");
    let fs=(h/14.).min(w/24.);
    let _=write!(out,r#"<text x="{}" y="{}" font-size="{fs}">{}</text>"#,w*0.05,fs*1.4,esc(&first.name));
    let scale=v.iter().map(|v|v.abs()).fold(0f64,f64::max).max(f64::MIN_POSITIVE);
    if area {
        let lo=v.iter().copied().fold(0f64,f64::min)/scale;
        let hi=v.iter().copied().fold(0f64,f64::max)/scale;
        let base=h*0.78;
        let py=|z:f64|base-h*0.54*(z/scale-lo)/(hi-lo).max(1.);
        let px=|i:usize|w*(0.08+0.84*i as f64/(v.len()-1).max(1) as f64);
        let mut d=format!("M{} {}",px(0),py(0.));
        for (i,z) in v.iter().enumerate(){let _=write!(d," L{} {}",px(i),py(*z));}
        if v.len()==1 {let _=write!(d," L{} {}",px(1),py(v[0]));}
        let _=write!(out,r##"<path d="{d} L{} {} Z" fill="#5392d8" stroke="#285c9b"/>"##,px((v.len()-1).max(1)),py(0.));
        for i in (0..v.len()).step_by(v.len().div_ceil(10)){
            if let Some(label)=chart.categories.get(i){
                let _=write!(out,r#"<text x="{}" y="{}" font-size="{fs}" text-anchor="middle">{}</text>"#,px(i),h*0.92,esc(label));
            }
        }
    }else{
        let colors=["3074bf","ed8744","559b64","7552a4","c7a123","3b9eac"];
        let total=v.iter().map(|z|z.abs()/scale).sum::<f64>();
        let (cx,cy,r)=(w*0.32,h*0.55,(h*0.39).min(w*0.29));
        let mut a=-std::f64::consts::FRAC_PI_2;
        for (i,z) in v.iter().enumerate(){
            let color=colors[i%colors.len()];
            let row=fs*(2.7+i as f64*1.3);
            if row<h {
                let label=chart.categories.get(i).map(|t|esc(t)).unwrap_or_default();
                let _=write!(out,r##"<text x="{}" y="{row}" font-size="{fs}" fill="#{color}">{label}  {z}</text>"##,w*0.64);
            }
            if *z==0. {continue}
            let b=a+std::f64::consts::TAU*(z.abs()/scale)/total;
            // Two half arcs also cover a 360-degree sector.
            let mut d=format!("M{cx} {cy} L{} {}",cx+r*a.cos(),cy+r*a.sin());
            for t in [(a+b)/2.,b]{let _=write!(d," A{r} {r} 0 0 1 {} {}",cx+r*t.cos(),cy+r*t.sin());}
            let _=write!(out,r##"<path d="{d} Z" fill="#{color}"/>"##);
            a=b;
        }
        if ring {let _=write!(out,r#"<circle cx="{cx}" cy="{cy}" r="{}" fill="white"/>"#,r/2.);}
    }
    out.push_str("</g>");
    out
}
""")
    # A contiguous print image avoids interpolation seams at band boundaries.
    # Retain banding for oversized bitmaps to limit peak allocations.
    file = dest/'src/renderer/image_resolver/print_jpeg_encode.rs'
    data = file.read_text()
    anchor = '    const MAX_BAND_PIXELS: u64 = 1 << 20;'
    assert data.count(anchor)==1
    data=data.replace(anchor,'    const MAX_BAND_PIXELS: u64 = 1 << 24;')
    # Hanword 2022's PDF device dithers opaque, true-colour PNG and BMP
    # surfaces to RGB555 before JPEG compression. Retain the original
    # quality decision, including palette-dependent quantization.
    old = 'let reconstruction = transfer == PrintJpegTransfer::Rgb555 && colors.len() > 256;'
    assert data.count(old)==1
    # With a lateral crop, keep the full 24-bit DIB in the SVG viewport.
    # Compute the print sampling density from the visible width only.
    anchor = 'if source == (0.0, 0.0, f64::from(width), f64::from(height)) {'
    assert data.count(anchor)==1
    data=data.replace('let source_window = if let Some(crop)', 'let mut lateral = None;\n    let source_window = if let Some(crop)',1)
    data=data.replace(anchor, '''if dib24 && !image.transform.has_transform() && source.1 == 0.
            && source.3 == f64::from(height) && source.0 >= 0.
            && source.2 > 0. && source.2 < f64::from(width)
            && source.0 + source.2 <= f64::from(width) {
            lateral=Some(source.2);
            None
        } else '''+anchor,1)
    data=data.replace('let quality = if mime == "image/jpeg" || retain_rgb {',
        '''let quality = if let Some(visible) = lateral {
        ((nominal_width * 75. / visible).floor() as u8).clamp(35,75)
    } else if mime == "image/jpeg" || retain_rgb {''',1)
    anchor = 'let mut colors = opaque_palette(&decoded)?;'
    assert data.count(anchor)==1
    # A single antialiased border around an opaque scan is printed
    # through a one-bit transparency mask. Keep interior alpha intact.
    data=data.replace(anchor, '''if width >= 1024 && height >= 1024 &&
                decoded.enumerate_pixels().all(|(x,y,p)| p[3]==255 ||
                    (p[3]>=128 && (x==0 || y==0 || x+1==width || y+1==height))) {
                for (x,y,p) in decoded.enumerate_pixels_mut() {
                    if p[3] < 255 {
                        let threshold = [[0,8,2,10],[12,4,14,6],[3,11,1,9],[15,7,13,5]]
                            [((height-y)%4) as usize][(x%4) as usize];
                        if p[3] / 16 <= threshold { p.0=[255;4]; }
                        p[3]=255;
                    }
                }
            }
            let mut colors = opaque_palette(&decoded)?;''')
    dither=data[data.index('const BAYER:'):data.index('\n            }\n            let rgb = image::DynamicImage::ImageRgba8(decoded)')]
    file.write_text(data.replace(old, '''let reconstruction = colors.len() > 256 &&
                (transfer == PrintJpegTransfer::Rgb555 ||
                 matches!(format, image::ImageFormat::Png | image::ImageFormat::Bmp));'''))
    file=dest/'src/renderer/image_resolver/print_fill_jpeg.rs'
    data=file.read_text()
    anchor='let quality = print_codec::quality_for_palette(quality, print_codec::palette_len(&rgb));'
    assert data.count(anchor)==1
    file.write_text(data.replace(anchor, '''let count = print_codec::palette_len(&rgb);
        let quality = print_codec::quality_for_palette(quality, count);
        let mut rgb=rgb;
        if count>256 {
            let height=rgb.height();
            '''+dither.replace('decoded.enumerate_pixels_mut()', 'rgb.enumerate_pixels_mut()')+'''
        }'''))
    # Windows Hanword 2022 H2HDRM.TTF (e50c7200...) matches the base
    # 1024-em ASCII metrics. The newer PDF-specific substitutions shift
    # every glyph following I/O/T in mixed display headings.
    file = dest/'src/renderer/font_metrics_technical_symbols.rs'
    data = file.read_text()
    start = data.index('        // H2hdrM의 한컴 2020')
    end = data.index('\n', data.index('("HYHeadLine-Medium", 1024, false, false, 0x5D)', start))
    assert data[start:end].count('("HYHeadLine-Medium"') == 12
    file.write_text(data[:start] + data[end+1:])
    # The Windows 2022 installation uses Batang for the missing HCI Poppy
    # Latin slot paired with Human Myeongjo. Keep the document's font IDs
    # unchanged so that editing and saving preserve the source declaration.
    file = dest/'src/renderer/style_resolver.rs'
    data = file.read_text()
    anchor = '    // base_size는 HWPUNIT 단위'
    start = data.index(anchor, data.index('pub(crate) fn try_resolve_single_char_style'))
    file.write_text(data[:start]+"""
    if let (Some(ko), Some(latin)) = (doc_info.font_faces.get(0), doc_info.font_faces.get(1)) {
        if ko.get(cs.font_ids[0] as usize).is_some_and(|f| f.name == "휴먼명조")
            && latin.get(cs.font_ids[1] as usize).is_some_and(|f|
                f.name == "HCI Poppy" && f.alt_type == 2 && !f.is_embedded
                && f.native_program.is_none() && f.subst_font.is_none())
        {
            if let Some(index) = latin.iter().position(|f| f.name == "바탕" && !f.is_embedded) {
                if let Ok(id) = index.try_into() {
                    let mut fallback = cs.clone();
                    fallback.font_ids[1] = id;
                    return try_resolve_single_char_style(&fallback, doc_info, dpi, storage);
                }
            }
        }
    }
""" +data[start:])
    # Keep search and copy available when svg2pdf paints paths after a
    # font subset failure. The layer uses the final usvg glyph transforms.
    from pathlib import Path
    file = dest/'src/renderer/pdf.rs'
    data = file.read_text()
    module = file.parent/'search_pdf.rs'
    module.write_text(Path(__file__).with_name('search_pdf.rs').read_text())
    def once(anchor, replacement):
        nonlocal data
        assert data.count(anchor)==1,anchor
        data=data.replace(anchor,replacement)
    once('    struct PageData {','    struct PageData {\n        search: Option<usvg::Tree>,')
    once('        page_datas.push(PageData {','''        page_datas.push(PageData {
            search: matches!(status,SvgPdfPageStatus::PathsFallback).then_some(tree),''')
    once('        let mut page = pdf.page(page_ref);','''        let search=pd.search.as_ref().map(|tree|renku_search::Layer::build(tree,&mut pdf,&mut alloc)).unwrap_or_default();
        let mut page = pdf.page(page_ref);''')
    once('        resources.x_objects().pair(svg_name, svg_ref);','''        resources.x_objects().pair(svg_name, svg_ref);
        if !search.fonts.is_empty() {
            let mut fonts=resources.fonts();
            for (name,id) in &search.fonts {fonts.pair(pdf_writer::Name(name.as_bytes()),*id);}
        }''')
    once('        content.transform([pd.width,','''        search.paint(&mut content);
        content.transform([pd.width,''')
    file.write_text(data+'\n#[cfg(not(target_arch="wasm32"))]\n#[path="search_pdf.rs"] mod renku_search;\n')
