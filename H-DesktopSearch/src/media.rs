//! Audio tags and cover art for the preview pane.
//!
//! Audio files have no picture to show unless they carry cover art in their tags. `lofty` reads
//! the common tag formats (ID3v2, Vorbis comments, MP4 atoms, …) and the stream properties, so a
//! selected song shows its title, artist, album, duration and cover instead of a generic card.

use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use lofty::prelude::*;
use lofty::probe::Probe;

/// Largest side of the cover picture shown in the pane.
const COVER_SIDE: u32 = 768;
/// Largest cover file decoded, and the memory its decoder may use.
const COVER_MAX_BYTES: u64 = 32 * 1024 * 1024;
const COVER_MAX_ALLOC: u64 = 128 * 1024 * 1024;

/// What the preview pane shows for an audio file.
pub struct AudioPreview {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Format, duration, rate, channels and bitrate, joined for one line.
    pub details: String,
    /// Cover art (or a rendered waveform when there is no cover), as straight RGBA.
    pub cover: Option<(usize, usize, Vec<u8>)>,
}

/// Reads the tags and stream properties of an audio file.
///
/// Returns `None` when the file is not a recognised audio stream; the caller falls back to the
/// shell thumbnail or the typed card.
pub fn read_audio(path: &Path, ext: &str) -> Option<AudioPreview> {
    let tagged = Probe::open(path)
        .ok()?
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    let properties = tagged.properties();
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());

    let text = |value: Option<std::borrow::Cow<'_, str>>| {
        value
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
    };
    let title = text(tag.and_then(|tag| tag.title()));
    let artist = text(tag.and_then(|tag| tag.artist()));
    let album = text(tag.and_then(|tag| tag.album()));

    let mut details = vec![if ext.is_empty() {
        "Audio".to_string()
    } else {
        ext.to_ascii_uppercase()
    }];
    let duration = properties.duration();
    if !duration.is_zero() {
        details.push(format_duration(duration));
    }
    if let Some(rate) = properties.sample_rate() {
        details.push(format!("{:.1} kHz", f64::from(rate) / 1000.0));
    }
    if let Some(channels) = properties.channels() {
        details.push(match channels {
            1 => "Mono".to_string(),
            2 => "Stereo".to_string(),
            other => format!("{other} channels"),
        });
    }
    if let Some(bitrate) = properties.audio_bitrate() {
        details.push(format!("{bitrate} kbps"));
    }

    let cover = tag
        .and_then(|tag| tag.pictures().first())
        .and_then(|picture| decode_cover(picture.data()))
        .or_else(|| audio_waveform(path));

    Some(AudioPreview {
        title,
        artist,
        album,
        details: details.join("  ·  "),
        cover,
    })
}

/// `m:ss`, or `h:mm:ss` once an hour is reached.
fn format_duration(duration: Duration) -> String {
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// Runs `program` without flashing a console window on Windows.
fn hidden_command(program: &str) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

#[cfg(windows)]
fn mci_send(command: &str) -> u32 {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn mciSendStringW(
            command: *const u16,
            return_string: *mut u16,
            return_length: u32,
            callback: *mut core::ffi::c_void,
        ) -> u32;
    }
    let wide: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    // SAFETY: the command is null-terminated and the return buffer is unused.
    unsafe { mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) }
}

#[cfg(windows)]
static AUDIO_ALIAS: std::sync::OnceLock<std::sync::Mutex<Option<String>>> =
    std::sync::OnceLock::new();

/// Starts playing an audio file through Windows' built-in MCI media control.
///
/// Returns an error when the system cannot decode the file; the UI reports it in the status bar.
#[cfg(windows)]
pub fn play_audio(path: &Path) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);
    stop_audio();
    let alias = format!("hdsaudio{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let path_text = path.to_string_lossy();
    if mci_send(&format!(
        "open \"{path_text}\" type mpegvideo alias {alias}"
    )) != 0
        && mci_send(&format!("open \"{path_text}\" alias {alias}")) != 0
    {
        return Err("this audio file cannot be played by Windows Media".into());
    }
    if mci_send(&format!("play {alias}")) != 0 {
        mci_send(&format!("close {alias}"));
        return Err("Windows could not start audio playback".into());
    }
    *AUDIO_ALIAS
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(alias);
    Ok(())
}

