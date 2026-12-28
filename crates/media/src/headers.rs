//! Reads the headers of H.264 and HEVC, as far as the containers need them.

use r264_tracer::nal::NalUnit;
use r264_tracer::pps::Pps;
use r264_tracer::slice::SliceHeader;
use r264_tracer::sps::{PicOrderCntType, Sps};

/// Types of NAL units in HEVC.
pub const VPS: u8 = 32;
pub const SPS: u8 = 33;
pub const PPS: u8 = 34;

/// Splits data with start codes into NAL units.
pub fn split(data: &[u8]) -> Vec<&[u8]> {
    r265_tracer::split_annex_b(data)
}

/// Puts the length in front of each NAL unit, in place of start codes.
pub fn with_lengths(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    for nal in split(data) {
        out.extend((nal.len() as u32).to_be_bytes());
        out.extend(nal);
    }
    out
}

/// The contents of an `avcC` box, from data with start codes that has the
/// parameter sets.
pub fn h264_config(data: &[u8]) -> Option<Vec<u8>> {
    let units = split(data);
    let of_kind = |kind: u8| -> Vec<&[u8]> {
        let mut found: Vec<&[u8]> = Vec::new();
        for &unit in units.iter().filter(|unit| unit[0] & 31 == kind) {
            if !found.contains(&unit) {
                found.push(unit);
            }
        }
        found
    };
    let (sequences, pictures) = (of_kind(7), of_kind(8));
    let sps = Sps::parse(&NalUnit::parse(sequences.first()?).ok()?.rbsp).ok()?;
    if pictures.is_empty() || sequences.len() > 31 || pictures.len() > 255 {
        return None;
    }
    let mut out = vec![1];
    out.extend(sequences[0].get(1..4)?);
    out.extend([0xff, 0xe0 | sequences.len() as u8]);
    let put = |out: &mut Vec<u8>, sets: &[&[u8]]| {
        for set in sets {
            out.extend(u16::try_from(set.len()).ok()?.to_be_bytes());
            out.extend(*set);
        }
        Some(())
    };
    put(&mut out, &sequences)?;
    out.push(pictures.len() as u8);
    put(&mut out, &pictures)?;
    if matches!(sps.profile_idc, 100 | 110 | 122 | 144 | 244) {
        out.push(0xfc | sps.chroma_format_idc);
        out.push(0xf8 | (sps.bit_depth_luma - 8));
        out.push(0xf8 | (sps.bit_depth_chroma - 8));
        out.push(0);
    }
    Some(out)
}

/// The contents of an `hvcC` box, from data with start codes that has the
/// parameter sets.
pub fn hevc_config(data: &[u8]) -> Option<Vec<u8>> {
    let units = split(data);
    let first = |kind| units.iter().find(|unit| unit[0] >> 1 & 63 == kind);
    let (vps, sps, pps) = (first(VPS)?, first(SPS)?, first(PPS)?);
    let mut order = HevcOrder::default();
    order.read_sps(sps)?;
    order.config(vps, sps, pps)
}

/// Finds out in which order the pictures of an H.264 video are shown. Only the
/// usual way of numbering them is understood, which all videos with B-frames
/// have.
#[derive(Default)]
pub struct H264Order {
    sequences: Vec<Sps>,
    pictures: Vec<Pps>,
    /// The number of the last picture that others refer to.
    previous: i64,
}

impl H264Order {
    /// Reads a picture with start codes: whether it starts a new group, in which
    /// numbers count from 0 again, and its number.
    pub fn place(&mut self, data: &[u8]) -> Option<(bool, i64)> {
        for unit in split(data) {
            let Ok(nal) = NalUnit::parse(unit) else {
                continue;
            };
            match unit[0] & 31 {
                7 => {
                    if let Ok(sps) = Sps::parse(&nal.rbsp) {
                        let id = sps.seq_parameter_set_id;
                        self.sequences
                            .retain(|known| known.seq_parameter_set_id != id);
                        self.sequences.push(sps);
                    }
                }
                8 => {
                    let chroma = |id| {
                        let mut known = self.sequences.iter();
                        known
                            .find(|sps| sps.seq_parameter_set_id == id)
                            .map_or(1, |sps| sps.chroma_format_idc)
                    };
                    if let Ok(pps) = Pps::parse(&nal.rbsp, chroma) {
                        let id = pps.pic_parameter_set_id;
                        self.pictures
                            .retain(|known| known.pic_parameter_set_id != id);
                        self.pictures.push(pps);
                    }
                }
                1 | 5 => return self.place_of(&nal),
                _ => {}
            }
        }
        None
    }

