//! Reads the text of subtitles, with `subtitle-tracer`.

use subtitle_tracer::{Channel, Cue, Decoder, Error, Format, Item, Screen};

use crate::{Codec, Source, SourceError, Stream, Trouble, TroubleKind, guard, obstacle};

/// Whether subtitles are text. The others are pictures.
pub fn is_text(format: Format) -> bool {
    !matches!(
        format,
        Format::Pgs
            | Format::VobSub
            | Format::DvbSub
            | Format::Xsub
            | Format::Svcd
            | Format::Cvd
            | Format::TtmlPictures
    )
}

/// Reads all text of a stream, sorted by time. `size` is that of the video.
///
/// Television can have captions in several languages in one stream. This takes
/// those that come first.
pub fn cues(
    source: &mut Source,
    stream: &Stream,
    size: (u32, u32),
    is_cancelled: impl Fn() -> bool,
) -> Result<Vec<Cue>, Trouble> {
    if let Some(trouble) = obstacle(stream) {
        return Err(trouble);
    }
    let Codec::Subtitle(format) = stream.codec else {
        let what = "these subtitles are not made of plain text";
        return Err(Trouble::new(TroubleKind::Unsupported, what));
    };
    let config = stream.config.as_deref().unwrap_or_default();
    let mut decoder = guard(|| Decoder::new(format, config).map_err(trouble))?;
    decoder.set_size(size.0, size.1);
    let failed = |error: SourceError| Trouble::new(TroubleKind::Damaged, error);
    source.select(&[stream.index]);
    source.seek(0).map_err(failed)?;
    let mut text = Text::default();
    while !is_cancelled() {
        let packet = match source.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(error) if error.is_final => return Err(failed(error)),
            Err(_) => continue,
        };
        let Some(time) = packet.time else { continue };
        // Damaged ones are left out.
        let _ = guard(|| {
            let addition = packet.addition.as_deref();
            let result = decoder.push(&packet.data, addition, time, packet.duration);
            result.map_err(trouble)
        });
        while let Some(item) = decoder.next_item() {
            text.add(item);
        }
    }
    let _ = guard(|| {
        decoder.finish();
        Ok(())
    });
    while let Some(item) = decoder.next_item() {
        text.add(item);
    }
    text.cues.sort_by_key(|cue| cue.start);
    if format == Format::Tx3g {
        text.cues.iter_mut().for_each(forget_tiny_size);
    }
    Ok(text.cues)
}

/// Many programs write a size of 16 into MP4 files whatever the size of the video
/// is, and players ignore it. Nobody could read such text.
fn forget_tiny_size(cue: &mut Cue) {
    for span in &mut cue.text {
        span.look.size = span.look.size.filter(|&size| size > 0.03);
    }
}

fn trouble(error: Error) -> Trouble {
    let kind = match error {
        Error::Unsupported(_) => TroubleKind::Unsupported,
        _ => TroubleKind::Damaged,
    };
    Trouble::new(kind, error)
}

#[derive(Default)]
struct Text {
    cues: Vec<Cue>,
    /// The channel to take.
    channel: Option<Channel>,
    /// Where the text begins that is on the screen now.
    shown: usize,
}

impl Text {
    fn add(&mut self, item: Item) {
        match item {
            Item::Text(cue) => self.cues.push(cue),
            Item::Screen(screen) => self.replace(screen),
            _ => {}
        }
    }

    /// Ends what is on the screen, and puts something else there.
    fn replace(&mut self, screen: Screen) {
        if screen.cues.is_empty() && self.channel.is_none() {
            return;
        }
        if *self.channel.get_or_insert(screen.channel) != screen.channel {
            return;
        }
        for cue in &mut self.cues[self.shown..] {
            cue.end = Some(cue.end.map_or(screen.start, |end| end.min(screen.start)));
        }
        self.shown = self.cues.len();
        self.cues.extend(screen.cues.into_iter().map(|mut cue| {
            cue.start = screen.start;
            cue
        }));
    }
}
