//! Finds black bars around the picture.

use serde::Serialize;

use crate::preview::Screen;

/// How many pixels to cut off at each side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Bars {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

/// What still counts as black, for noise and the like.
const BLACK: u32 = 12;

/// Looks at several pictures of a video. Dark ones say nothing, so the smallest
/// bars count. Returns `None` if all are dark.
pub fn find(screens: &[Screen]) -> Option<Bars> {
    let found = screens.iter().filter_map(bars_of);
    let smallest = found.reduce(|a, b| Bars {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    })?;
    // Colors are stored for two pixels at once, so round up to even numbers.
    let even = |side: u32| side.next_multiple_of(2);
    Some(Bars {
        left: even(smallest.left),
        top: even(smallest.top),
        right: even(smallest.right),
        bottom: even(smallest.bottom),
    })
}

fn bars_of(screen: &Screen) -> Option<Bars> {
    let (width, height) = (screen.width as usize, screen.height as usize);
    let brightness = |x: usize, y: usize| {
        let place = 4 * (y * width + x);
        let pixel = &screen.pixels[place..place + 3];
        pixel
            .iter()
            .map(|&value| u32::from(value))
            .max()
            .unwrap_or(0)
    };
    // A few bright dots do not make a line part of the picture.
    let is_black = |count: usize, value: &dyn Fn(usize) -> u32| {
        let bright = (0..count).filter(|&place| value(place) > BLACK).count();
        bright <= count / 100
    };
    let row = |y: usize| is_black(width, &|x| brightness(x, y));
    let top = (0..height).find(|&y| !row(y))?;
    let bottom = (0..height).rev().find(|&y| !row(y))?;
    let rows = bottom - top + 1;
    let column = |x: usize| is_black(rows, &|y| brightness(x, top + y));
    let left = (0..width).find(|&x| !column(x))?;
    let right = (0..width).rev().find(|&x| !column(x))?;
    Some(Bars {
        left: left as u32,
        top: top as u32,
        right: (width - 1 - right) as u32,
        bottom: (height - 1 - bottom) as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(first: u32, last: u32, value: u8) -> Screen {
        let (width, height) = (40, 30);
        let rows = (0..height).flat_map(|y| {
            let value = if (first..=last).contains(&y) {
                value
            } else {
                3
            };
            vec![value; 4 * width as usize]
        });
        Screen {
            width,
            height,
            pixels: rows.collect(),
        }
    }

    #[test]
    fn takes_the_smallest_bars() {
        let screens = [screen(9, 20, 90), screen(5, 24, 60), screen(5, 24, 2)];
        let bars = find(&screens).unwrap();
        assert_eq!(
            bars,
            Bars {
                left: 0,
                top: 6,
                right: 0,
                bottom: 6
            }
        );
        assert_eq!(find(&screens[2..]), None);
    }
}
