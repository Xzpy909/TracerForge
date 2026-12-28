//! Carries over what HDR video says about each of its pictures: Dolby Vision
//! and HDR10+.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;
use dolby_vision::rpu::extension_metadata::blocks::ExtMetadataBlock;
use dolby_vision::rpu::rpu_data_nlq::DoviELType;
use dolby_vision::utils::{
    add_start_code_emulation_prevention_3_byte, clear_start_code_emulation_prevention_3_byte,
};
use hdr10plus::metadata::Hdr10PlusMetadata;
use hdr10plus::metadata_json::generate_json;
use serde::{Deserialize, Serialize};
use tracerforge_media::{Codec, Index, Seeker, Source, Stream};

use crate::coded::{Extra, obus};

/// Code points for the transfer of HDR10 and HLG, and for one that is not told.
const PQ: u8 = 16;
const HLG: u8 = 18;
const UNKNOWN: u8 = 2;

/// What to carry over.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HdrJob {
    pub dolby_vision: bool,
    pub hdr10_plus: bool,
    /// What the script cuts off at the left, top, right and bottom before it
    /// changes the size.
    pub crop: [u32; 4],
}

/// What a video has, for the window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HdrInfo {
    pub dolby_vision: Option<DolbyInfo>,
    pub hdr10_plus: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DolbyInfo {
    /// Such as `7 FEL` or `8.1`.
    pub profile: String,
    /// The profile that is left when the base layer is encoded again. None, if
    /// it cannot be carried over.
    pub result: Option<&'static str>,
}

/// A profile of Dolby Vision that a new video can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dolby {
    /// Has colors of its own, and looks wrong without the metadata.
    P5,
    /// On top of HDR10.
    P81,
    /// On top of HLG.
    P84,
}

impl Dolby {
    /// What an RPU can become on top of a video with this transfer.
    fn of(rpu: &DoviRpu, transfer: u8) -> Option<Dolby> {
        match (rpu.dovi_profile, transfer) {
            (5, PQ | UNKNOWN) => Some(Dolby::P5),
            (7 | 8, PQ | UNKNOWN) => Some(Dolby::P81),
            (8, HLG) => Some(Dolby::P84),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dolby::P5 => "5",
            Dolby::P81 => "8.1",
            Dolby::P84 => "8.4",
        }
    }

    /// Describes an HEVC video in MKV and MP4 files.
    pub fn hevc_config(self, width: u32, height: u32, fps: (u32, u32)) -> [u8; 24] {
        let (profile, compatibility) = match self {
            Dolby::P5 => (5, 0),
            Dolby::P81 => (8, 1),
            Dolby::P84 => (8, 4),
        };
        let level = level(width, height, fps);
        let mut config = [0; 24];
        // Version 1.0, then flags for the RPU and the base layer.
        config[0] = 1;
        config[2] = profile << 1 | level >> 5;
        config[3] = level << 3 | 0b101;
        config[4] = compatibility << 4;
        config
    }
}

/// The name of the box for a configuration.
pub fn dolby_box(config: &[u8; 24]) -> [u8; 4] {
    match config[2] >> 1 {
        ..=7 => *b"dvcC",
        8..=10 => *b"dvvC",
        _ => *b"dvwC",
    }
}

/// The lowest level that allows so many pixels in a second.
fn level(width: u32, height: u32, fps: (u32, u32)) -> u8 {
    const LEVELS: [(u32, u64); 13] = [
        (1280, 22_118_400),
        (1280, 27_648_000),
        (1920, 49_766_400),
        (2560, 62_208_000),
        (3840, 124_416_000),
        (3840, 199_065_600),
        (3840, 248_832_000),
        (3840, 398_131_200),
        (3840, 497_664_000),
        (3840, 995_328_000),
        (7680, 995_328_000),
        (7680, 1_990_656_000),
        (7680, 3_981_312_000),
    ];
    let pixels = u64::from(width) * u64::from(height) * u64::from(fps.0);
    let pixels = pixels.div_ceil(fps.1.max(1).into());
    let fits = |&(widest, most): &(u32, u64)| width <= widest && pixels <= most;
    LEVELS.iter().position(fits).unwrap_or(12) as u8 + 1
}

// --- Reading ---

/// The metadata of a picture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Raw {
    /// A NAL unit of HEVC, also if it was in another codec.
    rpu: Option<Vec<u8>>,
    /// A message as in ITU-T T.35, from the country code on.
    hdr10_plus: Option<Vec<u8>>,
}

