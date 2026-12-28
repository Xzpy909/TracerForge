"""Encodes a short clip with the filters: try_encode.py ENCODE HOME"""

import json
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
        path = folder / "job.json"
        path.write_text(json.dumps(job), encoding="utf-8")
        subprocess.run([encode, home, str(path)], check=True)
        # Fails if anything in the file is wrong.
        check = [ffmpeg, "-v", "error", "-xerror", "-i", str(target), "-f", "null", "-"]
        subprocess.run(check, check=True)
        # Without an output it fails, but it describes the file first.
        about = subprocess.run([ffmpeg, "-i", str(target)], capture_output=True).stderr.decode()
        if date not in about or place not in about:
            sys.exit(f"The metadata is missing:\n{about}")


main(*sys.argv[1:])
