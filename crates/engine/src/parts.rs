//! Which parts of a file stay, and where they go.

use std::ops::RangeInclusive;

use tracerforge_media::Index;

/// A part of the source that stays. Times are in nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub start: i64,
    pub end: i64,
    /// Where it starts in the finished file.
    pub place: i64,
}

/// All parts that stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts(Vec<Part>);

impl Parts {
    /// Everything stays where it is.
    pub fn all() -> Parts {
        Parts(vec![Part {
            start: 0,
            end: i64::MAX / 2,
            place: 0,
        }])
    }

    /// Finds the times of some pictures. Without any, everything stays.
    pub fn new(keep: &[RangeInclusive<usize>], index: &Index) -> Parts {
        if keep.is_empty() {
            return Parts::all();
        }
        let mut place = 0;
        let parts = keep.iter().map(|frames| {
            let (first, last) = (*frames.start(), *frames.end());
            let part = Part {
                start: index.time(first),
                end: index.time(last) + index.duration(last),
                place,
            };
            place += part.end - part.start;
            part
        });
        Parts(parts.collect())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Part> {
        self.0.iter()
    }

    /// Where a time goes, if it stays.
    pub fn place(&self, time: i64) -> Option<i64> {
        let part = self
            .0
            .iter()
            .find(|part| part.start <= time && time < part.end)?;
        Some(part.place + time - part.start)
    }

    /// Where a time goes, or else what comes after it.
    pub fn place_or_next(&self, time: i64) -> Option<i64> {
        let part = self.0.iter().find(|part| time < part.end)?;
        Some(part.place + (time - part.start).max(0))
    }

    /// The pieces of a span that stay, as a time and a duration.
    pub fn pieces(&self, time: i64, duration: i64) -> impl Iterator<Item = (i64, i64)> {
        self.0.iter().filter_map(move |part| {
            let start = time.max(part.start);
            let end = (time + duration).min(part.end);
            (start < end).then(|| (part.place + start - part.start, end - start))
        })
    }
}

/// When each picture of the finished video is shown, and for how long.
pub fn times(keep: &[RangeInclusive<usize>], index: &Index) -> Vec<(i64, i64)> {
    let parts = Parts::new(keep, index);
    // Without cuts, the video may start later than the sound.
    let start = if keep.is_empty() { index.time(0) } else { 0 };
    let all = 0..if keep.is_empty() { index.len() } else { 0 };
    let frames = keep.iter().cloned().flatten().chain(all);
    let time = |frame| parts.place(index.time(frame)).unwrap_or(0);
    let times = frames.map(|frame| (time(frame), index.duration(frame)));
    if !index.is_constant() {
        return times.collect();
    }
    // MKV files round their times. This does not add up the errors.
    let (n, d) = index.frame_rate();
    let exact = |number: usize| {
        start + (number as i128 * 1_000_000_000 * i128::from(d) / i128::from(n)) as i64
    };
    let count = times.count();
    (0..count)
        .map(|number| (exact(number), exact(number + 1) - exact(number)))
        .collect()
}

/// The times after a filter made several pictures out of each one, as
/// deinterlacing does.
pub fn split(times: &[(i64, i64)], count: usize) -> Vec<(i64, i64)> {
    let count = count as i64;
    let pieces = times.iter().flat_map(|&(time, duration)| {
        let place = move |number: i64| time + duration * number / count;
        (0..count).map(move |number| (place(number), place(number + 1) - place(number)))
    });
    pieces.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(start: i64, end: i64, place: i64) -> Part {
        Part { start, end, place }
    }

    #[test]
    fn moves_what_stays() {
        let parts = Parts(vec![part(100, 200, 0), part(500, 600, 100)]);
        assert_eq!(parts.place(150), Some(50));
        assert_eq!(parts.place(200), None);
        assert_eq!(parts.place(500), Some(100));
        assert_eq!(parts.place_or_next(300), Some(100));
        assert_eq!(parts.place_or_next(600), None);
        let pieces: Vec<_> = parts.pieces(150, 400).collect();
        assert_eq!(pieces, [(50, 50), (100, 50)]);
        assert_eq!(Parts::all().place(123), Some(123));
    }

    #[test]
    fn splits_pictures() {
        let times = [(7, 40), (47, 33)];
        assert_eq!(split(&times, 2), [(7, 20), (27, 20), (47, 16), (63, 17)]);
        assert_eq!(split(&times, 1), times);
    }
}
