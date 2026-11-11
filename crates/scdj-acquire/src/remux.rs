//! Remuxing fragmented MP4 (an HLS `init.mp4` plus `moof`/`mdat` segments) into a plain,
//! non-fragmented MP4 (`ftyp` + `moov` + `mdat`) that every player and tagger reads.
//!
//! Nothing is re-encoded: the init segment's boxes are copied (only the durations are
//! patched), the `moof`/`traf`/`trun` boxes are read to find the samples, and the sample
//! tables (`stts`, `stsc`, `stsz`, `stco`/`co64`) are rebuilt. The `moov` comes first, so
//! the file starts playing before it is fully loaded ("faststart"). One audio track only.
//!
//! `tfdt` (decode times) is not used: durations come from the samples, which is right for
//! gapless streams like SoundCloud's.

use crate::provider::{Error, Result};

/// Samples per chunk in the rebuilt `stco`. About 1.5 s of AAC, so tables stay small.
const SAMPLES_PER_CHUNK: usize = 64;

fn bad(message: impl Into<String>) -> Error {
    Error::Format(message.into())
}

/// One box of a sequence: where it starts in the parsed slice and its bytes.
struct Mp4Box<'a> {
    kind: [u8; 4],
    offset: usize,
    header: usize,
    /// The whole box, header included.
    bytes: &'a [u8],
}

impl<'a> Mp4Box<'a> {
    fn payload(&self) -> &'a [u8] {
        &self.bytes[self.header..]
    }

    fn children(&self) -> Result<Vec<Mp4Box<'a>>> {
        parse_boxes(self.payload())
    }

    fn child(&self, kind: &[u8; 4]) -> Result<Option<Mp4Box<'a>>> {
        Ok(self.children()?.into_iter().find(|b| &b.kind == kind))
    }

    fn require(&self, kind: &[u8; 4]) -> Result<Mp4Box<'a>> {
        self.child(kind)?.ok_or_else(|| {
            bad(format!(
                "no {} box in {}",
                String::from_utf8_lossy(kind),
                String::from_utf8_lossy(&self.kind)
            ))
        })
    }
}

fn parse_boxes(data: &[u8]) -> Result<Vec<Mp4Box<'_>>> {
    let mut boxes = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let rest = &data[pos..];
        if rest.len() < 8 {
            return Err(bad("truncated box header"));
        }
        let size32 = u32::from_be_bytes(rest[0..4].try_into().unwrap());
        let kind: [u8; 4] = rest[4..8].try_into().unwrap();
        let (header, size) = match size32 {
            0 => (8, rest.len() as u64),
            1 => {
                if rest.len() < 16 {
                    return Err(bad("truncated box header"));
                }
                (16, u64::from_be_bytes(rest[8..16].try_into().unwrap()))
            }
            n => (8, u64::from(n)),
        };
        if size < header as u64 || size > rest.len() as u64 {
            return Err(bad(format!(
                "truncated {} box",
                String::from_utf8_lossy(&kind)
            )));
        }
        let size = size as usize;
        boxes.push(Mp4Box {
            kind,
            offset: pos,
            header,
            bytes: &rest[..size],
        });
        pos += size;
    }
    Ok(boxes)
}

/// Big-endian reader over a box payload.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos + n;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| bad("truncated box"))?;
        self.pos = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
}

fn make_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    out
}

fn make_container(kind: &[u8; 4], children: &[Vec<u8>]) -> Vec<u8> {
    make_box(kind, &children.concat())
}

/// A box with `version/flags` and a table: `entry_count` then the entries.
fn make_table(kind: &[u8; 4], count: usize, entries: &[u8]) -> Vec<u8> {
    let mut payload = vec![0u8; 4];
    payload.extend_from_slice(&(count as u32).to_be_bytes());
    payload.extend_from_slice(entries);
    make_box(kind, &payload)
}

