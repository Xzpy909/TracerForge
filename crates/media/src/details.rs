//! What a file contains besides its streams.

use mp4_tracer::{FourCc, TagKind, TagValue};

use crate::source::Reader;
use crate::units::{hevc_length, nals, obus, sei_messages};
use crate::{Codec, Source, SourceError, Stream};

/// Chapters, tags and files inside a file.
#[derive(Debug, Clone, Default)]
pub struct Details {
    pub chapters: Vec<Chapter>,
    pub tags: Vec<Tag>,
    pub attachments: Vec<Attachment>,
    /// The display that the video was mastered on.
    pub mastering: Option<Mastering>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    /// In nanoseconds.
    pub start: i64,
    pub end: Option<i64>,
    pub name: String,
}

/// Something about the whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub media_type: String,
    pub description: Option<String>,
    pub size: u64,
}

/// What HDR video says about its display and its brightness.
#[derive(Debug, Clone, PartialEq)]
pub struct Mastering {
    /// Chromaticity (x, y) of red, green and blue.
    pub primaries: Option<[(f64, f64); 3]>,
    pub white_point: Option<(f64, f64)>,
    /// Lowest and highest luminance in cd/m².
    pub luminance: Option<(f64, f64)>,
    /// The brightest pixel and the brightest average of a picture, in cd/m².
    pub content_light: Option<(u64, u64)>,
}

impl Source {
    pub fn details(&mut self) -> Result<Details, SourceError> {
        match &mut self.reader {
            Reader::Mkv(file) => {
                let editions = file.editions();
                let edition = editions.iter().find(|edition| edition.is_default);
                let edition = edition.or(editions.first());
                let chapters = edition.map_or(&[][..], |edition| &edition.chapters);
                let shown = chapters.iter().filter(|chapter| !chapter.is_hidden);
                let chapters = shown.map(|chapter| Chapter {
                    start: chapter.start,
                    end: chapter.end,
                    name: (chapter.names.first()).map_or_else(String::new, |n| n.text.clone()),
                });
                let about_all = file.tags().iter().filter(|tag| {
                    tag.track_uids.is_empty()
                        && tag.edition_uids.is_empty()
                        && tag.chapter_uids.is_empty()
                        && tag.attachment_uids.is_empty()
                });
                let entries = about_all.flat_map(|tag| &tag.entries);
                let tags = entries.filter_map(|entry| {
                    Some(Tag {
                        name: entry.name.clone(),
                        value: entry.text.clone()?,
                    })
                });
                let attachments = file.attachments().iter().map(|attachment| Attachment {
                    name: attachment.name.clone(),
                    media_type: attachment.media_type.clone(),
                    description: attachment.description.clone(),
                    size: attachment.size(),
                });
                let mut videos = file.tracks().iter().filter_map(|t| t.video.as_ref());
                Ok(Details {
                    chapters: chapters.collect(),
                    tags: tags.collect(),
                    attachments: attachments.collect(),
                    mastering: videos.find_map(|video| mastering(video.colour.as_ref()?)),
                })
            }
            Reader::Mp4(file) => {
                let tags = file.metadata().tags().iter().filter_map(|tag| {
                    // These say how the file was made, or are elsewhere.
                    if matches!(tag.kind, TagKind::Title | TagKind::Encoder | TagKind::Cover) {
                        return None;
                    }
                    let value = match &tag.value {
                        TagValue::Text(text) => text.clone(),
                        TagValue::Integer(number) => number.to_string(),
                        TagValue::NumberOf(number, _) => number.to_string(),
                        _ => return None,
                    };
                    let name = match tag.kind {
                        TagKind::Date => "DATE_RELEASED".into(),
                        TagKind::Other => tag.name.clone(),
                        kind => format!("{kind:?}").to_uppercase(),
                    };
                    Some(Tag { name, value })
                });
                let tags = tags.collect();
                let nanoseconds = |time: std::time::Duration| time.as_nanos() as i64;
                let chapters = file.chapters()?.into_iter().map(|chapter| Chapter {
                    start: nanoseconds(chapter.start),
                    end: Some(nanoseconds(chapter.end)),
                    name: chapter.title,
                });
                Ok(Details {
                    chapters: chapters.collect(),
                    tags,
                    ..Details::default()
                })
            }
            Reader::Other(_) | Reader::Bare(_) => Ok(Details::default()),
        }
    }

    /// Reads one of the [attachments](Details::attachments) by its place in the
    /// list.
    pub fn read_attachment(&mut self, index: usize) -> Result<Vec<u8>, SourceError> {
        if let Reader::Mkv(file) = &mut self.reader
            && let Some(attachment) = file.attachments().get(index).cloned()
        {
            return Ok(file.read_attachment(&attachment)?);
        }
        Err(SourceError {
            tracer: None,
            what: "there is no such attachment".into(),
            is_final: false,
        })
    }
}

fn mastering(colour: &mkv_tracer::Colour) -> Option<Mastering> {
    let display = colour.mastering.as_ref();
    let content_light = colour.max_content_light_level;
    let content_light = content_light.zip(colour.max_frame_average_light_level);
    let luminance = display.and_then(|display| display.min_luminance.zip(display.max_luminance));
    (display.is_some() || content_light.is_some()).then(|| Mastering {
        primaries: display.and_then(|display| display.primaries),
        white_point: display.and_then(|display| display.white_point),
        luminance,
        content_light,
    })
}