#[cfg(not(windows))]
pub fn play_audio(_path: &Path) -> Result<(), String> {
    Err("inline audio playback is only available on Windows".into())
}

/// Stops any audio started by [`play_audio`].
pub fn stop_audio() {
    #[cfg(windows)]
    {
        let slot = AUDIO_ALIAS.get_or_init(|| std::sync::Mutex::new(None));
        let mut guard = slot.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(alias) = guard.take() {
            mci_send(&format!("close {alias}"));
        }
    }
}

/// Decodes a video's first frame with ffmpeg when it is installed, returning straight RGBA.
pub fn video_frame(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    for seek in ["1", "0"] {
        let Ok(output) = hidden_command("ffmpeg")
            .args(["-v", "error", "-ss", seek, "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-f", "image2pipe", "-vcodec", "png", "-"])
            .output()
        else {
            return None;
        };
        if output.status.success()
            && !output.stdout.is_empty()
            && let Some(frame) = decode_image_bytes(&output.stdout, 1200)
        {
            return Some(frame);
        }
    }
    None
}

/// Renders an audio waveform with ffmpeg when it is installed, as a transparent RGBA image.
pub fn audio_waveform(path: &Path) -> Option<(usize, usize, Vec<u8>)> {
    let Ok(output) = hidden_command("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-ac", "1", "-ar", "4000", "-f", "s16le", "-"])
        .output()
    else {
        return None;
    };
    if !output.status.success() || output.stdout.len() < 4 {
        return None;
    }
    let samples: Vec<i16> = output
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    if samples.is_empty() {
        return None;
    }
    const WIDTH: usize = 900;
    const HEIGHT: usize = 180;
    let mut rgba = vec![0u8; WIDTH * HEIGHT * 4];
    let mid = HEIGHT / 2;
    // Draw one bar per image column; taller columns reach further from the centre line.
    for x in 0..WIDTH {
        let start = x * samples.len() / WIDTH;
        let end = ((x + 1) * samples.len() / WIDTH)
            .max(start + 1)
            .min(samples.len());
        let peak = samples[start..end]
            .iter()
            .map(|s| i32::from(*s).unsigned_abs())
            .max()
            .unwrap_or(0) as usize;
        let half = (peak * (mid - 4) / 32768).max(1);
        for y in mid.saturating_sub(half)..=(mid + half).min(HEIGHT - 1) {
            let i = (y * WIDTH + x) * 4;
            let shade = 150 + (y.abs_diff(mid) * 90 / (mid + 1)) as u8;
            rgba[i..i + 4].copy_from_slice(&[0x2D, 0x9C, 0xDB, shade]);
        }
    }
    Some((WIDTH, HEIGHT, rgba))
}

/// Decodes an image from bytes to straight RGBA within the preview limits.
fn decode_image_bytes(bytes: &[u8], max_side: u32) -> Option<(usize, usize, Vec<u8>)> {
    let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(COVER_MAX_ALLOC);
        reader.limits(limits);
        let mut image = reader.decode().ok()?;
        if image.width().max(image.height()) > max_side {
            image = image.thumbnail(max_side, max_side);
        }
        Some(image.into_rgba8())
    }))
    .ok()??;
    let (width, height) = decoded.dimensions();
    Some((width as usize, height as usize, decoded.into_raw()))
}

/// Decodes embedded cover art within the image budgets, scaled down to [`COVER_SIDE`].
fn decode_cover(bytes: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    if bytes.is_empty() || bytes.len() as u64 > COVER_MAX_BYTES {
        return None;
    }
    decode_image_bytes(bytes, COVER_SIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_track_times() {
        assert_eq!(format_duration(Duration::from_secs(0)), "0:00");
        assert_eq!(format_duration(Duration::from_secs(7)), "0:07");
        assert_eq!(format_duration(Duration::from_secs(194)), "3:14");
        assert_eq!(format_duration(Duration::from_secs(3725)), "1:02:05");
    }

    #[test]
    fn non_audio_files_are_declined() {
        let dir = std::env::temp_dir().join(format!(
            "h-desktop-search-audio-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("not-a-song.mp3");
        std::fs::write(&path, b"definitely not an audio stream").unwrap();
        assert!(read_audio(&path, "mp3").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
