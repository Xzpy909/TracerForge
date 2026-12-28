//! Puts all tracks into one file.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::time::Duration;

use mp4_tracer::{
    Chapter as Mp4Chapter, Codec, Format, FourCc, Metadata, SampleDescription, SampleInfo, TagKind,
    TrackSettings, Writer,
};

use tracerforge_media::Fact;

use crate::hdr::dolby_box;
use crate::mkv::{Extras, MkvWriter};
use crate::stamp;
use crate::track::{Look, Sample, Samples, Track, VideoLook};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    Mkv,
    Mp4,
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// Writes the finished file. `progress` gets the time up to which it is done,
/// in nanoseconds, and tells whether to go on.
pub fn write(
    path: &Path,
    container: Container,
    tracks: Vec<(Track, Samples)>,
    extras: &Extras,
    mut progress: impl FnMut(i64) -> bool,
) -> Result<(), String> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(text)?;
    let file = BufWriter::with_capacity(1 << 20, file);
    let (tracks, mut samples): (Vec<Track>, Vec<Samples>) = tracks.into_iter().unzip();
    match container {
        Container::Mkv => {
            let mut writer = MkvWriter::new(file, &tracks, extras).map_err(text)?;
            interleave(&mut samples, |track, sample| {
                writer.write(track, &sample).map_err(text)?;
                go_on(&mut progress, &sample)
            })?;
            writer.finish().map_err(text)?;
        }
        Container::Mp4 => {
            let mut samples: Vec<_> = samples.into_iter().map(Iterator::peekable).collect();
            let mut writer = Writer::new(file, Format::Mp4).map_err(text)?;
            let mut scales = Vec::new();
            for (track, samples) in tracks.iter().zip(&mut samples) {
                let first = match samples.peek() {
                    Some(Ok(sample)) => &sample.data[..],
                    _ => &[],
                };
                let (settings, scale) = mp4_track(track, first)?;
                writer.add_track(settings).map_err(text)?;
                scales.push(scale);
            }
            put_extras(&mut writer, extras)?;
            interleave(&mut samples, |track, sample| {
                let (scale, frame) = scales[track];
                let info = mp4_times(&sample, scale, frame);
                writer
                    .write_sample(track, info, &sample.data)
                    .map_err(text)?;
                go_on(&mut progress, &sample)
            })?;
            let file = writer.finish().map_err(text)?;
            let mut file = file.into_inner().map_err(text)?;
            stamp::put_origin(&mut file, &tracks, extras.origin.dates, &facts(extras))?;
        }
    }
    Ok(())
}

fn go_on(progress: &mut impl FnMut(i64) -> bool, sample: &Sample) -> Result<(), String> {
    match progress(sample.time) {
        true => Ok(()),
        false => Err("cancelled".into()),
    }
}

/// Goes through all tracks together, by time.
fn interleave(
    tracks: &mut [impl Iterator<Item = Result<Sample, String>>],
    mut write: impl FnMut(usize, Sample) -> Result<(), String>,
) -> Result<(), String> {
    let mut next = Vec::new();
    for track in tracks.iter_mut() {
        next.push(track.next().transpose()?);
    }
    loop {
        let times = next.iter().enumerate().filter_map(|(track, sample)| {
            let sample = sample.as_ref()?;
            Some((sample.decode_time.unwrap_or(sample.time), track))
        });
        let Some((_, track)) = times.min() else {
            return Ok(());
        };
        let sample = std::mem::replace(&mut next[track], tracks[track].next().transpose()?);
        write(track, sample.expect("it has a time"))?;
    }
}

/// The tags that somebody typed, then those of the source.
fn facts(extras: &Extras) -> Vec<Fact> {
    let typed = extras.tags.iter();
    let typed = typed.map(|tag| Fact::named(&tag.name, &tag.value));
    typed.chain(extras.origin.facts.iter().cloned()).collect()
}