/// `(timescale, duration)` positions inside `mvhd`/`mdhd` boxes, relative to the payload.
fn time_fields(version: u8) -> (usize, usize) {
    if version == 1 { (20, 24) } else { (12, 16) }
}

fn read_timescale(b: &Mp4Box<'_>) -> Result<u32> {
    let payload = b.payload();
    let (ts, _) = time_fields(*payload.first().ok_or_else(|| bad("empty box"))?);
    Reader::new(payload.get(ts..).ok_or_else(|| bad("truncated box"))?).u32()
}

/// A copy of `b` with its duration field replaced; `v0`/`v1` are the field's payload
/// offsets in version 0 and version 1 boxes.
fn patch_duration(b: &Mp4Box<'_>, v0: usize, v1: usize, duration: u64) -> Result<Vec<u8>> {
    let version = *b.payload().first().ok_or_else(|| bad("empty box"))?;
    let at = b.header + if version == 1 { v1 } else { v0 };
    let mut out = b.bytes.to_vec();
    if version == 1 {
        out.get_mut(at..at + 8)
            .ok_or_else(|| bad("truncated box"))?
            .copy_from_slice(&duration.to_be_bytes());
    } else {
        let duration = u32::try_from(duration).map_err(|_| bad("duration too long"))?;
        out.get_mut(at..at + 4)
            .ok_or_else(|| bad("truncated box"))?
            .copy_from_slice(&duration.to_be_bytes());
    }
    Ok(out)
}

/// `elst` with an open-ended single entry (segment duration 0, as in fragmented files)
/// closed to the real length; anything else is kept.
fn patch_elst(b: &Mp4Box<'_>, media_duration: u64, ratio: f64) -> Vec<u8> {
    let payload = b.payload();
    let mut out = b.bytes.to_vec();
    let mut r = Reader::new(payload);
    let parse = (|| -> Result<Option<(usize, bool, u64)>> {
        let version = r.take(4)?[0];
        if r.u32()? != 1 {
            return Ok(None);
        }
        let at = r.pos;
        let (segment, media_time) = if version == 1 {
            (r.u64()?, r.u64()? as i64)
        } else {
            (u64::from(r.u32()?), i64::from(r.i32()?))
        };
        if segment != 0 || media_time < 0 {
            return Ok(None);
        }
        let media_time = media_time as u64;
        let rest = media_duration.saturating_sub(media_time);
        Ok(Some((
            at,
            version == 1,
            (rest as f64 * ratio).round() as u64,
        )))
    })();
    if let Ok(Some((at, wide, segment))) = parse {
        let at = b.header + at;
        if wide {
            out[at..at + 8].copy_from_slice(&segment.to_be_bytes());
        } else if let Ok(segment) = u32::try_from(segment) {
            out[at..at + 4].copy_from_slice(&segment.to_be_bytes());
        }
    }
    out
}

/// Track defaults from the init segment's `trex`.
#[derive(Default, Clone, Copy)]
struct Trex {
    track_id: u32,
    sample_description: u32,
    duration: u32,
    size: u32,
}

#[derive(Clone, Copy)]
struct Sample {
    offset: usize,
    size: u32,
    duration: u32,
}

/// Whether `data` is a fragmented MP4 (has `moof` boxes at the top level).
pub fn is_fragmented(data: &[u8]) -> bool {
    parse_boxes(data).is_ok_and(|boxes| boxes.iter().any(|b| &b.kind == b"moof"))
}

/// Whether `data` is a complete, non-fragmented MP4: `ftyp` and `moov` at the top level
/// and no `moof`.
pub fn is_plain_mp4(data: &[u8]) -> bool {
    parse_boxes(data).is_ok_and(|boxes| {
        let has = |kind: &[u8; 4]| boxes.iter().any(|b| &b.kind == kind);
        has(b"ftyp") && has(b"moov") && !has(b"moof")
    })
}

