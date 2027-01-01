//! Writes MKV files.

use std::io::{self, Seek, SeekFrom, Write};

use tracerforge_media::{Chapter, Dates, Origin, Tag, date_text};

use crate::hdr::dolby_box;
use crate::track::{Look, Sample, Track};

/// All times in the file are in milliseconds.
const SCALE: i64 = 1_000_000;

/// A cluster ends after so many milliseconds or bytes.
const CLUSTER_TIME: i64 = 5000;
const CLUSTER_SIZE: usize = 8 << 20;

/// Space for the table of contents at the start.
const SEEK_ROOM: usize = 160;

/// What a file has besides its tracks.
#[derive(Debug, Clone, Default)]
pub struct Extras {
    pub title: Option<String>,
    pub chapters: Vec<Chapter>,
    pub tags: Vec<Tag>,
    /// What is kept of the source.
    pub origin: Origin,
    pub attachments: Vec<File>,
}

/// A file to put inside.
#[derive(Debug, Clone)]
pub struct File {
    pub name: String,
    pub media_type: String,
    pub description: Option<String>,
    pub data: Vec<u8>,
}

pub struct MkvWriter<W: Write + Seek> {
    out: W,
    /// The place that all others are relative to.
    start: u64,
    /// Where the length of everything goes.
    duration_place: u64,
    tracks: Vec<TrackState>,
    cluster: Option<Cluster>,
    /// Which elements are where.
    contents: Vec<(u32, u64)>,
    cues: Vec<Cue>,
    /// In nanoseconds.
    end: i64,
}

struct TrackState {
    is_video: bool,
    is_subtitle: bool,
    /// Whether each block says how long it lasts, because the track does not.
    has_durations: bool,
    /// What the times in the file have in addition.
    delay: i64,
    /// When the last block starts, in milliseconds.
    last: Option<i64>,
}

struct Cluster {
    /// In milliseconds.
    time: i64,
    data: Vec<u8>,
}

struct Cue {
    time: i64,
    track: usize,
    cluster: u64,
    /// The place inside the cluster.
    relative: u64,
}

fn put_id(out: &mut Vec<u8>, id: u32) {
    let bytes = id.to_be_bytes();
    out.extend(&bytes[id.leading_zeros() as usize / 8..]);
}

fn put_size(out: &mut Vec<u8>, size: u64) {
    // A size with only ones stands for unknown.
    let length = (1..=8).find(|&length| size < (1 << (7 * length)) - 1);
    let length = length.unwrap_or(8);
    let marked = size | 1 << (7 * length);
    out.extend(&marked.to_be_bytes()[8 - length as usize..]);
}

fn put_bytes(out: &mut Vec<u8>, id: u32, data: &[u8]) {
    put_id(out, id);
    put_size(out, data.len() as u64);
    out.extend(data);
}

fn put_text(out: &mut Vec<u8>, id: u32, text: &str) {
    put_bytes(out, id, text.as_bytes());
}

fn put_number(out: &mut Vec<u8>, id: u32, value: u64) {
    let bytes = value.to_be_bytes();
    let unused = (value.leading_zeros() as usize / 8).min(7);
    put_bytes(out, id, &bytes[unused..]);
}

fn put_float(out: &mut Vec<u8>, id: u32, value: f64) {
    put_bytes(out, id, &value.to_be_bytes());
}

fn put_master(out: &mut Vec<u8>, id: u32, fill: impl FnOnce(&mut Vec<u8>)) {
    let mut contents = Vec::new();
    fill(&mut contents);
    put_bytes(out, id, &contents);
}

