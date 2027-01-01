//! Estrazione delle icone in formato PNG.

use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
    HBITMAP, ReleaseDC,
};
use windows::Win32::UI::Shell::{IShellItem, IShellItemImageFactory, SIIGBF_ICONONLY};
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HICON, GetClassLongPtrW, GetIconInfo, HICON, ICON_BIG, ICONINFO, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_GETICON,
};
use windows::core::Interface;

const SIZE_PX: i32 = 128;
/// Sotto questa misura il sistema ha restituito un segnaposto, non un'icona.
const MIN_PX: i32 = 16;

pub fn from_shell_item(item: &IShellItem) -> Option<Vec<u8>> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let bitmap = factory.GetImage(SIZE { cx: SIZE_PX, cy: SIZE_PX }, SIIGBF_ICONONLY).ok()?;
        let image = read_bitmap(bitmap);
        let _ = DeleteObject(bitmap.into());
        let mut image = image?;
        make_opaque_if_no_alpha(&mut image.pixels);
        unpremultiply(&mut image.pixels);
        encode(&image)
    }
}

/// Icona impostata dalla finestra stessa: meno definita, usata come ripiego.
pub fn from_window(hwnd: HWND) -> Option<Vec<u8>> {
    unsafe {
        let mut handle = 0usize;
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut handle),
        );
        if handle == 0 {
            handle = GetClassLongPtrW(hwnd, GCLP_HICON);
        }
        if handle == 0 {
            return None;
        }
        // L'icona appartiene alla finestra: si liberano solo le copie dei bitmap.
        let mut info = ICONINFO::default();
        GetIconInfo(HICON(handle as *mut _), &mut info).ok()?;
        let color = read_bitmap(info.hbmColor);
        let mask = read_bitmap(info.hbmMask);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let mut image = color?;
        if !has_alpha(&image.pixels) {
            // Icone vecchio stile: la trasparenza è nella maschera (bianco = trasparente).
            let mask = mask.filter(|m| m.pixels.len() == image.pixels.len());
            for (i, px) in image.pixels.chunks_exact_mut(4).enumerate() {
                px[3] = if mask.as_ref().is_some_and(|m| m.pixels[i * 4] != 0) { 0 } else { 255 };
            }
        }
        encode(&image)
    }
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGBA, dall'alto in basso.
    pub pixels: Vec<u8>,
}

unsafe fn read_bitmap(bitmap: HBITMAP) -> Option<Image> {
    unsafe {
        let mut info = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        if GetObjectW(bitmap.into(), size, Some((&raw mut info).cast())) == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight);
        if !(MIN_PX..=1024).contains(&width) || !(MIN_PX..=1024).contains(&height) {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        if lines != height {
            return None;
        }
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2); // BGRA → RGBA
        }
        Some(Image { width: width as u32, height: height as u32, pixels })
    }
}

fn has_alpha(pixels: &[u8]) -> bool {
    pixels.chunks_exact(4).any(|px| px[3] != 0)
}

fn make_opaque_if_no_alpha(pixels: &mut [u8]) {
    if !has_alpha(pixels) {
        pixels.chunks_exact_mut(4).for_each(|px| px[3] = 255);
    }
}

fn unpremultiply(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(px[3]);
        if alpha != 0 && alpha != 255 {
            for c in &mut px[..3] {
                *c = (u32::from(*c) * 255 / alpha).min(255) as u8;
            }
        }
    }
}

pub fn encode(image: &Image) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&image.pixels).ok()?;
    writer.finish().ok()?;
    Some(out)
}