    fn place_of(&mut self, nal: &NalUnit) -> Option<(bool, i64)> {
        // The number of the first macroblock and the type come first.
        let mut bits = Bits::new(&nal.rbsp[..nal.rbsp.len().min(16)]);
        bits.code()?;
        bits.code()?;
        let id = bits.code()?;
        let mut pictures = self.pictures.iter();
        let pps = pictures.find(|pps| u32::from(pps.pic_parameter_set_id) == id)?;
        let mut sequences = self.sequences.iter();
        let sps = sequences.find(|sps| sps.seq_parameter_set_id == pps.seq_parameter_set_id)?;
        let PicOrderCntType::Lsb {
            log2_max_pic_order_cnt_lsb,
        } = sps.pic_order_cnt
        else {
            return None;
        };
        let (slice, _) = SliceHeader::parse(nal, sps, pps).ok()?;
        let low = i64::from(slice.pic_order_cnt_lsb);
        if slice.idr {
            self.previous = low;
            return Some((true, low));
        }
        let number = near(self.previous, low, log2_max_pic_order_cnt_lsb.into());
        if slice.nal_ref_idc != 0 {
            self.previous = number;
        }
        Some((false, number))
    }
}

/// The whole number, if only its lower bits are known. It is close to the
/// previous one.
fn near(previous: i64, low: i64, bits: u32) -> i64 {
    let size = 1 << bits;
    let previous_low = previous & (size - 1);
    let high = previous - previous_low;
    if low < previous_low && previous_low - low >= size / 2 {
        high + size + low
    } else if low > previous_low && low - previous_low > size / 2 {
        high - size + low
    } else {
        high + low
    }
}

/// Reads bits, without the bytes that only prevent start codes.
struct Bits {
    data: Vec<u8>,
    place: usize,
}

impl Bits {
    fn new(nal: &[u8]) -> Bits {
        let mut data = Vec::with_capacity(nal.len());
        let mut zeros = 0;
        for &byte in nal {
            if zeros >= 2 && byte == 3 {
                zeros = 0;
                continue;
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            data.push(byte);
        }
        Bits { data, place: 0 }
    }

    fn bits(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.data.get(self.place / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.place % 8) & 1);
            self.place += 1;
        }
        Some(value)
    }

    fn flag(&mut self) -> Option<bool> {
        Some(self.bits(1)? != 0)
    }

    /// An Exp-Golomb code.
    fn code(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1 << zeros) - 1 + self.bits(zeros)?)
    }
}

/// Finds out in which order pictures are shown.
#[derive(Default)]
pub struct HevcOrder {
    /// The bits of the numbers in slice headers.
    number_bits: u32,
    has_color_planes: bool,
    has_output_flag: bool,
    extra_bits: u32,
    /// The profile and level, as they are in the sequence header.
    profile: Vec<u8>,
    chroma: u32,
    depths: (u32, u32),
    sub_layers: u32,
    is_nested: bool,
    group: u32,
    previous: i64,
}

impl HevcOrder {
    /// Bits per sample.
    pub fn bits(&self) -> u32 {
        self.depths.0 + 8
    }

    pub fn read_sps(&mut self, nal: &[u8]) -> Option<()> {
        let mut bits = Bits::new(nal);
        bits.bits(16 + 4)?;
        self.sub_layers = bits.bits(3)?;
        self.is_nested = bits.flag()?;
        self.profile = bits.data.get(3..15)?.to_vec();
        bits.bits(96)?;
        let mut present = Vec::new();
        for _ in 0..self.sub_layers {
            present.push((bits.flag()?, bits.flag()?));
        }
        if self.sub_layers > 0 {
            bits.bits(2 * (8 - self.sub_layers))?;
        }
        for (has_profile, has_level) in present {
            for (is_there, count) in [(has_profile, 88), (has_level, 8)] {
                for _ in 0..if is_there { count } else { 0 } {
                    bits.bits(1)?;
                }
            }
        }
        bits.code()?;
        self.chroma = bits.code()?;
        self.has_color_planes = self.chroma == 3 && bits.flag()?;
        bits.code()?;
        bits.code()?;
        if bits.flag()? {
            for _ in 0..4 {
                bits.code()?;
            }
        }
        self.depths = (bits.code()?, bits.code()?);
        self.number_bits = bits.code()? + 4;
        (self.number_bits <= 16).then_some(())
    }

