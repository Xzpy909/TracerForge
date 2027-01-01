//! What a video says about its colors, and how encoders are told.

use serde::{Deserialize, Serialize};
use tracerforge_media::{Color, Mastering, Picture};
use tracerforge_shared::job::Encoder;

/// The names of a code point of ITU-T H.273: for x264 and x265, and for av1enc.
type Names = (u8, &'static str, &'static str);

const PRIMARIES: &[Names] = &[
    (1, "bt709", "bt709"),
    (4, "bt470m", "bt470m"),
    (5, "bt470bg", "bt470bg"),
    (6, "smpte170m", "smpte170m"),
    (7, "smpte240m", "smpte240m"),
    (8, "film", "film"),
    (9, "bt2020", "bt2020"),
    (10, "smpte428", "smpte428"),
    (11, "smpte431", "smpte431"),
    (12, "smpte432", "smpte432"),
    (22, "", "ebu3213"),
];

const TRANSFERS: &[Names] = &[
    (1, "bt709", "bt709"),
    (4, "bt470m", "gamma22"),
    (5, "bt470bg", "gamma28"),
    (6, "smpte170m", "smpte170m"),
    (7, "smpte240m", "smpte240m"),
    (8, "linear", "linear"),
    (9, "log100", "9"),
    (10, "log316", "10"),
    (11, "iec61966-2-4", "11"),
    (12, "bt1361e", "12"),
    (13, "iec61966-2-1", "srgb"),
    (14, "bt2020-10", "bt2020-10"),
    (15, "bt2020-12", "bt2020-12"),
    (16, "smpte2084", "pq"),
    (17, "smpte428", "smpte428"),
    (18, "arib-std-b67", "hlg"),
];

const MATRICES: &[Names] = &[
    (1, "bt709", "bt709"),
    (4, "fcc", "fcc"),
    (5, "bt470bg", "bt470bg"),
    (6, "smpte170m", "smpte170m"),
    (7, "smpte240m", "smpte240m"),
    (8, "ycgco", "ycgco"),
    (9, "bt2020nc", "bt2020nc"),
    (10, "bt2020c", "bt2020c"),
    (11, "smpte2085", "smpte2085"),
    (12, "chroma-derived-nc", "12"),
    (13, "chroma-derived-c", "13"),
    (14, "ictcp", "ictcp"),
];

fn name_of(names: &[Names], number: Option<u8>, encoder: Encoder) -> String {
    let found = names.iter().find(|name| Some(name.0) == number);
    let name = found.map_or("", |&(_, other, av1)| match encoder {
        Encoder::Av1 => av1,
        _ => other,
    });
    name.to_owned()
}

fn number_of(names: &[Names], text: &str) -> Option<u8> {
    let found = names.iter().find(|name| [name.1, name.2].contains(&text));
    match text {
        "unknown" | "undef" => Some(2),
        _ => found.map(|name| name.0).or_else(|| text.parse().ok()),
    }
}

/// An option and its value.
pub type Pair = (String, String);

/// For the window: what each encoder is told if the user says nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ColorOptions {
    pub av1: Vec<Pair>,
    pub x264: Vec<Pair>,
    pub x265: Vec<Pair>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Colors {
    pub primaries: Option<u8>,
    pub transfer: Option<u8>,
    pub matrix: Option<u8>,
    /// 1 stands for the full range.
    pub range: Option<u8>,
    /// Where the color samples are: 0 left, 1 center, 2 top left, 3 top.
    pub chroma: Option<u8>,
    mastering_x: Option<Vec<f64>>,
    mastering_y: Option<Vec<f64>>,
    white_x: Option<f64>,
    white_y: Option<f64>,
    min_luminance: Option<f64>,
    max_luminance: Option<f64>,
    max_light: Option<u64>,
    average_light: Option<u64>,
    pub aspect_x: Option<u32>,
    pub aspect_y: Option<u32>,
}

impl Colors {
    /// The same that the VapourSynth plugin tells about a video.
    pub fn of(color: Color, picture: Option<&Picture>, mastering: Option<&Mastering>) -> Colors {
        let chroma = picture.filter(|picture| picture.chroma_shift != (0, 0));
        let chroma = chroma.map(|picture| match picture.is_chroma_at_edge {
            (true, false) => 0,
            (false, false) => 1,
            (true, true) => 2,
            (false, true) => 3,
        });
        let mut colors = Colors {
            primaries: Some(color.primaries),
            transfer: Some(color.transfer),
            matrix: Some(color.matrix),
            range: color.full_range.map(u8::from),
            chroma,
            ..Colors::default()
        };
        if let Some(mastering) = mastering {
            colors.set_mastering(mastering);
        }
        colors
    }

