//! Turns subtitles into those of MKV files: text becomes ASS, and files with
//! subtitles become tracks.

use std::path::{Path, PathBuf};

use subtitle_tracer::{AssWriter, Cue, Format, Options, TextFile, read_sup, read_vobsub};
use tracerforge_media::{Source, Stream, cues, is_text};
use tracerforge_shared::tools::read;

use crate::file::TrackInfo;
use crate::parts::Parts;
use crate::track::{Look, Sample, Track};

const SECOND: i64 = 1_000_000_000;

/// What the text has to fit to.
#[derive(Debug, Clone, Copy)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Pictures per second. Some files count in pictures.
    pub rate: f64,
}

/// A track, with its packets at the times of the source.
type Subtitles = (Track, Vec<Sample>);

/// Turns the text of a stream into ASS.
pub fn convert(
    path: &Path,
    stream: &Stream,
    picture: Picture,
    is_cancelled: impl Fn() -> bool,
) -> Result<Subtitles, String> {
    let mut source = Source::open(path).map_err(|error| error.to_string())?;
    let size = (picture.width, picture.height);
    let cues = cues(&mut source, stream, size, is_cancelled);
    let cues = cues.map_err(|trouble| trouble.what)?;
    if cues.is_empty() {
        return Err("there is no text in these subtitles".into());
    }
    Ok(ass(&cues, picture))
}

fn ass(cues: &[Cue], picture: Picture) -> Subtitles {
    let writer = AssWriter::new(picture.width, picture.height);
    let samples = cues.iter().enumerate().map(|(number, cue)| {
        let later = cues[number + 1..].iter().map(|next| next.start);
        let next = later.into_iter().find(|&start| start > cue.start);
        // Without an end, text stays until the next one, but not forever.
        let limit = cue.start.saturating_add(5 * SECOND);
        let end = cue
            .end
            .unwrap_or_else(|| next.map_or(limit, |next| next.min(limit)));
        sample(
            cue.start,
            end - cue.start,
            writer.packet(cue, number as u32).into_bytes(),
        )
    });
    // What is shown for no time would never be seen.
    let samples = samples.filter(|sample| sample.duration > 0).collect();
    let track = Track {
        config: Some(writer.header().into_bytes()),
        ..Track::new("S_TEXT/ASS", Look::Subtitle)
    };
    (track, samples)
}

fn sample(time: i64, duration: i64, data: Vec<u8>) -> Sample {
    Sample {
        time,
        duration,
        is_key: true,
        data,
        ..Sample::default()
    }
}

/// Moves subtitles to where they are in the finished file, in the order of
/// their times.
pub fn place(samples: &[Sample], parts: &Parts, delay: i64) -> Vec<Sample> {
    let mut placed = Vec::new();
    for known in samples {
        let time = known.time + delay;
        let at = |(time, duration)| sample(time, duration, known.data.clone());
        match known.duration {
            // These last until something else comes.
            0 => placed.extend(parts.place(time).map(|time| at((time, 0)))),
            duration => placed.extend(parts.pieces(time, duration).map(at)),
        }
    }
    placed.sort_by_key(|sample| sample.time);
    placed
}

/// A track from a file with subtitles.
struct FileTrack {
    codec: &'static str,
    language: Option<String>,
    name: Option<String>,
    subtitles: Subtitles,
}

