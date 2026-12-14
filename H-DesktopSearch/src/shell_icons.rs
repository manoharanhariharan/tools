//! The real Explorer shell icons, cached as textures for the result list.
//!
//! A search tool is judged by its rows, and users recognise files by the icon Explorer gives
//! them: a red PDF page, a blue Word page, a green spreadsheet. Drawing our own approximations
//! makes every row look alike, so on Windows this module asks the shell for the icon of an
//! extension (`SHGetFileInfoW` with `SHGFI_USEFILEATTRIBUTES`, so no file has to exist) and
//! uploads the pixels once per extension.
//!
//! Other platforms, and any failure, return `None`; callers then draw the vector fallback from
//! [`crate::icons`].

use std::collections::HashMap;

use eframe::egui::{self, TextureHandle};

/// Cache key of folders.
const DIRECTORY_KEY: &str = "<directory>";

/// Shell icons already uploaded, by extension (or [`DIRECTORY_KEY`]).
///
/// The cache is bounded by the number of distinct extensions a set of results shows (hundreds at
/// most), and every texture is released with the app, so nothing needs eviction.
#[derive(Default)]
pub struct ShellIcons {
    cache: HashMap<String, Option<TextureHandle>>,
}

impl ShellIcons {
    /// The shell icon for `name`, or `None` when it cannot be had.
    pub fn get(&mut self, ctx: &egui::Context, name: &str, is_dir: bool) -> Option<TextureHandle> {
        // At 100 % scaling a 16-pixel icon is drawn one-to-one and stays sharp; on a denser
        // screen the 32-pixel icon is what fills the same 16 points.
        let large = ctx.pixels_per_point() > 1.25;
        let base = icon_key(name, is_dir);
        let key = format!("{}{base}", if large { 'l' } else { 's' });
        if let Some(known) = self.cache.get(&key) {
            return known.clone();
        }
        let texture = shell_texture(ctx, &key, &base, large);
        self.cache.insert(key, texture.clone());
        texture
    }
}

/// The cache key of a name: its lower-case extension, or the folder key.
///
/// Explorer picks the icon from the extension alone, so `.PDF`, `.pdf` and `.Pdf` share one entry.
/// Dotfiles (`.gitignore`) have no extension and use the generic file icon.
fn icon_key(name: &str, is_dir: bool) -> String {
    if is_dir {
        return DIRECTORY_KEY.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => ext.to_lowercase(),
        _ => String::new(),
    }
}

fn shell_texture(ctx: &egui::Context, key: &str, base: &str, large: bool) -> Option<TextureHandle> {
    let (width, height, rgba) = platform_icon(base, large)?;
    let image = egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba);
    Some(ctx.load_texture(
        format!("shell-icon-{key}"),
        image,
        egui::TextureOptions::LINEAR,
    ))
}