/// Finds the metadata in the packets of a stream.
enum Finder {
    /// With the number of bytes that the length of a NAL unit takes.
    Hevc(usize),
    Av1,
}

impl Finder {
    fn new(stream: &Stream) -> Option<Finder> {
        match stream.codec {
            Codec::Hevc => {
                let config = stream.config.as_deref()?;
                Some(Finder::Hevc(usize::from(config.get(21)? & 3) + 1))
            }
            Codec::Av1 => Some(Finder::Av1),
            _ => None,
        }
    }

    fn find(&self, packet: &[u8]) -> Raw {
        let mut raw = Raw::default();
        match *self {
            Finder::Hevc(length) => {
                for nal in nals(packet, length) {
                    match nal.first().map(|head| head >> 1 & 63) {
                        Some(39) => raw.hdr10_plus = hdr10_plus_of_sei(nal).or(raw.hdr10_plus),
                        Some(62) => raw.rpu = Some(nal.to_vec()),
                        _ => {}
                    }
                }
            }
            Finder::Av1 => {
                // Metadata of the type for ITU-T T.35.
                let metadata = obus(packet).filter(|obu| obu.kind == 5);
                for message in metadata.filter_map(|obu| obu.body.strip_prefix(&[4])) {
                    if message.starts_with(HDR10_PLUS) {
                        raw.hdr10_plus = Some(without_end(message).to_vec());
                    } else if let Ok(rpu) = DoviRpu::parse_itu_t35_dovi_metadata_obu(message) {
                        raw.rpu = rpu.write_hevc_unspec62_nalu().ok().or(raw.rpu);
                    }
                }
            }
        }
        raw
    }
}

/// Country, provider, its own code, and the application 4 of SMPTE ST 2094.
const HDR10_PLUS: &[u8] = &[0xb5, 0, 0x3c, 0, 1, 4];

/// Leaves out the bit that ends a unit, and what comes after it.
fn without_end(data: &[u8]) -> &[u8] {
    let last = data.iter().rposition(|&byte| byte != 0);
    match last {
        Some(last) if data[last] == 0x80 => &data[..last],
        _ => data,
    }
}

fn nals(mut data: &[u8], length: usize) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let (size, rest) = data.split_at_checked(length)?;
        let size = size
            .iter()
            .fold(0, |sum, &byte| sum << 8 | usize::from(byte));
        let (nal, rest) = rest.split_at_checked(size)?;
        data = rest;
        Some(nal)
    })
}

fn hdr10_plus_of_sei(nal: &[u8]) -> Option<Vec<u8>> {
    let data = clear_start_code_emulation_prevention_3_byte(nal);
    let mut rest = data.get(2..)?;
    // The type and the size of a message can take several bytes.
    let number = |rest: &mut &[u8]| {
        let mut sum = 0;
        loop {
            let (&byte, after) = rest.split_first()?;
            *rest = after;
            sum += usize::from(byte);
            if byte != 255 {
                return Some(sum);
            }
        }
    };
    while rest.len() > 2 {
        let kind = number(&mut rest)?;
        let size = number(&mut rest)?;
        let (message, after) = rest.split_at_checked(size)?;
        if kind == 4 && message.starts_with(HDR10_PLUS) {
            return Some(message.to_vec());
        }
        rest = after;
    }
    None
}

/// Looks at the start of a video.
pub fn look(mut source: Source, stream: &Stream, index: &Index) -> HdrInfo {
    const PACKETS: usize = 8;
    let mut info = HdrInfo::default();
    let Some(finder) = Finder::new(stream) else {
        return info;
    };
    source.select(&[stream.index]);
    if source.seek(0).is_err() {
        return info;
    }
    let mut rpu = None;
    for _ in 0..PACKETS {
        let Ok(Some(packet)) = source.next_packet() else {
            break;
        };
        let raw = finder.find(&packet.data);
        info.hdr10_plus |= raw.hdr10_plus.is_some();
        rpu = rpu.or_else(|| DoviRpu::parse_unspec62_nalu(&raw.rpu?).ok());
    }
    let Some(rpu) = rpu else {
        return info;
    };
    let mut transfer = stream.video.as_ref().map_or(UNKNOWN, |v| v.color.transfer);
    if transfer == UNKNOWN && rpu.dovi_profile == 8 {
        // The file does not tell, but the video itself may.
        let first = Seeker::new(source, stream.index, index.clone());
        if let Ok(picture) = first.and_then(|mut seeker| seeker.picture(0)) {
            transfer = picture.color.transfer;
        }
    }
    let result = Dolby::of(&rpu, transfer).map(Dolby::name);
    let profile = match (rpu.dovi_profile, &rpu.el_type, result) {
        (7, Some(DoviELType::FEL), _) => "7 FEL".into(),
        (7, Some(DoviELType::MEL), _) => "7 MEL".into(),
        (8, _, Some(result)) => result.into(),
        (0, ..) => "unknown".into(),
        (profile, ..) => profile.to_string(),
    };
    info.dolby_vision = Some(DolbyInfo { profile, result });
    info
}

