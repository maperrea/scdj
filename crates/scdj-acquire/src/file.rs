//! Downloading a file to disk safely: portable names, no overwrites, no half-written files.

use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tracing::debug;

use crate::provider::{Error, FetchedAudio, Progress, Result};

/// Audio file format, from the file name or the content type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFileFormat {
    Wav,
    Aiff,
    Flac,
    Mp3,
    /// `.m4a`: AAC (lossy) or ALAC (lossless); the container doesn't say which.
    M4a,
    Ogg,
    Other,
}

impl AudioFileFormat {
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_ascii_lowercase().as_str() {
            "wav" | "wave" => Self::Wav,
            "aif" | "aiff" | "aifc" => Self::Aiff,
            "flac" => Self::Flac,
            "mp3" => Self::Mp3,
            "m4a" | "mp4" | "aac" | "alac" => Self::M4a,
            "ogg" | "oga" | "opus" => Self::Ogg,
            _ => Self::Other,
        }
    }

    pub fn from_content_type(content_type: &str) -> Self {
        match content_type.split(';').next().unwrap_or_default().trim() {
            "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => Self::Wav,
            "audio/aiff" | "audio/x-aiff" => Self::Aiff,
            "audio/flac" | "audio/x-flac" => Self::Flac,
            "audio/mpeg" | "audio/mp3" => Self::Mp3,
            "audio/mp4" | "audio/x-m4a" | "audio/aac" => Self::M4a,
            "audio/ogg" | "audio/opus" => Self::Ogg,
            _ => Self::Other,
        }
    }

    /// `Some(true)` for lossless formats, `Some(false)` for lossy ones, `None` if the
    /// format alone doesn't tell (M4A, unknown).
    pub fn is_lossless(self) -> Option<bool> {
        match self {
            Self::Wav | Self::Aiff | Self::Flac => Some(true),
            Self::Mp3 | Self::Ogg => Some(false),
            Self::M4a | Self::Other => None,
        }
    }

    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::Wav => Some("wav"),
            Self::Aiff => Some("aiff"),
            Self::Flac => Some("flac"),
            Self::Mp3 => Some("mp3"),
            Self::M4a => Some("m4a"),
            Self::Ogg => Some("ogg"),
            Self::Other => None,
        }
    }
}

/// Downloads `url` into `dest_dir`.
///
/// The name comes from the server's `Content-Disposition`, else `fallback_stem` plus an
/// extension from the content type. Data goes to a hidden `.part` file first and is
/// renamed when complete; an existing file gets a ` (2)`, ` (3)`… suffix instead of being
/// overwritten.
pub async fn download_to_dir(
    http: &reqwest::Client,
    url: &str,
    dest_dir: &Path,
    fallback_stem: &str,
    progress: Progress<'_>,
) -> Result<FetchedAudio> {
    let mut response = http.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(Error::Status(status.as_u16()));
    }
    let headers = response.headers();
    let original_name = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(filename_from_content_disposition);
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let total = response.content_length();

    let (name, format) = choose_name(original_name.as_deref(), &content_type, fallback_stem);
    tokio::fs::create_dir_all(dest_dir).await?;
    let part = dest_dir.join(format!(".{name}.part"));
    debug!(path = %part.display(), "downloading");
    // Removes the part file if this ends early: on an error, or when the caller drops
    // the download (a cancelled job).
    let part_guard = PartFile(Some(part.clone()));

    let result: Result<(u64, String)> = async {
        let mut file = tokio::fs::File::create(&part).await?;
        let mut hasher = blake3::Hasher::new();
        let mut written = 0u64;
        while let Some(chunk) = response.chunk().await? {
            file.write_all(&chunk).await?;
            hasher.update(&chunk);
            written += chunk.len() as u64;
            progress(written, total);
        }
        file.flush().await?;
        file.sync_all().await?;
        if let Some(total) = total
            && written != total
        {
            return Err(Error::Unavailable(format!(
                "download ended early ({written} of {total} bytes)"
            )));
        }
        Ok((written, hasher.finalize().to_hex().to_string()))
    }
    .await;

    let (size, content_hash) = result?;
    let path = unique_path(dest_dir, &name);
    tokio::fs::rename(&part, &path).await?;
    part_guard.keep();
    Ok(FetchedAudio {
        path,
        size,
        content_hash,
        format,
        original_name,
    })
}

/// A part file that is deleted when dropped, unless kept.
struct PartFile(Option<PathBuf>);