    fn set_mastering(&mut self, mastering: &Mastering) {
        if let Some(points) = mastering.primaries {
            self.mastering_x = Some(points.map(|point| point.0).to_vec());
            self.mastering_y = Some(points.map(|point| point.1).to_vec());
        }
        if let Some((x, y)) = mastering.white_point {
            (self.white_x, self.white_y) = (Some(x), Some(y));
        }
        if let Some((low, high)) = mastering.luminance {
            (self.min_luminance, self.max_luminance) = (Some(low), Some(high));
        }
        if let Some((pixel, average)) = mastering.content_light {
            (self.max_light, self.average_light) = (Some(pixel), Some(average));
        }
    }

    pub fn color(&self) -> Color {
        Color {
            primaries: self.primaries.unwrap_or(2),
            transfer: self.transfer.unwrap_or(2),
            matrix: self.matrix.unwrap_or(2),
            full_range: self.range.map(|range| range == 1),
        }
    }

    pub fn mastering(&self) -> Option<Mastering> {
        let primaries = self.mastering_x.as_deref().zip(self.mastering_y.as_deref());
        let primaries = primaries.and_then(|(x, y)| match (x, y) {
            (&[rx, gx, bx], &[ry, gy, by]) => Some([(rx, ry), (gx, gy), (bx, by)]),
            _ => None,
        });
        let luminance = self.min_luminance.zip(self.max_luminance);
        let content_light = self.max_light.zip(self.average_light);
        let is_known = primaries.is_some() || luminance.is_some() || content_light.is_some();
        is_known.then(|| Mastering {
            primaries,
            white_point: self.white_x.zip(self.white_y),
            luminance,
            content_light,
        })
    }

    /// Takes over what the user tells the encoder, so that the finished file
    /// says the same as the video in it.
    pub fn heed(&mut self, options: &[String]) {
        let mut options = options.iter().peekable();
        while let Some(option) = options.next() {
            let (name, value) = match option.split_once('=') {
                Some(pair) => pair,
                None => (option.as_str(), options.peek().map_or("", |value| value)),
            };
            match name {
                "--primaries" | "--colorprim" => {
                    self.primaries = number_of(PRIMARIES, value).or(self.primaries);
                }
                "--transfer" => self.transfer = number_of(TRANSFERS, value).or(self.transfer),
                "--matrix" | "--colormatrix" => {
                    self.matrix = number_of(MATRICES, value).or(self.matrix);
                }
                "--range" => match value {
                    "full" | "pc" => self.range = Some(1),
                    "limited" | "tv" => self.range = Some(0),
                    _ => {}
                },
                "--chroma" => match value {
                    "left" => self.chroma = Some(0),
                    "topleft" => self.chroma = Some(2),
                    _ => {}
                },
                "--chromaloc" => self.chroma = value.parse().ok().or(self.chroma),
                "--master-display" | "--mastering-display" => {
                    if let Some(display) = read_display(value) {
                        self.set_mastering(&display);
                    }
                }
                "--max-cll" | "--cll" => {
                    let numbers = value.split_once(',');
                    let numbers = numbers.map(|(a, b)| (a.trim().parse(), b.trim().parse()));
                    if let Some((Ok(pixel), Ok(average))) = numbers {
                        (self.max_light, self.average_light) = (Some(pixel), Some(average));
                    }
                }
                _ => {}
            }
        }
    }

    /// Options that tell an encoder about the colors, without what is not known.
    pub fn options(&self, encoder: Encoder) -> Vec<Pair> {
        let range = match (self.range, encoder) {
            (Some(1), Encoder::X264) => "pc",
            (Some(1), _) => "full",
            _ => "",
        };
        let chroma = match (self.chroma, encoder) {
            (Some(0), Encoder::Av1) => "left",
            (Some(2), Encoder::Av1) => "topleft",
            // The others take this for what is usual.
            _ => "",
        };
        let mastering = self.mastering();
        let display = mastering.as_ref().and_then(write_display);
        let light = mastering.and_then(|mastering| mastering.content_light);
        let light = light.map(|(pixel, average)| format!("{pixel},{average}"));
        let [primaries, matrix, display_name, light_name] = match encoder {
            Encoder::Av1 => ["--primaries", "--matrix", "--master-display", "--max-cll"],
            Encoder::X264 => [
                "--colorprim",
                "--colormatrix",
                "--mastering-display",
                "--cll",
            ],
            Encoder::X265 => [
                "--colorprim",
                "--colormatrix",
                "--master-display",
                "--max-cll",
            ],
        };
        let options = [
            (primaries, name_of(PRIMARIES, self.primaries, encoder)),
            ("--transfer", name_of(TRANSFERS, self.transfer, encoder)),
            (matrix, name_of(MATRICES, self.matrix, encoder)),
            ("--range", range.to_owned()),
            ("--chroma", chroma.to_owned()),
            (display_name, display.unwrap_or_default()),
            (light_name, light.unwrap_or_default()),
        ];
        let known = options.into_iter().filter(|(_, value)| !value.is_empty());
        known
            .map(|(name, value)| (name.to_owned(), value))
            .collect()
    }

