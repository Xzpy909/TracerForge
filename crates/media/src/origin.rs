//! What a file tells about its recording: when, where and with what.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::time::UNIX_EPOCH;

use mp4_tracer::{TagKind, TagValue};

use crate::source::Reader;
use crate::{Source, SourceError};

/// Seconds from 1904, where the time of MP4 files starts, to 1970.
const MP4_EPOCH: i64 = 2_082_844_800;

/// No header of a file is that long.
const LONGEST_MOVIE: u64 = 1 << 30;

/// What stays true when the video is encoded anew.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Origin {
    pub dates: Dates,
    /// The same for each stream. MKV files have none.
    pub streams: Vec<StreamDates>,
    pub facts: Vec<Fact>,
}

/// Seconds since 1970, in UTC.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dates {
    pub created: Option<i64>,
    pub modified: Option<i64>,
}

/// An MP4 file has dates for a track, and others for what is in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamDates {
    pub track: Dates,
    pub media: Dates,
}

/// Something else that the file says, such as the place or the camera.
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub kind: TagKind,
    /// The name in the source.
    pub name: String,
    pub value: TagValue,
}

/// Kinds with a name of their own in MKV files.
const KINDS: [(TagKind, &str); 23] = [
    (TagKind::Artist, "ARTIST"),
    (TagKind::AlbumArtist, "ALBUM_ARTIST"),
    (TagKind::Album, "ALBUM"),
    (TagKind::Composer, "COMPOSER"),
    (TagKind::Genre, "GENRE"),
    (TagKind::Date, "DATE_RELEASED"),
    (TagKind::Track, "TRACK"),
    (TagKind::Disc, "DISC"),
    (TagKind::Comment, "COMMENT"),
    (TagKind::Description, "DESCRIPTION"),
    (TagKind::LongDescription, "SYNOPSIS"),
    (TagKind::Copyright, "COPYRIGHT"),
    (TagKind::Lyrics, "LYRICS"),
    (TagKind::Keywords, "KEYWORDS"),
    (TagKind::Director, "DIRECTOR"),
    (TagKind::Producer, "PRODUCER"),
    (TagKind::Publisher, "PUBLISHER"),
    (TagKind::Show, "SHOW"),
    (TagKind::Season, "SEASON_NUMBER"),
    (TagKind::Episode, "EPISODE_SORT"),
    (TagKind::Location, "LOCATION"),
    (TagKind::Make, "MAKE"),
    (TagKind::Model, "MODEL"),
];

/// Ends of names that tell how the source was encoded, which is no longer true.
const OUTDATED: [&str; 16] = [
    // The dates of the file say it already.
    "CREATION_TIME",
    "TITLE",
    "ENCODER",
    "ENCODER_SETTINGS",
    "ENCODED_BY",
    "DATE_ENCODED",
    "ENCODING TOOL",
    "SOFTWARE",
    "BPS",
    "DURATION",
    "NUMBER_OF_FRAMES",
    "NUMBER_OF_BYTES",
    "MAJOR_BRAND",
    "MINOR_VERSION",
    "COMPATIBLE_BRANDS",
    "ITUNSMPB",
];

impl Fact {
    /// Reads a tag of an MKV file, or one that somebody typed.
    pub fn named(name: &str, value: &str) -> Fact {
        Fact::with(name.trim(), value.into())
    }

    fn with(name: &str, value: TagValue) -> Fact {
        let known = KINDS
            .iter()
            .find(|known| known.1.eq_ignore_ascii_case(name));
        Fact {
            kind: known.map_or(TagKind::Other, |known| known.0),
            name: name.to_owned(),
            value,
        }
    }

    /// What phones call it, such as `com.android.version`, if this is a name of
    /// that sort.
    pub fn long_name(&self) -> Option<String> {
        match self.kind {
            // Programs do not look for these under a short name.
            TagKind::Make => return Some("com.apple.quicktime.make".into()),
            TagKind::Model => return Some("com.apple.quicktime.model".into()),
            _ => {}
        }
        let is_long = self
            .name
            .get(..4)
            .is_some_and(|start| start.eq_ignore_ascii_case("com."));
        // MKV files have capitals.
        let is_shouted = !self.name.contains(|c: char| c.is_ascii_lowercase());
        is_long.then(|| match is_shouted {
            true => self.name.to_ascii_lowercase(),
            false => self.name.clone(),
        })
    }

    /// Its name in an MKV file.
    pub fn mkv_name(&self) -> String {
        let known = KINDS.iter().find(|known| known.0 == self.kind);
        match known {
            // The date of a recording has another meaning than that of a movie.
            Some(_) if self.kind == TagKind::Date && self.long_name().is_some() => {}
            Some((_, name)) => return (*name).to_owned(),
            None => {}
        }
        let own = self.name.rsplit(':').next().unwrap_or_default();
        own.trim_start_matches('©').to_uppercase()
    }