/// The metadata of all pictures that stay, in the order in which they are shown.
pub struct Dynamic {
    pictures: Vec<Raw>,
    /// Places of the pictures that did not follow the one in front of them in
    /// the source.
    cuts: Vec<usize>,
    /// The size of the source without what is cut off, and what that is.
    size: (u32, u32),
    crop: [u32; 4],
    has_rpu: bool,
    has_hdr10_plus: bool,
}

/// Reads the metadata of the pictures to keep, or of all if there are none.
/// `progress` gets the part that is done, and tells whether to go on.
pub fn read(
    source: &mut Source,
    stream: &Stream,
    index: &Index,
    keep: &[RangeInclusive<usize>],
    wanted: &HdrJob,
    mut progress: impl FnMut(f64) -> bool,
) -> Result<Option<Dynamic>, String> {
    let Some(finder) = Finder::new(stream) else {
        return Ok(None);
    };
    let all = 0..=index.len().saturating_sub(1);
    let keep = match keep.is_empty() {
        true => std::slice::from_ref(&all),
        false => keep,
    };
    let mut cuts = Vec::new();
    let mut places = HashMap::new();
    for frames in keep {
        cuts.push(places.len());
        for frame in frames.clone() {
            places.insert(index.time(frame), places.len());
        }
    }
    if keep[0].start() == &0 {
        cuts.remove(0);
    }
    let mut pictures = vec![Raw::default(); places.len()];
    let last = keep.last().map_or(0, |frames| index.time(*frames.end()));
    let start = index.time(*keep[0].start());
    let span = (last - start).max(1) as f64;

    source.select(&[stream.index]);
    source.seek(start).map_err(|error| error.to_string())?;
    let mut missing = places.len();
    let mut count = 0usize;
    while missing > 0 {
        let packet = match source.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(error) if error.is_final => return Err(error.to_string()),
            // The decoder goes on after a damaged part, too.
            Err(_) => continue,
        };
        let Some(time) = packet.time else { continue };
        if count.is_multiple_of(64) && !progress(((time - start) as f64 / span).clamp(0.0, 1.0)) {
            return Err("cancelled".into());
        }
        count += 1;
        let Some(place) = places.remove(&time) else {
            continue;
        };
        missing -= 1;
        let mut raw = finder.find(&packet.data);
        raw.rpu = raw.rpu.filter(|_| wanted.dolby_vision);
        raw.hdr10_plus = raw.hdr10_plus.filter(|_| wanted.hdr10_plus);
        pictures[place] = raw;
    }
    let has_rpu = pictures.iter().any(|raw| raw.rpu.is_some());
    let has_hdr10_plus = pictures.iter().any(|raw| raw.hdr10_plus.is_some());
    let format = stream.video.as_ref();
    let (width, height) = format.map_or((0, 0), |format| (format.width, format.height));
    let [left, top, right, bottom] = wanted.crop;
    Ok((has_rpu || has_hdr10_plus).then(|| Dynamic {
        pictures,
        cuts,
        size: (
            width.saturating_sub(left + right),
            height.saturating_sub(top + bottom),
        ),
        crop: wanted.crop,
        has_rpu,
        has_hdr10_plus,
    }))
}

// --- Fitting it to the new video ---

/// Metadata for each picture of the new video.
#[derive(Debug, Default)]
pub struct Fitted {
    pub dolby: Option<(Dolby, Vec<Vec<u8>>)>,
    /// Messages as in ITU-T T.35, from the country code on.
    pub hdr10_plus: Option<Vec<Vec<u8>>>,
    /// What to tell about it.
    pub notes: Vec<String>,
}

