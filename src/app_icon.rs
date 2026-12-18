//! The icon of an executable, as a PNG picture for the UI.

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW,
    HBITMAP, ReleaseDC,
};
use windows_sys::Win32::UI::Shell::SHDefExtractIconW;
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

/// Pixels of a bitmap as 32-bit BGRA rows from top to bottom.
unsafe fn pixels(bitmap: HBITMAP) -> Option<(usize, usize, Vec<u8>)> {
    unsafe {
        let mut info: BITMAP = std::mem::zeroed();
        if GetObjectW(bitmap, size_of::<BITMAP>() as i32, (&mut info as *mut BITMAP).cast()) == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        if width <= 0 || height <= 0 || width > 512 || height > 512 {
            return None;
        }
        let mut header: BITMAPINFO = std::mem::zeroed();
        header.bmiHeader.biSize = size_of_val(&header.bmiHeader) as u32;
        header.bmiHeader.biWidth = width;
        header.bmiHeader.biHeight = -height;
        header.bmiHeader.biPlanes = 1;
        header.bmiHeader.biBitCount = 32;
        header.bmiHeader.biCompression = BI_RGB;
        let mut data = vec![0u8; (width * height * 4) as usize];
        let screen = GetDC(std::ptr::null_mut());
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            data.as_mut_ptr().cast(),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(std::ptr::null_mut(), screen);
        (rows != 0).then_some((width as usize, height as usize, data))
    }
}

/// RGBA pixels of an icon, transparency included.
unsafe fn icon_pixels(icon: HICON) -> Option<(usize, usize, Vec<u8>)> {
    unsafe {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(icon, &mut info) == 0 {
            return None;
        }
        let color = if info.hbmColor.is_null() {
            None
        } else {
            pixels(info.hbmColor)
        };
        let mask = pixels(info.hbmMask);
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        DeleteObject(info.hbmMask);
        let (width, height, mut data) = color?;
        // Old icons have no opacity of their own, only a mask.
        if data.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0) {
            let (_, _, mask) = mask.filter(|(w, h, _)| *w == width && *h == height)?;
            for (pixel, bit) in data.as_chunks_mut::<4>().0.iter_mut().zip(mask.as_chunks::<4>().0) {
                pixel[3] = if bit[0] == 0 { 255 } else { 0 };
            }
        }
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Some((width, height, data))
    }
}

/// The main icon of an executable, about `size` pixels wide, as PNG.
pub fn png(path: &str, size: u32) -> Option<Vec<u8>> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut icon: HICON = std::ptr::null_mut();
    let result = unsafe {
        SHDefExtractIconW(wide.as_ptr(), 0, 0, &mut icon, std::ptr::null_mut(), size & 0xFFFF)
    };
    if result < 0 || icon.is_null() {
        return None;
    }
    let picture = unsafe { icon_pixels(icon) };
    unsafe { DestroyIcon(icon) };
    let (width, height, data) = picture?;
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().ok()?.write_image_data(&data).ok()?;
    }
    Some(encoded)
}

#[cfg(test)]
mod tests {
    #[test]
    fn notepad_has_an_icon() {
        let picture = super::png(r"C:\Windows\System32\notepad.exe", 48).unwrap();
        assert_eq!(&picture[1..4], b"PNG");
    }
}