//! One adapter for each sound tracer.

use crate::{Codec, PcmFormat, Speaker, Stream, Trouble, TroubleKind, guard, obstacle};

/// Decoded sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub sample_rate: u32,
    /// Where each channel belongs.
    pub speakers: Vec<Speaker>,
    /// One value for each channel in turn, mostly from -1 to 1.
    pub samples: Vec<f32>,
}

impl Sound {
    /// Number of samples of each channel.
    pub fn len(&self) -> usize {
        self.samples.len() / self.speakers.len().max(1)
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

enum Adapter {
    Aac(Box<aac_tracer::Decoder>),
    Opus {
        decoder: opus_tracer::MultistreamDecoder,
        speakers: Vec<Speaker>,
        buffer: Vec<f32>,
    },
    /// The start of a file, which goes in front of each packet.
    Flac(Vec<u8>),
    Pcm {
        format: PcmFormat,
        sample_rate: u32,
        speakers: Vec<Speaker>,
    },
}

/// Decodes a sound stream with its tracer.
pub struct AudioDecoder {
    adapter: Adapter,
    stream: Stream,
}

impl AudioDecoder {
    /// Fails if there is no tracer for the stream, or if it does not accept the
    /// configuration.
    pub fn new(stream: &Stream) -> Result<AudioDecoder, Trouble> {
        if let Some(trouble) = obstacle(stream) {
            return Err(trouble);
        }
        let adapter = guard(|| new_adapter(stream))?;
        Ok(AudioDecoder {
            adapter,
            stream: stream.clone(),
        })
    }

    /// Decodes a packet.
    pub fn decode(&mut self, data: &[u8]) -> Result<Sound, Trouble> {
        let result = guard(|| self.adapter.decode(data));
        if result
            .as_ref()
            .is_err_and(|trouble| trouble.kind == TroubleKind::Crashed)
        {
            self.reset();
        }
        result
    }

    /// Prepares for a packet from somewhere else in the file.
    pub fn reset(&mut self) {
        if let Ok(adapter) = guard(|| new_adapter(&self.stream)) {
            self.adapter = adapter;
        }
    }
}

fn trouble_aac(error: aac_tracer::DecodeError) -> Trouble {
    let kind = match error {
        aac_tracer::DecodeError::Unsupported(_) => TroubleKind::Unsupported,
        _ => TroubleKind::Damaged,
    };
    Trouble::new(kind, error)
}

fn trouble_opus(error: opus_tracer::Error) -> Trouble {
    Trouble::new(TroubleKind::Damaged, error)
}

/// Opus always decodes to this rate here.
const OPUS_RATE: u32 = 48000;

fn new_adapter(stream: &Stream) -> Result<Adapter, Trouble> {
    let missing = || {
        Trouble::new(
            TroubleKind::Damaged,
            "the container has no decoder configuration",
        )
    };
    let config = stream.config.as_deref();
    match stream.codec {
        Codec::Aac => {
            let config = aac_tracer::AudioConfig::new(config.ok_or_else(missing)?);
            let config = config.map_err(trouble_aac)?;
            Ok(Adapter::Aac(Box::new(aac_tracer::Decoder::new(config))))
        }
        Codec::Opus => {
            let config = config.ok_or_else(missing)?;
            let head = if config.starts_with(b"OpusHead") {
                opus_tracer::OpusHead::parse(config)
            } else {
                opus_tracer::OpusHead::parse(&opus_head(config).ok_or_else(missing)?)
            };
            let head = head.map_err(trouble_opus)?;
            let channels = head.mapping.channels();
            let speakers = match head.mapping_family {
                0 | 1 => Speaker::of_opus(channels),
                _ => vec![Speaker::Unknown; channels],
            };
            let decoder = opus_tracer::MultistreamDecoder::new(OPUS_RATE, head.mapping);
            let mut decoder = decoder.map_err(trouble_opus)?;
            decoder.set_gain(head.output_gain);
            // The longest packet has 120 ms.
            let buffer = vec![0.0; OPUS_RATE as usize * 120 / 1000 * channels];
            Ok(Adapter::Opus {
                decoder,
                speakers,
                buffer,
            })
        }
        Codec::Flac => {
            let config = config.ok_or_else(missing)?;
            Ok(Adapter::Flac(flac_head(config).ok_or_else(missing)?))
        }
        Codec::Pcm(format) => {
            let audio = stream.audio.as_ref().ok_or_else(missing)?;
            if !matches!(
                (format.bits, format.is_float),
                (8 | 16 | 24 | 32, false) | (32 | 64, true)
            ) || audio.channels == 0
                || audio.sample_rate == 0
            {
                let what = format!("PCM with {} bits", format.bits);
                return Err(Trouble::new(TroubleKind::Unsupported, what));
            }
            Ok(Adapter::Pcm {
                format,
                sample_rate: audio.sample_rate,
                speakers: Speaker::of_wave(audio.channels as usize),
            })
        }
        _ => Err(Trouble::new(TroubleKind::NoTracer, "this is not sound")),
    }
}

/// Turns a `dOps` box of an MP4 file into the header of Ogg files. It has the
/// same fields, but with the most significant byte first.
fn opus_head(dops: &[u8]) -> Option<Vec<u8>> {
    let (fixed, table) = dops.split_at_checked(11)?;
    let &[_, channels, s0, s1, r0, r1, r2, r3, g0, g1, family] = fixed else {
        return None;
    };
    let mut head = b"OpusHead".to_vec();
    head.extend([1, channels, s1, s0, r3, r2, r1, r0, g1, g0, family]);
    head.extend(table);
    Some(head)
}

/// Turns the configuration into the start of a FLAC file. MKV files have it
/// already, and MP4 files have something else in the first four bytes.
pub(crate) fn flac_head(config: &[u8]) -> Option<Vec<u8>> {
    // Of the metadata, only the first block says something about the sound.
    let info = config.get(4..42)?;
    let mut head = b"fLaC".to_vec();
    head.extend(info);
    head[4] |= 0x80;
    // The length and the checksum are for the whole file, not for a packet.
    head[21] &= 0xf0;
    head[22..].fill(0);
    Some(head)
}

fn trouble_flac(error: flac_tracer::Error) -> Trouble {
    Trouble::new(TroubleKind::Damaged, error)
}

impl Adapter {
    fn decode(&mut self, data: &[u8]) -> Result<Sound, Trouble> {
        match self {
            Adapter::Aac(decoder) => {
                let frame = decoder.decode(data).map_err(trouble_aac)?;
                let channels = frame.channels();
                let mut samples = Vec::with_capacity(frame.len() * channels.len());
                for index in 0..frame.len() {
                    samples.extend(channels.iter().map(|channel| channel[index]));
                }
                let speakers = frame
                    .speakers()
                    .iter()
                    .map(|&speaker| speaker.into())
                    .collect();
                Ok(Sound {
                    sample_rate: frame.sample_rate(),
                    speakers,
                    samples,
                })
            }
            Adapter::Opus {
                decoder,
                speakers,
                buffer,
            } => {
                let length = decoder.decode(data, buffer).map_err(trouble_opus)?;
                Ok(Sound {
                    sample_rate: OPUS_RATE,
                    speakers: speakers.clone(),
                    samples: buffer[..length * speakers.len()].to_vec(),
                })
            }
            Adapter::Flac(head) => {
                let input = std::io::Read::chain(&head[..], data);
                let mut reader = flac_tracer::FlacReader::new(input).map_err(trouble_flac)?;
                let mut samples = Vec::new();
                let info = reader.stream_info();
                let (sample_rate, channels) = (info.sample_rate, info.channels as usize);
                while let Some(frame) = reader.next_frame().map_err(trouble_flac)? {
                    frame.append_interleaved_f32(&mut samples);
                }
                Ok(Sound {
                    sample_rate,
                    speakers: Speaker::of_wave(channels),
                    samples,
                })
            }
            Adapter::Pcm {
                format,
                sample_rate,
                speakers,
            } => Ok(Sound {
                sample_rate: *sample_rate,
                samples: read_pcm(data, *format, speakers.len()),
                speakers: speakers.clone(),
            }),
        }
    }
}

fn read_pcm(data: &[u8], format: PcmFormat, channels: usize) -> Vec<f32> {
    let size = format.bits as usize / 8;
    let whole = data.len() / (size * channels) * (size * channels);
    let convert = |sample: &[u8]| {
        // The most significant byte goes to the top.
        let mut bits = [0; 8];
        for (index, &byte) in sample.iter().enumerate() {
            let from_top = if format.is_big_endian {
                index
            } else {
                size - 1 - index
            };
            bits[from_top] = byte;
        }
        let bits = u64::from_be_bytes(bits);
        match (format.is_float, format.bits) {
            (true, 32) => f32::from_bits((bits >> 32) as u32),
            (true, _) => f64::from_bits(bits) as f32,
            (false, _) => {
                let bits = if format.is_signed {
                    bits
                } else {
                    bits ^ 1 << 63
                };
                (bits as i64 as f64 / (1u64 << 63) as f64) as f32
            }
        }
    };
    data[..whole].chunks_exact(size).map(convert).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_uncompressed_sound() {
        let format = |bits, is_float, is_signed, is_big_endian| PcmFormat {
            bits,
            is_float,
            is_signed,
            is_big_endian,
        };
        assert_eq!(
            read_pcm(&[0, 0x40, 0, 0x80], format(16, false, true, false), 2),
            [0.5, -1.0]
        );
        assert_eq!(
            read_pcm(&[0x40, 0, 0], format(24, false, true, true), 1),
            [0.5]
        );
        assert_eq!(
            read_pcm(&[128, 0], format(8, false, false, false), 1),
            [0.0, -1.0]
        );
        assert_eq!(
            read_pcm(&0.25f32.to_le_bytes(), format(32, true, true, false), 1),
            [0.25]
        );
        assert_eq!(
            read_pcm(&0.25f64.to_be_bytes(), format(64, true, true, true), 1),
            [0.25]
        );
        // A sample that is cut off is left out.
        assert_eq!(
            read_pcm(&[0; 5], format(16, false, true, false), 2),
            [0.0, 0.0]
        );
    }

    #[test]
    fn converts_the_header_of_opus() {
        let dops = [0, 2, 1, 56, 0, 0, 0xbb, 0x80, 0, 0, 0];
        let head = opus_tracer::OpusHead::parse(&opus_head(&dops).unwrap()).unwrap();
        assert_eq!((head.pre_skip, head.input_sample_rate), (312, 48000));
        assert_eq!(head.mapping.channels(), 2);
    }
}
