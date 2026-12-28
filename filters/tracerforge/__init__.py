"""The filters of TracerForge that need more than one call of a plugin.

Each of them takes and returns a clip in the same format.
"""

import vapoursynth as vs

core = vs.core

# Numbers of vs-placebo.
_HDR = {16: 1, 18: 2}
_LUMA = [0]


def _prop(clip, name, default):
    """A property of the first frame. 2 stands for unspecified in most."""
    value = clip.get_frame(0).props.get(name)
    return default if value is None or value == 2 else int(value)


def _planes(clip, chroma=True):
    return list(range(clip.format.num_planes)) if chroma else _LUMA


def _scale(clip, value):
    """Turns a difference between 8-bit samples into one for this clip."""
    return value * (1 << (clip.format.bits_per_sample - 8))


def _limited(planes, clip, expression):
    """The expression for some planes. The others stay as they are."""
    return [expression if plane in planes else "" for plane in _planes(clip)]


# --- Field ---


def qtgmc(clip, top_first=None, quality="normal", double=True, match=0, sharpness=1.0, grain=0.0):
    """Makes whole pictures out of interlaced ones, with the QTGMC of vsjetpack.

    top_first: which field is the earlier one. None takes what the video says.
    double: gives each field its own picture, so there are twice as many.
    match: how often to compare the result with the source, up to 3, to get
    closer to it. Then nothing is sharpened.
    grain: how much of the noise in the source to put back, from 0 to 1.
    """
    from vsaa import NNEDI3
    from vsdeinterlace import QTempGaussMC

    if clip.height % (2 << clip.format.subsampling_h):
        raise vs.Error(f"QTGMC: a height of {clip.height} cannot be split into fields")
    if top_first is None:
        top_first = clip.get_frame(0).props.get("TracerTopFirst", 1)
    clip = clip.std.SetFieldBased(2 if top_first else 1)

    filters = QTempGaussMC().source_match(iterations=match)
    if quality == "fast":
        draw = NNEDI3(nsize=1, nns=0, qual=1)
        radius, calm, refine = 1, 1, 0
    elif quality == "normal":
        draw = NNEDI3(nsize=1, nns=1, qual=1)
        radius, calm, refine = 2, 1, 1
    elif quality == "slow":
        draw = NNEDI3(nsize=1, nns=4, qual=2)
        radius, calm, refine = 2, 2, 1
    else:
        raise vs.Error(f"QTGMC: there is no quality {quality}")
    # Most of the grain comes back before the last smoothing, which steadies it.
    filters.basic(bobber=draw, tr=radius, noise_restore=0.3 * grain)
    filters.final(tr=calm, noise_restore=0.1 * grain)
    filters.analyze(refine=refine)
    if not match:
        filters.sharpen(strength=sharpness)
    result = filters.bob(clip) if double else filters.motion_blur(fps_divisor=2).deinterlace(clip)
    return result.std.SetFieldBased(0).std.RemoveFrameProps("TracerTopFirst")


# --- Color ---


def tonemap(clip, curve="spline", gamut=1, peak=203.0, contrast=0.3, dynamic=True):
    """Turns HDR10 and HLG into ordinary BT.709 video, with libplacebo."""
    source = _HDR.get(_prop(clip, "_Transfer", 16))
    if source is None:
        raise vs.Error("Tonemap: this video is not HDR")
    chroma = {} if clip.format.subsampling_w == 0 else {"resample_filter_uv": "spline36"}
    deep = clip.resize.Bicubic(
        format=vs.RGB48,
        matrix_in=_prop(clip, "_Matrix", 9),
        transfer_in=_prop(clip, "_Transfer", 16),
        primaries_in=_prop(clip, "_Primaries", 9),
        **chroma,
    )
    # The light of the display that the video was made for.
    props = clip.get_frame(0).props
    limits = {}
    if "MasteringDisplayMaxLuminance" in props:
        limits["src_max"] = float(props["MasteringDisplayMaxLuminance"])
    mapped = deep.placebo.Tonemap(
        src_csp=source,
        dst_csp=0,
        dst_prim=3,
        dst_max=peak,
        dynamic_peak_detection=dynamic,
        gamut_mapping=gamut,
        tone_mapping_function_s=curve,
        contrast_recovery=contrast,
        **limits,
    )
    mapped = mapped.std.SetFrameProps(_Transfer=1, _Primaries=1, _Matrix=0)
    result = mapped.resize.Bicubic(
        format=clip.format.id,
        matrix=1,
        range_s="limited",
        dither_type="error_diffusion",
        **chroma,
    )
    return result.std.RemoveFrameProps(["MasteringDisplay*", "ContentLightLevel*"])