impl PartFile {
    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A safe file name and its format.
fn choose_name(
    original: Option<&str>,
    content_type: &str,
    fallback_stem: &str,
) -> (String, AudioFileFormat) {
    if let Some(original) = original {
        let name = sanitize_filename(original);
        if let Some((_, ext)) = name.rsplit_once('.') {
            let format = AudioFileFormat::from_extension(ext);
            if format != AudioFileFormat::Other {
                return (name, format);
            }
        }
    }
    let format = AudioFileFormat::from_content_type(content_type);
    let stem = sanitize_filename(fallback_stem);
    let name = match format.extension() {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem,
    };
    (name, format)
}

/// The file name from a `Content-Disposition` header: `filename*=UTF-8''…` (RFC 5987)
/// takes precedence over `filename="…"`. Any directory part is dropped.
pub fn filename_from_content_disposition(header: &str) -> Option<String> {
    let mut plain = None;
    let mut extended = None;
    for part in header.split(';').map(str::trim) {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                // charset'language'percent-encoded-value
                let encoded = value.trim().splitn(3, '\'').nth(2)?;
                extended = Some(percent_decode_str(encoded).decode_utf8_lossy().into_owned());
            }
            "filename" => {
                let value = value.trim();
                let unquoted = value
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .unwrap_or(value);
                plain = Some(unquoted.replace("\\\"", "\""));
            }
            _ => {}
        }
    }
    let name = extended.or(plain)?;
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    (!base.is_empty()).then(|| base.to_string())
}

/// A file name that works on every target (Linux, Windows, FAT32 USB sticks):
/// no reserved characters or names, no trailing dots or spaces, at most 200 bytes.
pub fn sanitize_filename(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    out = out.trim().trim_end_matches(['.', ' ']).to_string();
    if out.is_empty() {
        out = "track".to_string();
    }
    // Windows reserved device names (also with an extension: "CON.wav").
    let stem = out
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        out.insert(0, '_');
    }
    truncate_keeping_extension(&out, 200)
}

fn truncate_keeping_extension(name: &str, max_bytes: usize) -> String {
    if name.len() <= max_bytes {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 5 => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let mut end = max_bytes.saturating_sub(ext.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", stem[..end].trim_end())
}

/// `dir/name`, or `dir/stem (2).ext`, `(3)`… if that exists already.
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) => (stem, format!(".{ext}")),
        None => (name, String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some suffix is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_disposition() {
        assert_eq!(
            filename_from_content_disposition(
                r#"attachment; filename="Artist - Track (Original Mix).wav""#
            )
            .as_deref(),
            Some("Artist - Track (Original Mix).wav")
        );
        assert_eq!(
            filename_from_content_disposition(
                r#"attachment; filename="fallback.wav"; filename*=UTF-8''Caf%C3%A9%20Dub.aiff"#
            )
            .as_deref(),
            Some("Café Dub.aiff")
        );
        assert_eq!(
            filename_from_content_disposition("attachment; filename=../../etc/passwd").as_deref(),
            Some("passwd")
        );
        assert_eq!(filename_from_content_disposition("inline"), None);
    }

    #[test]
    fn sanitizes_names_for_every_platform() {
        assert_eq!(sanitize_filename("AC/DC: Live?.wav"), "AC_DC_ Live_.wav");
        assert_eq!(sanitize_filename("  name. . "), "name");
        assert_eq!(sanitize_filename("CON.wav"), "_CON.wav");
        assert_eq!(sanitize_filename("com1"), "_com1");
        assert_eq!(sanitize_filename("Compilation.wav"), "Compilation.wav");
        assert_eq!(sanitize_filename(""), "track");
        let long = format!("{}.flac", "é".repeat(150));
        let cut = sanitize_filename(&long);
        assert!(cut.len() <= 200 && cut.ends_with(".flac"), "{cut}");
    }

    #[test]
    fn detects_formats() {
        assert_eq!(
            AudioFileFormat::from_extension("AIF"),
            AudioFileFormat::Aiff
        );
        assert_eq!(
            AudioFileFormat::from_content_type("audio/x-wav; charset=binary"),
            AudioFileFormat::Wav
        );
        assert_eq!(AudioFileFormat::Flac.is_lossless(), Some(true));
        assert_eq!(AudioFileFormat::Mp3.is_lossless(), Some(false));
        assert_eq!(AudioFileFormat::M4a.is_lossless(), None);
    }

    #[test]
    fn names_fall_back_to_content_type() {
        assert_eq!(
            choose_name(None, "audio/flac", "Artist - Title"),
            ("Artist - Title.flac".to_string(), AudioFileFormat::Flac)
        );
        // An original name without a known audio extension uses the fallback too.
        assert_eq!(
            choose_name(Some("download"), "audio/mpeg", "A - B"),
            ("A - B.mp3".to_string(), AudioFileFormat::Mp3)
        );
    }

    #[test]
    fn never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        std::fs::write(dir.path().join("a (2).wav"), b"x").unwrap();
        assert_eq!(
            unique_path(dir.path(), "a.wav"),
            dir.path().join("a (3).wav")
        );
        assert_eq!(unique_path(dir.path(), "b.wav"), dir.path().join("b.wav"));
    }
}