impl Dynamic {
    /// Changes the metadata so that it is right for the new video.
    pub fn fit(
        &self,
        width: u32,
        height: u32,
        frames: usize,
        transfer: u8,
    ) -> Result<Fitted, String> {
        if frames != self.pictures.len() {
            return Err(format!(
                "The script turns {} frames into {frames}, so the HDR metadata does not fit \
                 anymore. Switch off Dolby Vision and HDR10+ to encode without it.",
                self.pictures.len()
            ));
        }
        let mut fitted = Fitted::default();
        if self.has_rpu {
            self.fit_dolby(width, height, transfer, &mut fitted)?;
        }
        if self.has_hdr10_plus {
            if matches!(transfer, PQ | UNKNOWN) {
                let messages = self.pictures.iter().map(|raw| raw.hdr10_plus.clone());
                let (messages, note) = filled(messages.collect());
                fitted.notes.push(format!("HDR10+: {note}"));
                fitted.hdr10_plus = Some(messages);
            } else {
                let note = "HDR10+: left out, because the new video has other colors";
                fitted.notes.push(note.into());
            }
        }
        Ok(fitted)
    }

    fn fit_dolby(
        &self,
        width: u32,
        height: u32,
        transfer: u8,
        fitted: &mut Fitted,
    ) -> Result<(), String> {
        let mut dolby = None;
        let mut source = 0;
        let mut trouble = None;
        let mut change = |place: usize, nal: &[u8]| -> Result<Option<Vec<u8>>, String> {
            let mut rpu = DoviRpu::parse_unspec62_nalu(nal).map_err(|error| error.to_string())?;
            let Some(kind) = Dolby::of(&rpu, transfer) else {
                return Ok(None);
            };
            if dolby.is_none() {
                (dolby, source) = (Some(kind), rpu.dovi_profile);
            }
            if rpu.dovi_profile == 7 {
                // The enhancement layer is not encoded.
                rpu.convert_with_mode(ConversionMode::To81)
                    .map_err(|error| error.to_string())?;
            }
            if let Some(data) = &mut rpu.vdr_dm_data {
                if let Some(ExtMetadataBlock::Level5(area)) = data.get_block_mut(5) {
                    let (left, right, top, bottom) = area.get_offsets();
                    let old = [left, top, right, bottom];
                    let new = self.bars(old, width, height);
                    if new != old {
                        area.set_offsets(new[0], new[2], new[1], new[3]);
                        rpu.modified = true;
                    }
                }
                if data.scene_refresh_flag == 0 && self.cuts.contains(&place) {
                    data.set_scene_cut(true);
                    rpu.modified = true;
                }
            }
            let nal = rpu.write_hevc_unspec62_nalu();
            nal.map(Some).map_err(|error| error.to_string())
        };
        let pictures = self.pictures.iter().enumerate().map(|(place, raw)| {
            let result = change(place, raw.rpu.as_deref()?);
            result.unwrap_or_else(|error| {
                trouble.get_or_insert(error);
                None
            })
        });
        let pictures: Vec<_> = pictures.collect();
        let Some(dolby) = dolby else {
            if let Some(trouble) = trouble {
                return Err(format!(
                    "The Dolby Vision metadata cannot be read: {trouble}. Switch it off to encode \
                     without it."
                ));
            }
            let note = "Dolby Vision: left out, because it does not fit the new video";
            fitted.notes.push(note.into());
            return Ok(());
        };
        if pictures.iter().all(Option::is_none) {
            return Err(format!(
                "The Dolby Vision metadata cannot be changed: {}. Switch it off to encode without \
                 it.",
                trouble.unwrap_or_default()
            ));
        }
        let (pictures, note) = filled(pictures);
        fitted.notes.push(match source {
            7 => format!("Dolby Vision: profile 7 becomes 8.1, {note}"),
            _ => format!("Dolby Vision: profile {}, {note}", dolby.name()),
        });
        fitted.dolby = Some((dolby, pictures));
        Ok(())
    }

    /// How wide the black bars at the left, top, right and bottom are in the
    /// new video.
    fn bars(&self, old: [u16; 4], width: u32, height: u32) -> [u16; 4] {
        let sizes = [(width, self.size.0), (height, self.size.1)];
        std::array::from_fn(|side| {
            let (new, old_size) = sizes[side % 2];
            let left = u32::from(old[side]).saturating_sub(self.crop[side]);
            let scaled = f64::from(left) * f64::from(new) / f64::from(old_size.max(1));
            scaled.round() as u16
        })
    }
}

