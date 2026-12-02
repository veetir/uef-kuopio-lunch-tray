//! Offscreen popup snapshots for `--render-png`.
//!
//! Renders exactly what the popup would paint, at the size it would choose,
//! into a bitmap instead of a window, and writes it as a PNG. It exists so UI
//! work can be checked by looking at files: no tray icon, no clicking, no
//! single-instance clash with an installed copy.
//!
//! The PNG writer is deliberately minimal (stored deflate blocks, no
//! compression) so the snapshot path adds no dependency to the app.

use super::*;
use std::io::Write;
use std::path::Path;

/// Renders the popup for `state` and writes it to `path`. Returns the size.
pub(super) fn render_png(hwnd: HWND, state: &AppState, path: &Path) -> anyhow::Result<(i32, i32)> {
    let (width, height) = layout::desired_size(hwnd, state);
    let bgrx = render::render_offscreen(hwnd, state, width, height)
        .ok_or_else(|| anyhow::anyhow!("offscreen render failed at {width}x{height}"))?;
    let png = encode_png_rgb(width as u32, height as u32, &bgrx);
    let mut file = std::fs::File::create(path)?;
    file.write_all(&png)?;
    Ok((width, height))
}

/// Renders the settings page or a setup step at `width` x `height` pixels
/// and writes it to `path`.
pub fn render_page_png(
    view: &super::PageView,
    width: i32,
    height: i32,
    dpi: u32,
    path: &Path,
) -> anyhow::Result<()> {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let dc = CreateCompatibleDC(None);
        let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(dc, bmp);
        let rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let painted = super::paint_page(dc, &rect, dpi, view).is_some();
        let pixels =
            std::slice::from_raw_parts(bits as *const u8, (width * height * 4) as usize).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(dc);
        if !painted {
            return Err(anyhow::anyhow!("page render failed"));
        }
        let png = encode_png_rgb(width as u32, height as u32, &pixels);
        std::fs::File::create(path)?.write_all(&png)?;
    }
    Ok(())
}

/// Encodes top-down BGRx pixels as an 8-bit RGB PNG.
fn encode_png_rgb(width: u32, height: u32, bgrx: &[u8]) -> Vec<u8> {
    let row_len = width as usize * 3 + 1;
    let mut raw = Vec::with_capacity(row_len * height as usize);
    for row in bgrx.chunks_exact(width as usize * 4).take(height as usize) {
        raw.push(0); // filter: none
        for px in row.chunks_exact(4) {
            raw.extend_from_slice(&[px[2], px[1], px[0]]);
        }
    }

    let mut out = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit, truecolour, deflate, no filter set, no interlace
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// A zlib stream made only of stored (uncompressed) deflate blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 11);
    out.extend_from_slice(&[0x78, 0x01]);
    let mut chunks = data.chunks(65535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        let len = chunk.len() as u16;
        out.push(u8::from(last));
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::{adler32, crc32, encode_png_rgb, zlib_stored};

    #[test]
    fn checksums_match_known_values() {
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn stored_blocks_split_at_the_deflate_limit() {
        let data = vec![7u8; 70_000];
        let z = zlib_stored(&data);
        // Header, two block headers, payload, adler.
        assert_eq!(z.len(), 2 + 5 * 2 + data.len() + 4);
        assert_eq!(z[2], 0, "first block is not final");
        assert_eq!(z[2 + 5 + 65535], 1, "second block is final");
    }

    #[test]
    fn png_has_signature_and_swaps_bgr_to_rgb() {
        let png = encode_png_rgb(1, 1, &[10, 20, 30, 0]);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        // Raw scanline sits after the zlib header and stored-block header.
        let idat = png.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        assert_eq!(&png[idat + 2 + 5..idat + 2 + 5 + 4], &[0, 30, 20, 10]);
    }
}