fn put_extras<W: std::io::Write + std::io::Seek>(
    writer: &mut Writer<W>,
    extras: &Extras,
) -> Result<(), String> {
    let mut metadata = Metadata::new();
    if let Some(title) = extras.title.as_ref().filter(|title| !title.is_empty()) {
        metadata.add(TagKind::Title, title.as_str());
    }
    for fact in facts(extras) {
        match fact.kind {
            // These have better places, see `stamp`.
            TagKind::Location => {}
            _ if fact.long_name().is_some() => {}
            TagKind::Other => metadata.add_other(&fact.name, fact.value),
            kind => metadata.add(kind, fact.value),
        }
    }
    writer.set_metadata(metadata);
    if extras.chapters.is_empty() {
        return Ok(());
    }
    let time = |time: i64| Duration::from_nanos(time.max(0) as u64);
    let chapters = extras.chapters.iter().enumerate().map(|(number, chapter)| {
        let next = extras.chapters.get(number + 1).map(|next| next.start);
        let end = next
            .or(chapter.end)
            .unwrap_or(chapter.start + 1_000_000_000);
        Mp4Chapter::new(time(chapter.start), time(end), chapter.name.as_str())
    });
    writer.set_chapters(chapters.collect()).map_err(text)
}

/// The units per second of a track, and how many a picture has if all have the
/// same.
type Scale = (u32, Option<u32>);

/// Converts times so that they add up exactly.
fn mp4_times(sample: &Sample, scale: u32, frame: Option<u32>) -> SampleInfo {
    let unit = i128::from(frame.unwrap_or(1));
    let convert = |time: i64| {
        let units = i128::from(time) * i128::from(scale);
        // The start of the video may lie between two pictures.
        let whole = 1_000_000_000
            * if sample.decode_time.is_some() {
                unit
            } else {
                1
            };
        let unit = whole / 1_000_000_000;
        ((units + whole / 2).div_euclid(whole) * unit) as i64
    };
    let time = convert(sample.time);
    let duration = convert(sample.time + sample.duration - sample.trim_end) - time;
    let mut info = SampleInfo::new(time, duration.clamp(1, u32::MAX.into()) as u32);
    info.decode_time = convert(sample.decode_time.unwrap_or(sample.time));
    info.is_key = sample.is_key;
    info
}

/// Whether a codec can be in an MP4 file.
pub fn mp4_codec(codec_id: &str) -> Option<Codec> {
    Some(match codec_id {
        "V_AV1" => Codec::Av1,
        "V_MPEG4/ISO/AVC" => Codec::H264,
        "V_MPEGH/ISO/HEVC" => Codec::Hevc,
        "A_AAC" => Codec::Aac,
        "A_OPUS" => Codec::Opus,
        "A_FLAC" => Codec::Flac,
        "A_MPEG/L3" => Codec::Mp3,
        "A_AC3" => Codec::Ac3,
        "A_EAC3" => Codec::Eac3,
        _ => return None,
    })
}

fn mp4_track(track: &Track, first: &[u8]) -> Result<(TrackSettings, Scale), String> {
    let codec = mp4_codec(&track.codec_id);
    let codec = codec.ok_or_else(|| format!("{} does not fit into MP4 files", track.codec_id))?;
    let stored = track.config.as_deref().unwrap_or_default();
    let (description, scale) = match &track.look {
        Look::Video(video) => {
            let description =
                SampleDescription::for_video(codec, stored, video.width, video.height);
            let (x, y) = video.pixel_aspect;
            let mut description = description.with_extension(FourCc(*b"colr"), &colr(video));
            if x != y {
                description = description.with_pixel_aspect(x, y);
            }
            if let Some(config) = &video.dolby_vision {
                description = description.with_extension(FourCc(dolby_box(config)), config);
            }
            let scale = match video.frame_rate {
                Some((n, d)) => (n, Some(d)),
                None => (90_000, None),
            };
            (description, scale)
        }
        Look::Audio(audio) => {
            let config =
                mp4_config(codec, stored, first).ok_or("the sound is described wrongly")?;
            let rate = audio.sample_rate;
            (
                SampleDescription::for_audio(codec, &config, audio.channels, rate),
                (rate, None),
            )
        }
        Look::Subtitle => return Err("subtitles need an MKV file".into()),
    };
    let mut settings = TrackSettings::new(scale.0, description);
    let language = track
        .language
        .as_deref()
        .and_then(|l| l.as_bytes().try_into().ok());
    if let Some(language) = language {
        settings = settings.with_language(language);
    }
    if let Look::Video(video) = &track.look {
        settings = settings.with_rotation(video.rotation);
    }
    if let Some(name) = track.name.as_ref().filter(|name| !name.is_empty()) {
        settings = settings.with_name(name);
    }
    let is_video = matches!(track.look, Look::Video(_));
    Ok((settings.with_enabled(is_video || track.is_default), scale))
}

