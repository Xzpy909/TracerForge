//! Reads the headers of H.264 and HEVC, as far as the containers need them.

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
    let sps = H264Sequence::read(sequences.first()?)?;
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
    if matches!(sps.profile, 100 | 110 | 122 | 144 | 244) {
        out.push(0xfc | sps.chroma);
        out.push(0xf8 | sps.depths.0);
        out.push(0xf8 | sps.depths.1);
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

/// The part of a sequence parameter set of H.264 that is needed here. The decoder
/// has all of it, but only tells what matters for showing the video.
#[derive(Clone)]
pub struct H264Sequence {
    id: u32,
    profile: u8,
    chroma: u8,
    /// Bits per sample above 8, for brightness and color.
    depths: (u8, u8),
    has_color_planes: bool,
    /// The bits of the frame numbers in slice headers.
    frame_bits: u32,
    /// The bits of the numbers that tell the order. `None` if it is told in
    /// another way.
    number_bits: Option<u32>,
    has_only_frames: bool,
    /// Whether it says something about colors, the shape of pixels or times.
    pub has_usability: bool,
}

impl H264Sequence {
    pub fn read(nal: &[u8]) -> Option<H264Sequence> {
        let mut bits = Bits::new(nal);
        bits.bits(8)?;
        let profile = bits.bits(8)? as u8;
        bits.bits(16)?;
        let id = bits.code()?;
        let (mut chroma, mut depths, mut has_color_planes) = (1, (0, 0), false);
        if matches!(
            profile,
            44 | 83 | 86 | 100 | 110 | 118 | 122 | 128 | 134 | 135 | 138 | 139 | 244
        ) {
            chroma = bits.code_up_to(3)?;
            has_color_planes = chroma == 3 && bits.flag()?;
            depths = (bits.code_up_to(6)?, bits.code_up_to(6)?);
            bits.flag()?;
            if bits.flag()? {
                for list in 0..if chroma == 3 { 12 } else { 8 } {
                    if bits.flag()? {
                        bits.skip_scaling_list(if list < 6 { 16 } else { 64 })?;
                    }
                }
            }
        }
        let frame_bits = bits.code_up_to(12)? + 4;
        let number_bits = match bits.code()? {
            0 => Some(bits.code_up_to(12)? + 4),
            1 => {
                bits.flag()?;
                bits.code()?;
                bits.code()?;
                for _ in 0..bits.code_up_to(255)? {
                    bits.code()?;
                }
                None
            }
            _ => None,
        };
        // References, gaps, width and height
        bits.code()?;
        bits.flag()?;
        bits.code()?;
        bits.code()?;
        let has_only_frames = bits.flag()?;
        if !has_only_frames {
            bits.flag()?;
        }
        bits.flag()?;
        if bits.flag()? {
            for _ in 0..4 {
                bits.code()?;
            }
        }
        Some(H264Sequence {
            id,
            profile,
            chroma: chroma as u8,
            depths: (depths.0 as u8, depths.1 as u8),
            has_color_planes,
            frame_bits,
            number_bits,
            has_only_frames,
            has_usability: bits.flag()?,
        })
    }
}

/// Finds out in which order the pictures of an H.264 video are shown. Only the
/// usual way of numbering them is understood, which all videos with B-frames
/// have.
#[derive(Default)]
pub struct H264Order {
    sequences: Vec<H264Sequence>,
    /// The numbers of the picture parameter sets, and of the sequences they are for.
    pictures: Vec<(u32, u32)>,
    /// The number of the last picture that others refer to.
    previous: i64,
}

impl H264Order {
    /// Reads a picture with start codes: whether it starts a new group, in which
    /// numbers count from 0 again, and its number.
    pub fn place(&mut self, data: &[u8]) -> Option<(bool, i64)> {
        for unit in split(data) {
            match unit[0] & 31 {
                7 => {
                    if let Some(sps) = H264Sequence::read(unit) {
                        self.sequences.retain(|known| known.id != sps.id);
                        self.sequences.push(sps);
                    }
                }
                8 => {
                    let mut bits = Bits::new(&unit[..unit.len().min(16)]);
                    bits.bits(8)?;
                    if let (Some(id), Some(sequence)) = (bits.code(), bits.code()) {
                        self.pictures.retain(|known| known.0 != id);
                        self.pictures.push((id, sequence));
                    }
                }
                1 | 5 => return self.place_of(unit),
                _ => {}
            }
        }
        None
    }

    fn place_of(&mut self, nal: &[u8]) -> Option<(bool, i64)> {
        let is_instant = nal[0] & 31 == 5;
        let is_reference = nal[0] >> 5 & 3 != 0;
        let mut bits = Bits::new(&nal[..nal.len().min(48)]);
        bits.bits(8)?;
        // The number of the first macroblock and the type come first.
        bits.code()?;
        bits.code()?;
        let id = bits.code()?;
        let (_, sequence) = self.pictures.iter().find(|picture| picture.0 == id)?;
        let sps = self.sequences.iter().find(|sps| sps.id == *sequence)?;
        let number_bits = sps.number_bits?;
        if sps.has_color_planes {
            bits.bits(2)?;
        }
        bits.bits(sps.frame_bits)?;
        // Whether it is a single field, and which one
        if !sps.has_only_frames && bits.flag()? {
            bits.flag()?;
        }
        if is_instant {
            bits.code()?;
        }
        let low = i64::from(bits.bits(number_bits)?);
        if is_instant {
            self.previous = low;
            return Some((true, low));
        }
        let number = near(self.previous, low, number_bits);
        if is_reference {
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

    fn code_up_to(&mut self, most: u32) -> Option<u32> {
        self.code().filter(|&code| code <= most)
    }

    /// Goes past a scaling list of H.264.
    fn skip_scaling_list(&mut self, count: u32) -> Option<()> {
        let mut last = 8;
        for _ in 0..count {
            let code = self.code()?;
            // Codes stand for 0, 1, -1, 2, -2 and so on.
            let half = i64::from(code.div_ceil(2));
            let change = if code % 2 == 1 { half } else { -half };
            last = (last + change).rem_euclid(256);
            if last == 0 {
                break;
            }
        }
        Some(())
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

    /// Bits for making headers.
    #[derive(Default)]
    struct Written(Vec<bool>);

    impl Written {
        fn bits(mut self, value: u32, count: u32) -> Written {
            self.0
                .extend((0..count).rev().map(|place| value >> place & 1 == 1));
            self
        }

        fn code(self, value: u32) -> Written {
            let count = (value + 1).ilog2();
            self.bits(0, count).bits(value + 1, count + 1)
        }

        /// With a start code and the bytes that prevent others.
        fn unit(self) -> Vec<u8> {
            let mut out = vec![0, 0, 1];
            let mut zeros = 0;
            for bits in self.bits(1, 1).0.chunks(8) {
                let byte = (0..8).fold(0, |byte, place| {
                    byte << 1 | u8::from(bits.get(place) == Some(&true))
                });
                if zeros == 2 && byte <= 3 {
                    out.push(3);
                    zeros = 0;
                }
                zeros = if byte == 0 { zeros + 1 } else { 0 };
                out.push(byte);
            }
            out
        }
    }

    /// Interlaced High 4:2:2 with 10 bits, scaling lists and cropping. Numbers of
    /// frames have 4 bits and those for the order have 6.
    fn sequence() -> Vec<u8> {
        let mut bits = Written::default().bits(0x67, 8).bits(122, 8);
        bits = bits.bits(0, 8).bits(41, 8).code(3).code(2).code(2).code(2);
        bits = bits.bits(0, 1).bits(1, 1);
        // The first list goes back to the usual one: a change by -8.
        bits = bits.bits(1, 1).code(16);
        // The second one has 16 values, and the others are not there.
        bits = bits.bits(1, 1);
        for _ in 0..16 {
            bits = bits.code(1);
        }
        bits = bits.bits(0, 6).code(0).code(0).code(2).code(4).bits(0, 1);
        // 1920x1080, in fields
        bits = bits.code(119).code(33).bits(0, 1).bits(0, 1).bits(1, 1);
        bits = bits.bits(1, 1).code(0).code(0).code(0).code(2);
        bits.bits(1, 1).unit()
    }

    fn picture_set() -> Vec<u8> {
        let bits = Written::default().bits(0x68, 8);
        bits.code(5).code(3).bits(0, 2).code(0).unit()
    }

    fn slice(kind: u32, number: u32, field: Option<u32>) -> Vec<u8> {
        let mut bits = Written::default().bits(kind, 8).code(0).code(7).code(5);
        bits = bits.bits(0, 4);
        bits = match field {
            Some(field) => bits.bits(2 | field, 2),
            None => bits.bits(0, 1),
        };
        if kind & 31 == 5 {
            bits = bits.code(0);
        }
        bits.bits(number, 6).bits(0, 20).unit()
    }

    #[test]
    fn reads_h264_sequences() {
        let data = sequence();
        let sps = H264Sequence::read(&data[3..]).unwrap();
        assert_eq!((sps.id, sps.profile, sps.chroma), (3, 122, 2));
        assert_eq!((sps.depths, sps.frame_bits), ((2, 2), 4));
        assert_eq!(sps.number_bits, Some(6));
        assert!(!sps.has_only_frames && sps.has_usability);
        assert!(H264Sequence::read(&data[3..12]).is_none());

        let config = h264_config(&[data, picture_set()].concat()).unwrap();
        assert_eq!(config[..6], [1, 122, 0, 41, 0xff, 0xe1]);
        assert_eq!(config[config.len() - 4..], [0xfe, 0xfa, 0xfa, 0]);
    }

    #[test]
    fn orders_h264_pictures() {
        let mut order = H264Order::default();
        let first = [sequence(), picture_set(), slice(0x65, 0, None)].concat();
        assert_eq!(order.place(&first), Some((true, 0)));
        assert_eq!(order.place(&slice(0x41, 30, None)), Some((false, 30)));
        // Others do not refer to this one.
        assert_eq!(order.place(&slice(0x01, 10, Some(1))), Some((false, 10)));
        assert_eq!(order.place(&slice(0x41, 60, Some(0))), Some((false, 60)));
        assert_eq!(order.place(&slice(0x41, 4, None)), Some((false, 68)));
        assert_eq!(H264Order::default().place(&slice(0x65, 0, None)), None);
    }
}