    pub fn read_pps(&mut self, nal: &[u8]) -> Option<()> {
        let mut bits = Bits::new(nal);
        bits.bits(16)?;
        bits.code()?;
        bits.code()?;
        bits.flag()?;
        self.has_output_flag = bits.flag()?;
        self.extra_bits = bits.bits(3)?;
        Some(())
    }

    /// The group and the place in it of the picture with this first slice.
    pub fn place(&mut self, nal: &[u8]) -> Option<(u32, i64)> {
        let kind = nal[0] >> 1 & 63;
        let layer = nal.get(1)? & 7;
        let mut bits = Bits::new(&nal[..nal.len().min(64)]);
        bits.bits(17)?;
        if (16..=23).contains(&kind) {
            bits.flag()?;
        }
        bits.code()?;
        bits.bits(self.extra_bits)?;
        bits.code()?;
        if self.has_output_flag {
            bits.flag()?;
        }
        if self.has_color_planes {
            bits.bits(2)?;
        }
        let is_fresh = matches!(kind, 16..=20);
        let is_instant = matches!(kind, 19 | 20);
        let low = if is_instant {
            0
        } else {
            i64::from(bits.bits(self.number_bits)?)
        };
        if is_fresh {
            self.group += 1;
            self.previous = low;
            return Some((self.group, low));
        }
        let number = near(self.previous, low, self.number_bits);
        // Pictures that others never refer to do not count for the next one.
        let is_reference = kind > 15 || kind % 2 == 1;
        if layer == 1 && is_reference && !(6..=9).contains(&kind) {
            self.previous = number;
        }
        Some((self.group, number))
    }

    /// The contents of an `hvcC` box, which MKV files have too.
    pub fn config(&self, vps: &[u8], sps: &[u8], pps: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![1];
        out.extend(&self.profile);
        out.extend([0xf0, 0, 0xfc]);
        out.push(0xfc | self.chroma as u8);
        out.push(0xf8 | self.depths.0 as u8);
        out.push(0xf8 | self.depths.1 as u8);
        out.extend([0, 0]);
        // The last two bits: lengths have four bytes.
        out.push(((self.sub_layers + 1) as u8) << 3 | u8::from(self.is_nested) << 2 | 3);
        out.push(3);
        for (kind, nal) in [(VPS, vps), (SPS, sps), (PPS, pps)] {
            out.push(0x80 | kind);
            out.extend([0, 1]);
            out.extend(u16::try_from(nal.len()).ok()?.to_be_bytes());
            out.extend(nal);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_extra_bytes() {
        let bits = Bits::new(&[1, 0, 0, 3, 1, 0, 0, 3, 0, 0, 3]);
        assert_eq!(bits.data, [1, 0, 0, 1, 0, 0, 0, 0]);
    }

    #[test]
    fn reads_codes() {
        // 1, 010, 011, 00100
        let mut bits = Bits::new(&[0b1010_0110, 0b0100_0000]);
        assert_eq!(
            [(); 4].map(|()| bits.code()),
            [Some(0), Some(1), Some(2), Some(3)]
        );
    }

    #[test]
    fn counts_on_with_few_bits() {
        assert_eq!(near(14, 2, 4), 18);
        assert_eq!(near(16, 14, 4), 14);
        assert_eq!(near(20, 6, 4), 22);
    }

    #[test]
    fn replaces_start_codes() {
        let data = [0, 0, 0, 1, 7, 7, 0, 0, 1, 8, 0, 3];
        assert_eq!(with_lengths(&data), [0, 0, 0, 2, 7, 7, 0, 0, 0, 3, 8, 0, 3]);
        assert_eq!(h264_config(&data), None);
    }
}
