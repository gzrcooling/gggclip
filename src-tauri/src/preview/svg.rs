//! Render untrusted local SVG to pixels. The WebView never receives the XML.
use resvg::{tiny_skia, usvg};

pub(super) const MAX_SIZE: usize = 2 * 1024 * 1024;

pub(super) fn rasterize(data: &[u8], side: u32) -> Option<Vec<u8>> {
    if data.len() > MAX_SIZE || !(1..=1400).contains(&side) {
        return None;
    }
    let xml = usvg::roxmltree::Document::parse_with_options(
        std::str::from_utf8(data).ok()?,
        usvg::roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 50_000,
            ..Default::default()
        },
    )
    .ok()?;
    // The default string resolver opens arbitrary paths. Neither external
    // resources nor recursively embedded data URLs are needed for previews.
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let options = usvg::Options {
        max_depth: 64,
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&xml, &options, &resolvers).ok()?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if w.max(h) > 100_000.0 || tree.root().children().is_empty() {
        return None;
    }
    let scale = (side as f32 / w.max(h)).min(1.0);
    let pixels = |n: f32| (n * scale).round().clamp(1., side as f32) as u32;
    let mut image = tiny_skia::Pixmap::new(pixels(w), pixels(h))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    image.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_pixels_and_refuses_embedded_or_external_resources() {
        let svg = |body: &str| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="2600" height="1300">{body}</svg>"#
            )
        };
        let red = svg(r#"<rect width="2600" height="1300" fill="red"/>"#);
        let png = rasterize(red.as_bytes(), 520).unwrap();
        let image = tiny_skia::Pixmap::decode_png(&png).unwrap();
        assert_eq!((image.width(), image.height()), (520, 260));
        assert_eq!(image.pixel(100, 100).unwrap().red(), 255);
        assert!(rasterize(red.as_bytes(), 1500).is_none());
        assert!(rasterize(&vec![b' '; MAX_SIZE + 1], 520).is_none());
        assert!(rasterize(format!("<!DOCTYPE svg>{red}").as_bytes(), 520).is_none());
        let linked = svg(
            r#"<image href="data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20width='1'%20height='1'%3E%3Crect%20width='1'%20height='1'/%3E%3C/svg%3E"/>"#,
        );
        assert!(rasterize(linked.as_bytes(), 520).is_none());
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("linked.svg");
        std::fs::write(&path, red).unwrap();
        let reference = svg(&format!(
            r#"<image width="2600" height="1300" href="{}"/>"#,
            path.display()
        ));
        assert!(rasterize(reference.as_bytes(), 520).is_none());
    }
}