/// A number for something, that stays the same when the job runs again.
fn uid(kind: u64, index: usize) -> u64 {
    let mixed = (kind << 32 | (index as u64 + 1)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (mixed ^ mixed >> 29) >> 8 | 1
}

/// Rounds nanoseconds to milliseconds.
fn milliseconds(time: i64) -> i64 {
    (time + SCALE / 2).div_euclid(SCALE)
}

const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_a966;
const TRACKS: u32 = 0x1654_ae6b;
const CHAPTERS: u32 = 0x1043_a770;
const TAGS: u32 = 0x1254_c367;
const ATTACHMENTS: u32 = 0x1941_a469;
const CUES: u32 = 0x1c53_bb6b;
const CLUSTER: u32 = 0x1f43_b675;
const VOID: u32 = 0xec;

impl<W: Write + Seek> MkvWriter<W> {
    /// Writes everything that comes before the sound and the pictures.
    pub fn new(mut out: W, tracks: &[Track], extras: &Extras) -> io::Result<MkvWriter<W>> {
        let mut head = Vec::new();
        put_master(&mut head, 0x1a45_dfa3, |out| {
            put_number(out, 0x4286, 1);
            put_number(out, 0x42f7, 1);
            put_number(out, 0x42f2, 4);
            put_number(out, 0x42f3, 8);
            put_text(out, 0x4282, "matroska");
            put_number(out, 0x4287, 4);
            put_number(out, 0x4285, 2);
        });
        put_id(&mut head, SEGMENT);
        // Unknown until the end.
        head.extend([0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        let start = head.len();
        put_void(&mut head, SEEK_ROOM);

        let mut contents = Vec::new();
        contents.push((INFO, (head.len() - start) as u64));
        put_master(&mut head, INFO, |out| {
            put_number(out, 0x2ad7b1, SCALE as u64);
            // Always the first float, so that it is easy to find below.
            put_float(out, 0x4489, 0.0);
            let date = extras.origin.dates.created;
            // Nanoseconds since 2001.
            let date = date.and_then(|date| (date - 978_307_200).checked_mul(1_000_000_000));
            if let Some(date) = date {
                put_bytes(out, 0x4461, &date.to_be_bytes());
            }
            let program = concat!("TracerForge ", env!("CARGO_PKG_VERSION"));
            put_text(out, 0x4d80, program);
            put_text(out, 0x5741, program);
            if let Some(title) = extras.title.as_ref().filter(|title| !title.is_empty()) {
                put_text(out, 0x7ba9, title);
            }
        });
        let info = contents[0].1 as usize + start;
        let duration = head[info..]
            .windows(3)
            .position(|bytes| bytes == [0x44, 0x89, 0x88]);
        let duration_place = info + duration.expect("the info was just written") + 3;

        contents.push((TRACKS, (head.len() - start) as u64));
        put_master(&mut head, TRACKS, |out| {
            for (index, track) in tracks.iter().enumerate() {
                put_master(out, 0xae, |out| put_track(out, index, track));
            }
        });
        if !extras.chapters.is_empty() {
            contents.push((CHAPTERS, (head.len() - start) as u64));
            put_chapters(&mut head, &extras.chapters);
        }
        let tags = file_tags(extras);
        let track_tags: Vec<Vec<Tag>> = tracks.iter().map(track_tags).collect();
        if !tags.is_empty() || track_tags.iter().any(|tags| !tags.is_empty()) {
            contents.push((TAGS, (head.len() - start) as u64));
            put_master(&mut head, TAGS, |out| {
                put_tags(out, None, &tags);
                for (index, tags) in track_tags.iter().enumerate() {
                    put_tags(out, Some(index), tags);
                }
            });
        }
        if !extras.attachments.is_empty() {
            contents.push((ATTACHMENTS, (head.len() - start) as u64));
            put_attachments(&mut head, &extras.attachments);
        }
        out.write_all(&head)?;
        let tracks = tracks.iter().map(|track| TrackState {
            is_video: matches!(track.look, Look::Video(_)),
            is_subtitle: matches!(track.look, Look::Subtitle),
            has_durations: match &track.look {
                Look::Video(video) => video.frame_rate.is_none(),
                Look::Audio(_) => false,
                Look::Subtitle => true,
            },
            delay: track.delay,
            last: None,
        });
        Ok(MkvWriter {
            out,
            start: start as u64,
            duration_place: duration_place as u64,
            tracks: tracks.collect(),
            cluster: None,
            contents,
            cues: Vec::new(),
            end: 0,
        })
    }

    /// Writes the next sample. They have to come in the order to decode them
    /// in, and close to those of the other tracks from the same time.
    pub fn write(&mut self, track: usize, sample: &Sample) -> io::Result<()> {
        let state = &mut self.tracks[track];
        let time = milliseconds(sample.time + state.delay).max(0);
        let (is_video, is_subtitle) = (state.is_video, state.is_subtitle);
        // MP4 files have sound before the start that is not meant to be heard. At the
        // start of an MKV file it would make everything after it late.
        let end = sample.time + state.delay + sample.duration;
        if !is_video && !is_subtitle && sample.time + state.delay < 0 && end <= 0 {
            return Ok(());
        }
        // Without one, subtitles last until the next ones. Some programs leave
        // out pictures that do not have one.
        let duration = (state.has_durations && sample.duration > 0).then(|| {
            let end = match is_subtitle {
                true => time + milliseconds(sample.duration),
                // Up to where the next picture starts, which is rounded too.
                false => milliseconds(sample.time + state.delay + sample.duration),
            };
            (end - time).max(1)
        });
        let previous = state.last.replace(time);
        let has_video = self.tracks.iter().any(|track| track.is_video);
        let is_full = self.cluster.as_ref().is_some_and(|cluster| {
            let distance = time - cluster.time;
            // Jumping to a key picture works best at the start of a cluster.
            is_video && sample.is_key && distance > 0
                || !(-30_000..=30_000).contains(&distance)
                || distance > CLUSTER_TIME && !(has_video && !is_video)
                || cluster.data.len() > CLUSTER_SIZE
        });
        if is_full {
            self.end_cluster()?;
        }
        if self.cluster.is_none() {
            let mut data = Vec::new();
            put_number(&mut data, 0xe7, time as u64);
            self.cluster = Some(Cluster { time, data });
        }
        let cluster_place = self.out.stream_position()? - self.start;
        let cluster = self.cluster.as_mut().expect("there is one now");
        if sample.is_key
            && (is_video || !has_video && self.cues.last().is_none_or(|cue| cue.time + 1000 < time))
        {
            self.cues.push(Cue {
                time,
                track,
                cluster: cluster_place,
                relative: cluster.data.len() as u64,
            });
        }
        let mut block = Vec::with_capacity(sample.data.len() + 4);
        put_size(&mut block, track as u64 + 1);
        block.extend(((time - cluster.time) as i16).to_be_bytes());
        // A block in a group is a key picture if it refers to no other.
        let needs_group = is_subtitle || duration.is_some() || sample.trim_end > 0;
        block.push(if sample.is_key && !needs_group {
            0x80
        } else {
            0
        });
        block.extend(&sample.data);
        if needs_group {
            put_master(&mut cluster.data, 0xa0, |out| {
                put_bytes(out, 0xa1, &block);
                if let Some(duration) = duration {
                    put_number(out, 0x9b, duration as u64);
                }
                if let Some(previous) = previous.filter(|_| !sample.is_key) {
                    put_bytes(out, 0xfb, &(previous - time).to_be_bytes());
                }
                if sample.trim_end > 0 {
                    put_bytes(out, 0x75a2, &sample.trim_end.to_be_bytes());
                }
            });
        } else {
            put_bytes(&mut cluster.data, 0xa3, &block);
        }
        self.end = self
            .end
            .max(sample.time + sample.duration - sample.trim_end);
        Ok(())
    }

    fn end_cluster(&mut self) -> io::Result<()> {
        if let Some(cluster) = self.cluster.take() {
            let mut head = Vec::new();
            put_id(&mut head, CLUSTER);
            put_size(&mut head, cluster.data.len() as u64);
            self.out.write_all(&head)?;
            self.out.write_all(&cluster.data)?;
        }
        Ok(())
    }

    /// Writes the index, and fills in what was not known at the start.
    pub fn finish(mut self) -> io::Result<W> {
        self.end_cluster()?;
        if !self.cues.is_empty() {
            let mut out = Vec::new();
            self.contents
                .push((CUES, self.out.stream_position()? - self.start));
            put_master(&mut out, CUES, |out| {
                for cue in &self.cues {
                    put_master(out, 0xbb, |out| {
                        put_number(out, 0xb3, cue.time as u64);
                        put_master(out, 0xb7, |out| {
                            put_number(out, 0xf7, cue.track as u64 + 1);
                            put_number(out, 0xf1, cue.cluster);
                            put_number(out, 0xf0, cue.relative);
                        });
                    });
                }
            });
            self.out.write_all(&out)?;
        }
        let end = self.out.stream_position()?;
        self.out.seek(SeekFrom::Start(self.start - 7))?;
        self.out.write_all(&(end - self.start).to_be_bytes()[1..])?;

        let mut seek_head = Vec::new();
        put_master(&mut seek_head, 0x114d_9b74, |out| {
            for &(id, place) in &self.contents {
                put_master(out, 0x4dbb, |out| {
                    put_bytes(out, 0x53ab, &id.to_be_bytes());
                    put_number(out, 0x53ac, place);
                });
            }
        });
        let rest = SEEK_ROOM - seek_head.len();
        put_void(&mut seek_head, rest);
        self.out.write_all(&seek_head)?;

        self.out.seek(SeekFrom::Start(self.duration_place))?;
        let duration = self.end as f64 / SCALE as f64;
        self.out.write_all(&duration.to_be_bytes())?;
        self.out.seek(SeekFrom::Start(end))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Fills some space, of 9 bytes or more.
fn put_void(out: &mut Vec<u8>, size: usize) {
    put_id(out, VOID);
    out.extend((1 << 56 | (size as u64 - 9)).to_be_bytes());
    out.resize(out.len() + size - 9, 0);
}

fn put_language(out: &mut Vec<u8>, language: Option<&str>) {
    let language = language
        .filter(|language| !language.is_empty())
        .unwrap_or("und");
    if language.len() == 3 {
        put_text(out, 0x22b59c, language);
    } else {
        put_text(out, 0x22b59c, "und");
        put_text(out, 0x22b59d, language);
    }
}

fn put_track(out: &mut Vec<u8>, index: usize, track: &Track) {
    put_number(out, 0xd7, index as u64 + 1);
    put_number(out, 0x73c5, uid(1, index));
    put_number(
        out,
        0x83,
        match track.look {
            Look::Video(_) => 1,
            Look::Audio(_) => 2,
            Look::Subtitle => 17,
        },
    );
    put_number(out, 0x9c, 0);
    put_number(out, 0x88, track.is_default.into());
    put_number(out, 0x55aa, track.is_forced.into());
    for (id, is_set) in [(0x55ab, track.is_for_deaf), (0x55af, track.is_commentary)] {
        if is_set {
            put_number(out, id, 1);
        }
    }
    if let Some(name) = track.name.as_ref().filter(|name| !name.is_empty()) {
        put_text(out, 0x536e, name);
    }
    put_language(out, track.language.as_deref());
    put_text(out, 0x86, &track.codec_id);
    if let Some(config) = &track.config {
        put_bytes(out, 0x63a2, config);
    }
    if track.delay > 0 {
        put_number(out, 0x56aa, track.delay as u64);
    }
    if track.pre_roll > 0 {
        put_number(out, 0x56bb, track.pre_roll as u64);
    }
    match &track.look {
        Look::Video(video) => {
            if let Some((n, d)) = video.frame_rate {
                let duration = 1e9 * f64::from(d) / f64::from(n);
                put_number(out, 0x23e383, duration.round() as u64);
            }
            put_master(out, 0xe0, |out| {
                put_number(out, 0x9a, 2);
                put_number(out, 0xb0, video.width.into());
                put_number(out, 0xba, video.height.into());
                let (n, d) = video.pixel_aspect;
                let width = f64::from(video.width) * f64::from(n) / f64::from(d.max(1));
                put_number(out, 0x54b0, width.round().max(1.0) as u64);
                put_number(out, 0x54ba, video.height.into());
                put_master(out, 0x55b0, |out| put_colour(out, video));
                if video.rotation != 0 {
                    // Counter-clockwise, from -180 to 180.
                    let turn = f64::from(video.rotation);
                    let roll = if turn > 180.0 { 360.0 - turn } else { -turn };
                    put_master(out, 0x7670, |out| {
                        put_number(out, 0x7671, 0);
                        put_float(out, 0x7675, roll);
                    });
                }
            });
            if let Some(config) = &video.dolby_vision {
                put_master(out, 0x41e4, |out| {
                    put_text(out, 0x41a4, "Dolby Vision configuration");
                    let kind = u32::from_be_bytes(dolby_box(config));
                    put_number(out, 0x41e7, kind.into());
                    put_bytes(out, 0x41ed, config);
                });
            }
        }
        Look::Audio(audio) => put_master(out, 0xe1, |out| {
            put_float(out, 0xb5, audio.sample_rate.into());
            put_number(out, 0x9f, audio.channels.into());
            if let Some(bits) = audio.bits {
                put_number(out, 0x6264, bits.into());
            }
        }),
        Look::Subtitle => {}
    }
}

fn put_colour(out: &mut Vec<u8>, video: &crate::track::VideoLook) {
    let color = video.color;
    put_number(out, 0x55b1, color.matrix.into());
    put_number(out, 0x55b2, video.bits.into());
    if let Some((x, y)) = video.chroma_place {
        put_number(out, 0x55b7, x);
        put_number(out, 0x55b8, y);
    }
    put_number(
        out,
        0x55b9,
        color.full_range.map_or(0, |is_full| 1 + u64::from(is_full)),
    );
    put_number(out, 0x55ba, color.transfer.into());
    put_number(out, 0x55bb, color.primaries.into());
    let Some(mastering) = &video.mastering else {
        return;
    };
    if let Some((pixel, average)) = mastering.content_light {
        put_number(out, 0x55bc, pixel);
        put_number(out, 0x55bd, average);
    }
    put_master(out, 0x55d0, |out| {
        for (index, (x, y)) in mastering.primaries.into_iter().flatten().enumerate() {
            put_float(out, 0x55d1 + 2 * index as u32, x);
            put_float(out, 0x55d2 + 2 * index as u32, y);
        }
        if let Some((x, y)) = mastering.white_point {
            put_float(out, 0x55d7, x);
            put_float(out, 0x55d8, y);
        }
        if let Some((low, high)) = mastering.luminance {
            put_float(out, 0x55d9, high);
            put_float(out, 0x55da, low);
        }
    });
}

fn put_chapters(out: &mut Vec<u8>, chapters: &[Chapter]) {
    put_master(out, CHAPTERS, |out| {
        put_master(out, 0x45b9, |out| {
            put_number(out, 0x45bc, uid(2, 0));
            put_number(out, 0x45db, 1);
            for (index, chapter) in chapters.iter().enumerate() {
                put_master(out, 0xb6, |out| {
                    put_number(out, 0x73c4, uid(3, index));
                    put_number(out, 0x91, chapter.start.max(0) as u64);
                    if let Some(end) = chapter.end {
                        put_number(out, 0x92, end.max(0) as u64);
                    }
                    put_master(out, 0x80, |out| {
                        put_text(out, 0x85, &chapter.name);
                        put_text(out, 0x437c, "und");
                    });
                });
            }
        });
    });
}

/// Facts about the whole file. MKV files only have a place for one date.
fn file_tags(extras: &Extras) -> Vec<Tag> {
    let facts = extras.origin.facts.iter().filter_map(|fact| {
        Some(Tag {
            name: fact.mkv_name(),
            value: fact.text()?,
        })
    });
    let dates = Dates {
        created: None,
        ..extras.origin.dates
    };
    let tags = extras.tags.iter().cloned();
    tags.chain(facts).chain(date_tags(dates)).collect()
}

fn track_tags(track: &Track) -> Vec<Tag> {
    let tags = track.tags.iter().cloned();
    tags.chain(date_tags(track.dates.track)).collect()
}

/// Dates as tags, with the names that FFmpeg uses too.
fn date_tags(dates: Dates) -> impl Iterator<Item = Tag> {
    let dates = [
        ("CREATION_TIME", dates.created),
        ("MODIFICATION_TIME", dates.modified),
    ];
    dates.into_iter().filter_map(|(name, date)| {
        Some(Tag {
            name: name.into(),
            value: date_text(date?),
        })
    })
}

/// Writes facts about a track, or about the whole file.
fn put_tags(out: &mut Vec<u8>, track: Option<usize>, tags: &[Tag]) {
    if tags.is_empty() {
        return;
    }
    put_master(out, 0x7373, |out| {
        put_master(out, 0x63c0, |out| {
            put_number(out, 0x68ca, 50);
            if let Some(index) = track {
                put_number(out, 0x63c5, uid(1, index));
            }
        });
        for tag in tags {
            put_master(out, 0x67c8, |out| {
                put_text(out, 0x45a3, &tag.name);
                put_text(out, 0x447a, "und");
                put_text(out, 0x4487, &tag.value);
            });
        }
    });
}

fn put_attachments(out: &mut Vec<u8>, files: &[File]) {
    put_master(out, ATTACHMENTS, |out| {
        for (index, file) in files.iter().enumerate() {
            put_master(out, 0x61a7, |out| {
                if let Some(description) = &file.description {
                    put_text(out, 0x467e, description);
                }
                put_text(out, 0x466e, &file.name);
                put_text(out, 0x4660, &file.media_type);
                put_number(out, 0x46ae, uid(4, index));
                put_bytes(out, 0x465c, &file.data);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use mkv_tracer::MkvFile;
    use std::time::{Duration, UNIX_EPOCH};

    use tracerforge_media::{AudioFormat, Color, Fact, Mastering};

    use super::*;
    use crate::track::VideoLook;

    #[test]
    fn writes_sizes() {
        let size = |size| {
            let mut out = Vec::new();
            put_size(&mut out, size);
            out
        };
        assert_eq!(size(0), [0x80]);
        assert_eq!(size(126), [0xfe]);
        assert_eq!(size(127), [0x40, 127]);
        assert_eq!(size(16383), [0x20, 0x3f, 0xff]);
    }

    #[test]
    fn a_reader_finds_everything() {
        let video = Track {
            tags: vec![Tag {
                name: "ENCODER".into(),
                value: "av1-tracer".into(),
            }],
            look: Look::Video(VideoLook {
                width: 1920,
                height: 800,
                pixel_aspect: (1, 1),
                rotation: 270,
                frame_rate: Some((24, 1)),
                bits: 10,
                color: Color {
                    primaries: 9,
                    transfer: 16,
                    matrix: 9,
                    full_range: Some(false),
                },
                chroma_place: Some((1, 2)),
                mastering: Some(Mastering {
                    primaries: Some([(0.68, 0.32), (0.265, 0.69), (0.15, 0.06)]),
                    white_point: Some((0.3127, 0.329)),
                    luminance: Some((0.005, 1000.0)),
                    content_light: Some((900, 300)),
                }),
                dolby_vision: None,
            }),
            ..Track::new("V_AV1", Look::Subtitle)
        };
        let audio = Track {
            language: Some("jpn".into()),
            name: Some("Stereo".into()),
            delay: 6_500_000,
            pre_roll: 80_000_000,
            is_default: true,
            ..Track::new(
                "A_OPUS",
                Look::Audio(AudioFormat {
                    sample_rate: 48000,
                    channels: 2,
                    bits: None,
                }),
            )
        };
        let text = Track {
            language: Some("pt-BR".into()),
            is_forced: true,
            is_for_deaf: true,
            ..Track::new("S_TEXT/UTF8", Look::Subtitle)
        };
        let extras = Extras {
            title: Some("Moonforge".into()),
            chapters: vec![
                Chapter {
                    start: 0,
                    end: None,
                    name: "Opening".into(),
                },
                Chapter {
                    start: 4_000_000_000,
                    end: None,
                    name: "The anvil".into(),
                },
            ],
            tags: vec![Tag {
                name: "GENRE".into(),
                value: "Fantasy".into(),
            }],
            origin: Origin {
                dates: Dates {
                    created: Some(1_580_702_706),
                    modified: Some(1_580_702_706),
                },
                facts: vec![Fact::named("location", "+27.5+086.5/")],
                ..Origin::default()
            },
            attachments: vec![File {
                name: "Moonforge Sans.ttf".into(),
                media_type: "font/ttf".into(),
                description: None,
                data: vec![7; 1000],
            }],
        };
        let mut writer =
            MkvWriter::new(Cursor::new(Vec::new()), &[video, audio, text], &extras).unwrap();
        let sample = |time: i64, duration: i64, is_key, size| Sample {
            time: time * SCALE,
            duration: duration * SCALE,
            is_key,
            data: vec![3; size],
            ..Sample::default()
        };
        for number in 0..240 {
            let time = number * 1000 / 24;
            writer
                .write(0, &sample(time, 42, number % 48 == 0, 200))
                .unwrap();
            writer.write(1, &sample(time, 42, true, 20)).unwrap();
            if number == 100 {
                writer.write(2, &sample(time, 1500, true, 9)).unwrap();
            }
        }
        let mut last = sample(10_000, 20, true, 20);
        last.trim_end = 5 * SCALE;
        writer.write(1, &last).unwrap();
        let data = writer.finish().unwrap();

        let mut file = MkvFile::open(data).unwrap();
        assert_eq!(file.info().title.as_deref(), Some("Moonforge"));
        assert_eq!(file.info().duration, Some(10_015 * SCALE));
        let date = UNIX_EPOCH + Duration::from_secs(1_580_702_706);
        assert_eq!(file.info().date, Some(date));
        let tracks = file.tracks();
        let video = tracks[0].video.as_ref().unwrap();
        assert_eq!(video.projection.as_ref().unwrap().roll, 90.0);
        let colour = tracks[0].video.as_ref().unwrap().colour.as_ref().unwrap();
        assert_eq!(
            (colour.primaries, colour.transfer, colour.range),
            (9, 16, 1)
        );
        let mastering = colour.mastering.as_ref().unwrap();
        assert_eq!(mastering.primaries.unwrap()[1], (0.265, 0.69));
        assert_eq!(mastering.max_luminance, Some(1000.0));
        assert_eq!(
            (tracks[1].language.as_str(), tracks[2].language.as_str()),
            ("jpn", "pt-BR")
        );
        assert!(tracks[2].is_forced && !tracks[1].is_forced);
        assert!(tracks[2].is_for_hearing_impaired && !tracks[2].is_commentary);
        assert_eq!(file.editions()[0].chapters[1].names[0].text, "The anvil");
        assert_eq!(file.tags()[0].entries[0].text.as_deref(), Some("Fantasy"));
        let entry = |index: usize| {
            let entry = &file.tags()[0].entries[index];
            (entry.name.as_str(), entry.text.as_deref().unwrap())
        };
        assert_eq!(entry(1), ("LOCATION", "+27.5+086.5/"));
        assert_eq!(entry(2), ("MODIFICATION_TIME", "2020-02-03T04:05:06Z"));
        let tag = &file.tags()[1];
        assert_eq!(tag.entries[0].text.as_deref(), Some("av1-tracer"));
        assert_eq!(tag.track_uids, [uid(1, 0)]);
        let attachment = file.attachments()[0].clone();
        assert_eq!(file.read_attachment(&attachment).unwrap(), [7; 1000]);

        let mut counts = [0; 3];
        while let Some(frame) = file.next_frame().unwrap() {
            counts[frame.track() as usize - 1] += 1;
            if frame.track() == 3 {
                assert_eq!(frame.duration(), Some(1500 * SCALE));
            }
        }
        assert_eq!(counts, [240, 241, 1]);
        file.seek(1, 5_000 * SCALE).unwrap();
        file.select_tracks(|track| track.number == 1);
        let frame = file.next_frame().unwrap().unwrap();
        assert_eq!((frame.time(), frame.is_key()), (Some(4_000 * SCALE), true));
    }

    #[test]
    fn pictures_of_an_uneven_video_have_durations() {
        let look = VideoLook {
            width: 640,
            height: 360,
            pixel_aspect: (1, 1),
            rotation: 0,
            frame_rate: None,
            bits: 10,
            color: Color {
                primaries: 1,
                transfer: 1,
                matrix: 1,
                full_range: None,
            },
            chroma_place: None,
            mastering: None,
            dolby_vision: None,
        };
        let video = Track::new("V_AV1", Look::Video(look));
        let out = Cursor::new(Vec::new());
        let mut writer = MkvWriter::new(out, &[video], &Extras::default()).unwrap();
        // In microseconds.
        let times = [0, 24_356, 41_044, 57_733, 74_422];
        for (number, pair) in times.windows(2).enumerate() {
            let sample = Sample {
                time: pair[0] * 1000,
                duration: (pair[1] - pair[0]) * 1000,
                is_key: number == 0,
                data: vec![3; 5],
                ..Sample::default()
            };
            writer.write(0, &sample).unwrap();
        }
        let mut file = MkvFile::open(writer.finish().unwrap()).unwrap();
        let mut found = Vec::new();
        while let Some(frame) = file.next_frame().unwrap() {
            let duration = frame.duration().unwrap() / SCALE;
            found.push((frame.time().unwrap() / SCALE, duration, frame.is_key()));
        }
        let expected = [
            (0, 24, true),
            (24, 17, false),
            (41, 17, false),
            (58, 16, false),
        ];
        assert_eq!(found, expected);
    }
}