/// Turns fragmented MP4 (`ftyp`, `moov` with `mvex`, then `moof`+`mdat` pairs, i.e. the
/// init segment followed by all media segments) into a plain MP4.
pub fn remux_fragmented(data: &[u8]) -> Result<Vec<u8>> {
    let top = parse_boxes(data)?;
    let moov = top
        .iter()
        .find(|b| &b.kind == b"moov")
        .ok_or_else(|| bad("no init segment (moov)"))?;
    let moov_children = moov.children()?;
    let mvhd = moov_children
        .iter()
        .find(|b| &b.kind == b"mvhd")
        .ok_or_else(|| bad("no mvhd box"))?;
    let movie_ts = read_timescale(mvhd)?;
    let mut traks = moov_children.iter().filter(|b| &b.kind == b"trak");
    let trak = traks.next().ok_or_else(|| bad("no track in the stream"))?;
    if traks.next().is_some() {
        return Err(bad("streams with several tracks are not supported"));
    }

    let trak_children = trak.children()?;
    let tkhd = trak_children
        .iter()
        .find(|b| &b.kind == b"tkhd")
        .ok_or_else(|| bad("no tkhd box"))?;
    let mdia = trak.require(b"mdia")?;
    let mdhd = mdia.require(b"mdhd")?;
    let hdlr = mdia.require(b"hdlr")?;
    if hdlr.payload().get(8..12) != Some(b"soun") {
        return Err(bad("only audio streams are supported"));
    }
    let media_ts = read_timescale(&mdhd)?;
    if movie_ts == 0 || media_ts == 0 {
        return Err(bad("zero timescale"));
    }
    let minf = mdia.require(b"minf")?;
    let stbl = minf.require(b"stbl")?;
    let stsd = stbl.require(b"stsd")?;
    reject_encrypted(moov, trak, &stsd)?;

    let track_id = {
        let payload = tkhd.payload();
        let at = if payload.first() == Some(&1) { 20 } else { 12 };
        Reader::new(payload.get(at..).ok_or_else(|| bad("truncated tkhd"))?).u32()?
    };
    let mut trex = Trex {
        track_id,
        sample_description: 1,
        ..Trex::default()
    };
    if let Some(mvex) = moov.child(b"mvex")? {
        for b in mvex.children()? {
            if &b.kind == b"trex" {
                let mut r = Reader::new(b.payload());
                r.take(4)?;
                if r.u32()? == track_id {
                    trex.sample_description = r.u32()?;
                    trex.duration = r.u32()?;
                    trex.size = r.u32()?;
                }
            }
        }
    }

    for moof in top.iter().filter(|b| &b.kind == b"moof") {
        for traf in moof.children()?.iter().filter(|b| &b.kind == b"traf") {
            reject_encryption_boxes(traf)?;
        }
    }
    let (samples, sample_description) = collect_samples(data, &top, trex)?;
    if samples.is_empty() {
        return Err(bad("the stream has no audio samples"));
    }
    let media_duration: u64 = samples.iter().map(|s| u64::from(s.duration)).sum();
    let ratio = f64::from(movie_ts) / f64::from(media_ts);
    let movie_duration = (media_duration as f64 * ratio).round() as u64;
    let payload_len: u64 = samples.iter().map(|s| u64::from(s.size)).sum();

    // The sample tables.
    let mut stts = Vec::new();
    let mut runs = 0usize;
    let mut i = 0;
    while i < samples.len() {
        let delta = samples[i].duration;
        let count = samples[i..]
            .iter()
            .take_while(|s| s.duration == delta)
            .count();
        stts.extend_from_slice(&(count as u32).to_be_bytes());
        stts.extend_from_slice(&delta.to_be_bytes());
        runs += 1;
        i += count;
    }
    let stts = make_table(b"stts", runs, &stts);
    let chunks = samples.len().div_ceil(SAMPLES_PER_CHUNK);
    let last_chunk = samples.len() - (chunks - 1) * SAMPLES_PER_CHUNK;
    let mut runs_per_chunk = vec![(
        1u32,
        if chunks == 1 {
            last_chunk
        } else {
            SAMPLES_PER_CHUNK
        },
    )];
    if chunks > 1 && last_chunk != SAMPLES_PER_CHUNK {
        runs_per_chunk.push((chunks as u32, last_chunk));
    }
    let mut stsc = Vec::new();
    for (first_chunk, count) in &runs_per_chunk {
        stsc.extend_from_slice(&first_chunk.to_be_bytes());
        stsc.extend_from_slice(&(*count as u32).to_be_bytes());
        stsc.extend_from_slice(&sample_description.to_be_bytes());
    }
    let stsc_entries = runs_per_chunk.len();
    let stsc = make_table(b"stsc", stsc_entries, &stsc);
    let mut stsz = vec![0u8; 8]; // version/flags, sample_size 0 (a table follows)
    stsz.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    for s in &samples {
        stsz.extend_from_slice(&s.size.to_be_bytes());
    }
    let stsz = make_box(b"stsz", &stsz);
    // Where each chunk starts inside the mdat payload.
    let mut chunk_starts = Vec::with_capacity(chunks);
    let mut at = 0u64;
    for (n, s) in samples.iter().enumerate() {
        if n % SAMPLES_PER_CHUNK == 0 {
            chunk_starts.push(at);
        }
        at += u64::from(s.size);
    }

    let ftyp = {
        let mut p = Vec::new();
        p.extend_from_slice(b"M4A ");
        p.extend_from_slice(&0u32.to_be_bytes());
        for brand in [b"M4A ", b"mp42", b"isom"] {
            p.extend_from_slice(brand);
        }
        make_box(b"ftyp", &p)
    };

    let build_moov = |mdat_payload_start: u64, co64: bool| -> Result<Vec<u8>> {
        let stco = if co64 {
            let entries: Vec<u8> = chunk_starts
                .iter()
                .flat_map(|c| (mdat_payload_start + c).to_be_bytes())
                .collect();
            make_table(b"co64", chunk_starts.len(), &entries)
        } else {
            let entries: Vec<u8> = chunk_starts
                .iter()
                .flat_map(|c| ((mdat_payload_start + c) as u32).to_be_bytes())
                .collect();
            make_table(b"stco", chunk_starts.len(), &entries)
        };
        let stbl = make_container(
            b"stbl",
            &[
                stsd.bytes.to_vec(),
                stts.clone(),
                stsc.clone(),
                stsz.clone(),
                stco,
            ],
        );
        let mut minf_out = Vec::new();
        for b in minf.children()? {
            minf_out.push(if &b.kind == b"stbl" {
                stbl.clone()
            } else {
                b.bytes.to_vec()
            });
        }
        let mut mdia_out = Vec::new();
        for b in mdia.children()? {
            mdia_out.push(match &b.kind {
                b"mdhd" => patch_duration(&b, 16, 24, media_duration)?,
                b"minf" => make_container(b"minf", &minf_out),
                _ => b.bytes.to_vec(),
            });
        }
        let mut trak_out = Vec::new();
        for b in &trak_children {
            trak_out.push(match &b.kind {
                b"tkhd" => patch_duration(b, 20, 28, movie_duration)?,
                b"edts" => {
                    let mut edts = Vec::new();
                    for e in b.children()? {
                        edts.push(if &e.kind == b"elst" {
                            patch_elst(&e, media_duration, ratio)
                        } else {
                            e.bytes.to_vec()
                        });
                    }
                    make_container(b"edts", &edts)
                }
                b"mdia" => make_container(b"mdia", &mdia_out),
                _ => b.bytes.to_vec(),
            });
        }
        let mut moov_out = Vec::new();
        for b in &moov_children {
            match &b.kind {
                b"mvhd" => moov_out.push(patch_duration(b, 16, 24, movie_duration)?),
                b"mvex" => {} // not fragmented any more
                b"trak" => moov_out.push(make_container(b"trak", &trak_out)),
                _ => moov_out.push(b.bytes.to_vec()),
            }
        }
        Ok(make_container(b"moov", &moov_out))
    };

    let mdat_header = |payload: u64| {
        if payload + 8 > u64::from(u32::MAX) {
            16
        } else {
            8
        }
    };
    let mut co64 = false;
    let mut moov = build_moov(0, co64)?;
    if ftyp.len() as u64 + moov.len() as u64 + 16 + payload_len > u64::from(u32::MAX) {
        co64 = true;
        moov = build_moov(0, co64)?;
    }
    let header = mdat_header(payload_len);
    let moov = build_moov(ftyp.len() as u64 + moov.len() as u64 + header, co64)?;

    let mut out =
        Vec::with_capacity(ftyp.len() + moov.len() + header as usize + payload_len as usize);
    out.extend_from_slice(&ftyp);
    out.extend_from_slice(&moov);
    if header == 16 {
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(b"mdat");
        out.extend_from_slice(&(16 + payload_len).to_be_bytes());
    } else {
        out.extend_from_slice(&((8 + payload_len) as u32).to_be_bytes());
        out.extend_from_slice(b"mdat");
    }
    for s in &samples {
        out.extend_from_slice(&data[s.offset..s.offset + s.size as usize]);
    }
    Ok(out)
}

