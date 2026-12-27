//! `core.tracer.Source(path)` opens a video in VapourSynth. The containers and
//! codecs are read with the tracers.

use std::error::Error;
use std::ffi::{CStr, CString, c_void};
use std::path::Path;
use std::ptr;
use std::sync::{Mutex, PoisonError};

use tracerforge_media::{
    Color, Index, Mastering, Picture, Plane, Samples, Seeker, Source, StreamKind,
};
use vapoursynth4_rs::core::CoreRef;
use vapoursynth4_rs::ffi::{VSActivationReason, VSVideoFormat};
use vapoursynth4_rs::frame::{FrameContext, VideoFrame, VideoFrameMut};
use vapoursynth4_rs::map::{AppendMode, KeyStr, MapMut, MapPropertyError, MapRef, Value};
use vapoursynth4_rs::node::{Dependencies, Filter, FilterMode};
use vapoursynth4_rs::{ColorFamily, SampleType, VideoInfo, declare_plugin, key};

struct Video {
    /// Decoding is only possible for one picture after another.
    seeker: Mutex<Seeker>,
    format: VSVideoFormat,
    width: i32,
    height: i32,
    color: Color,
    pixel_aspect: (i64, i64),
    mastering: Option<Mastering>,
}

fn c_string(text: impl ToString) -> CString {
    CString::new(text.to_string().replace('\0', " ")).expect("there are no zeros left")
}

impl Filter for Video {
    const FILTER_MODE: FilterMode = FilterMode::Unordered;
    type Error = CString;
    type FrameType = VideoFrame;
    type FilterData = ();

    const NAME: &'static CStr = c"Source";
    const ARGS: &'static CStr = c"path:data;track:int:opt;";
    const RETURN_TYPE: &'static CStr = c"clip:vnode;";

    fn create(
        input: MapRef,
        mut output: MapMut,
        _: Option<&()>,
        core: CoreRef,
    ) -> Result<(), CString> {
        let path = input.get_utf8(key!(c"path"), 0).map_err(c_string)?;
        let track = input.get_int(key!(c"track"), 0).ok();
        let opened = open(Path::new(path), track, &core);
        let (video, info) = opened.map_err(|error| c_string(format!("Source: {error}")))?;
        core.create_video_filter(
            &mut output,
            Self::NAME,
            &info,
            Box::new(video),
            Dependencies::new(&[]).expect("no dependencies are few enough"),
        );
        Ok(())
    }

    fn get_frame(
        &self,
        n: i32,
        _: VSActivationReason,
        _: *mut *mut c_void,
        _: FrameContext,
        core: CoreRef,
    ) -> Result<Option<VideoFrame>, CString> {
        let mut seeker = self.seeker.lock().unwrap_or_else(PoisonError::into_inner);
        let number = usize::try_from(n).unwrap_or(0);
        let picture = seeker.picture(number);
        let picture = picture.map_err(|trouble| c_string(format!("Source: {}", trouble.what)))?;
        let time = seeker.index().time(number);
        let duration = seeker.index().duration(number);
        let frame_rate = seeker.index().frame_rate();
        let is_constant = seeker.index().is_constant();
        drop(seeker);

        if (picture.width as i32, picture.height as i32) != (self.width, self.height) {
            return Err(c"Source: the size of the pictures changes inside the video".into());
        }
        let mut frame = core.new_video_frame(&self.format, self.width, self.height, None);
        for (number, plane) in picture.planes.iter().enumerate() {
            fill(
                &mut frame,
                number as i32,
                plane,
                self.format.bytes_per_sample,
            );
        }
        if let Some(mut properties) = frame.properties_mut() {
            let duration = match is_constant {
                true => (frame_rate.1.into(), frame_rate.0.into()),
                false => shortened(duration, 1_000_000_000),
            };
            self.describe(&mut properties, &picture, time, duration)
                .map_err(c_string)?;
        }
        Ok(Some(frame.freeze()))
    }
}

impl Video {
    fn describe(
        &self,
        properties: &mut MapMut,
        picture: &Picture,
        time: i64,
        duration: (i64, i64),
    ) -> Result<(), MapPropertyError> {
        let color = picture.color.or(self.color);
        let is_full = color.full_range.unwrap_or(false);
        let chroma_location = match picture.is_chroma_at_edge {
            (true, false) => 0,
            (false, false) => 1,
            (true, true) => 2,
            (false, true) => 3,
        };
        let numbers: [(&KeyStr, i64); 9] = [
            (key!(c"_DurationNum"), duration.0),
            (key!(c"_DurationDen"), duration.1),
            (key!(c"_SARNum"), self.pixel_aspect.0),
            (key!(c"_SARDen"), self.pixel_aspect.1),
            (key!(c"_Primaries"), color.primaries.into()),
            (key!(c"_Transfer"), color.transfer.into()),
            (key!(c"_Matrix"), color.matrix.into()),
            (key!(c"_Range"), is_full.into()),
            (key!(c"_FieldBased"), 0),
        ];
        let mut set = |key: &KeyStr, value| properties.set(key, value, AppendMode::Append);
        for (key, value) in numbers {
            set(key, Value::Int(value))?;
        }
        if picture.chroma_shift != (0, 0) {
            set(key!(c"_ChromaLocation"), Value::Int(chroma_location))?;
        }
        set(key!(c"_AbsoluteTime"), Value::Float(time as f64 / 1e9))?;
        let Some(mastering) = &self.mastering else {
            return Ok(());
        };
        for (x, y) in mastering.primaries.into_iter().flatten() {
            set(key!(c"MasteringDisplayPrimariesX"), Value::Float(x))?;
            set(key!(c"MasteringDisplayPrimariesY"), Value::Float(y))?;
        }
        if let Some((x, y)) = mastering.white_point {
            set(key!(c"MasteringDisplayWhitePointX"), Value::Float(x))?;
            set(key!(c"MasteringDisplayWhitePointY"), Value::Float(y))?;
        }
        if let Some((low, high)) = mastering.luminance {
            set(key!(c"MasteringDisplayMinLuminance"), Value::Float(low))?;
            set(key!(c"MasteringDisplayMaxLuminance"), Value::Float(high))?;
        }
        if let Some((pixel, average)) = mastering.content_light {
            set(key!(c"ContentLightLevelMax"), Value::Int(pixel as i64))?;
            set(
                key!(c"ContentLightLevelAverage"),
                Value::Int(average as i64),
            )?;
        }
        Ok(())
    }
}