# --- Line ---


def _nnedi3(plane):
    return plane.znedi3.nnedi3(field=1, dh=True, nsize=3, nns=1, qual=2)


def _eedi3(plane):
    # The other one decides where this finds nothing.
    guide = _nnedi3(plane)
    return plane.eedi3m.EEDI3(
        field=1, dh=True, alpha=0.5, beta=0.2, gamma=20, nrad=3, mdis=20, sclip=guide, vcheck=2
    )


def _smooth(plane, double, strength, sangnom):
    """Draws a plane anew at twice the height, then at twice the width."""
    width, height = plane.width, plane.height
    # A smaller picture to start with loses jagged edges, and some detail.
    factor = 1 - min(max(strength, 0), 0.5)
    small = plane
    if factor < 1:
        size = [max(round(side * factor / 4) * 4, 16) for side in (width, height)]
        small = plane.resize.Spline36(*size)
    middle = (small.width * 3 // 8 * 4, small.height * 3 // 8 * 4) if sangnom else (width, height)
    for turn in range(2):
        side = middle[1 - turn]
        small = double(small)
        small = small.resize.Spline36(small.width, side, src_top=-0.5)
        small = small.std.Transpose()
    if sangnom:
        for _ in range(2):
            small = small.sangnom.SangNom(aa=48).std.Transpose()
        small = small.resize.Spline36(width, height)
    return small


def _edges(luma, threshold):
    """White where the picture has lines."""
    peak = (1 << luma.format.bits_per_sample) - 1
    limit = _scale(luma, threshold)
    lines = luma.std.Prewitt()
    lines = lines.std.Expr(f"x {limit} < 0 x {limit} - 4 * {peak} min ?")
    return lines.std.Maximum().std.Convolution([1, 2, 1, 2, 4, 2, 1, 2, 1])


def antialias(clip, method="nnedi3", strength=0.0, mask=24, chroma=True):
    """Smooths jagged lines, in the way of the script TAAmbk.

    method: "nnedi3" is quick, "eedi3" is better with long slanted lines, and
    "sangnom" is for the worst cases.
    """
    double = {"nnedi3": _nnedi3, "sangnom": _nnedi3, "eedi3": _eedi3}.get(method)
    if double is None:
        raise vs.Error(f"antialias: there is no method {method}")
    count = clip.format.num_planes
    parts = [clip.std.ShufflePlanes(plane, vs.GRAY) for plane in range(count)]
    for plane in _planes(clip, chroma):
        amount = strength if plane == 0 else 0
        parts[plane] = _smooth(parts[plane], double, amount, method == "sangnom" and plane == 0)
    smooth = parts[0]
    if count > 1:
        smooth = core.std.ShufflePlanes(parts, [0] * count, clip.format.color_family)
    smooth = smooth.std.CopyFrameProps(clip)
    if mask <= 0:
        return smooth
    edges = _edges(clip.std.ShufflePlanes(0, vs.GRAY), mask)
    return core.std.MaskedMerge(clip, smooth, edges, first_plane=True)


# --- Noise ---


def smdegrain(clip, tr=2, thsad=300, thsadc=150, refine=False, sharpen=False, prefilter=-1):
    """Takes the average of moving blocks over several frames.

    prefilter: how much noise not to look at when searching for motion, from -1
    for all of it up to 2.
    """
    from smdegrain_bis import SMDegrain

    if prefilter == 2:
        from dfttest2 import DFTTest

        prefilter = DFTTest(clip, sigma=12, tbsize=1)

    clean = SMDegrain(
        clip,
        tr=tr,
        thSAD=thsad,
        thSADC=thsadc,
        RefineMotion=refine,
        contrasharp=False,
        prefilter=prefilter,
        UHDhalf=False,
    )
    return contrasharpen(clean, clip) if sharpen else clean


def _blur(clip, planes, wide):
    clip = clip.std.Convolution([1, 2, 1, 2, 4, 2, 1, 2, 1], planes=planes)
    return clip.std.Convolution([1] * 9, planes=planes) if wide else clip


def contrasharpen(clean, original, planes=None):
    """Sharpens a clip by no more than what a filter took from it."""
    planes = _planes(clean) if planes is None else planes
    middle = 1 << (clean.format.bits_per_sample - 1)
    wide = clean.width > 960
    # Whatever spots are left must not be sharpened.
    blurred = _blur(clean, planes, wide)
    median = clean.zsmooth.Median([2 if wide and p in planes else int(p in planes) for p in _planes(clean)])
    calm = core.std.Expr(
        [clean, blurred, median],
        _limited(planes, clean, "x y - x z - * 0 < x x y - abs x z - abs < y z ? ?"),
    )
    sharpening = core.std.MakeDiff(calm, _blur(calm, planes, wide), planes)
    removed = core.std.MakeDiff(original, clean, planes)
    limit = sharpening.zsmooth.Repair(removed, [13 if p in planes else 0 for p in _planes(clean)])
    smaller = core.std.Expr(
        [limit, sharpening],
        _limited(planes, clean, f"x {middle} - abs y {middle} - abs < x y ?"),
    )
    return core.std.MergeDiff(clean, smaller, planes)


def temporal_degrain2(clip, tr=2, sad1=10, sad2=5, post=0, sigma=1.0, chroma=True, sharpen=True):
    """Removes most grain and keeps the detail, as the script of this name.

    tr: how many frames to look at in each direction, up to 6.
    sad1, sad2: how different blocks can be in the first and in the second pass.
    post: how many frames in each direction to clean of the rest, 0 for none.
    sigma: strength of that.
    """
    if not 1 <= tr <= 6:
        raise vs.Error("temporal_degrain2: tr goes from 1 to 6")
    planes = _planes(clip, chroma)
    longest = max(clip.width, clip.height)
    pel = 4 if longest < 960 else 2 if longest < 2080 else 1
    block = 8 if longest < 1280 else 16 if longest < 2080 else 32
    limit = 8 if longest < 960 else 12 if longest < 1280 else 16 if longest < 2080 else 32
    has_color = clip.format.num_planes > 1
    pad = {"hpad": block, "vpad": block}

    # Motion is easier to find without the noise.
    two, seven = _scale(clip, 2), _scale(clip, 7)
    calm = clip.std.Convolution([1, 2, 1, 2, 4, 2, 1, 2, 1]).std.Convolution([1] * 9)
    calm = core.std.Merge(calm, clip, 0.1)
    calm = core.std.Expr(
        [calm, clip], f"x {seven} + y < x {two} + x {seven} - y > x {two} - x y + 2 / ? ?"
    )
    search = calm.mv.Super(pel=pel, sharp=1, rfilter=4, chroma=has_color, **pad)
    reach = max(tr, post)
    vectors = {}
    for delta in range(1, reach + 1):
        for backward in (True, False):
            vectors[delta, backward] = search.mv.Analyse(
                blksize=block,
                overlap=block // 2,
                search=5,
                pelsearch=pel,
                truemotion=False,
                **{"lambda": 100 * block * block // 64, "global": True},
                lsad=400,
                pnew=25,
                plevel=0,
                chroma=has_color,
                delta=delta,
                isb=backward,
            )
    scenes = {"thscd1": 4 * 64, "thscd2": 100}
    around = [vectors[delta, way] for delta in range(1, tr + 1) for way in (True, False)]
    plane = 4 if has_color and chroma else 0

    def average(noisy, sad):
        frames = noisy.mv.Super(pel=pel, sharp=2, levels=1, rfilter=1, chroma=has_color, **pad)
        degrain = getattr(core.mv, f"Degrain{tr}")
        return degrain(noisy, frames, *around, thsad=sad * 64, plane=plane, **scenes)

    # The first pass must not change more than a filter that knows no motion.
    from dfttest2 import DFTTest

    middle = 1 << (clip.format.bits_per_sample - 1)
    spatial = DFTTest(clip, sigma=limit, tbsize=3, planes=planes)
    allowed = core.std.MakeDiff(clip, spatial, planes)
    removed = core.std.MakeDiff(clip, average(clip, sad1), planes)
    smaller = core.std.Expr(
        [allowed, removed],
        _limited(planes, clip, f"x {middle} - abs y {middle} - abs < x y ?"),
    )
    first = core.std.MakeDiff(clip, smaller, planes)
    clean = average(first, sad2)
    # The last dancing pixels.
    clean = clean.zsmooth.RemoveGrain([1 if p in planes else 0 for p in _planes(clip)])

    if post > 0:
        frames = clean.mv.Super(pel=pel, sharp=2, levels=1, rfilter=1, chroma=has_color, **pad)
        order = [(d, False) for d in range(post, 0, -1)] + [None]
        order += [(d, True) for d in range(1, post + 1)]
        window = [
            clean if key is None else clean.mv.Compensate(frames, vectors[key], **scenes)
            for key in order
        ]
        size = len(window)
        window = core.std.Interleave(window)
        window = DFTTest(window, sigma=sigma * 4, tbsize=size, planes=planes)
        clean = window.std.SelectEvery(size, post).std.CopyFrameProps(clip)
    return contrasharpen(clean, clip, planes) if sharpen else clean