fn encrypted() -> Error {
    bad("the stream is encrypted")
}

/// Fails if a direct child of `container` is one of the boxes that mark encrypted media.
fn reject_encryption_boxes(container: &Mp4Box<'_>) -> Result<()> {
    const MARKERS: [&[u8; 4]; 5] = [b"sinf", b"pssh", b"senc", b"saiz", b"saio"];
    if container
        .children()?
        .iter()
        .any(|b| MARKERS.contains(&&b.kind))
    {
        return Err(encrypted());
    }
    Ok(())
}

/// Encrypted media is never remuxed: encrypted sample entries (`enca`/`encv`) and the
/// protection boxes in `moov`, `trak` (and the boxes below it) are refused.
fn reject_encrypted(moov: &Mp4Box<'_>, trak: &Mp4Box<'_>, stsd: &Mp4Box<'_>) -> Result<()> {
    reject_encryption_boxes(moov)?;
    reject_encryption_boxes(trak)?;
    let mdia = trak.require(b"mdia")?;
    let minf = mdia.require(b"minf")?;
    reject_encryption_boxes(&minf)?;
    reject_encryption_boxes(&minf.require(b"stbl")?)?;
    // `stsd`: version/flags, entry count, then the sample entries as boxes.
    let entries = stsd.payload().get(8..).unwrap_or_default();
    if parse_boxes(entries)?
        .iter()
        .any(|e| matches!(&e.kind, b"enca" | b"encv"))
    {
        return Err(encrypted());
    }
    Ok(())
}

