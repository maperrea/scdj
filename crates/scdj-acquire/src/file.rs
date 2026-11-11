//! Downloading a file to disk safely: portable names, no overwrites, no half-written files.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use percent_encoding::percent_decode_str;
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_TYPE, RETRY_AFTER};
use serde::Serialize;
use tokio::io::AsyncWriteExt;
use tracing::{debug, warn};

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
    /// `.aac`: raw ADTS AAC (lossy).
    Aac,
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
            "m4a" | "mp4" | "alac" => Self::M4a,
            "aac" => Self::Aac,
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
            "audio/mp4" | "audio/x-m4a" => Self::M4a,
            "audio/aac" | "audio/aacp" => Self::Aac,
            "audio/ogg" | "audio/opus" => Self::Ogg,
            _ => Self::Other,
        }
    }

    /// `Some(true)` for lossless formats, `Some(false)` for lossy ones, `None` if the
    /// format alone doesn't tell (M4A, unknown).
    pub fn is_lossless(self) -> Option<bool> {
        match self {
            Self::Wav | Self::Aiff | Self::Flac => Some(true),
            Self::Mp3 | Self::Aac | Self::Ogg => Some(false),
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
            Self::Aac => Some("aac"),
            Self::Ogg => Some("ogg"),
            Self::Other => None,
        }
    }
}

/// Downloads `url` into `dest_dir`.
///
/// The name comes from the server's `Content-Disposition`, else `fallback_stem` plus an
/// extension from the content type. Data goes to a hidden, job-unique `.part` file first
/// and is moved into place when complete; an existing file gets a ` (2)`, ` (3)`… suffix
/// instead of being overwritten.
///
/// `provider` and the quality fields of the result are filled in from the format only;
/// callers that know more override them.
pub async fn download_to_dir(
    http: &reqwest::Client,
    url: &str,
    dest_dir: &Path,
    fallback_stem: &str,
    progress: Progress<'_>,
) -> Result<FetchedAudio> {
    download_named(http, url, dest_dir, progress, |original, content_type| {
        choose_name(original, content_type, fallback_stem)
    })
    .await
}

/// Like [`download_to_dir`], but `choose` picks the (unsanitized-safe) file name and
/// format from the server's offered name and content type.
pub async fn download_named(
    http: &reqwest::Client,
    url: &str,
    dest_dir: &Path,
    progress: Progress<'_>,
    choose: impl FnOnce(Option<&str>, &str) -> (String, AudioFileFormat),
) -> Result<FetchedAudio> {
    let mut response = get_with_retries(http, url).await?;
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

    let (name, format) = choose(original_name.as_deref(), &content_type);
    tokio::fs::create_dir_all(dest_dir).await?;
    let part = part_path(dest_dir, &name);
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
    let path = place_part(&part, dest_dir, &name)?;
    part_guard.keep();
    Ok(FetchedAudio {
        path,
        size,
        content_hash,
        format,
        original_name,
        provider: "",
        lossless: format.is_lossless(),
        bitrate_kbps: None,
        codec: None,
    })
}

/// Retries of a request that SoundCloud's servers rejected (429/5xx) before giving up.
const MAX_RETRIES: u32 = 3;
/// A `Retry-After` longer than this isn't waited for here: the error goes to the caller,
/// whose download queue pauses for as long as needed.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(30);

/// One GET, retried with a growing delay (or the server's `Retry-After`) on 429 and 5xx.
async fn get_with_retries(http: &reqwest::Client, url: &str) -> Result<reqwest::Response> {
    let mut attempt = 0;
    loop {
        let response = http.get(url).send().await?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let transient = status.as_u16() == 429 || status.is_server_error();
        // The server's wish is a lower bound: `Retry-After: 0` still backs off.
        let backoff = Duration::from_millis(500) * 2u32.pow(attempt);
        let delay = retry_after(&response).map_or(backoff, |after| after.max(backoff));
        if !transient || attempt >= MAX_RETRIES || delay > MAX_RETRY_AFTER {
            return Err(if status.as_u16() == 429 {
                Error::RateLimited(retry_after(&response))
            } else {
                Error::Status(status.as_u16())
            });
        }
        attempt += 1;
        warn!(
            status = status.as_u16(),
            attempt, "download request rejected, retrying"
        );
        tokio::time::sleep(delay).await;
    }
}

/// The delay in a `Retry-After: <seconds>` header.
pub(crate) fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    let seconds = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    seconds.trim().parse().ok().map(Duration::from_secs)
}

/// Writes `data` to a new file in `dest_dir` (via a hidden, job-unique `.part` file; an
/// existing file gets a ` (2)` suffix instead of being overwritten). Returns the final
/// path. Blocking: call it from `spawn_blocking`.
pub fn save_bytes(dest_dir: &Path, name: &str, data: &[u8]) -> Result<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(dest_dir)?;
    let part = part_path(dest_dir, name);
    let part_guard = PartFile(Some(part.clone()));
    let mut file = std::fs::File::create(&part)?;
    file.write_all(data)?;
    file.flush()?;
    file.sync_all()?;
    drop(file);
    let path = place_part(&part, dest_dir, name)?;
    part_guard.keep();
    Ok(path)
}