    /// Its name for people.
    pub fn label(&self) -> String {
        match (self.kind, self.long_name()) {
            (TagKind::Other, Some(name)) if name == "com.android.version" => {
                "Android version".into()
            }
            (TagKind::Other, Some(name)) => name,
            (TagKind::Date, Some(_)) => "Recorded".into(),
            _ => {
                let name = self.mkv_name().to_lowercase().replace('_', " ");
                let mut letters = name.chars();
                let first = letters.next().map(|letter| letter.to_uppercase());
                first.into_iter().flatten().chain(letters).collect()
            }
        }
    }

    /// The value in words. Pictures and unknown data have none.
    pub fn text(&self) -> Option<String> {
        Some(match &self.value {
            TagValue::Text(text) => text.clone(),
            TagValue::Integer(number) => number.to_string(),
            TagValue::Float(number) => number.to_string(),
            TagValue::NumberOf(number, 0) => number.to_string(),
            TagValue::NumberOf(number, count) => format!("{number}/{count}"),
            _ => return None,
        })
    }

    fn is_lasting(&self) -> bool {
        let is_about_file = matches!(
            self.kind,
            TagKind::Title | TagKind::Encoder | TagKind::Cover
        );
        let name = self.mkv_name();
        let is_outdated = OUTDATED
            .iter()
            .any(|&end| name == end || name.strip_suffix(end).is_some_and(|n| n.ends_with('.')));
        !is_about_file
            && !is_outdated
            && !name.starts_with("_STATISTICS")
            && self.text().is_some_and(|text| !text.is_empty())
    }
}

impl Source {
    /// Collects what does not depend on how the video is encoded.
    pub fn origin(&mut self) -> Result<Origin, SourceError> {
        let mut origin = match &self.reader {
            Reader::Mkv(file) => {
                let date = file
                    .info()
                    .date
                    .map(|date| match date.duration_since(UNIX_EPOCH) {
                        Ok(after) => after.as_secs() as i64,
                        Err(before) => -(before.duration().as_secs() as i64),
                    });
                Origin {
                    dates: Dates {
                        created: date,
                        modified: None,
                    },
                    streams: Vec::new(),
                    facts: Vec::new(),
                }
            }
            Reader::Mp4(file) => {
                let movie = read_movie(&mut File::open(&self.path)?)?;
                let movie = movie.map(|movie| movie.contents).unwrap_or_default();
                let (dates, tracks) = movie_dates(&movie);
                let streams = file.tracks().iter().map(|track| {
                    let found = tracks.iter().find(|(id, _)| *id == track.id());
                    found.map(|found| found.1).unwrap_or_default()
                });
                let facts = file.metadata().tags().iter().map(|tag| match tag.kind {
                    // Some programs write names of MKV files.
                    TagKind::Other => Fact::with(&tag.name, tag.value.clone()),
                    kind => Fact {
                        kind,
                        name: tag.name.clone(),
                        value: tag.value.clone(),
                    },
                });
                Origin {
                    dates,
                    streams: streams.collect(),
                    facts: facts.collect(),
                }
            }
            Reader::Other(_) | Reader::Bare(_) => Origin::default(),
        };
        if matches!(self.reader, Reader::Mkv(_)) {
            let tags = self.details()?.tags;
            origin.facts = tags
                .iter()
                .map(|tag| Fact::named(&tag.name, &tag.value))
                .collect();
        }
        origin.facts.retain(Fact::is_lasting);
        Ok(origin)
    }
}

/// The header of an MP4 file, a `moov` box.
pub struct Movie {
    /// Where the box starts in the file, and where it ends.
    pub start: u64,
    pub end: u64,
    pub contents: Vec<u8>,
}

/// Finds the header of an MP4 file.
pub fn read_movie(file: &mut (impl Read + Seek)) -> io::Result<Option<Movie>> {
    let length = file.seek(SeekFrom::End(0))?;
    let mut start = 0;
    while length - start >= 8 {
        file.seek(SeekFrom::Start(start))?;
        let mut head = [0; 8];
        file.read_exact(&mut head)?;
        let [a, b, c, d, kind @ ..] = head;
        let (size, head) = match u32::from_be_bytes([a, b, c, d]) {
            0 => (length - start, 8),
            1 if length - start >= 16 => {
                let mut size = [0; 8];
                file.read_exact(&mut size)?;
                (u64::from_be_bytes(size), 16)
            }
            size => (size.into(), 8),
        };
        if size < head {
            break;
        }
        let end = start.saturating_add(size).min(length);
        if &kind == b"moov" && size <= LONGEST_MOVIE {
            let mut contents = Vec::new();
            file.take(end - start - head).read_to_end(&mut contents)?;
            return Ok(Some(Movie {
                start,
                end,
                contents,
            }));
        }
        start = end;
    }
    Ok(None)
}

/// Goes through the boxes in another one: their types and contents.
pub fn boxes(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (&[a, b, c, d, w, x, y, z], rest) = data.split_first_chunk::<8>()?;
        let (size, rest) = match u32::from_be_bytes([a, b, c, d]) {
            0 => (rest.len(), rest),
            1 => {
                let (size, rest) = rest.split_first_chunk::<8>()?;
                let size = usize::try_from(u64::from_be_bytes(*size)).ok()?;
                (size.checked_sub(16)?, rest)
            }
            size => ((size as usize).checked_sub(8)?, rest),
        };
        let (contents, others) = rest.split_at(size.min(rest.len()));
        data = others;
        Some(([w, x, y, z], contents))
    })
}

