//! Text recognition with the OCR engine built into Windows
//! (`Windows.Media.Ocr`) – offline, no extra download. Uses the languages
//! of the user profile (e.g. German + English).

use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use xcap::image::{imageops, Rgba, RgbaImage};

/// Small crops get scaled up – the engine reads tiny UI text much better.
const MIN_SIDE: u32 = 600;

pub struct Recognized {
    pub text: String,
    pub lines: usize,
}

pub fn recognize(img: &RgbaImage) -> Result<Recognized, String> {
    // SAFETY: joining the MTA is harmless if this thread already did.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
        crate::i18n::tr(
            "Keine OCR-Sprache installiert (Windows-Einstellungen → Sprache)",
            "No OCR language installed (Windows Settings → Language)",
        )
        .to_string()
    })?;

    let prepared = prepare(img);
    let max = OcrEngine::MaxImageDimension().unwrap_or(10_000);
    if prepared.width() > max || prepared.height() > max {
        return Err(crate::trf!(
            "Bereich zu groß für die Texterkennung (max. {max} px)",
            "Area too large for text recognition (max. {max} px)"
        ));
    }

    let bgra: Vec<u8> = prepared
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0], 255])
        .collect();
    let e = |what: &'static str| move |err: windows::core::Error| format!("OCR {what}: {err}");
    let writer = DataWriter::new().map_err(e("Writer"))?;
    writer.WriteBytes(&bgra).map_err(e(crate::i18n::tr("Daten", "data")))?;
    let buffer = writer.DetachBuffer().map_err(e(crate::i18n::tr("Puffer", "buffer")))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        prepared.width() as i32,
        prepared.height() as i32,
    )
    .map_err(e(crate::i18n::tr("Bild", "image")))?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(e("Start"))?
        .join()
        .map_err(e(crate::i18n::tr("Erkennung", "recognition")))?;

    let mut lines = Vec::new();
    for line in result.Lines().map_err(e(crate::i18n::tr("Zeilen", "lines")))? {
        let t = fix_hex(&line.Text().map_err(e("Text"))?.to_string());
        if !t.trim().is_empty() {
            lines.push(t);
        }
    }
    Ok(Recognized {
        lines: lines.len(),
        text: lines.join("\n"),
    })
}

/// OCR often reads the `0` of hex literals as `o`/`O` ("ox80070005").
/// Error codes are exactly what developers snip, so repair that pattern:
/// a standalone `ox`/`Ox`/`OX` followed by ≥ 2 hex digits becomes `0x`.
pub fn fix_hex(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let starts_word = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if starts_word
            && i + 3 < b.len()
            && matches!(b[i], b'o' | b'O')
            && matches!(b[i + 1], b'x' | b'X')
            && b[i + 2..]
                .iter()
                .take_while(|c| c.is_ascii_hexdigit())
                .count()
                >= 2
        {
            out.push_str("0x");
            i += 2;
            continue;
        }
        // Safe: we only ever skip ASCII bytes above.
        let ch = s[i..].chars().next().unwrap_or_default();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Flatten transparency (freeform cut-outs) onto white and upscale small
/// selections.
fn prepare(img: &RgbaImage) -> RgbaImage {
    let mut flat = img.clone();
    for p in flat.pixels_mut() {
        let a = p.0[3] as u32;
        if a < 255 {
            let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
            *p = Rgba([mix(p.0[0]), mix(p.0[1]), mix(p.0[2]), 255]);
        }
    }
    let (w, h) = flat.dimensions();
    let side = w.min(h).max(1);
    if side >= MIN_SIDE / 3 && w.max(h) >= MIN_SIDE {
        return flat;
    }
    let factor = (MIN_SIDE as f32 / w.max(h) as f32).clamp(1.0, 4.0);
    if factor <= 1.0 {
        return flat;
    }
    imageops::resize(
        &flat,
        (w as f32 * factor) as u32,
        (h as f32 * factor) as u32,
        imageops::FilterType::CatmullRom,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draw text with GDI into an image, then read it back with the real
    /// Windows OCR engine.
    fn render(text: &str, px: i32) -> RgbaImage {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::*;
        let (w, h) = (900i32, 160i32);
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            let old = SelectObject(dc, bmp.into());
            let len = (w * h * 4) as usize;
            std::ptr::write_bytes(bits as *mut u8, 255, len);
            let font = CreateFontW(
                px,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                &HSTRING::from("Segoe UI"),
            );
            SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, windows::Win32::Foundation::COLORREF(0));
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut r = RECT {
                left: 20,
                top: 20,
                right: w - 20,
                bottom: h - 20,
            };
            DrawTextW(dc, &mut wide, &mut r, DT_LEFT | DT_NOPREFIX);
            let src = std::slice::from_raw_parts(bits as *const u8, len);
            let mut img = RgbaImage::new(w as u32, h as u32);
            for (dst, s) in img
                .as_mut()
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(src.as_chunks::<4>().0)
            {
                *dst = [s[2], s[1], s[0], 255];
            }
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            img
        }
    }

    #[test]
    fn repairs_hex() {
        assert_eq!(fix_hex("Fehler ox80070005"), "Fehler 0x80070005");
        assert_eq!(fix_hex("OX1F und box12 bleibt"), "0x1F und box12 bleibt");
        assert_eq!(fix_hex("ox und oxford"), "ox und oxford");
        assert_eq!(fix_hex("Größe ox10 ü"), "Größe 0x10 ü");
    }

    #[test]
    fn reads_rendered_text() {
        let img = render("Island Texterkennung 2026", 44);
        let r = recognize(&img).expect("ocr");
        assert!(r.text.contains("Island"), "erkannt: {:?}", r.text);
        assert!(r.text.contains("2026"), "erkannt: {:?}", r.text);
        assert_eq!(r.lines, 1);
    }

    #[test]
    fn small_text_is_upscaled() {
        let img = render("Fehler 0x80070005 Zugriff verweigert", 13);
        let crop = imageops::crop_imm(&img, 0, 0, 360, 50).to_image();
        let r = recognize(&crop).expect("ocr");
        assert!(r.text.contains("0x80070005"), "erkannt: {:?}", r.text);
    }
}
