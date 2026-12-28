# TracerForge

Filters and encodes videos. VapourSynth does the filtering; reading, decoding,
sound and the finished MKV and MP4 files are done by the tracers, and so is the
encoding to AV1. x264 and x265 are used as separate programs.

## What it does

- Opens MKV and MP4 files with AV1, H.264, HEVC, VP8 and VP9.
- Shows source and filtered picture next to each other, with chapters on the slider.
- Keeps the parts between cuts, crops, and finds black bars.
- Filters: tone mapping (placebo), antialiasing, CAS, SMDegrain,
  TemporalDegrain2, and resizing with Lanczos, Spline36 and Bicubic.
- Keeps the sound and subtitles that are wanted, one by one or by language, and
  copies them or converts sound to Opus or FLAC.
- Zones on the timeline give parts of an AV1 video a better or worse quality.
- Encodes AV1 with a constant quality, or in two passes for a bitrate or a file size.
- Keeps the Dolby Vision and HDR10+ metadata of HEVC and AV1 videos, matched to
  the frames, the cropping and the new size. x265 videos get it inside. For AV1 it
  is saved next to the video, as the files of `dovi_tool` and `hdr10plus_tool`,
  because `av1enc` cannot take it yet. Profile 7 becomes 8.1.
- Can keep the metadata of the source, such as dates, the place and the device.
  Videos that phones store on their side are always shown upright.
- Templates can remember which languages to keep in new files.
- Runs jobs one after the other and shows what the encoder says.

## Windows

Every run of the *Windows* workflow has a folder with all that is needed, under
*Artifacts*. Start `TracerForge.exe`. x264 and x265 are not part of it: choose
your own under *Tools, Programs*.

## Parts

| Folder | What it is |
| --- | --- |
| `app` | The window: Svelte pages, and in `src-tauri` the Rust side |
| `crates/engine` | Jobs: runs the encoder, converts sound, writes MKV and MP4 |
| `crates/media` | Reads and decodes with the tracers |
| `crates/source` | The VapourSynth plugin `core.tracer.Source` |
| `filters` | The filter functions, and the process that runs scripts |

## Working on it

It needs Rust, Node, and Python 3.12 or newer with the packages in
`filters/requirements.txt`. The program looks for `filters`, `python` and `tools`
in the folder `TRACERFORGE_HOME`, or else next to itself. `python` can be a
virtual environment, and `tools` holds `av1enc` and the built
`tracerforge_source` library.

```sh
cargo build --profile fast -p tracerforge-source
cd app && npm install && npm run tauri dev
```

`cargo test --workspace` and `npm test` run the tests. To run a job without the
window, see `crates/engine/examples/encode.rs`.
