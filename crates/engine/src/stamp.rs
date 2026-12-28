//! Adds to a finished MP4 file what mp4-tracer cannot write: dates, and the
//! place and system of a recording where phones put them.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};

use mp4_tracer::{TagKind, TagValue};
use tracerforge_media::{Dates, Fact, StreamDates, boxes, mp4_date, read_movie};

use crate::track::Track;

/// Rewrites the header, which is the last thing in a new file, so nothing else
/// has to move.
pub fn put_origin(
    file: &mut File,
    tracks: &[Track],
    dates: Dates,
    facts: &[Fact],
) -> Result<(), String> {
    let streams: Vec<StreamDates> = tracks.iter().map(|track| track.dates).collect();
    let location = facts.iter().find(|fact| fact.kind == TagKind::Location);
    let location = location.and_then(Fact::text);
    let location = location.filter(|text| u16::try_from(text.len()).is_ok());
    let named = facts.iter().filter_map(|fact| {
        let name = fact.long_name()?;
        Some((name, data(&fact.value)?))
    });
    let named: Vec<(String, Vec<u8>)> = named.collect();
    let has_dates =
        dates != Dates::default() || streams.iter().any(|s| *s != StreamDates::default());
    if !has_dates && location.is_none() && named.is_empty() {
        return Ok(());
    }
    let movie = read_movie(file).map_err(|error| error.to_string())?;
    let length = file.metadata().map_err(|error| error.to_string())?.len();
    let movie = movie.filter(|movie| movie.end == length);
    let movie = movie.ok_or("the header of the new file is not at its end")?;
    let mut out = Vec::new();
    put_box(&mut out, b"moov", |out| {
        put_movie(out, &movie.contents, dates, &streams, location.as_deref());
        if !named.is_empty() {
            put_box(out, b"meta", |out| put_named(out, &named));
        }
    });
    // The new header is at least as long as the old one.
    file.seek(SeekFrom::Start(movie.start))
        .and_then(|_| file.write_all(&out))
        .map_err(|error| error.to_string())
}