/// Gives pictures without metadata that of the one in front of them, and says
/// how many there are.
fn filled(pictures: Vec<Option<Vec<u8>>>) -> (Vec<Vec<u8>>, String) {
    let missing = pictures.iter().filter(|picture| picture.is_none()).count();
    let mut last = pictures.iter().flatten().next().cloned();
    let mut note = format!("{} frames", pictures.len());
    if missing > 0 {
        note += &format!(", {missing} of them had none and got that of their neighbor");
    }
    let filled = pictures.into_iter().map(|picture| {
        last = picture.or(last.take());
        last.clone().unwrap_or_default()
    });
    (filled.collect(), note)
}

// --- Writing ---

impl Fitted {
    /// The file for encoders that dovi_tool writes: all RPUs, each after a start
    /// code and without the two bytes that make it a NAL unit.
    pub fn rpu_file(&self) -> Option<Vec<u8>> {
        let (_, nals) = self.dolby.as_ref()?;
        let parts = nals.iter().flat_map(|nal| [&[0, 0, 0, 1], &nal[2..]]);
        Some(parts.flatten().copied().collect())
    }

    /// The JSON file for encoders that hdr10plus_tool writes.
    pub fn hdr10_plus_file(&self) -> Option<Result<String, String>> {
        let messages = self.hdr10_plus.as_ref()?;
        let parsed = messages.iter().map(|data| Hdr10PlusMetadata::parse(data));
        let parsed: Result<Vec<_>, _> = parsed.collect();
        Some(
            parsed
                .map_err(|error| error.to_string())
                .and_then(|parsed| {
                    // The file is either with curves or without.
                    let has_curve = |data: &Hdr10PlusMetadata| data.bezier_curve.is_some();
                    let is_plain = parsed.iter().all(|data| data.profile == "A");
                    if !is_plain && !parsed.iter().all(has_curve) {
                        return Err("only some of the pictures have a curve".into());
                    }
                    let list: Vec<_> = parsed.iter().collect();
                    let json = generate_json(&list, "TracerForge", env!("CARGO_PKG_VERSION"));
                    Ok(format!("{json:#}\n"))
                }),
        )
    }

    /// The same for the pictures of an HEVC video.
    pub fn hevc_extras(self) -> Vec<Extra> {
        let rpus = self.dolby.map(|(_, nals)| nals).unwrap_or_default();
        let messages = self.hdr10_plus.unwrap_or_default();
        let count = rpus.len().max(messages.len());
        let (mut rpus, mut messages) = (rpus.into_iter(), messages.into_iter());
        let extras = (0..count).map(|_| Extra {
            before: messages.next().map(|message| sei(&message)),
            after: rpus.next(),
        });
        extras.collect()
    }
}

/// Puts a message into a NAL unit of HEVC.
fn sei(message: &[u8]) -> Vec<u8> {
    let mut nal = vec![39 << 1, 1, 4];
    nal.extend(std::iter::repeat_n(255, message.len() / 255));
    nal.push((message.len() % 255) as u8);
    nal.extend(message);
    nal.push(0x80);
    add_start_code_emulation_prevention_3_byte(&mut nal);
    nal
}

#[cfg(test)]
mod tests {
    use dolby_vision::rpu::extension_metadata::blocks::ExtMetadataBlockLevel5;
    use dolby_vision::rpu::generate::GenerateConfig;

    use super::*;

    /// With black bars at the left, right, top and bottom.
    fn rpu(left: u16, right: u16, top: u16, bottom: u16) -> DoviRpu {
        let mut rpu = DoviRpu::profile81_config(&GenerateConfig::default()).unwrap();
        rpu.set_active_area_offsets(left, right, top, bottom)
            .unwrap();
        rpu
    }

    fn area(nal: &[u8]) -> ExtMetadataBlockLevel5 {
        let rpu = DoviRpu::parse_unspec62_nalu(nal).unwrap();
        match rpu.vdr_dm_data.unwrap().get_block(5) {
            Some(ExtMetadataBlock::Level5(area)) => area.clone(),
            _ => panic!("no area"),
        }
    }

    fn message() -> Vec<u8> {
        let metadata = Hdr10PlusMetadata {
            itu_t_t35_country_code: 0xb5,
            itu_t_t35_terminal_provider_code: 0x3c,
            itu_t_t35_terminal_provider_oriented_code: 1,
            application_identifier: 4,
            application_version: 1,
            num_windows: 1,
            average_maxrgb: 1234,
            ..Hdr10PlusMetadata::default()
        };
        let options = hdr10plus::metadata::Hdr10PlusMetadataEncOpts {
            validate: false,
            ..Default::default()
        };
        metadata.encode_with_opts(&options).unwrap()
    }