/// Describes the tracks in a file with subtitles.
pub fn describe(path: &Path) -> Result<Vec<TrackInfo>, String> {
    // The numbers do not matter for this.
    let picture = Picture {
        width: 1920,
        height: 1080,
        rate: 25.0,
    };
    let (language, is_forced) = from_name(path);
    let tracks = open(path, picture)?;
    // VobSub has its pictures in a second file.
    let files = [path.to_owned(), path.with_extension("sub")];
    let is_pair = path
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case("idx"));
    let files = files.iter().take(1 + usize::from(is_pair));
    let bytes: u64 = files
        .filter_map(|file| Some(std::fs::metadata(file).ok()?.len()))
        .sum();
    let bytes = bytes / tracks.len().max(1) as u64;
    let tracks = tracks.into_iter().enumerate();
    Ok(tracks
        .map(|(index, track)| {
            (
                index,
                matches!(track.codec, "ASS" | "PGS" | "VobSub"),
                track,
            )
        })
        .map(|(index, stays, track)| TrackInfo {
            index,
            file: Some(path.to_string_lossy().into_owned()),
            kind: "subtitle",
            codec: track.codec.to_owned(),
            language: track
                .language
                .and_then(|code| long_code(&code))
                .or_else(|| language.clone()),
            name: track.name,
            is_default: false,
            is_forced,
            can_copy: stays,
            can_convert: !stays,
            fits_mp4: false,
            bytes: Some(bytes),
            packets: None,
            marks: Vec::new(),
            delay: 0,
        })
        .collect())
}

/// Reads a track of a file with subtitles.
pub fn from_file(path: &Path, index: usize, picture: Picture) -> Result<Subtitles, String> {
    let track = open(path, picture)?.into_iter().nth(index);
    Ok(track.ok_or("the file has changed")?.subtitles)
}

fn open(path: &Path, picture: Picture) -> Result<Vec<FileTrack>, String> {
    let data = read(path)?;
    let tracks = match Format::detect(&data) {
        Some(Format::Pgs) => vec![read_sup(&data).map_err(|error| error.to_string())?],
        Some(Format::VobSub) => {
            let (index, pictures) = pair(path);
            read_vobsub(&read(&index)?, &read(&pictures)?).map_err(|error| error.to_string())?
        }
        _ => return Ok(vec![text_file(&data, picture)?]),
    };
    let tracks: Vec<FileTrack> = tracks
        .into_iter()
        .map(|track| {
            let (codec, codec_id) = match track.format {
                Format::VobSub => ("VobSub", "S_VOBSUB"),
                _ => ("PGS", "S_HDMV/PGS"),
            };
            let packets = track.packets.into_iter();
            let samples = packets
                .map(|packet| sample(packet.start, packet.duration.unwrap_or(0), packet.data));
            let described = Track {
                config: Some(track.config).filter(|config| !config.is_empty()),
                ..Track::new(codec_id, Look::Subtitle)
            };
            FileTrack {
                codec,
                language: track.language,
                name: track.name,
                subtitles: (described, samples.collect()),
            }
        })
        .collect();
    match tracks.iter().any(|track| !track.subtitles.1.is_empty()) {
        true => Ok(tracks),
        false => Err("There are no subtitles in this file.".into()),
    }
}

/// The two files of VobSub, of which somebody chose one.
fn pair(path: &Path) -> (PathBuf, PathBuf) {
    let is_large = |name: &str| name.chars().any(char::is_uppercase);
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let (index, pictures) = match is_large(&ending) {
        true => ("IDX", "SUB"),
        false => ("idx", "sub"),
    };
    (path.with_extension(index), path.with_extension(pictures))
}

fn text_file(data: &[u8], picture: Picture) -> Result<FileTrack, String> {
    let track = |codec, language, subtitles| FileTrack {
        codec,
        language,
        name: None,
        subtitles,
    };
    if let Some(script) = script(&decoded(data)) {
        return Ok(track("ASS", None, script));
    }
    let mut options = Options::default();
    options.frame_rate = Some(picture.rate);
    let file = TextFile::parse(data, &options);
    let file = file.map_err(|_| "This is not a file with subtitles.")?;
    if file.cues.is_empty() || !is_text(file.format) {
        return Err("There is no text in this file.".into());
    }
    let language = file.cues.iter().find_map(|cue| cue.language.clone());
    let language = language.map(|code| code.split('-').next().unwrap_or_default().to_owned());
    let name = tracerforge_media::subtitle_name(file.format);
    Ok(track(name, language, ass(&file.cues, picture)))
}

