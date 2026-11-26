//! QR codes: read one from a screen selection, or show text/links as a QR
//! code to grab them with the phone.

use xcap::image::{imageops, GrayImage, RgbaImage};

/// Decode every QR code in the image. Small selections are upscaled first.
pub fn decode(img: &RgbaImage) -> Vec<String> {
    let mut gray: GrayImage = imageops::grayscale(img);
    if gray.width().min(gray.height()) < 300 {
        let f = (300.0 / gray.width().min(gray.height()).max(1) as f32).min(4.0);
        gray = imageops::resize(
            &gray,
            (gray.width() as f32 * f) as u32,
            (gray.height() as f32 * f) as u32,
            imageops::FilterType::Nearest,
        );
    }
    let mut prepared = rqrr::PreparedImage::prepare(gray);
    prepared
        .detect_grids()
        .into_iter()
        .filter_map(|g| g.decode().ok().map(|(_, text)| text))
        .collect()
}

/// QR code as SVG markup (white modules on black, matching the island).
pub fn svg(text: &str) -> Result<String, String> {
    if text.is_empty() || text.len() > 2000 {
        return Err(crate::i18n::tr("Text leer oder zu lang für einen QR-Code", "Text empty or too long for a QR code").into());
    }
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(200, 200)
        .dark_color(qrcode::render::svg::Color("#000000"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let text = "https://example.com/island?x=1";
        let code = qrcode::QrCode::new(text.as_bytes()).unwrap();
        let luma = code
            .render::<xcap::image::Luma<u8>>()
            .module_dimensions(6, 6)
            .build();
        let rgba = xcap::image::DynamicImage::ImageLuma8(luma).to_rgba8();
        assert_eq!(decode(&rgba), vec![text.to_string()]);
    }

    #[test]
    fn svg_is_svg() {
        let s = svg("hallo").unwrap();
        assert!(s.contains("<svg"));
        assert!(svg("").is_err());
    }
}
