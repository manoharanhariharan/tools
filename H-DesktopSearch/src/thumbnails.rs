//! Explorer thumbnail previews for documents and media.
//!
//! The text and image decoders in [`crate::preview`] only cover plain files. PDFs, Office
//! documents, videos and audio files have no built-in decoder here, but Windows already knows how
//! to draw them: every registered thumbnail handler is available through the shell's
//! `IShellItemImageFactory`. Asking the shell for a thumbnail gives the same picture Explorer
//! shows for the file, and the file's own handler decides whether it can render one.
//!
//! Other platforms, and files without a handler, return `None`; the preview pane then shows the
//! typed card.

use std::path::Path;

/// Largest side requested from the shell, in pixels.
///
/// The preview pane is narrower than this, so the picture stays sharp on a scaled display while
/// a single preview never holds more than about two megabytes.
const THUMBNAIL_SIDE: i32 = 768;

/// Initializes COM on the calling thread for the lifetime of the guard.
///
/// The shell's thumbnail handlers are COM servers, so the preview worker has to join an
/// apartment before asking for one. Guarding it keeps the matching uninitialize on every exit.
pub struct ComGuard {
    #[cfg(windows)]
    owned: bool,
}

impl ComGuard {
    pub fn init() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
            };
            // SAFETY: a null reserved pointer is required; no object is created.
            let hr = unsafe {
                CoInitializeEx(
                    std::ptr::null(),
                    (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
                )
            };
            // S_OK and S_FALSE both leave the apartment initialized and both need CoUninitialize.
            Self { owned: hr >= 0 }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.owned {
            // SAFETY: every successful CoInitializeEx on this thread is balanced once.
            unsafe { windows_sys::Win32::System::Com::CoUninitialize() };
        }
    }
}

/// The shell's thumbnail for `path`, as straight RGBA.
///
/// Returns `None` when the file has no thumbnail handler, the handler refuses the file, or the
/// picture comes back empty.
#[cfg(windows)]
pub fn thumbnail(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::UI::Shell::{SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY};
    try_thumbnail(
        path,
        THUMBNAIL_SIDE,
        SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
    )
    .ok()
}

#[cfg(windows)]
fn try_thumbnail(path: &Path, side: i32, flags: i32) -> Result<(u32, u32, Vec<u8>), i32> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::UI::Shell::{SHCreateItemFromParsingName, SIIGBF};

    // The handler is a COM server: join an apartment for the call, and leave it after.
    let _com = ComGuard::init();

    /// A minimal `IShellItemImageFactory` (`bcc18b79-ba16-442f-80c4-8a59c30c463b`). Only
    /// `GetImage` and `Release` are called; the vtable order is fixed by the COM ABI.
    #[repr(C)]
    struct Factory {
        vtbl: *const FactoryVtbl,
    }
    #[repr(C)]
    struct FactoryVtbl {
        query_interface: unsafe extern "system" fn(
            *mut c_void,
            *const windows_sys::core::GUID,
            *mut *mut c_void,
        ) -> i32,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_image: unsafe extern "system" fn(*mut c_void, SIZE, SIIGBF, *mut *mut c_void) -> i32,
    }
    const IID_SHELL_ITEM_IMAGE_FACTORY: windows_sys::core::GUID =
        windows_sys::core::GUID::from_u128(0xbcc18b79_ba16_442f_80c4_8a59c30c463b);

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut raw: *mut c_void = std::ptr::null_mut();
    // SAFETY: `wide` is null-terminated and outlives the call, and `raw` receives one interface
    // reference that is released below.
    let hr = unsafe {
        SHCreateItemFromParsingName(
            wide.as_ptr(),
            std::ptr::null_mut(),
            &IID_SHELL_ITEM_IMAGE_FACTORY,
            &mut raw,
        )
    };
    if hr < 0 || raw.is_null() {
        return Err(hr);
    }
    // SAFETY: `raw` is the interface named by the IID above, so it starts with that vtable.
    let vtbl = unsafe { &*(*(raw as *const Factory)).vtbl };
    let mut bitmap: *mut c_void = std::ptr::null_mut();
    // Ask for the biggest thumbnail the handler has; the icon-only fallback is deliberately not
    // accepted, because an icon is not a preview of the document.
    // SAFETY: `raw` is a live interface and `bitmap` is writable.
    let got = unsafe { (vtbl.get_image)(raw, SIZE { cx: side, cy: side }, flags, &mut bitmap) };
    // SAFETY: the reference from SHCreateItemFromParsingName is released once.
    unsafe { (vtbl.release)(raw) };
    if got < 0 || bitmap.is_null() {
        return Err(got);
    }
    let pixels = bitmap_to_rgba(bitmap);
    // SAFETY: the shell handed this bitmap over; it is copied into `pixels` and freed once.
    unsafe { windows_sys::Win32::Graphics::Gdi::DeleteObject(bitmap) };
    pixels.ok_or(0)
}

