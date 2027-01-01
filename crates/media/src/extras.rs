//! What the name of a codec does not tell about sound: whether it has the
//! objects of Dolby Atmos, and which kind of DTS it is. Names of tracks can say
//! anything, so only the sound itself counts.

use audio_tracer::ac3;

use crate::{Codec, SoundCodec, Source, SourceError, StreamKind};

/// How many packets of a track to look at.
const LOOK: usize = 12;
/// TrueHD says what it has in one of so many packets.
const LOOK_TRUEHD: usize = 300;
/// How many packets to read for all tracks together.
const LOOK_AT_ALL: usize = 20_000;

/// Looks at one track.
enum Look {
    TrueHd,
    Ac3(Box<ac3::Decoder>),
    Dts(Dts),
}

/// What was seen in the packets of a DTS track.
#[derive(Default)]
struct Dts {
    has_extension: bool,
    is_lossless: bool,
    /// How many packets have DTS:X.
    with_objects: usize,
}

/// The start of an extension, of lossless sound, and of what DTS:X adds.
const DTS_EXTENSION: [u8; 4] = [0x64, 0x58, 0x20, 0x25];
const DTS_LOSSLESS: [u8; 4] = [0x41, 0xa2, 0x95, 0x47];
const DTS_X: [[u8; 4]; 2] = [[0x02, 0x00, 0x08, 0x50], [0xf1, 0x40, 0x00, 0xd0]];

impl Dts {
    fn take(&mut self, data: &[u8]) {
        let find = |known: [u8; 4]| data.windows(4).position(|four| four == known);
        let Some(extension) = find(DTS_EXTENSION) else {
            return;
        };
        self.has_extension = true;
        let Some(lossless) = find(DTS_LOSSLESS).filter(|&place| place > extension) else {
            return;
        };
        self.is_lossless = true;
        let rest = &data[lossless..];
        let has_more = rest
            .windows(4)
            .any(|four| DTS_X.iter().any(|known| known == four));
        self.with_objects += usize::from(has_more);
    }

    fn name(&self) -> Option<&'static str> {
        match self {
            // Once can be by chance.
            Dts {
                with_objects: 2.., ..
            } => Some("DTS:X"),
            Dts {
                is_lossless: true, ..
            } => Some("DTS-HD MA"),
            Dts {
                has_extension: true,
                ..
            } => Some("DTS-HD"),
            _ => None,
        }
    }
}

/// Whether a TrueHD packet says that there are objects. `None` if it says nothing.
fn has_objects(packet: &[u8]) -> Option<bool> {
    let format = packet.get(4..4 + 18)?;
    match format {
        [0xf8, 0x72, 0x6f, 0xba, ..] => Some(format[16] >> 4 == 4 && format[17] & 0x80 != 0),
        [0xf8, 0x72, 0x6f, 0xbb, ..] => Some(false),
        _ => None,
    }
}

/// Puts better names on the sound of a file, such as "TrueHD Atmos". Reads the
/// start of the file, so go somewhere afterwards.
pub fn name_sound(source: &mut Source) -> Result<(), SourceError> {
    let looks = source.streams().iter().map(|stream| {
        if stream.kind != StreamKind::Audio || stream.blocked.is_some() {
            return None;
        }
        match stream.codec {
            Codec::Sound(SoundCodec::TrueHd) => Some((LOOK_TRUEHD, Look::TrueHd)),
            Codec::Sound(SoundCodec::Ac3) => {
                let mut decoder = ac3::Decoder::new();
                decoder.set_objects(true);
                Some((LOOK, Look::Ac3(Box::new(decoder))))
            }
            Codec::Sound(SoundCodec::Dts) => Some((LOOK, Look::Dts(Dts::default()))),
            _ => None,
        }
    });
    let mut looks: Vec<Option<(usize, Look)>> = looks.collect();
    let is_open = |looks: &[Option<(usize, Look)>]| looks.iter().flatten().any(|look| look.0 > 0);
    let wanted = looks.iter().enumerate().filter(|(_, look)| look.is_some());
    let wanted: Vec<usize> = wanted.map(|(index, _)| index).collect();
    if wanted.is_empty() {
        return Ok(());
    }
    source.select(&wanted);
    source.seek(0)?;
    let mut names: Vec<Option<&str>> = vec![None; looks.len()];
    for _ in 0..LOOK_AT_ALL {
        if !is_open(&looks) {
            break;
        }
        let packet = match source.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(error) if error.is_final => break,
            Err(_) => continue,
        };
        let Some(Some((left, look))) = looks.get_mut(packet.stream) else {
            continue;
        };
        if *left == 0 {
            continue;
        }
        *left -= 1;
        let name = &mut names[packet.stream];
        match look {
            Look::TrueHd => {
                if let Some(has_objects) = has_objects(&packet.data) {
                    *name = has_objects.then_some("TrueHD Atmos");
                    *left = 0;
                }
            }
            Look::Ac3(decoder) => {
                let frame = crate::guard(|| Ok(decoder.decode(&packet.data).ok()));
                if frame
                    .ok()
                    .flatten()
                    .is_some_and(|frame| !frame.objects().is_empty())
                {
                    *name = Some("E-AC-3 Atmos");
                    *left = 0;
                }
            }
            Look::Dts(dts) => {
                dts.take(&packet.data);
                *name = dts.name();
            }
        }
    }
    for (index, name) in names.into_iter().enumerate() {
        if let Some(name) = name {
            source.rename(index, name);
        }
    }
    Ok(())
}
