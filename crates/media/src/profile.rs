//! Reads from the decoder configuration which variant of a codec it is.

use crate::{Codec, Stream};

/// Profile and level for people to read, such as `High, level 4.1`.
pub fn profile(stream: &Stream) -> Option<String> {
    let config = stream.config.as_deref()?;
    match stream.codec {
        Codec::H264 => h264(config),
        Codec::Hevc => hevc(config),
        Codec::Av1 => av1(config),
        Codec::Aac => aac(config),
        _ => None,
    }
}

/// `avcC`, with the names of H.264, annex A.
fn h264(config: &[u8]) -> Option<String> {
    let &[_, profile, constraints, level, ..] = config else {
        return None;
    };
    let is_intra = constraints & 0x10 != 0;
    let name = match profile {
        66 if constraints & 0x40 != 0 => "Constrained Baseline",
        66 => "Baseline",
        77 => "Main",
        88 => "Extended",
        100 => "High",
        110 if is_intra => "High 10 Intra",
        110 => "High 10",
        122 if is_intra => "High 4:2:2 Intra",
        122 => "High 4:2:2",
        244 if is_intra => "High 4:4:4 Intra",
        244 => "High 4:4:4 Predictive",
        44 => "CAVLC 4:4:4 Intra",
        other => return Some(format!("profile {other}")),
    };
    Some(format!("{name}, level {}.{}", level / 10, level % 10))
}

/// `hvcC`, with the names of H.265, annex A.
fn hevc(config: &[u8]) -> Option<String> {
    let (profile, level) = (config.get(1)? & 31, *config.get(12)?);
    let name = match profile {
        1 => "Main".into(),
        2 => "Main 10".into(),
        3 => "Main Still Picture".into(),
        4 => "range extensions".into(),
        5 => "High Throughput".into(),
        9 => "screen content coding".into(),
        other => format!("profile {other}"),
    };
    let tier = if config[1] & 32 != 0 {
        ", High tier"
    } else {
        ""
    };
    Some(format!(
        "{name}{tier}, level {}.{}",
        level / 30,
        level % 30 / 3
    ))
}

/// `av1C`, with the names of the AV1 specification, annex A.
fn av1(config: &[u8]) -> Option<String> {
    let codes = *config.get(1)?;
    let level = codes & 31;
    let name = ["Main", "High", "Professional"].get(usize::from(codes >> 5))?;
    Some(format!("{name}, level {}.{}", 2 + level / 4, level % 4))
}

/// `AudioSpecificConfig` of MPEG-4, section 1.6.
fn aac(config: &[u8]) -> Option<String> {
    let first = u16::from_be_bytes([*config.first()?, *config.get(1)?]);
    let kind = match first >> 11 {
        31 => 32 + (first >> 5 & 63),
        kind => kind,
    };
    Some(match kind {
        1 => "Main".into(),
        2 => "LC".into(),
        5 => "HE-AAC".into(),
        29 => "HE-AAC v2".into(),
        23 => "LD".into(),
        39 => "ELD".into(),
        42 => "USAC".into(),
        other => format!("object type {other}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_profiles() {
        let h264 = |bytes: &[u8]| h264(bytes).unwrap();
        assert_eq!(
            h264(&[1, 244, 0, 41, 0]),
            "High 4:4:4 Predictive, level 4.1"
        );
        assert_eq!(
            h264(&[1, 66, 0xc0, 30, 0]),
            "Constrained Baseline, level 3.0"
        );
        let mut config = [0; 13];
        (config[1], config[12]) = (2, 153);
        assert_eq!(hevc(&config).unwrap(), "Main 10, level 5.1");
        assert_eq!(av1(&[0x81, 0x08]).unwrap(), "Main, level 4.0");
        assert_eq!(aac(&[0x12, 0x10]).unwrap(), "LC");
        assert_eq!(super::h264(&[1]), None);
    }
}