fn put_box(out: &mut Vec<u8>, kind: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend([0; 4]);
    out.extend(kind);
    fill(out);
    let size = (out.len() - start) as u32;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

/// Copies the contents of the header with the dates and the place filled in.
fn put_movie(
    out: &mut Vec<u8>,
    movie: &[u8],
    dates: Dates,
    streams: &[StreamDates],
    location: Option<&str>,
) {
    let mut streams = streams.iter();
    let mut location = location;
    for (kind, contents) in boxes(movie) {
        put_box(out, &kind, |out| match &kind {
            b"mvhd" => put_dated(out, contents, dates),
            b"trak" => {
                // The names of chapters are a track too, which has no dates.
                let known = streams.next().copied().unwrap_or_default();
                let or_all = |own: Dates| if own == Dates::default() { dates } else { own };
                for (kind, contents) in boxes(contents) {
                    put_box(out, &kind, |out| match &kind {
                        b"tkhd" => put_dated(out, contents, or_all(known.track)),
                        b"mdia" => {
                            for (kind, contents) in boxes(contents) {
                                put_box(out, &kind, |out| match &kind {
                                    b"mdhd" => put_dated(out, contents, or_all(known.media)),
                                    _ => out.extend(contents),
                                });
                            }
                        }
                        _ => out.extend(contents),
                    });
                }
            }
            b"udta" => {
                out.extend(contents);
                location
                    .take()
                    .into_iter()
                    .for_each(|text| put_location(out, text));
            }
            _ => out.extend(contents),
        });
    }
    if let Some(location) = location {
        put_box(out, b"udta", |out| put_location(out, location));
    }
}

/// Copies `mvhd`, `tkhd` or `mdhd` with other dates.
fn put_dated(out: &mut Vec<u8>, contents: &[u8], dates: Dates) {
    let start = out.len();
    out.extend(contents);
    let is_long = contents.first() == Some(&1);
    for (place, date) in [dates.created, dates.modified].into_iter().enumerate() {
        let date = mp4_date(date);
        let bytes = match is_long {
            true => date.to_be_bytes().to_vec(),
            // Enough until 2040.
            false => u32::try_from(date).unwrap_or(0).to_be_bytes().to_vec(),
        };
        let place = start + 4 + place * bytes.len();
        if let Some(old) = out.get_mut(place..place + bytes.len()) {
            old.copy_from_slice(&bytes);
        }
    }
}

/// The place in the way of Android, which galleries look for.
fn put_location(out: &mut Vec<u8>, text: &str) {
    put_box(out, b"\xa9xyz", |out| {
        out.extend((text.len() as u16).to_be_bytes());
        // English, as phones say.
        out.extend(0x15c7u16.to_be_bytes());
        out.extend(text.bytes());
    });
}

/// The type and the bytes of a value.
fn data(value: &TagValue) -> Option<Vec<u8>> {
    let (kind, bytes) = match value {
        TagValue::Text(text) => (1u32, text.clone().into_bytes()),
        TagValue::Integer(number) => match i32::try_from(*number) {
            Ok(short) => (67, short.to_be_bytes().to_vec()),
            Err(_) => (74, number.to_be_bytes().to_vec()),
        },
        TagValue::Float(number) => match *number as f32 {
            short if f64::from(short) == *number => (23, short.to_be_bytes().to_vec()),
            _ => (24, number.to_be_bytes().to_vec()),
        },
        _ => return None,
    };
    let mut out = kind.to_be_bytes().to_vec();
    out.extend([0; 4]);
    out.extend(bytes);
    Some(out)
}

/// The contents of a `meta` box with names such as `com.android.version`.
fn put_named(out: &mut Vec<u8>, facts: &[(String, Vec<u8>)]) {
    put_box(out, b"hdlr", |out| {
        out.extend([0; 8]);
        out.extend(b"mdta");
        out.extend([0; 13]);
    });
    put_box(out, b"keys", |out| {
        out.extend([0; 4]);
        out.extend((facts.len() as u32).to_be_bytes());
        for (name, _) in facts {
            put_box(out, b"mdta", |out| out.extend(name.bytes()));
        }
    });
    put_box(out, b"ilst", |out| {
        for (number, (_, value)) in (1u32..).zip(facts) {
            put_box(out, &number.to_be_bytes(), |out| {
                put_box(out, b"data", |out| out.extend(value));
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use mp4_tracer::{Codec, Format, Metadata, Reader, SampleDescription, SampleInfo};
    use mp4_tracer::{TrackSettings, Writer};
    use tracerforge_media::{Source, StreamKind};

    use super::*;
    use crate::track::{Look, Track};

    #[test]
    fn a_reader_finds_the_origin() {
        let path = std::env::temp_dir().join(format!("tracerforge {}.mp4", std::process::id()));
        let mut options = File::options();
        let options = options.read(true).write(true).create(true).truncate(true);
        let mut writer = Writer::new(options.open(&path).unwrap(), Format::Mp4).unwrap();
        let config = [0x81, 0, 0x0c, 0];
        let description = SampleDescription::for_video(Codec::Av1, &config, 320, 180);
        let settings = TrackSettings::new(24, description).with_rotation(90);
        writer.add_track(settings).unwrap();
        let mut metadata = Metadata::new();
        metadata.add(TagKind::Title, "Moonforge");
        writer.set_metadata(metadata);
        writer
            .write_sample(0, SampleInfo::new(0, 1), &[1, 2, 3])
            .unwrap();
        let mut file = writer.finish().unwrap();

        let at = |created, modified| Dates {
            created: Some(created),
            modified: Some(modified),
        };
        let dates = StreamDates {
            track: at(1_580_702_707, 1_580_702_708),
            media: at(1_580_702_709, 1_580_702_710),
        };
        let track = Track {
            dates,
            ..Track::new("V_AV1", Look::Subtitle)
        };
        let mut rate = Fact::named("com.android.capture.fps", "");
        rate.value = TagValue::Float(30.0);
        let facts = [
            Fact::named("LOCATION", "+27.5000+086.5000/"),
            Fact::named("COM.ANDROID.VERSION", "14"),
            rate,
        ];
        let all = at(1_580_702_705, 1_580_702_706);
        put_origin(&mut file, &[track], all, &facts).unwrap();
        drop(file);

        let mut source = Source::open(&path).unwrap();
        let origin = source.origin().unwrap();
        let mut reader = Reader::open(File::open(&path).unwrap()).unwrap();
        let sample = reader.next_packet().unwrap().unwrap().data;
        std::fs::remove_file(&path).unwrap();
        assert_eq!((origin.dates, origin.streams), (all, vec![dates]));
        let find = |name: &str| {
            let fact = origin.facts.iter().find(|fact| fact.name == name);
            fact.map(|fact| fact.value.clone())
        };
        assert_eq!(find("©xyz"), Some("+27.5000+086.5000/".into()));
        assert_eq!(find("com.android.version"), Some("14".into()));
        assert_eq!(find("com.android.capture.fps"), Some(TagValue::Float(30.0)));
        assert_eq!(reader.metadata().text(TagKind::Title), Some("Moonforge"));
        assert_eq!(sample, [1, 2, 3]);
        let stream = &source.streams()[0];
        assert_eq!(stream.kind, StreamKind::Video);
        assert_eq!(stream.video.as_ref().unwrap().rotation, 90);
    }
}
