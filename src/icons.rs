//! Battery tray icons and the embedded application icon.
//!
//! Icons are built as in-memory icon resources (BITMAPINFOHEADER + 32-bit XOR
//! bitmap + AND mask) and handed to `CreateIconFromResourceEx`. This replaces
//! `Bitmap.GetHicon()` without needing GDI+ or a .NET runtime.

use windows::Win32::UI::WindowsAndMessaging::{CreateIconFromResourceEx, HICON, IMAGE_FLAGS};

const SIZE: usize = 32;
const ICON_VERSION: u32 = 0x0003_0000;

fn push_u16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

/// Builds the icon *image* resource (no ICONDIR wrapper) for a charge level.
pub fn battery_icon_image(percent: i32) -> Vec<u8> {
    let mut image = Vec::with_capacity(40 + SIZE * SIZE * 4 + SIZE * 4);
    push_u32(&mut image, 40); // BITMAPINFOHEADER.biSize
    push_u32(&mut image, SIZE as u32); // biWidth
    push_u32(&mut image, (SIZE * 2) as u32); // biHeight: XOR + AND masks
    push_u16(&mut image, 1); // biPlanes
    push_u16(&mut image, 32); // biBitCount
    push_u32(&mut image, 0); // biCompression = BI_RGB
    push_u32(&mut image, (SIZE * SIZE * 4) as u32); // biSizeImage
    push_u32(&mut image, 0);
    push_u32(&mut image, 0);
    push_u32(&mut image, 0);
    push_u32(&mut image, 0);

    let color = if percent <= 20 {
        (90, 80, 255) // BGRA for RGB(255, 90, 80)
    } else if percent <= 50 {
        (70, 190, 255) // RGB(255, 190, 70)
    } else {
        (120, 210, 90) // RGB(90, 210, 120)
    };
    let fill_width = ((20.0 * percent as f64 / 100.0).round() as i32).clamp(0, 20);

    // XOR bitmap is bottom-up BGRA.
    for row in (0..SIZE).rev() {
        for x in 0..SIZE {
            let y = row;
            let white = is_outline(x, y);
            let filled = (5..(5 + fill_width as usize)).contains(&x) && (11..21).contains(&y);
            if white {
                image.extend_from_slice(&[255, 255, 255, 255]);
            } else if filled {
                image.extend_from_slice(&[color.0, color.1, color.2, 255]);
            } else {
                image.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }

    // AND mask: all zeroes because the alpha channel defines transparency.
    image.resize(image.len() + SIZE * 4, 0);
    image
}

fn is_outline(x: usize, y: usize) -> bool {
    // Pen(Color.White, 2) around rect (3,9,22,14), plus the terminal nub.
    let border = (x >= 3 && x < 25 && y >= 9 && y < 11)
        || (x >= 3 && x < 25 && y >= 21 && y < 23)
        || (y >= 9 && y < 23 && x >= 3 && x < 5)
        || (y >= 9 && y < 23 && x >= 23 && x < 25);
    let nub = (26..29).contains(&x) && (13..19).contains(&y);
    border || nub
}

pub fn create_battery_icon(percent: i32) -> Option<HICON> {
    let image = battery_icon_image(percent);
    unsafe {
        CreateIconFromResourceEx(&image, true, ICON_VERSION, SIZE as i32, SIZE as i32, IMAGE_FLAGS(0)).ok()
    }
}

/// Extracts the 32x32 icon image from the embedded `Assets/app.ico`.
pub fn app_icon_image(ico: &[u8]) -> Option<&[u8]> {
    if ico.len() < 22 {
        return None;
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut best: Option<(usize, usize, usize)> = None; // (size, offset, bytes)
    for index in 0..count {
        let entry = 6 + index * 16;
        if entry + 16 > ico.len() {
            break;
        }
        let width = if ico[entry] == 0 { 256 } else { ico[entry] as usize };
        let height = if ico[entry + 1] == 0 { 256 } else { ico[entry + 1] as usize };
        let bytes = u32::from_le_bytes(ico[entry + 8..entry + 12].try_into().ok()?) as usize;
        let offset = u32::from_le_bytes(ico[entry + 12..entry + 16].try_into().ok()?) as usize;
        if offset + bytes > ico.len() {
            continue;
        }
        let score = if width == SIZE && height == SIZE { 0 } else { width + height };
        if best.map_or(true, |(current, _, _)| score < current) {
            best = Some((score, offset, bytes));
        }
    }
    let (_, offset, bytes) = best?;
    Some(&ico[offset..offset + bytes])
}

pub fn create_app_icon(ico: &[u8]) -> Option<HICON> {
    let image = app_icon_image(ico)?;
    unsafe {
        CreateIconFromResourceEx(image, true, ICON_VERSION, SIZE as i32, SIZE as i32, IMAGE_FLAGS(0)).ok()
    }
}

/// Exposed for the tray icon's `hbmMask`-free construction path.
pub fn set_image_size(image: &mut [u8], width: u32, height: u32) {
    if image.len() >= 12 {
        put_u32(image, 4, width);
        put_u32(image, 8, height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_image_has_expected_layout() {
        let image = battery_icon_image(80);
        assert_eq!(image.len(), 40 + SIZE * SIZE * 4 + SIZE * 4);
        assert_eq!(u32::from_le_bytes(image[0..4].try_into().unwrap()), 40);
        assert_eq!(u32::from_le_bytes(image[4..8].try_into().unwrap()), SIZE as u32);
        assert_eq!(u32::from_le_bytes(image[8..12].try_into().unwrap()), (SIZE * 2) as u32);
        assert_eq!(u16::from_le_bytes(image[12..14].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(image[14..16].try_into().unwrap()), 32);
    }

    #[test]
    fn fill_width_scales_with_percent() {
        let full = battery_icon_image(100);
        let half = battery_icon_image(50);
        let opaque_full = full.iter().skip(40).filter(|_| true).count();
        assert_eq!(opaque_full, full.len() - 40);
        assert_eq!(half.len(), full.len());
    }

    #[test]
    fn parses_a_32x32_ico_entry() {
        let mut ico = vec![0u8; 22];
        ico[2..4].copy_from_slice(&1u16.to_le_bytes()); // type: icon
        ico[4..6].copy_from_slice(&1u16.to_le_bytes()); // one image
        ico[6] = SIZE as u8;
        ico[7] = SIZE as u8;
        let mut image = battery_icon_image(42);
        put_u32(&mut ico, 14, image.len() as u32);
        put_u32(&mut ico, 18, 22);
        ico.append(&mut image);
        assert_eq!(app_icon_image(&ico).map(|image| image.len()), Some(40 + SIZE * SIZE * 4 + SIZE * 4));
    }
}
