//! Takes the packets of videos apart.

/// A unit of an AV1 stream.
pub struct Obu<'a> {
    pub kind: u8,
    pub whole: &'a [u8],
    /// The same without its header.
    pub body: &'a [u8],
}

pub fn obus(mut data: &[u8]) -> impl Iterator<Item = Obu<'_>> {
    std::iter::from_fn(move || {
        let &head = data.first()?;
        let mut place = if head & 4 != 0 { 2 } else { 1 };
        let mut size = 0usize;
        if head & 2 != 0 {
            for shift in (0..56).step_by(7) {
                let &byte = data.get(place)?;
                place += 1;
                size |= usize::from(byte & 0x7f) << shift;
                if byte & 0x80 == 0 {
                    break;
                }
            }
        } else {
            size = data.len().checked_sub(place)?;
        }
        let (whole, rest) = data.split_at_checked(place.checked_add(size)?)?;
        data = rest;
        Some(Obu {
            kind: head >> 3 & 15,
            whole,
            body: &whole[place..],
        })
    })
}

/// How many bytes the length of a NAL unit takes, from the configuration of an
/// HEVC video.
pub fn hevc_length(config: &[u8]) -> Option<usize> {
    Some(usize::from(config.get(21)? & 3) + 1)
}

/// The NAL units of a packet, where each has its length in front.
pub fn nals(mut data: &[u8], length: usize) -> impl Iterator<Item = &[u8]> {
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

/// The messages in a NAL unit of HEVC for additional information, with their
/// types.
pub fn sei_messages(nal: &[u8]) -> Vec<(usize, Vec<u8>)> {
    let mut data = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &byte in nal.get(2..).unwrap_or_default() {
        // This one only prevents start codes.
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        data.push(byte);
    }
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
    let mut rest = &data[..];
    let messages = std::iter::from_fn(|| {
        // The last byte is the end of the unit.
        if rest.len() < 3 {
            return None;
        }
        let kind = number(&mut rest)?;
        let size = number(&mut rest)?;
        let (message, after) = rest.split_at_checked(size)?;
        rest = after;
        Some((kind, message.to_vec()))
    });
    messages.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_units() {
        let data = [0x12, 0, 0x0a, 2, 7, 8, 0x32, 1, 9];
        let found: Vec<_> = obus(&data).map(|obu| (obu.kind, obu.whole.len())).collect();
        assert_eq!(found, [(2, 2), (1, 4), (6, 3)]);
    }

    #[test]
    fn splits_messages() {
        let nal = [78, 1, 4, 2, 9, 9, 144, 4, 0, 0, 3, 1, 5, 0x80];
        assert_eq!(
            sei_messages(&nal),
            [(4, vec![9, 9]), (144, vec![0, 0, 1, 5])]
        );
        assert_eq!(sei_messages(&nal[..5]), []);
    }
}
