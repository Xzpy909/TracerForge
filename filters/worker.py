"""Runs scripts for TracerForge, in a process of its own.

    worker.py preview           answers requests for frames on the standard input
    worker.py encode SCRIPT FACTS
                                writes the video as y4m to the standard output,
                                and what y4m cannot tell to the file FACTS

A request is a line of JSON, and so is the start of each answer. `size` tells
how many bytes of a picture follow.
"""

import gc
import json
import os
import sys
import traceback

# Plugins print what they want. Nothing of that may get into the video.
OUTPUT = os.fdopen(os.dup(1), "wb", buffering=1 << 20)
os.dup2(2, 1)

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import vapoursynth as vs  # noqa: E402

core = vs.core


def load_source():
    path = os.environ.get("TRACERFORGE_SOURCE")
    if path and not hasattr(core, "tracer"):
        core.std.LoadPlugin(path)


def explain(error):
    """The message, and the line of the script if it is from there."""
    lines = [entry.lineno for entry in traceback.extract_tb(error.__traceback__) if entry.filename == "script"]
    if isinstance(error, SyntaxError):
        lines = [error.lineno]
    text = str(error) or type(error).__name__
    return f"Line {lines[-1]}: {text}" if lines and lines[-1] else text


def run(script):
    """Runs a script and returns its outputs."""
    exec(compile(script, "script", "exec"), {"__name__": "__vapoursynth__"})
    outputs = {number: output.clip for number, output in vs.get_outputs().items()}
    if 0 not in outputs:
        raise vs.Error("the script has no output")
    return outputs


def describe(clip):
    return {
        "width": clip.width,
        "height": clip.height,
        "frames": clip.num_frames,
        "fps": [clip.fps.numerator, clip.fps.denominator],
        "bits": clip.format.bits_per_sample,
        "format": clip.format.name,
    }


def colors(clip):
    """What the first frame says about its colors, for the finished file."""
    props = clip.get_frame(0).props
    names = {
        "primaries": "_Primaries",
        "transfer": "_Transfer",
        "matrix": "_Matrix",
        "range": "_Range",
        "chroma": "_ChromaLocation",
        "masteringX": "MasteringDisplayPrimariesX",
        "masteringY": "MasteringDisplayPrimariesY",
        "whiteX": "MasteringDisplayWhitePointX",
        "whiteY": "MasteringDisplayWhitePointY",
        "minLuminance": "MasteringDisplayMinLuminance",
        "maxLuminance": "MasteringDisplayMaxLuminance",
        "maxLight": "ContentLightLevelMax",
        "averageLight": "ContentLightLevelAverage",
        "aspectX": "_SARNum",
        "aspectY": "_SARDen",
    }
    # Several values come one by one as a list.
    plain = lambda value: list(value) if hasattr(value, "__iter__") else value
    return {key: plain(props[name]) for key, name in names.items() if name in props}


def within(clip, number):
    return min(max(number, 0), clip.num_frames - 1)


def for_screen(clip, number):
    """Converts a clip to what screens show. Looks at the frame of the number,
    since any other one would have to be made first."""
    if clip.format.color_family == vs.RGB:
        return clip.resize.Bicubic(format=vs.RGB24)
    props = clip.get_frame(within(clip, number)).props
    fallback = {}
    if clip.format.color_family == vs.YUV and props.get("_Matrix", 2) in (2, 3):
        is_large = clip.width >= 1280 or clip.height > 576
        fallback["matrix_in"] = 1 if is_large else 6
    return clip.resize.Bicubic(format=vs.RGB24, **fallback)


def picture(frame):
    """The rows of red, then those of green and blue, without gaps."""
    return b"".join(bytes(frame[plane]) for plane in range(3))


def show(clip, number):
    """The size and the data of a frame."""
    with clip.get_frame(within(clip, number)) as frame:
        data = picture(frame)
    return {"width": clip.width, "height": clip.height, "size": len(data)}, data


def preview():
    screens = {}
    clips = {}
    for line in sys.stdin.buffer:
        request = json.loads(line)
        answer = {"id": request["id"]}
        data = b""
        try:
            if request["do"] == "open":
                # Without its last user, the source keeps its decoded pictures.
                screens.clear()
                clips = {}
                vs.clear_outputs()
                gc.collect()
                clips = run(request["script"])
                answer["outputs"] = {number: describe(clip) for number, clip in clips.items()}
            elif request["do"] == "frame":
                output = request["output"]
                if output not in screens:
                    screens[output] = for_screen(clips[output], request["number"])
                size, data = show(screens[output], request["number"])
                answer.update(size)
            elif request["do"] == "look":
                from tracerforge.fields import look

                answer["look"] = look(clips[request["output"]], request["number"])
            elif request["do"] == "fields":
                from tracerforge.fields import decide

                answer["fields"] = decide(request["looks"])
            else:
                raise ValueError(f"unknown request {request['do']}")
        except Exception as error:
            answer["error"] = explain(error)
        OUTPUT.write(json.dumps(answer).encode() + b"\n")
        OUTPUT.write(data)
        OUTPUT.flush()


def encode(path, facts):
    with open(path, encoding="utf-8") as file:
        script = file.read()
    try:
        clip = run(script)[0]
        with open(facts, "w", encoding="utf-8") as file:
            json.dump({**describe(clip), "colors": colors(clip)}, file)
        clip.output(OUTPUT, y4m=True)
        OUTPUT.flush()
    except Exception as error:
        sys.exit(explain(error))


def main():
    load_source()
    if sys.argv[1:] == ["preview"]:
        preview()
    elif len(sys.argv) == 4 and sys.argv[1] == "encode":
        encode(sys.argv[2], sys.argv[3])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
