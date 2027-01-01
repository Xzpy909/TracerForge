"""Encodes a short clip with the filters: try_encode.py ENCODE HOME"""

import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import imageio_ffmpeg

SCRIPT = """import vapoursynth as vs
import tracerforge as tf

core = vs.core

clip = core.tracer.Source({source!r})
clip = clip[12:36]
{filters}
clip = core.resize.Lanczos(clip, width=320, height=180)
clip.set_output()
"""

FILTERS = [
    "clip = tf.smdegrain(clip, thsad=300, tr=2)",
    "clip = tf.temporal_degrain2(clip, tr=2)",
    'clip = tf.antialias(clip, method="nnedi3")',
    'clip = tf.antialias(clip, method="eedi3")',
    'clip = tf.antialias(clip, method="sangnom")',
    "clip = core.cas.CAS(clip, sharpness=0.5)",
]

OPTIONS = ["--speed", "7", "--zones", "0,11,q=60/12,23,b=0.5"]
ONE_PASS = [["--quantizer", "120", *OPTIONS]]
TWO_PASSES = [
    ["--pass", number, "--stats", "passes.txt", "--bitrate", "500", *OPTIONS] for number in "12"
]


SUBTITLES = """1
00:00:00,500 --> 00:00:01,500
Moonforge
"""

# Older formats, and what to do with their tracks.
OLDER = {
    "disc.m2ts": (["-c:v", "mpeg2video", "-c:a", "ac3"], ["opus"]),
    "tape.avi": (["-c:v", "mpeg4", "-c:a", "libmp3lame"], ["flac"]),
    "camera.mov": (["-c:v", "prores_ks", "-c:a", "pcm_s16le"], ["flac"]),
    "phone.mp4": (["-c:v", "mpeg4", "-c:a", "alac", "-c:s", "mov_text"], ["opus", "ass"]),
}


def try_older(encode, home, ffmpeg, folder, inputs):
    """Encodes older formats, with sound and subtitles from files."""
    sound = folder / "added.ac3"
    subprocess.run([ffmpeg, "-v", "error", *inputs, "-vn", str(sound)], check=True)
    added = [{"index": 0, "file": str(sound), "isSound": True, "action": "copy"}]
    added += [{**added[0], "action": "flac", "delay": 100}]
    subtitles = folder / "added.srt"
    subtitles.write_text(SUBTITLES, encoding="utf-8")
    for name, (formats, actions) in OLDER.items():
        source = folder / name
        if "ass" in actions:
            inputs = [*inputs, "-i", str(subtitles)]
        subprocess.run([ffmpeg, "-v", "error", *inputs, *formats, str(source)], check=True)
        target = folder / f"{name}.mkv"
        tracks = [{"index": i, "action": action} for i, action in enumerate(actions, 1)]
        job = {
            "source": str(source),
            "target": str(target),
            "script": "import vapoursynth as vs\n\n"
            f"vs.core.tracer.Source({str(source)!r}).set_output()\n",
            "encoder": "av1",
            "passes": [["--quantizer", "120", "--speed", "9"]],
            "tracks": [*tracks, *added, {"index": 0, "file": str(subtitles), "action": "ass"}],
            "container": {},
        }
        about = run(encode, home, ffmpeg, folder, job)
        if about.count("Subtitle: ass") != actions.count("ass") + 1:
            sys.exit(f"The subtitles are missing:\n{about}")
        if about.count("Audio: ") != len(actions) - actions.count("ass") + len(added):
            sys.exit(f"The added sound is missing:\n{about}")


def try_interlaced(encode, home, ffmpeg, folder):
    """Makes two pictures out of each one of an interlaced video."""
    source, target = folder / "tape.ts", folder / "tape.mkv"
    inputs = ["-f", "lavfi", "-i", "testsrc2=s=720x576:r=50:d=2", "-f", "lavfi", "-i", "sine=d=2"]
    formats = ["-vf", "tinterlace=interleave_top,setfield=tff"]
    formats += ["-c:v", "mpeg2video", "-flags", "+ilme+ildct", "-b:v", "8M", "-c:a", "mp2"]
    subprocess.run([ffmpeg, "-v", "error", *inputs, *formats, str(source)], check=True)
    job = {
        "source": str(source),
        "target": str(target),
        "script": "import vapoursynth as vs\nimport tracerforge as tf\n\n"
        f"clip = vs.core.tracer.Source({str(source)!r})\n"
        "clip = clip[5:15] + clip[20:35]\n"
        "clip = tf.qtgmc(clip, match=1, grain=0.5)\n"
        "clip.set_output()\n",
        "keep": [[5, 14], [20, 34]],
        "encoder": "av1",
        "passes": [["--quantizer", "120", "--speed", "9", "--zones", "0,19,q=60/20,49,b=0.5"]],
        "tracks": [{"index": 1, "action": "opus"}],
        "container": {},
    }
    about = run(encode, home, ffmpeg, folder, job)
    count = [ffmpeg, "-i", str(target), "-map", "0:v", "-f", "null", "-"]
    counted = subprocess.run(count, capture_output=True).stderr.decode()
    frames = re.findall(r"frame= *(\d+)", counted)
    if frames[-1:] != ["50"] or " 50 fps" not in about or "Duration: 00:00:01.0" not in about:
        sys.exit(f"The deinterlaced video has a wrong length:\n{about}{counted}")


def run(encode, home, ffmpeg, folder, job):
    """Runs a job, checks the finished file and describes it."""
    path = folder / "job.json"
    path.write_text(json.dumps(job), encoding="utf-8")
    subprocess.run([encode, home, str(path)], check=True)
    # Fails if anything in the file is wrong.
    check = [ffmpeg, "-v", "error", "-xerror", "-i", job["target"], "-f", "null", "-"]
    subprocess.run(check, check=True)
    # Without an output it fails, but it describes the file first.
    return subprocess.run([ffmpeg, "-i", job["target"]], capture_output=True).stderr.decode()


def main(encode, home):
    folder = Path(tempfile.mkdtemp())
    ffmpeg = imageio_ffmpeg.get_ffmpeg_exe()
    source = folder / "source.mkv"
    inputs = ["-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=2", "-f", "lavfi", "-i", "sine=d=2"]
    formats = ["-pix_fmt", "yuv420p", "-c:v", "libx264", "-c:a", "aac"]
    # Made up, to see whether they are kept.
    date, place = "2020-02-03T04:05:06", "+27.5000+086.5000/"
    tags = ["-metadata", f"creation_time={date}Z", "-metadata", f"location={place}"]
    subprocess.run([ffmpeg, "-v", "error", *inputs, *formats, *tags, str(source)], check=True)
    for is_mp4 in (False, True):
        target = folder / ("result.mp4" if is_mp4 else "result.mkv")
        job = {
            "source": str(source),
            "target": str(target),
            "script": SCRIPT.format(source=str(source), filters="\n".join(FILTERS)),
            "keep": [[12, 35]],
            "encoder": "av1",
            "passes": TWO_PASSES if is_mp4 else ONE_PASS,
            "tracks": [{"index": 1, "action": "opus", "kbps": 96}],
            "container": {"isMp4": is_mp4, "keepsOrigin": True},
        }
        about = run(encode, home, ffmpeg, folder, job)
        if date not in about or place not in about:
            sys.exit(f"The metadata is missing:\n{about}")
    try_older(encode, home, ffmpeg, folder, inputs)
    try_interlaced(encode, home, ffmpeg, folder)


main(*sys.argv[1:])