    fn dynamic(pictures: Vec<Raw>) -> Dynamic {
        Dynamic {
            pictures,
            cuts: vec![1],
            size: (3840, 1600),
            crop: [0, 280, 0, 280],
            has_rpu: true,
            has_hdr10_plus: true,
        }
    }

    #[test]
    fn finds_metadata_in_hevc() {
        let rpu = rpu(0, 0, 280, 280).write_hevc_unspec62_nalu().unwrap();
        let mut packet = Vec::new();
        for nal in [&sei(&message())[..], &[2, 1, 9, 9], &rpu] {
            packet.extend((nal.len() as u32).to_be_bytes());
            packet.extend(nal);
        }
        let raw = Finder::Hevc(4).find(&packet);
        assert_eq!(raw.hdr10_plus, Some(message()));
        assert_eq!(raw.rpu, Some(rpu));
        // A packet that ends too early.
        assert_eq!(Finder::Hevc(4).find(&packet[..20]), Raw::default());
    }

    #[test]
    fn finds_metadata_in_av1() {
        let rpu = rpu(0, 0, 280, 280);
        let mut packet = Vec::new();
        let messages = [
            message(),
            rpu.write_av1_rpu_metadata_obu_t35_complete().unwrap(),
        ];
        for message in messages {
            let size = message.len() + 2;
            packet.extend([5 << 3 | 2, size as u8 | 0x80, (size >> 7) as u8, 4]);
            packet.extend(message);
            packet.push(0x80);
        }
        let raw = Finder::Av1.find(&packet);
        assert_eq!(raw.hdr10_plus, Some(message()));
        assert_eq!(raw.rpu, Some(rpu.write_hevc_unspec62_nalu().unwrap()));
    }

    #[test]
    fn follows_cropping_and_resizing() {
        let nal = |top| Some(rpu(0, 100, top, 280).write_hevc_unspec62_nalu().unwrap());
        let raw = |rpu| Raw {
            rpu,
            hdr10_plus: Some(message()),
        };
        let pictures = vec![raw(nal(280)), raw(nal(380)), raw(None)];
        let fitted = dynamic(pictures).fit(1920, 800, 3, PQ).unwrap();
        let (dolby, nals) = fitted.dolby.as_ref().unwrap();
        assert_eq!(*dolby, Dolby::P81);
        assert_eq!(area(&nals[0]).get_offsets(), (0, 50, 0, 0));
        assert_eq!(area(&nals[1]).get_offsets(), (0, 50, 50, 0));
        // The last one has none of its own.
        assert_eq!(nals[1], nals[2]);
        let refresh = |nal: &[u8]| {
            let rpu = DoviRpu::parse_unspec62_nalu(nal).unwrap();
            rpu.vdr_dm_data.unwrap().scene_refresh_flag
        };
        assert_eq!((refresh(&nals[0]), refresh(&nals[1])), (0, 1));
        let json = fitted.hdr10_plus_file().unwrap().unwrap();
        assert_eq!(json.matches("\"AverageRGB\": 1234").count(), 3);
        let extras = fitted.hevc_extras();
        assert_eq!(extras.len(), 3);
        assert_eq!(extras[2].before, Some(sei(&message())));
    }

    #[test]
    fn leaves_out_what_does_not_fit() {
        let nal = rpu(0, 0, 0, 0).write_hevc_unspec62_nalu().unwrap();
        let picture = Raw {
            rpu: Some(nal),
            hdr10_plus: Some(message()),
        };
        let dynamic = dynamic(vec![picture; 2]);
        let mapped = dynamic.fit(1920, 800, 2, 1).unwrap();
        assert!(mapped.dolby.is_none() && mapped.hdr10_plus.is_none());
        assert_eq!(mapped.notes.len(), 2);
        assert!(dynamic.fit(1920, 800, 3, PQ).is_err());
    }

    #[test]
    fn describes_dolby_vision() {
        let config = Dolby::P81.hevc_config(3840, 2160, (24000, 1001));
        assert_eq!(config[..5], [1, 0, 8 << 1, 6 << 3 | 5, 1 << 4]);
        assert_eq!(dolby_box(&config), *b"dvvC");
        let config = Dolby::P5.hevc_config(1920, 1080, (60, 1));
        assert_eq!(config[..5], [1, 0, 5 << 1, 5 << 3 | 5, 0]);
        assert_eq!(dolby_box(&config), *b"dvcC");
    }

    #[test]
    fn writes_long_messages() {
        let nal = sei(&[7; 300]);
        assert_eq!(nal[..5], [78, 1, 4, 255, 45]);
    }
}