/// The dates of the file, and those of each track with its number.
fn movie_dates(movie: &[u8]) -> (Dates, Vec<(u32, StreamDates)>) {
    let mut dates = Dates::default();
    let mut tracks = Vec::new();
    for (kind, contents) in boxes(movie) {
        match &kind {
            b"mvhd" => dates = read_dates(contents).map_or(dates, |read| read.0),
            b"trak" => {
                let mut id = 0;
                let mut found = StreamDates::default();
                for (kind, contents) in boxes(contents) {
                    if &kind == b"tkhd"
                        && let Some((dates, rest)) = read_dates(contents)
                    {
                        found.track = dates;
                        id = rest.first_chunk().map_or(0, |id| u32::from_be_bytes(*id));
                    }
                    if &kind == b"mdia" {
                        let header = boxes(contents).find(|(kind, _)| kind == b"mdhd");
                        let dates = header.and_then(|(_, contents)| read_dates(contents));
                        found.media = dates.unwrap_or_default().0;
                    }
                }
                tracks.push((id, found));
            }
            _ => {}
        }
    }
    (dates, tracks)
}

/// Reads the start of `mvhd`, `tkhd` or `mdhd`, and returns what follows too.
fn read_dates(contents: &[u8]) -> Option<(Dates, &[u8])> {
    let (head, rest) = contents.split_first_chunk::<4>()?;
    let (created, modified, rest) = if head[0] == 1 {
        let (created, rest) = rest.split_first_chunk()?;
        let (modified, rest) = rest.split_first_chunk()?;
        let read = |bytes: &[u8; 8]| i64::from_be_bytes(*bytes);
        (read(created), read(modified), rest)
    } else {
        let (created, rest) = rest.split_first_chunk()?;
        let (modified, rest) = rest.split_first_chunk()?;
        let read = |bytes: &[u8; 4]| u32::from_be_bytes(*bytes).into();
        (read(created), read(modified), rest)
    };
    // Nothing is known if it is 0, and damaged files can have anything.
    let known = |date: i64| (1..1 << 40).contains(&date).then(|| date - MP4_EPOCH);
    let dates = Dates {
        created: known(created),
        modified: known(modified),
    };
    Some((dates, rest))
}

/// Turns a date into that of an MP4 file, where 0 means unknown.
pub fn mp4_date(date: Option<i64>) -> u64 {
    let date = date.and_then(|date| u64::try_from(date.checked_add(MP4_EPOCH)?).ok());
    date.unwrap_or(0)
}

/// Writes a date such as `2020-02-03T04:05:06Z`.
pub fn date_text(date: i64) -> String {
    let (days, seconds) = (date.div_euclid(86400), date.rem_euclid(86400));
    // Years that start in March have their leap day at the end.
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_dates() {
        assert_eq!(date_text(0), "1970-01-01T00:00:00Z");
        assert_eq!(date_text(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(date_text(1_580_702_706), "2020-02-03T04:05:06Z");
        assert_eq!(date_text(-1), "1969-12-31T23:59:59Z");
        assert_eq!(mp4_date(Some(0)), 2_082_844_800);
        assert_eq!(mp4_date(None), 0);
    }

    #[test]
    fn names_facts() {
        let fact = |kind, name: &str| Fact {
            kind,
            name: name.into(),
            value: "14".into(),
        };
        let android = fact(TagKind::Other, "com.android.version");
        assert_eq!(android.mkv_name(), "COM.ANDROID.VERSION");
        let back = Fact::named(&android.mkv_name(), "14");
        assert_eq!(back.long_name().as_deref(), Some("com.android.version"));
        assert_eq!(android.label(), "Android version");
        assert_eq!(Fact::named("ALBUM_ARTIST", "").label(), "Album artist");
        assert_eq!(fact(TagKind::Location, "©xyz").mkv_name(), "LOCATION");
        assert_eq!(Fact::named("location", "").kind, TagKind::Location);
        let own = fact(TagKind::Other, "----:com.apple.iTunes:LABEL");
        assert_eq!((own.mkv_name().as_str(), own.long_name()), ("LABEL", None));
        let recorded = fact(TagKind::Date, "com.apple.quicktime.creationdate");
        assert_eq!(recorded.mkv_name(), "COM.APPLE.QUICKTIME.CREATIONDATE");
    }

    #[test]
    fn leaves_out_the_old_encoder() {
        for name in [
            "ENCODER",
            "encoder_settings",
            "BPS",
            "_STATISTICS_TAGS",
            "com.maker.software",
        ] {
            assert!(!Fact::named(name, "x").is_lasting(), "{name}");
        }
        assert!(Fact::named("COM.ANDROID.VERSION", "14").is_lasting());
        assert!(!Fact::named("COMMENT", "").is_lasting());
    }
}
