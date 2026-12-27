//! What a file contains besides its streams.

use mp4_tracer::{TagKind, TagValue};

use crate::source::Reader;
use crate::{Source, SourceError};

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