impl Source {
    /// The display that a video was mastered on, as the file or else the video
    /// itself says. Go to some time afterwards.
    pub fn mastering(&mut self, stream: &Stream) -> Result<Option<Mastering>, SourceError> {
        let mut found = self.details()?.mastering;
        if let Reader::Mp4(file) = &self.reader {
            let description = file.tracks()[stream.index].descriptions().first();
            let extension = |name| description.and_then(|known| known.extension(FourCc(name)));
            let display = extension(*b"mdcv").and_then(display_of_hevc);
            add(&mut found, display);
            add(&mut found, extension(*b"clli").and_then(light));
        }
        let is_complete = |found: &Option<Mastering>| {
            let known = found.as_ref();
            known.is_some_and(|known| known.primaries.is_some() && known.content_light.is_some())
        };
        if is_complete(&found) || !matches!(stream.codec, Codec::Hevc | Codec::Av1) {
            return Ok(found);
        }
        self.select(&[stream.index]);
        self.seek(0)?;
        // It is at the first picture.
        if let Ok(Some(packet)) = self.next_packet() {
            for part in in_video(stream, &packet.data) {
                add(&mut found, Some(part));
            }
        }
        Ok(found)
    }
}

/// Fills in what is not known yet.
fn add(known: &mut Option<Mastering>, more: Option<Mastering>) {
    let Some(more) = more else { return };
    let Some(known) = known else {
        *known = Some(more);
        return;
    };
    known.primaries = known.primaries.or(more.primaries);
    known.white_point = known.white_point.or(more.white_point);
    known.luminance = known.luminance.or(more.luminance);
    known.content_light = known.content_light.or(more.content_light);
}

fn in_video(stream: &Stream, packet: &[u8]) -> Vec<Mastering> {
    if stream.codec == Codec::Av1 {
        let metadata = obus(packet).filter(|obu| obu.kind == 5);
        let parts = metadata.filter_map(|obu| match obu.body {
            [1, data @ ..] => light(data),
            [2, data @ ..] => display_of_av1(data),
            _ => None,
        });
        return parts.collect();
    }
    let Some(length) = stream.config.as_deref().and_then(hevc_length) else {
        return Vec::new();
    };
    let messages = nals(packet, length)
        .filter(|nal| nal.first().is_some_and(|head| head >> 1 & 63 == 39))
        .flat_map(sei_messages);
    let parts = messages.filter_map(|(kind, data)| match kind {
        137 => display_of_hevc(&data),
        144 => light(&data),
        _ => None,
    });
    parts.collect()
}

/// The brightest pixel and the brightest average. 0 stands for unknown.
fn light(data: &[u8]) -> Option<Mastering> {
    let &[a, b, c, d, ..] = data else { return None };
    let numbers = [[a, b], [c, d]].map(|bytes| u64::from(u16::from_be_bytes(bytes)));
    (numbers != [0, 0]).then_some(Mastering {
        primaries: None,
        white_point: None,
        luminance: None,
        content_light: Some((numbers[0], numbers[1])),
    })
}

/// Eight coordinates, then the highest and the lowest luminance.
fn display(data: &[u8], units: [f64; 3], order: [usize; 3]) -> Option<Mastering> {
    let (places, light) = data.get(..24)?.split_at(16);
    let places: Vec<(f64, f64)> = places
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[a, b, c, d]| {
            let [x, y] = [[a, b], [c, d]].map(|bytes| f64::from(u16::from_be_bytes(bytes)));
            (x / units[0], y / units[0])
        })
        .collect();
    let light = light.as_chunks::<4>().0;
    let [high, low] = [light[0], light[1]].map(|bytes| f64::from(u32::from_be_bytes(bytes)));
    (high > 0.0).then(|| Mastering {
        primaries: Some(order.map(|place| places[place])),
        white_point: Some(places[3]),
        luminance: Some((low / units[2], high / units[1])),
        content_light: None,
    })
}

/// As in HEVC and MP4 files: green comes first.
fn display_of_hevc(data: &[u8]) -> Option<Mastering> {
    display(data, [50_000.0, 10_000.0, 10_000.0], [2, 0, 1])
}

fn display_of_av1(data: &[u8]) -> Option<Mastering> {
    display(data, [65_536.0, 256.0, 16_384.0], [0, 1, 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_displays() {
        let bytes = |places: [u16; 8], light: [u32; 2]| {
            let mut data: Vec<u8> = places.into_iter().flat_map(u16::to_be_bytes).collect();
            data.extend(light.into_iter().flat_map(u32::to_be_bytes));
            data
        };
        let places = [13250, 34500, 7500, 3000, 34000, 16000, 15635, 16450];
        let known = display_of_hevc(&bytes(places, [10_000_000, 50])).unwrap();
        let primaries = [(0.68, 0.32), (0.265, 0.69), (0.15, 0.06)];
        assert_eq!(known.primaries, Some(primaries));
        assert_eq!(known.white_point, Some((0.3127, 0.329)));
        assert_eq!(known.luminance, Some((0.005, 1000.0)));
        let places = [32768, 16384, 0, 0, 0, 0, 0, 0];
        let known = display_of_av1(&bytes(places, [256_000, 16_384])).unwrap();
        assert_eq!(known.primaries.unwrap()[0], (0.5, 0.25));
        assert_eq!(known.luminance, Some((1.0, 1000.0)));
        assert_eq!(
            light(&[3, 232, 1, 144]).unwrap().content_light,
            Some((1000, 400))
        );
        assert_eq!(light(&[0; 4]), None);
        assert_eq!(display_of_hevc(&[1; 20]), None);
    }
}