#[cfg(not(windows))]
pub fn thumbnail(_path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    None
}

/// Reads a shell bitmap out as straight RGBA.
///
/// The shell usually hands over a 32-bit bottom-up or top-down bitmap with an alpha channel that
/// is premultiplied; some handlers return no alpha at all, which means the picture is opaque.
#[cfg(windows)]
fn bitmap_to_rgba(
    bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP,
) -> Option<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, GetDIBits, GetObjectW,
        HDC, ReleaseDC,
    };

    // SAFETY: `bitmap` is a live bitmap handle and `info` is writable.
    let mut info: BITMAP = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is sized for a BITMAP as GetObjectW requires.
    let read = unsafe {
        GetObjectW(
            bitmap,
            std::mem::size_of::<BITMAP>() as i32,
            (&mut info as *mut BITMAP).cast(),
        )
    };
    if read == 0 || info.bmWidth <= 0 || info.bmHeight <= 0 {
        return None;
    }
    let width = info.bmWidth as u32;
    let height = info.bmHeight as u32;
    let len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;

    // SAFETY: a null window asks for the screen DC, which is released below.
    let screen: HDC = unsafe { GetDC(std::ptr::null_mut()) };
    // SAFETY: `screen` is a valid device context for the duration of the call below.
    let mut header: BITMAPINFO = unsafe { std::mem::zeroed() };
    header.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    header.bmiHeader.biWidth = width as i32;
    // A negative height asks for a top-down DIB, the order egui textures use.
    header.bmiHeader.biHeight = -(height as i32);
    header.bmiHeader.biPlanes = 1;
    header.bmiHeader.biBitCount = 32;
    header.bmiHeader.biCompression = BI_RGB;
    let mut bgra = vec![0u8; len];
    // SAFETY: `bgra` holds width * height 32-bit pixels and `header` describes that layout.
    let lines = unsafe {
        GetDIBits(
            screen,
            bitmap,
            0,
            height,
            bgra.as_mut_ptr().cast(),
            &mut header,
            DIB_RGB_COLORS,
        )
    };
    // SAFETY: `screen` came from GetDC on this thread and is released once.
    unsafe { ReleaseDC(std::ptr::null_mut(), screen) };
    if lines == 0 {
        return None;
    }
    let rgba = straighten(&bgra);
    if rgba.iter().all(|&byte| byte == 0) {
        return None;
    }
    Some((width, height, rgba))
}

/// Converts a 32-bit BGRA bitmap to straight RGBA.
///
/// A bitmap with no alpha anywhere is opaque (the alpha byte of a 32-bit DIB is then padding).
/// Otherwise the shell's colours are premultiplied by alpha when every channel fits under it;
/// dividing them back out keeps translucent edges from showing as dark fringes in egui, which
/// blends straight alpha.
fn straighten(bgra: &[u8]) -> Vec<u8> {
    let mut rgba = vec![0u8; bgra.len()];
    let pixels = bgra.as_chunks::<4>().0;
    let opaque = pixels.iter().all(|p| p[3] == 0);
    let premultiplied = !opaque
        && pixels
            .iter()
            .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
    for (out, src) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
        out[0] = src[2];
        out[1] = src[1];
        out[2] = src[0];
        out[3] = if opaque { 255 } else { src[3] };
        if premultiplied && src[3] != 0 && src[3] != 255 {
            let alpha = u32::from(src[3]);
            for channel in &mut out[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_bitmaps_ignore_the_alpha_byte() {
        let bgra = [10, 20, 30, 0, 40, 50, 60, 0];
        assert_eq!(straighten(&bgra), vec![30, 20, 10, 255, 60, 50, 40, 255]);
    }

    #[test]
    fn premultiplied_edges_are_unmultiplied() {
        // Half-transparent red and a dim blue: premultiplied channels are 128, so straight is 255.
        let bgra = [0, 0, 128, 128, 128, 64, 0, 128];
        assert_eq!(straighten(&bgra), vec![255, 0, 0, 128, 0, 128, 255, 128]);
    }

    #[test]
    fn straight_bitmaps_keep_their_colours() {
        let bgra = [255, 0, 0, 128, 0, 0, 0, 255];
        assert_eq!(straighten(&bgra), vec![0, 0, 255, 128, 0, 0, 0, 255]);
    }

    #[cfg(windows)]
    #[test]
    fn the_shell_draws_a_thumbnail_for_an_image() {
        let dir = std::env::temp_dir().join(format!(
            "h-desktop-search-thumbnails-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("swatch.png");
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(96, 64, image::Rgba([220, 90, 30, 255]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&path, &png).unwrap();
        let result = thumbnail(&path);
        let _ = std::fs::remove_dir_all(&dir);
        let (width, height, rgba) = result.expect("the shell has an image thumbnail handler");
        assert!(width > 0 && height > 0);
        assert_eq!(rgba.len(), width as usize * height as usize * 4);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0 && p[0] > p[2]),
            "the orange swatch is visible in the thumbnail"
        );
    }
}