/// The text of a file, which is Unicode or else Western European.
fn decoded(data: &[u8]) -> String {
    let wide = |data: &[u8], number: fn([u8; 2]) -> u16| {
        let numbers = data.as_chunks::<2>().0.iter().map(|&pair| number(pair));
        let letters = char::decode_utf16(numbers);
        letters
            .map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    match data {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => match str::from_utf8(data) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            Err(_) => data.iter().map(|&byte| char::from(byte)).collect(),
        },
    }
}

/// Reads an ASS or SSA file.
fn script(text: &str) -> Option<Subtitles> {
    let is_section = |line: &str, name: &str| line.trim().eq_ignore_ascii_case(name);
    let mut lines = text.lines();
    let mut head = String::new();
    let mut is_old = true;
    loop {
        let line = lines.next()?;
        if is_section(line, "[Events]") {
            break;
        }
        is_old &= !is_section(line, "[V4+ Styles]");
        head.push_str(line.trim_end());
        head.push('\n');
    }
    if !head.to_ascii_lowercase().contains("[script info]") {
        return None;
    }
    let first = if is_old { "Marked" } else { "Layer" };
    head.push_str(&format!(
        "[Events]\nFormat: {first}, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n"
    ));
    let mut names: Vec<String> = Vec::new();
    let usual = "layer,start,end,style,name,marginl,marginr,marginv,effect,text";
    let split = |line: &str| -> Vec<String> {
        let names = line.split(',');
        names.map(|name| name.trim().to_ascii_lowercase()).collect()
    };
    let mut samples = Vec::new();
    for line in lines {
        let line = line.trim_start();
        if line.starts_with('[') {
            break;
        }
        let Some((kind, rest)) = line.split_once(':') else {
            continue;
        };
        if kind.eq_ignore_ascii_case("Format") {
            names = split(rest);
        }
        if !kind.eq_ignore_ascii_case("Dialogue") {
            continue;
        }
        if names.is_empty() {
            names = split(usual);
        }
        // Only the text at the end can have commas.
        let values: Vec<&str> = rest.trim_start().splitn(names.len(), ',').collect();
        let value = |name: &str| {
            let place = names.iter().position(|known| known == name);
            place.and_then(|place| values.get(place).copied())
        };
        let times = value("start")
            .and_then(ass_time)
            .zip(value("end").and_then(ass_time));
        let (Some((start, end)), Some(text)) = (times, value("text")) else {
            continue;
        };
        if end <= start {
            continue;
        }
        let layer = value("layer").map_or("0", str::trim);
        let name = value("name").or(value("actor")).unwrap_or_default();
        let others = [
            value("style").unwrap_or("Default"),
            name,
            value("marginl").unwrap_or("0"),
            value("marginr").unwrap_or("0"),
            value("marginv").unwrap_or("0"),
            value("effect").unwrap_or_default(),
        ];
        let others = others.map(str::trim).join(",");
        let order = samples.len();
        let data = format!("{order},{layer},{others},{}", text.trim_end());
        samples.push(sample(start, end - start, data.into_bytes()));
    }
    let id = if is_old { "S_TEXT/SSA" } else { "S_TEXT/ASS" };
    let track = Track {
        config: Some(head.into_bytes()),
        ..Track::new(id, Look::Subtitle)
    };
    Some((track, samples))
}

/// Reads a time such as `0:01:02.34`.
fn ass_time(text: &str) -> Option<i64> {
    let mut parts = text.trim().splitn(3, ':');
    let mut whole = || parts.next()?.trim().parse::<u32>().ok();
    let (hours, minutes) = (whole()?, whole()?);
    let seconds: f64 = parts.next()?.trim().parse().ok()?;
    let seconds = f64::from(hours) * 3600.0 + f64::from(minutes) * 60.0 + seconds;
    // Whole milliseconds, because that is what MKV files have.
    Some((seconds * 1000.0).round() as i64 * 1_000_000)
}