/// The contents of a `colr` box.
fn colr(video: &VideoLook) -> Vec<u8> {
    let mut out = b"nclx".to_vec();
    for code in [
        video.color.primaries,
        video.color.transfer,
        video.color.matrix,
    ] {
        out.extend([0, code]);
    }
    out.push(if video.color.full_range == Some(true) {
        0x80
    } else {
        0
    });
    out
}

/// Turns the configuration of an MKV file into the one for MP4 files. The first
/// packet has what is missing.
fn mp4_config(codec: Codec, config: &[u8], first: &[u8]) -> Option<Vec<u8>> {
    match codec {
        Codec::Opus => {
            let fixed = config.get(8..19)?;
            let mut out = vec![0, fixed[1]];
            for range in [2..4, 4..8, 8..10] {
                out.extend(fixed[range].iter().rev());
            }
            out.push(fixed[10]);
            out.extend(&config[19..]);
            Some(out)
        }
        Codec::Flac => {
            // Only the block that says how the sound is coded.
            let mut out = vec![0; 4];
            out.extend(config.get(4..42)?);
            out[4] |= 0x80;
            Some(out)
        }
        Codec::Ac3 => {
            let &[0x0b, 0x77, _, _, rates, version, layout, more, ..] = first else {
                return None;
            };
            // The bit for the subwoofer comes after some that not all have.
            let mode = layout >> 5;
            let mut skipped = 3;
            skipped += if mode & 1 != 0 && mode != 1 { 2 } else { 0 };
            skipped += if mode & 4 != 0 { 2 } else { 0 };
            skipped += if mode == 2 { 2 } else { 0 };
            let bits = u16::from_be_bytes([layout, more]);
            let lfe = u32::from(bits >> (15 - skipped) & 1);
            let (fscod, rate) = (u32::from(rates >> 6), u32::from(rates >> 1 & 31));
            let (bsid, bsmod) = (u32::from(version >> 3), u32::from(version & 7));
            let mut out = fscod << 22 | bsid << 17 | bsmod << 14 | u32::from(mode) << 11;
            out |= lfe << 10 | rate << 5;
            Some(out.to_be_bytes()[1..].to_vec())
        }
        Codec::Eac3 => {
            let &[0x0b, 0x77, size, low, layout, version, ..] = first else {
                return None;
            };
            let words = (u32::from(size & 7) << 8 | u32::from(low)) + 1;
            let fscod = u32::from(layout >> 6);
            let blocks = match (fscod, layout >> 4 & 3) {
                (3, _) | (_, 3) => 6,
                (_, code) => u32::from(code) + 1,
            };
            let rate = [48000, 44100, 32000, 24000][fscod as usize];
            let kilobits = words * 16 * rate / (blocks * 256) / 1000;
            let mode = u32::from(layout >> 1 & 7);
            let lfe = u32::from(layout & 1);
            let stream = fscod << 22 | u32::from(version >> 3) << 17 | mode << 9 | lfe << 8;
            let mut out = ((kilobits << 3) as u16).to_be_bytes().to_vec();
            out.extend(&stream.to_be_bytes()[1..]);
            Some(out)
        }
        _ => Some(config.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_ac3() {
        // 48 kHz, 448 kb/s, 5.1
        let first = [0x0b, 0x77, 0, 0, 0x1e, 0x40, 0xe1, 0xff];
        let config = mp4_config(Codec::Ac3, &[], &first).unwrap();
        assert_eq!(config, [0x10, 0x3d, 0xe0]);
    }

    #[test]
    fn times_add_up() {
        let time = |number: i64| number * 1_001_000_000_000 / 24_000;
        for number in 0..5000 {
            let sample = Sample {
                time: time(number),
                decode_time: Some(time(number)),
                duration: time(number + 1) - time(number),
                ..Sample::default()
            };
            let info = mp4_times(&sample, 24000, Some(1001));
            assert_eq!((info.time, info.duration), (number * 1001, 1001));
        }
    }
}
