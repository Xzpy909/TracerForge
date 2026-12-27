//! Reads the raw video on its way to the encoder.

use std::io::{self, BufRead};

/// The first line of the video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Format {
    pub width: usize,
    pub height: usize,
    pub bits: u32,
    /// How much smaller the color planes are, as powers of two. `None` stands
    /// for video without color.
    pub chroma_shift: Option<(u32, u32)>,
}

impl Format {
    pub fn parse(line: &str) -> Option<Format> {
        let mut fields = line.split_whitespace();
        if fields.next() != Some("YUV4MPEG2") {
            return None;
        }
        let mut format = Format {
            width: 0,
            height: 0,
            bits: 8,
            chroma_shift: Some((1, 1)),
        };
        for field in fields {
            let (kind, value) = field.split_at_checked(1)?;
            match kind {
                "W" => format.width = value.parse().ok()?,
                "H" => format.height = value.parse().ok()?,
                "C" => {
                    let (chroma, rest) = match value.strip_prefix("mono") {
                        Some(rest) => (None, rest),
                        None => {
                            let (layout, rest) = value.split_at_checked(3)?;
                            let shift = match layout {
                                "420" => (1, 1),
                                "422" => (1, 0),
                                "444" => (0, 0),
                                _ => return None,
                            };
                            (Some(shift), rest)
                        }
                    };
                    format.chroma_shift = chroma;
                    format.bits = rest.trim_start_matches('p').parse().unwrap_or(8);
                }
                _ => {}
            }
        }
        (format.width > 0 && format.height > 0).then_some(format)
    }

    fn chroma_size(&self) -> Option<(usize, usize)> {
        let (x, y) = self.chroma_shift?;
        Some((
            (self.width + x as usize) >> x,
            (self.height + y as usize) >> y,
        ))
    }

    fn sample_size(&self) -> usize {
        if self.bits > 8 { 2 } else { 1 }
    }

    /// The number of bytes of a frame.
    pub fn frame_size(&self) -> usize {
        let chroma = self
            .chroma_size()
            .map_or(0, |(width, height)| 2 * width * height);
        (self.width * self.height + chroma) * self.sample_size()
    }

    /// Makes a small picture for the screen, with four bytes for each pixel.
    /// `is_bt709` tells which colors the numbers mean.
    pub fn thumbnail(&self, frame: &[u8], limit: usize, is_bt709: bool) -> (u32, u32, Vec<u8>) {
        let step = self.width.div_ceil(limit).max(1);
        let (width, height) = (self.width / step, self.height / step);
        let size = self.sample_size();
        let sample = |place: usize| -> f32 {
            let value = match size {
                1 => u32::from(frame[place]),
                _ => u32::from(u16::from_le_bytes([frame[2 * place], frame[2 * place + 1]])),
            };
            value as f32 / (1 << (self.bits - 8)) as f32
        };
        let (red_v, green_u, green_v, blue_u) = match is_bt709 {
            true => (1.793, -0.213, -0.533, 2.112),
            false => (1.596, -0.392, -0.813, 2.017),
        };
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                let (x, y) = (x * step, y * step);
                let luma = 1.164 * (sample(y * self.width + x) - 16.0);
                let (u, v) = match (self.chroma_shift, self.chroma_size()) {
                    (Some((shift_x, shift_y)), Some((width, height))) => {
                        let place = (y >> shift_y) * width + (x >> shift_x);
                        let start = self.width * self.height;
                        (
                            sample(start + place) - 128.0,
                            sample(start + width * height + place) - 128.0,
                        )
                    }
                    _ => (0.0, 0.0),
                };
                let color = [
                    luma + red_v * v,
                    luma + green_u * u + green_v * v,
                    luma + blue_u * u,
                ];
                pixels.extend(color.map(|value| value.clamp(0.0, 255.0) as u8));
                pixels.push(255);
            }
        }
        (width as u32, height as u32, pixels)
    }
}

/// Reads the next frame with the line in front of it. Returns whether there was
/// one.
pub fn read_frame(
    input: &mut impl BufRead,
    format: &Format,
    line: &mut Vec<u8>,
    frame: &mut Vec<u8>,
) -> io::Result<bool> {
    line.clear();
    if input.read_until(b'\n', line)? == 0 {
        return Ok(false);
    }
    if !line.starts_with(b"FRAME") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the raw video is damaged",
        ));
    }
    frame.resize(format.frame_size(), 0);
    input.read_exact(frame)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_format() {
        let format = Format::parse("YUV4MPEG2 C420p10 W1280 H641 F24000:1001 Ip A0:0 XLENGTH=21");
        let format = format.unwrap();
        assert_eq!((format.width, format.height, format.bits), (1280, 641, 10));
        assert_eq!(format.frame_size(), 2 * (1280 * 641 + 2 * 640 * 321));
        let format = Format::parse("YUV4MPEG2 W4 H2 Cmono").unwrap();
        assert_eq!(format.frame_size(), 8);
        assert_eq!(Format::parse("RIFF"), None);
    }

    #[test]
    fn makes_small_pictures() {
        let format = Format::parse("YUV4MPEG2 W4 H4 C420jpeg").unwrap();
        let mut frame = vec![235; 16];
        frame.extend([128; 8]);
        let (width, height, pixels) = format.thumbnail(&frame, 2, true);
        assert_eq!((width, height, pixels.len()), (2, 2, 16));
        assert_eq!(pixels[..4], [254, 254, 254, 255]);
    }
}