/// All samples of the track, in order, and the sample description they use.
fn collect_samples(data: &[u8], top: &[Mp4Box<'_>], trex: Trex) -> Result<(Vec<Sample>, u32)> {
    let mut samples = Vec::new();
    let mut description = None;
    for moof in top.iter().filter(|b| &b.kind == b"moof") {
        for traf in moof.children()?.iter().filter(|b| &b.kind == b"traf") {
            let tfhd = traf.require(b"tfhd")?;
            let mut r = Reader::new(tfhd.payload());
            let flags = r.u32()? & 0x00ff_ffff;
            if r.u32()? != trex.track_id {
                continue;
            }
            // Segments are concatenated, so an absolute base offset can't be right.
            if flags & 0x1 != 0 {
                return Err(bad("explicit base data offsets are not supported"));
            }
            // Offsets count from the start of the `moof`.
            let base = moof.offset as i64;
            let sd = if flags & 0x2 != 0 {
                r.u32()?
            } else {
                trex.sample_description
            };
            if *description.get_or_insert(sd) != sd {
                return Err(bad("several sample descriptions are not supported"));
            }
            let default_duration = if flags & 0x8 != 0 {
                r.u32()?
            } else {
                trex.duration
            };
            let default_size = if flags & 0x10 != 0 {
                r.u32()?
            } else {
                trex.size
            };

            let mut cursor = base;
            for trun in traf.children()?.iter().filter(|b| &b.kind == b"trun") {
                let mut r = Reader::new(trun.payload());
                let flags = r.u32()? & 0x00ff_ffff;
                let count = r.u32()?;
                if flags & 0x1 != 0 {
                    cursor = base + i64::from(r.i32()?);
                }
                if flags & 0x4 != 0 {
                    r.u32()?; // first sample flags: irrelevant for audio
                }
                for _ in 0..count {
                    let duration = if flags & 0x100 != 0 {
                        r.u32()?
                    } else {
                        default_duration
                    };
                    let size = if flags & 0x200 != 0 {
                        r.u32()?
                    } else {
                        default_size
                    };
                    if flags & 0x400 != 0 {
                        r.u32()?;
                    }
                    if flags & 0x800 != 0 {
                        r.u32()?; // composition offset: none in audio
                    }
                    if duration == 0 || size == 0 {
                        return Err(bad("a sample has no duration or size"));
                    }
                    let offset = usize::try_from(cursor)
                        .ok()
                        .filter(|o| {
                            o.checked_add(size as usize)
                                .is_some_and(|e| e <= data.len())
                        })
                        .ok_or_else(|| bad("a sample lies outside the data"))?;
                    samples.push(Sample {
                        offset,
                        size,
                        duration,
                    });
                    cursor += i64::from(size);
                }
            }
        }
    }
    Ok((samples, description.unwrap_or(trex.sample_description)))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let path = format!(
            "{}/../../fixtures/audio/hls-aac/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read(path).unwrap()
    }

    pub(crate) fn fragmented() -> Vec<u8> {
        let mut data = fixture("init.mp4");
        for i in 0..4 {
            data.extend(fixture(&format!("data{i:03}.m4s")));
        }
        data
    }

    /// Decoded frames and the container's reported frame count.
    fn decode_frames(data: Vec<u8>) -> (usize, Option<u64>) {
        let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("mp4");
        let mut format = symphonia::default::get_probe()
            .probe(
                &hint,
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .unwrap();
        let track = format.default_track(TrackType::Audio).unwrap();
        let track_id = track.id;
        let num_frames = track.num_frames;
        let params = track
            .codec_params
            .as_ref()
            .unwrap()
            .audio()
            .unwrap()
            .clone();
        let mut decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .unwrap();
        let mut frames = 0;
        while let Ok(Some(packet)) = format.next_packet() {
            if packet.track_id == track_id {
                frames += decoder.decode(&packet).unwrap().frames();
            }
        }
        (frames, num_frames)
    }

    fn sample_count(plain: &[u8]) -> u32 {
        let top = parse_boxes(plain).unwrap();
        let moov = top.iter().find(|b| &b.kind == b"moov").unwrap();
        let stsz = moov
            .require(b"trak")
            .unwrap()
            .require(b"mdia")
            .unwrap()
            .require(b"minf")
            .unwrap()
            .require(b"stbl")
            .unwrap()
            .require(b"stsz")
            .unwrap();
        Reader::new(&stsz.payload()[8..]).u32().unwrap()
    }

    #[test]
    fn remuxes_to_a_plain_mp4() {
        let data = fragmented();
        assert!(is_fragmented(&data));
        let plain = remux_fragmented(&data).unwrap();
        assert!(!is_fragmented(&plain));

        let top = parse_boxes(&plain).unwrap();
        let kinds: Vec<_> = top.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [*b"ftyp", *b"moov", *b"mdat"]);
        let moov = &top[1];
        assert!(moov.child(b"mvex").unwrap().is_none());
        let moofs = data.windows(4).filter(|w| w == b"moof").count();
        assert!(moofs >= 4);
        assert!(!plain.windows(4).any(|w| w == b"moof"));
        // 1.02 + 1.0 + 1.0 + 0.02 s of 1024-sample frames at 44.1 kHz.
        assert!(sample_count(&plain) >= 80);
    }

    #[test]
    fn plain_and_fragmented_decode_alike() {
        let data = fragmented();
        let plain = remux_fragmented(&data).unwrap();
        let (fragmented_frames, _) = decode_frames(data);
        let (plain_frames, num_frames) = decode_frames(plain.clone());
        assert!(plain_frames > 0);
        assert_eq!(plain_frames, fragmented_frames);
        // The container now knows its length.
        assert!(num_frames.is_some_and(|n| n > 0));
        // Remuxing again isn't needed (and the result is stable).
        assert!(remux_fragmented(&plain).is_err());
    }

    #[test]
    fn rejects_garbage() {
        assert!(remux_fragmented(b"not an mp4 at all").is_err());
        assert!(remux_fragmented(&fixture("init.mp4")).is_err());
        assert!(!is_fragmented(b"xx"));
    }

    /// The fixture's `init.mp4` with `extra` boxes appended inside `moov`.
    fn with_moov_child(extra: &[u8]) -> Vec<u8> {
        let mut data = fragmented();
        let top = parse_boxes(&data).unwrap();
        let moov = top.iter().find(|b| &b.kind == b"moov").unwrap();
        let (at, len) = (moov.offset, moov.bytes.len());
        data.splice(at + len..at + len, extra.iter().copied());
        data[at..at + 4].copy_from_slice(&((len + extra.len()) as u32).to_be_bytes());
        data
    }

    #[test]
    fn rejects_encrypted_media() {
        let pssh = make_box(b"pssh", &[0u8; 24]);
        let err = remux_fragmented(&with_moov_child(&pssh)).unwrap_err();
        assert!(err.to_string().contains("encrypted"), "{err}");

        // An encrypted sample entry.
        let mut data = fragmented();
        let at = data.windows(4).position(|w| w == b"mp4a").unwrap();
        data[at..at + 4].copy_from_slice(b"enca");
        let err = remux_fragmented(&data).unwrap_err();
        assert!(err.to_string().contains("encrypted"), "{err}");

        // Control: the unmodified stream still works.
        assert!(remux_fragmented(&fragmented()).is_ok());
    }

    #[test]
    fn rejects_senc_in_a_fragment() {
        let mut data = fragmented();
        let top = parse_boxes(&data).unwrap();
        let moof = top.iter().find(|b| &b.kind == b"moof").unwrap();
        let traf = moof.require(b"traf").unwrap();
        let (moof_at, moof_len) = (moof.offset, moof.bytes.len());
        let traf_at = moof_at + 8 + traf.offset;
        let traf_len = traf.bytes.len();
        let senc = make_box(b"senc", &[0u8; 8]);
        // Appending to the traf shifts the data offsets, so only the error matters.
        data.splice(traf_at + traf_len..traf_at + traf_len, senc.iter().copied());
        let n = senc.len();
        data[traf_at..traf_at + 4].copy_from_slice(&((traf_len + n) as u32).to_be_bytes());
        data[moof_at..moof_at + 4].copy_from_slice(&((moof_len + n) as u32).to_be_bytes());
        let err = remux_fragmented(&data).unwrap_err();
        assert!(err.to_string().contains("encrypted"), "{err}");
    }

    #[test]
    fn rejects_explicit_base_data_offsets() {
        let mut data = fragmented();
        let at = data.windows(4).position(|w| w == b"tfhd").unwrap();
        // The box's version/flags follow the type: set the base-data-offset flag.
        data[at + 7] |= 0x1;
        let err = remux_fragmented(&data).unwrap_err();
        assert!(err.to_string().contains("base data offset"), "{err}");
    }
}
