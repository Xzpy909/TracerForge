"""Finds out whether a video is interlaced.

What videos say about themselves is often wrong, so this looks at the pictures.
"""

import numpy as np

# How many places to look at.
PLACES = 16
# How much better one explanation must be than the other.
ORDER_MARGIN = 1.04
COMB_MARGIN = 1.5


def _luma(clip, number):
    with clip.get_frame(number) as frame:
        flag = frame.props.get("TracerTopFirst")
        return np.asarray(frame[0]).astype(np.int32), flag


def _look(before, picture, after):
    """What a picture is: "top" or "bottom" first, "whole", or None if it does
    not move enough to tell.

    Rows between those of a field fit best to the field that is closest in time.
    """
    around = picture[:-2] + picture[2:]
    comb = np.abs(around - 2 * picture[1:-1]).sum()

    def gap(other, field):
        # The rows of a field in another frame, and those around them in this one.
        start = 1 - field
        return np.abs(around[start::2] - 2 * other[1:-1][start::2]).sum()

    top, bottom = 0, 1
    top_first = gap(before, bottom) + gap(after, top)
    bottom_first = gap(before, top) + gap(after, bottom)
    if top_first * ORDER_MARGIN < bottom_first:
        return "top"
    if bottom_first * ORDER_MARGIN < top_first:
        return "bottom"
    if min(top_first, bottom_first) > COMB_MARGIN * comb:
        return "whole"
    return None


def examine(clip):
    """Looks at some places all over a clip."""
    found = {"top": 0, "bottom": 0, "whole": 0, None: 0}
    flags = []
    last = clip.num_frames - 2
    numbers = {max(1, last * (2 * place + 1) // (2 * PLACES)) for place in range(PLACES)}
    for number in sorted(numbers):
        if number > last:
            break
        pictures, told = zip(*(_luma(clip, number + step) for step in (-1, 0, 1)))
        flags += [flag for flag in told if flag is not None]
        found[_look(*pictures)] += 1
    fields = found["top"] + found["bottom"]
    is_top_first = None
    if found["top"] != found["bottom"]:
        is_top_first = found["top"] > found["bottom"]
    elif flags:
        is_top_first = 2 * sum(flags) >= len(flags)
    # Single pictures can be mistaken, for example at cuts.
    return {"isInterlaced": fields > 1 and fields > found["whole"] / 4, "isTopFirst": is_top_first}
