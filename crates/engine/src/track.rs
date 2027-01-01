//! What goes into the finished file.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use tracerforge_media::{AudioFormat, Color, Mastering, StreamDates, Tag};

/// A track of the finished file.
#[derive(Debug, Clone)]
pub struct Track {
    /// The name of the codec in MKV files.
    pub codec_id: String,
    /// What the decoder needs first, as MKV files have it.
    pub config: Option<Vec<u8>>,
    pub look: Look,
    pub name: Option<String>,
    pub language: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    /// Whether subtitles also tell what is heard besides speech.
    pub is_for_deaf: bool,
    pub is_commentary: bool,
    /// How much of the decoded sound comes before time 0, in nanoseconds.
    pub delay: i64,
    /// How much to decode after a jump before the sound is right.
    pub pre_roll: i64,
    /// Facts about this track alone. Only MKV files have them.
    pub tags: Vec<Tag>,
    /// Those of the source, if they are kept.
    pub dates: StreamDates,
}

impl Track {
    pub fn new(codec_id: &str, look: Look) -> Track {
        Track {
            codec_id: codec_id.to_owned(),
            config: None,
            look,
            name: None,
            language: None,
            is_default: false,
            is_forced: false,
            is_for_deaf: false,
            is_commentary: false,
            delay: 0,
            pre_roll: 0,
            tags: Vec::new(),
            dates: StreamDates::default(),
        }
    }
}

#[derive(Debug, Clone)]
#[expect(clippy::large_enum_variant, reason = "a file has only a few tracks")]
pub enum Look {
    Video(VideoLook),
    Audio(AudioFormat),
    Subtitle,
}

#[derive(Debug, Clone)]
pub struct VideoLook {
    pub width: u32,
    pub height: u32,
    pub pixel_aspect: (u32, u32),
    /// How far players turn the picture clockwise: 0, 90, 180 or 270 degrees.
    pub rotation: u32,
    /// Pictures per second, if that never changes.
    pub frame_rate: Option<(u32, u32)>,
    pub bits: u32,
    pub color: Color,
    /// Where the color samples are, as in MKV files: 1 is at the edge, 2 in the
    /// middle.
    pub chroma_place: Option<(u64, u64)>,
    pub mastering: Option<Mastering>,
    /// The kind of Dolby Vision, as files describe it.
    pub dolby_vision: Option<[u8; 24]>,
}

/// A packet of the finished file. Times are in nanoseconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sample {
    pub time: i64,
    /// When to decode it, if that is not when it is shown.
    pub decode_time: Option<i64>,
    pub duration: i64,
    pub is_key: bool,
    /// How much of the end of the sound is not meant to be heard.
    pub trim_end: i64,
    pub data: Vec<u8>,
}

/// Gives the packets of a track, in the order to decode them in.
pub type Samples = Box<dyn Iterator<Item = Result<Sample, String>>>;

/// Keeps packets in a file until everything else is ready.
pub struct Store {
    path: PathBuf,
    file: BufWriter<File>,
}

impl Store {
    pub fn create(path: &Path) -> io::Result<Store> {
        Ok(Store {
            path: path.to_owned(),
            file: BufWriter::new(File::create(path)?),
        })
    }

    pub fn write(&mut self, sample: &Sample) -> io::Result<()> {
        for number in [sample.time, sample.duration, sample.trim_end] {
            self.file.write_all(&number.to_le_bytes())?;
        }
        self.file
            .write_all(&(sample.data.len() as u32).to_le_bytes())?;
        self.file.write_all(&sample.data)
    }

    /// Gives back what was written. All of these packets are key packets.
    pub fn read(self) -> io::Result<Samples> {
        self.file.into_inner()?;
        let mut file = BufReader::new(File::open(self.path)?);
        let mut next = move || -> io::Result<Option<Sample>> {
            let mut head = [0; 28];
            match file.read_exact(&mut head) {
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
                result => result?,
            }
            let number =
                |at: usize| i64::from_le_bytes(head[at..at + 8].try_into().expect("8 bytes"));
            let size = u32::from_le_bytes(head[24..].try_into().expect("4 bytes"));
            let mut data = vec![0; size as usize];
            file.read_exact(&mut data)?;
            Ok(Some(Sample {
                time: number(0),
                decode_time: None,
                duration: number(8),
                is_key: true,
                trim_end: number(16),
                data,
            }))
        };
        Ok(Box::new(std::iter::from_fn(move || {
            next().map_err(|error| error.to_string()).transpose()
        })))
    }
}