    /// The same without what the user has told already.
    pub fn missing(&self, encoder: Encoder, given: &[String]) -> Vec<String> {
        let is_given = |name: &str| {
            let mut given = given.iter();
            given.any(|option| option.split('=').next() == Some(name))
        };
        let options = self.options(encoder).into_iter();
        let missing = options.filter(|(name, _)| !is_given(name));
        missing.flat_map(|(name, value)| [name, value]).collect()
    }

    pub fn all_options(&self) -> ColorOptions {
        ColorOptions {
            av1: self.options(Encoder::Av1),
            x264: self.options(Encoder::X264),
            x265: self.options(Encoder::X265),
        }
    }
}

/// Writes a screen with the large numbers of HEVC, which all encoders know.
fn write_display(mastering: &Mastering) -> Option<String> {
    let [red, green, blue] = mastering.primaries?;
    let white = mastering.white_point?;
    let (low, high) = mastering.luminance?;
    let point =
        |(x, y): (f64, f64)| format!("({},{})", (x * 50000.0).round(), (y * 50000.0).round());
    Some(format!(
        "G{}B{}R{}WP{}L({},{})",
        point(green),
        point(blue),
        point(red),
        point(white),
        (high * 10000.0).round(),
        (low * 10000.0).round()
    ))
}

/// Reads the same. For av1enc, the numbers can also be plain ones.
fn read_display(text: &str) -> Option<Mastering> {
    let mut found = [None; 5];
    for part in text.trim().strip_suffix(')')?.split(')') {
        let (name, numbers) = part.split_once('(')?;
        let place = ["R", "G", "B", "WP", "L"]
            .iter()
            .position(|known| *known == name.trim())?;
        let (a, b) = numbers.split_once(',')?;
        found[place] = Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?));
    }
    let [
        Some(red),
        Some(green),
        Some(blue),
        Some(white),
        Some((high, low)),
    ] = found
    else {
        return None;
    };
    let points = [red, green, blue, white];
    let is_plain = points.iter().all(|&(x, y)| x <= 1.0 && y <= 1.0);
    let (place, light) = if is_plain {
        (1.0, 1.0)
    } else {
        (50000.0, 10000.0)
    };
    let [red, green, blue, white] = points.map(|(x, y)| (x / place, y / place));
    Some(Mastering {
        primaries: Some([red, green, blue]),
        white_point: Some(white),
        luminance: Some((low / light, high / light)),
        content_light: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPLAY: &str = "G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1)";

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    fn hdr() -> Colors {
        let mut colors = Colors {
            primaries: Some(9),
            transfer: Some(16),
            matrix: Some(9),
            range: Some(0),
            chroma: Some(2),
            ..Colors::default()
        };
        colors.heed(&words("--max-cll 1000,400"));
        colors
    }

    #[test]
    fn tells_encoders_about_colors() {
        let options = |encoder, given| hdr().missing(encoder, &words(given)).join(" ");
        assert_eq!(
            options(Encoder::Av1, ""),
            "--primaries bt2020 --transfer pq --matrix bt2020nc --chroma topleft --max-cll 1000,400"
        );
        assert_eq!(
            options(Encoder::Av1, "--transfer hlg --chroma=left"),
            "--primaries bt2020 --matrix bt2020nc --max-cll 1000,400"
        );
        assert_eq!(
            options(Encoder::X264, ""),
            "--colorprim bt2020 --transfer smpte2084 --colormatrix bt2020nc --cll 1000,400"
        );
    }

    /// Dolby Vision profile 5 has colors without a number, in the full range.
    #[test]
    fn says_nothing_about_unknown_colors() {
        let color = Color {
            full_range: Some(true),
            ..Color::UNKNOWN
        };
        let colors = Colors::of(color, None, None);
        assert_eq!(colors.missing(Encoder::Av1, &[]), ["--range", "full"]);
    }

    #[test]
    fn heeds_the_user() {
        let mut colors = hdr();
        colors.heed(&words(
            "--speed 2 --primaries smpte432 --transfer=hlg --matrix unknown --range full --chroma left",
        ));
        let color = colors.color();
        assert_eq!((color.primaries, color.transfer, color.matrix), (12, 18, 2));
        assert_eq!((color.full_range, colors.chroma), (Some(true), Some(0)));
        colors.heed(&words("--colorprim bt709 --cll --transfer nonsense"));
        assert_eq!((colors.primaries, colors.transfer), (Some(1), Some(18)));
    }

    #[test]
    fn reads_screens() {
        let plain = "G(0.265,0.69)B(0.15,0.06)R(0.68,0.32)WP(0.3127,0.329)L(1000,0.0001)";
        for text in [DISPLAY, plain] {
            assert_eq!(
                write_display(&read_display(text).unwrap()).unwrap(),
                DISPLAY
            );
        }
        assert_eq!(read_display("G(1,2)"), None);
    }
}