fn open(
    path: &Path,
    track: Option<i64>,
    core: &CoreRef,
) -> Result<(Video, VideoInfo), Box<dyn Error>> {
    let mut source = Source::open(path)?;
    let mut videos = source.streams().iter().filter(|stream| {
        let is_wanted = track.is_none_or(|track| stream.index as i64 == track);
        stream.kind == StreamKind::Video && is_wanted
    });
    let stream = videos
        .next()
        .ok_or("there is no video in this file")?
        .clone();
    let mastering = source.details()?.mastering;
    let index = Index::open(path, &mut source, stream.index, |_| {})?;
    if index.is_empty() {
        return Err("the video has no pictures".into());
    }
    let length = i32::try_from(index.len())?;
    let (fps_num, fps_den) = index.frame_rate();
    let mut seeker = Seeker::new(source, stream.index, index).map_err(|trouble| trouble.what)?;
    let first = seeker.picture(0).map_err(|trouble| trouble.what)?;
    if first.depth.0 != first.depth.1 && first.planes.len() > 1 {
        return Err("brightness and color have different bit depths".into());
    }
    let family = match first.planes.len() {
        1 => ColorFamily::Gray,
        _ if first.color.matrix == 0 => return Err("RGB video is not supported yet".into()),
        _ => ColorFamily::YUV,
    };
    let (shift_x, shift_y) = first.chroma_shift;
    let format = core.query_video_format(
        family,
        SampleType::Integer,
        first.depth.0.into(),
        shift_x.into(),
        shift_y.into(),
    );
    let format = format.ok_or("VapourSynth does not know the format of the pictures")?;
    let (width, height) = (first.width as i32, first.height as i32);
    let video = stream.video.as_ref();
    let color = video.map_or(Color::UNKNOWN, |video| video.color);
    let aspect = video.map_or(1.0, |video| video.pixel_aspect);
    let info = VideoInfo {
        format: format.clone(),
        fps_num: fps_num.into(),
        fps_den: fps_den.into(),
        width,
        height,
        num_frames: length,
    };
    let video = Video {
        seeker: Mutex::new(seeker),
        format,
        width,
        height,
        color,
        pixel_aspect: shortened((aspect * 1000.0).round() as i64, 1000),
        mastering,
    };
    Ok((video, info))
}

/// The same fraction with the smallest numbers.
fn shortened(a: i64, b: i64) -> (i64, i64) {
    let (mut x, mut y) = (a, b);
    while y != 0 {
        (x, y) = (y, x % y);
    }
    let divisor = x.abs().max(1);
    (a / divisor, b / divisor)
}

fn fill(frame: &mut VideoFrameMut, number: i32, plane: &Plane, sample_size: i32) {
    let width = (frame.frame_width(number) as usize).min(plane.width);
    let height = (frame.frame_height(number) as usize).min(plane.height);
    let stride = frame.stride(number);
    let start = frame.plane_mut(number);
    for y in 0..height {
        let row = y * plane.width..y * plane.width + width;
        // SAFETY: The plane has `height` rows with room for `width` samples of
        // the size of the format, and nobody else has the frame yet.
        unsafe {
            let target = start.offset(y as isize * stride);
            match (&plane.samples, sample_size) {
                (Samples::Bytes(samples), 1) => {
                    ptr::copy_nonoverlapping(samples[row].as_ptr(), target, width);
                }
                (Samples::Words(samples), 2) => {
                    ptr::copy_nonoverlapping(samples[row].as_ptr(), target.cast(), width);
                }
                (Samples::Words(samples), _) => {
                    let target = std::slice::from_raw_parts_mut(target, width);
                    for (target, &sample) in target.iter_mut().zip(&samples[row]) {
                        *target = sample as u8;
                    }
                }
                (Samples::Bytes(samples), _) => {
                    let target = std::slice::from_raw_parts_mut(target.cast::<u16>(), width);
                    for (target, &sample) in target.iter_mut().zip(&samples[row]) {
                        *target = sample.into();
                    }
                }
            }
        }
    }
}

declare_plugin!(
    c"com.tracerforge.source",
    c"tracer",
    c"Opens videos with the tracers",
    (0, 1),
    0,
    0,
    (Video, None)
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_fractions() {
        assert_eq!(
            shortened(41_708_333, 1_000_000_000),
            (41_708_333, 1_000_000_000)
        );
        assert_eq!(shortened(40_000_000, 1_000_000_000), (1, 25));
        assert_eq!(shortened(0, 5), (0, 1));
    }
}