/// A hidden part file name no other job in this process or another one uses.
fn part_path(dir: &Path, name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".{name}.{}-{n}.part", std::process::id()))
}

/// `dir/name`, then `dir/stem (2).ext`, `(3)`… without end.
fn candidate_paths<'a>(dir: &'a Path, name: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) => (stem, format!(".{ext}")),
        None => (name, String::new()),
    };
    std::iter::once(dir.join(name))
        .chain((2..).map(move |n| dir.join(format!("{stem} ({n}){ext}"))))
}

/// Moves a finished part file to `dir/name`, or `dir/stem (2).ext`, `(3)`… if taken. The
/// name is claimed atomically (a hard link fails if the target exists; without hard link
/// support an exclusive placeholder is created first), so concurrent saves of the same
/// name never overwrite each other.
fn place_part(part: &Path, dir: &Path, name: &str) -> Result<PathBuf> {
    for candidate in candidate_paths(dir, name) {
        match std::fs::hard_link(part, &candidate) {
            Ok(()) => {
                let _ = std::fs::remove_file(part);
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // No hard links here: reserve the name, then replace the placeholder.
                match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&candidate)
                {
                    Ok(_) => {
                        std::fs::rename(part, &candidate)?;
                        return Ok(candidate);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    unreachable!("some suffix is free")
}

/// How [`copy_into_folder`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Copied {
    /// A new file was written here.
    New(PathBuf),
    /// The same file (size and content) was in the folder already; nothing was written.
    AlreadyThere(PathBuf),
}

/// blake3 of a file's bytes, as hex (the same as the `content_hash` of a downloaded file).
fn hash_file(path: &Path) -> std::io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(std::fs::File::open(path)?)?;
    Ok(hasher.finalize().to_hex().to_string())
}

/// A path for comparing folders: resolved if it exists.
fn resolved(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Bytes copied between two checks of the cancel flag.
const COPY_CHUNK: usize = 1024 * 1024;

/// Copies `src` into `dir` as `name` (created if missing), never overwriting. A file
/// already there under `name`, `stem (2).ext`, `(3)`… (up to the first free name) with the
/// same size and content as `src` is the same file: nothing is written then (the stored
/// hash of a file isn't used: DJ tools retag files in place, so `src` is hashed here, once,
/// when a candidate has its size; a candidate that can't be read counts as different). A
/// `src` that is in `dir` already is `AlreadyThere` as it is. Otherwise the copy goes in
/// chunks via a hidden part file to the first free name; setting `cancel` stops it between
/// chunks (nothing is placed, the part file is removed, and the error says so). Blocking:
/// call it from `spawn_blocking`.
pub fn copy_into_folder(src: &Path, dir: &Path, name: &str, cancel: &AtomicBool) -> Result<Copied> {
    use std::io::{Read, Write};
    std::fs::create_dir_all(dir)?;
    if let Some(parent) = src.parent()
        && resolved(parent) == resolved(dir)
    {
        return Ok(Copied::AlreadyThere(src.to_path_buf()));
    }
    let size = std::fs::metadata(src)?.len();
    let mut src_hash: Option<String> = None;
    for candidate in candidate_paths(dir, name) {
        match std::fs::metadata(&candidate) {
            Ok(meta) => {
                if !meta.is_file() || meta.len() != size {
                    continue;
                }
                let hash = match &src_hash {
                    Some(hash) => hash,
                    None => src_hash.insert(hash_file(src)?),
                };
                if hash_file(&candidate).is_ok_and(|h| h == *hash) {
                    return Ok(Copied::AlreadyThere(candidate));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    let part = part_path(dir, name);
    let part_guard = PartFile(Some(part.clone()));
    let mut input = std::fs::File::open(src)?;
    let mut output = std::fs::File::create(&part)?;
    let mut buffer = vec![0u8; COPY_CHUNK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Unavailable("the copy was cancelled".into()));
        }
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n])?;
    }
    output.flush()?;
    output.sync_all()?;
    drop(output);
    let path = place_part(&part, dir, name)?;
    part_guard.keep();
    Ok(Copied::New(path))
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
        let part = dir.path().join("p.part");
        std::fs::write(&part, b"new").unwrap();
        let path = place_part(&part, dir.path(), "a.wav").unwrap();
        assert_eq!(path, dir.path().join("a (3).wav"));
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(std::fs::read(dir.path().join("a.wav")).unwrap(), b"x");
        assert!(!part.exists());
    }

    #[test]
    fn concurrent_saves_of_one_name_stay_intact() {
        let dir = tempfile::tempdir().unwrap();
        let handles: Vec<_> = (0..8u8)
            .map(|i| {
                let dir = dir.path().to_path_buf();
                std::thread::spawn(move || save_bytes(&dir, "same.m4a", &[i; 1000]).unwrap())
            })
            .collect();
        let mut paths: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), 8);
        let mut seen: Vec<u8> = paths
            .iter()
            .map(|p| {
                let data = std::fs::read(p).unwrap();
                assert_eq!(data.len(), 1000);
                assert!(data.iter().all(|b| *b == data[0]));
                data[0]
            })
            .collect();
        seen.sort();
        assert_eq!(seen, (0..8).collect::<Vec<u8>>());
        // No part files left behind.
        let hidden = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with('.')
            })
            .count();
        assert_eq!(hidden, 0);
    }

    fn hidden_files(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with('.')
            })
            .count()
    }

    fn no_cancel() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn copies_into_a_new_folder_and_recognizes_the_same_file_again() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.m4a");
        std::fs::write(&src, b"audio").unwrap();
        let dir = tmp.path().join("out/sub");
        let first = copy_into_folder(&src, &dir, "A - B.m4a", &no_cancel()).unwrap();
        assert_eq!(first, Copied::New(dir.join("A - B.m4a")));
        assert_eq!(std::fs::read(dir.join("A - B.m4a")).unwrap(), b"audio");
        let again = copy_into_folder(&src, &dir, "A - B.m4a", &no_cancel()).unwrap();
        assert_eq!(again, Copied::AlreadyThere(dir.join("A - B.m4a")));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(hidden_files(&dir), 0);
    }

    #[test]
    fn a_different_file_under_the_name_gets_a_suffix_and_is_found_again() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.m4a");
        std::fs::write(&src, b"new").unwrap();
        let dir = tmp.path().join("out");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("A - B.m4a"), b"old").unwrap();
        // Same size, other content: still a different file.
        std::fs::write(dir.join("A - B (2).m4a"), b"nex").unwrap();
        let first = copy_into_folder(&src, &dir, "A - B.m4a", &no_cancel()).unwrap();
        assert_eq!(first, Copied::New(dir.join("A - B (3).m4a")));
        let again = copy_into_folder(&src, &dir, "A - B.m4a", &no_cancel()).unwrap();
        assert_eq!(again, Copied::AlreadyThere(dir.join("A - B (3).m4a")));
        assert_eq!(std::fs::read(dir.join("A - B.m4a")).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        assert_eq!(hidden_files(&dir), 0);
    }

    #[test]
    fn a_retagged_source_of_the_same_size_is_copied() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.m4a");
        let dir = tmp.path().join("out");
        std::fs::write(&src, b"tag-A").unwrap();
        copy_into_folder(&src, &dir, "t.m4a", &no_cancel()).unwrap();
        // Retagged in place: same size, other bytes.
        std::fs::write(&src, b"tag-B").unwrap();
        let again = copy_into_folder(&src, &dir, "t.m4a", &no_cancel()).unwrap();
        assert_eq!(again, Copied::New(dir.join("t (2).m4a")));
        assert_eq!(std::fs::read(dir.join("t (2).m4a")).unwrap(), b"tag-B");
    }

    #[test]
    fn a_source_already_in_the_folder_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.m4a");
        std::fs::write(&src, b"audio").unwrap();
        let dir = tmp.path().join("sub/..");
        std::fs::create_dir(tmp.path().join("sub")).unwrap();
        let result = copy_into_folder(&src, &dir, "Other name.m4a", &no_cancel()).unwrap();
        assert_eq!(result, Copied::AlreadyThere(src));
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_cancelled_copy_places_nothing_and_leaves_no_part_file() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.m4a");
        std::fs::write(&src, vec![7u8; 3 * COPY_CHUNK]).unwrap();
        let dir = tmp.path().join("out");
        let cancel = AtomicBool::new(true);
        assert!(copy_into_folder(&src, &dir, "a.m4a", &cancel).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_candidate_counts_as_a_different_file() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src.m4a");
        std::fs::write(&src, b"audio").unwrap();
        let dir = tmp.path().join("out");
        std::fs::create_dir(&dir).unwrap();
        let locked = dir.join("a.m4a");
        std::fs::write(&locked, b"audio").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&locked).is_ok() {
            return; // running as root: permissions don't stop reading
        }
        std::fs::write(dir.join("a (2).m4a"), b"audio").unwrap();
        let result = copy_into_folder(&src, &dir, "a.m4a", &no_cancel()).unwrap();
        assert_eq!(result, Copied::AlreadyThere(dir.join("a (2).m4a")));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn a_failed_copy_leaves_no_part_file() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("out");
        let missing = tmp.path().join("missing.m4a");
        assert!(copy_into_folder(&missing, &dir, "a.m4a", &no_cancel()).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}
