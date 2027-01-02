# TracerForge

Filters and encodes videos. VapourSynth does the filtering; reading, decoding,
sound and the finished MKV and MP4 files are done by the tracers, and so is the
encoding to AV1. x264 and x265 are used as separate programs.

## What it does

- Opens MKV, MP4, M2TS, TS, VOB, MPG, AVI, WMV, FLV, OGV, MXF and DV files. Next to AV1,
  H.264, HEVC, VP8 and VP9, it reads MPEG-2, MPEG-4 (DivX and Xvid), VC-1, WMV, ProRes,
  DNxHD, FFV1, DV, Motion JPEG, Theora and more. Videos in RGB do not work yet.
- Shows source and filtered picture next to each other, with chapters on the slider.
- Keeps the parts between cuts, crops, and finds black bars.
- Notices interlaced video, as on DVDs, television and DV tapes, and deinterlaces it with
  QTGMC. The order of the fields is found in the pictures, because files often have it wrong.
- Filters: QTGMC, tone mapping (placebo), antialiasing, CAS, SMDegrain,
  TemporalDegrain2, and resizing with Lanczos, Spline36 and Bicubic.
- Keeps the sound and subtitles that are wanted, one by one or by language, and
  copies them or converts sound to Opus or FLAC: AAC, MP3, AC-3, E-AC-3, DTS, TrueHD,
  Vorbis, ALAC, WMA, PCM and more.
- Adds sound from other files, such as what another program has encoded: AC-3, E-AC-3, DTS,
  DTS-HD, TrueHD, AAC, MP3, MP2, FLAC and WAV without a container, and the sound in MKA, M4A,
  Opus, Ogg and video files. A delay in the name, as in `Whiplash DELAY -21ms.ac3`, is used.
- Tells Dolby Atmos, DTS-HD MA and DTS:X from the sound itself, not from the names of tracks.
- Turns the subtitles of MP4 files into ASS for MKV, and adds subtitles from files: SRT,
  ASS, WebVTT, PGS (`.sup`), VobSub (`.idx` with `.sub`), TTML and more. These need an MKV
  file.
- Zones on the timeline give parts of an AV1 video a better or worse quality.
- Encodes AV1 with a constant quality, or in two passes for a bitrate or a file size.
- Tells the encoder about the colors of the source, such as BT.2020 and PQ, and shows that in the
  command line. For AV1, each of them can be changed.
- Keeps the Dolby Vision and HDR10+ metadata of HEVC and AV1 videos, matched to
  the frames, the cropping and the new size. Profile 7 becomes 8.1.
- Can keep the metadata of the source, such as dates, the place and the device.
  Videos that phones store on their side are always shown upright.
- Templates have everything that is the same for many files: the encoder, the filters, which
  languages of sound and subtitles to keep, the folder and the name. They keep a file size or
  a bitrate: with a size, each file gets the bitrate that leads to it. They can also crop and
  deinterlace the videos that need it.
- Several videos or a whole folder can be added at once. One window asks for the template and
  shows what is unusual about some of them, such as sound in another language.
- Runs jobs one after the other and shows what the encoder says.
- Jobs can be moved, skipped, changed, stopped and repeated. Those that wait are still there at
  the next start. When all are done, the computer can sleep or shut down.
- Updates itself, and its tracers from their main branches, see below.

Films that were stretched from 24 to 30 frames per second with repeated fields cannot be
turned back yet. QTGMC removes their comb lines, but their movement stays uneven.

## Windows

The installer is on the page of the [newest release](https://github.com/Xzpy909/TracerForge/releases/latest).
It needs no administrator, and videos keep opening in the same player as before. It is not
signed with a certificate, so Windows may warn: choose *More info*, *Run anyway*. x264 and
x265 are not part of it: choose your own under *Tools, Programs*. Uninstalling keeps the
settings and templates, unless you tick them.

Every run of the *Windows* workflow also has the newest state as a folder, under
*Artifacts*. Such a copy does not update itself.

## Updates

*Tools, Updates* is about TracerForge itself and about its tracers.

**TracerForge** looks for a new release once a day, downloads it and asks. It can also wait
until the window is closed, or only tell. An update never stops a job, and it brings back the
open files with their settings and the jobs that wait. Only updates that are signed with the
key of the project are installed, see [packaging/update](packaging/update/README.md).

**Tracers** can be updated from their main branches without waiting for a release. The list
shows which version of each is in use, and which one an update would get. *Update tracers*
builds those and switches to them without a restart. A job that runs keeps the versions that
it started with. This needs [Rust](https://rustup.rs) with the MSVC build tools, and the
first time takes a few minutes.

The source of a tracer can be a branch (`main`), a commit (`5b92098`), or a folder on
this computer. If a tracer has changed so much that TracerForge has to change too, the
update stops with the message of the compiler, and everything stays as it was.

All tracers are in three programs that the window starts: `tracers`, the VapourSynth
plugin and `av1enc`. An update puts them into the folder `builds`, which is in
`%LOCALAPPDATA%\TracerForge\tracers` if TracerForge was installed. It does not update the
filters, x264 or x265.

After an update of TracerForge, tracers that were newer than its own, or that came from
another source than `main`, are built again for it, from the same commits. Until that is
done, or if they do not fit any more, it uses those that it came with.

## Parts

| Folder | What it is |
| --- | --- |
| `app` | The window: Svelte pages, and in `src-tauri` the Rust side |
| `crates/engine` | The program `tracers`. It describes files and does jobs: runs the encoder, converts sound, writes MKV and MP4 |
| `crates/shared` | What the window and `tracers` share, and the updater. It has no tracers in it |
| `crates/media` | Reads and decodes with the tracers |
| `crates/source` | The VapourSynth plugin `core.tracer.Source` |
| `filters` | The filter functions, and the process that runs scripts |
| `packaging` | The installer, and how releases are made |

## Working on it

It needs Rust, Node, and Python 3.13 or newer with the packages in
`filters/requirements.txt`. The program looks for `filters`, `python` and `tools`
in the folder `TRACERFORGE_HOME`, or else next to itself. `python` can be a
virtual environment, and `tools` holds `av1enc`, and the built `tracers` and
`tracerforge_source` library. To try the updater, put `Cargo.toml`, `Cargo.lock` and
`crates` into `source` there.

```sh
cargo build --profile fast --workspace
cd app && npm install && npm run tauri dev
```

`cargo test --workspace`, in `app/src-tauri` too, and `npm test` run the tests. To run a job without the
window, see `crates/shared/examples/encode.rs`.

## Credit

TracerForge is by xzpy, see [NOTICE](NOTICE). [THIRD-PARTY.md](THIRD-PARTY.md) lists the work by
others in it.