/// Short and long codes of languages.
const LANGUAGES: [(&str, &str); 35] = [
    ("ar", "ara"),
    ("bg", "bul"),
    ("cs", "ces"),
    ("da", "dan"),
    ("de", "deu"),
    ("el", "ell"),
    ("en", "eng"),
    ("es", "spa"),
    ("fi", "fin"),
    ("fr", "fra"),
    ("he", "heb"),
    ("hi", "hin"),
    ("hr", "hrv"),
    ("hu", "hun"),
    ("id", "ind"),
    ("it", "ita"),
    ("ja", "jpn"),
    ("ko", "kor"),
    ("nb", "nor"),
    ("nl", "nld"),
    ("no", "nor"),
    ("pl", "pol"),
    ("pt", "por"),
    ("ro", "ron"),
    ("ru", "rus"),
    ("sk", "slk"),
    ("sl", "slv"),
    ("sr", "srp"),
    ("sv", "swe"),
    ("ta", "tam"),
    ("th", "tha"),
    ("tr", "tur"),
    ("uk", "ukr"),
    ("vi", "vie"),
    ("zh", "zho"),
];

fn long_code(code: &str) -> Option<String> {
    let code = code.to_ascii_lowercase();
    let mut known = LANGUAGES.iter();
    let long = known.find(|(short, long)| *short == code || *long == code);
    long.map(|(_, long)| (*long).to_owned())
}

/// The language in a name such as `Moonforge.hu.forced.srt`, and whether the
/// subtitles are forced.
pub fn from_name(path: &Path) -> (Option<String>, bool) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    // The first part is the title.
    let words: Vec<&str> = stem.split(['.', '_']).skip(1).collect();
    let language = words.iter().rev().take(3).find_map(|word| long_code(word));
    let is_forced = words.iter().any(|word| word.eq_ignore_ascii_case("forced"));
    (language, is_forced)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Picture = Picture {
        width: 1280,
        height: 720,
        rate: 25.0,
    };

    fn text(sample: &Sample) -> &str {
        str::from_utf8(&sample.data).unwrap()
    }

    #[test]
    fn reads_ass_files() {
        let file = "\u{feff}[Script Info]\r\nTitle: Moonforge\r\n\r\n[V4+ Styles]\r\nStyle: x\r\n\r\n\
            [Events]\r\nFormat: Layer, Start, End, Style, Actor, MarginL, MarginR, MarginV, Effect, Text\r\n\
            Comment: 0,0:00:00.00,0:00:01.00,x,,0,0,0,,no\r\n\
            Dialogue: 2,0:00:01.50,0:01:02.00,x,Calypso,0,0,10,,Hello, {\\i1}you\r\n";
        let track = text_file(file.as_bytes(), PICTURE).unwrap();
        let (described, samples) = track.subtitles;
        assert_eq!(described.codec_id, "S_TEXT/ASS");
        let head = String::from_utf8(described.config.unwrap()).unwrap();
        assert!(head.starts_with("[Script Info]\nTitle: Moonforge\n"));
        assert_eq!(samples.len(), 1);
        assert_eq!(text(&samples[0]), "0,2,x,Calypso,0,0,10,,Hello, {\\i1}you");
        assert_eq!(samples[0].time, 1_500_000_000);
        assert_eq!(samples[0].duration, 60_500_000_000);
    }

    #[test]
    fn reads_other_text() {
        let file = b"1\n00:00:01,000 --> 00:00:02,500\n<i>Whiplash</i>\n";
        let track = text_file(file, PICTURE).unwrap();
        assert_eq!(track.codec, "SRT");
        let samples = &track.subtitles.1;
        assert_eq!(text(&samples[0]), "0,0,Default,,0,0,0,,{\\i1}Whiplash");
        // The rate of the video tells when these are shown.
        let file = b"{25}{50}Whiplash\n{75}{100}Calypso\n";
        let track = text_file(file, PICTURE).unwrap();
        assert_eq!(track.subtitles.1[0].time, SECOND);
        assert!(text_file(b"nothing", PICTURE).is_err());
    }

    #[test]
    fn understands_names() {
        let of = |name: &str| from_name(Path::new(name));
        assert_eq!(of("Moonforge.hu.forced.srt"), (Some("hun".into()), true));
        assert_eq!(of("Moonforge.eng.srt"), (Some("eng".into()), false));
        assert_eq!(of("it.srt"), (None, false));
    }
}