/// The pixels of the shell icon for `key`, as straight RGBA.
#[cfg(windows)]
fn platform_icon(key: &str, large: bool) -> Option<(usize, usize, Vec<u8>)> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
    };
    use windows_sys::Win32::UI::Shell::{
        SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
        SHGetFileInfoW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    // The shell resolves icons from the name's extension, so a made-up name is enough and no file
    // has to exist.
    let probe = if key == DIRECTORY_KEY {
        "folder".to_owned()
    } else if key.is_empty() {
        "file".to_owned()
    } else {
        format!("icon.{key}")
    };
    let wide: Vec<u16> = probe.encode_utf16().chain(std::iter::once(0)).collect();
    let attributes = if key == DIRECTORY_KEY {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    // SAFETY: an all-zero SHFILEINFOW is a valid value for the shell to fill in.
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    // SAFETY: `wide` is null-terminated and outlives the call, and `info` is writable with the
    // size passed alongside it.
    let found = unsafe {
        SHGetFileInfoW(
            wide.as_ptr(),
            attributes,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON
                | if large {
                    SHGFI_LARGEICON
                } else {
                    SHGFI_SMALLICON
                }
                | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if found == 0 || info.hIcon.is_null() {
        return None;
    }
    let side = if large { 32 } else { 16 };
    let pixels = hicon_to_rgba(info.hIcon, side);
    // SAFETY: the handle came from SHGetFileInfoW, was copied into `pixels`, and is not used again.
    unsafe { DestroyIcon(info.hIcon) };
    pixels
}

#[cfg(not(windows))]
fn platform_icon(_key: &str, _large: bool) -> Option<(usize, usize, Vec<u8>)> {
    None
}

#[cfg(windows)]
fn hicon_to_rgba(
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
    side: usize,
) -> Option<(usize, usize, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::DeleteObject;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    // SAFETY: an all-zero ICONINFO is a valid value for GetIconInfo to fill in.
    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    // SAFETY: `icon` is a live handle and `info` is writable.
    if unsafe { GetIconInfo(icon, &mut info) } == 0 {
        return None;
    }
    let pixels = draw_icon(icon, &info, side);
    // SAFETY: GetIconInfo handed over these two bitmaps; they are not used again.
    unsafe {
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
    }
    pixels
}

/// Draws `icon` into a square 32-bit top-down bitmap of `side` pixels and reads it back as
/// straight RGBA.
///
/// The mask bitmap is only consulted when the colour bitmap carries no alpha (pre-Vista icons),
/// where the mask is what says which pixels are transparent.
#[cfg(windows)]
fn draw_icon(
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
    info: &windows_sys::Win32::UI::WindowsAndMessaging::ICONINFO,
    side: usize,
) -> Option<(usize, usize, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};

    // SAFETY: the desktop DC is a valid device context for the screen; it is released below.
    let screen = unsafe { GetDC(std::ptr::null_mut()) };
    // SAFETY: `screen` is a device context that lives until the end of this function.
    let memory = unsafe { CreateCompatibleDC(screen) };
    if memory.is_null() {
        // SAFETY: the DC came from GetDC and nothing else uses it.
        unsafe { ReleaseDC(std::ptr::null_mut(), screen) };
        return None;
    }
    // SAFETY: an all-zero BITMAPINFO is a valid value to fill in.
    let mut header: BITMAPINFO = unsafe { std::mem::zeroed() };
    header.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    header.bmiHeader.biWidth = side as i32;
    header.bmiHeader.biHeight = -(side as i32);
    header.bmiHeader.biPlanes = 1;
    header.bmiHeader.biBitCount = 32;
    header.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `header` describes a 32x32 32-bit DIB and `bits` receives the pixel pointer.
    let bitmap = unsafe {
        CreateDIBSection(
            memory,
            &header,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        )
    };
    if bitmap.is_null() || bits.is_null() {
        // SAFETY: both handles were created above and are not used again.
        unsafe {
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
        return None;
    }
    // SAFETY: `bitmap` is a bitmap and `memory` a DC, both live.
    let previous = unsafe { SelectObject(memory, bitmap) };
    // SAFETY: the DC, the icon and the size are all valid.
    let drawn = unsafe {
        DrawIconEx(
            memory,
            0,
            0,
            icon,
            side as i32,
            side as i32,
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        )
    };

    let mut rgba = vec![0u8; side * side * 4];
    // SAFETY: `bits` addresses side*side 32-bit pixels, as created by CreateDIBSection.
    let bgra = unsafe { std::slice::from_raw_parts(bits as *const u8, rgba.len()) };
    if drawn != 0 {
        for (pixel, src) in rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(bgra.as_chunks::<4>().0)
        {
            pixel[0] = src[2];
            pixel[1] = src[1];
            pixel[2] = src[0];
            pixel[3] = src[3];
        }
    }
    if drawn != 0 && rgba.iter().skip(3).step_by(4).all(|&a| a == 0) {
        mask_alpha(&header, memory, info, side, &mut rgba);
    }

    // SAFETY: the handles selected into and created for `memory` are released in reverse order.
    unsafe {
        SelectObject(memory, previous);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
    if drawn == 0 {
        None
    } else {
        Some((side, side, rgba))
    }
}

/// Fills the alpha channel from the icon's mask, for icons that have no alpha of their own.
#[cfg(windows)]
fn mask_alpha(
    header: &windows_sys::Win32::Graphics::Gdi::BITMAPINFO,
    memory: windows_sys::Win32::Graphics::Gdi::HDC,
    info: &windows_sys::Win32::UI::WindowsAndMessaging::ICONINFO,
    side: usize,
    rgba: &mut [u8],
) {
    use windows_sys::Win32::Graphics::Gdi::{DIB_RGB_COLORS, GetDIBits};

    if info.hbmMask.is_null() {
        rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        return;
    }
    let height = side as u32;
    let mut mask = vec![0u8; rgba.len()];
    // SAFETY: `header` asks for the same 32-bit layout, and `mask` holds one row per scan line.
    let lines = unsafe {
        GetDIBits(
            memory,
            info.hbmMask,
            0,
            height,
            mask.as_mut_ptr().cast(),
            header as *const _ as *mut _,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        return;
    }
    for (pixel, mask_pixel) in rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(mask.as_chunks::<4>().0)
    {
        // The mask is white where the icon is transparent.
        pixel[3] = if mask_pixel[0] == 0 { 255 } else { 0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_share_one_key() {
        assert_eq!(icon_key("report.pdf", false), "pdf");
        assert_eq!(icon_key("REPORT.PDF", false), "pdf");
        assert_eq!(icon_key("report.PdF", false), "pdf");
        assert_eq!(icon_key("archive.tar.gz", false), "gz");
        assert_eq!(icon_key("no-extension", false), "");
        assert_eq!(icon_key(".gitignore", false), "");
        assert_eq!(icon_key("folder", true), DIRECTORY_KEY);
    }

    #[cfg(windows)]
    #[test]
    fn the_shell_draws_an_icon_for_a_known_extension() {
        for large in [false, true] {
            let side = if large { 32 } else { 16 };
            let (width, height, rgba) =
                platform_icon("pdf", large).expect("the shell has a PDF icon");
            assert_eq!((width, height), (side, side));
            assert_eq!(rgba.len(), width * height * 4);
            assert!(
                rgba.as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 0 && (p[0] + p[1] + p[2]) > 0),
                "the icon has at least one visible pixel"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn an_unknown_extension_still_gets_the_generic_icon() {
        assert!(platform_icon("hds-no-such-extension", false).is_some());
    }
}
