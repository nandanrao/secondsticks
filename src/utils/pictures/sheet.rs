//! A contact sheet: several frames in one picture, each with its number underneath.

#![deny(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::disallowed_macros
)]

use image::{imageops, Rgb, RgbImage};

pub const PER_SHEET: usize = 12;
const COLUMNS: u32 = 4;
/// Each dot of a digit is this many pixels wide.
const DOT: u32 = 4;
const LABEL_HEIGHT: u32 = 9 * DOT;

/// Digits 5 dots wide and 7 high, one number per row.
const DIGITS: [[u8; 7]; 10] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [31, 2, 4, 2, 1, 17, 14],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 30, 1, 1, 17, 14],
    [6, 8, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 2, 12],
];

/// Frames must all be the same size.
pub fn sheet(frames: &[(u64, RgbImage)]) -> RgbImage {
    let (width, height) = frames.first().map_or((1, 1), |(_, f)| f.dimensions());
    let columns = COLUMNS.min(frames.len().max(1) as u32);
    let rows = (frames.len() as u32).div_ceil(columns).max(1);
    let cell = height + LABEL_HEIGHT;
    let mut sheet = RgbImage::new(columns * width, rows * cell);
    for (i, (number, frame)) in frames.iter().enumerate() {
        let (x, y) = (i as u32 % columns * width, i as u32 / columns * cell);
        imageops::replace(&mut sheet, frame, x.into(), y.into());
        write_number(&mut sheet, *number, x + DOT, y + height + DOT);
    }
    sheet
}

fn write_number(sheet: &mut RgbImage, number: u64, left: u32, top: u32) {
    for (i, digit) in number.to_string().bytes().enumerate() {
        let shape = DIGITS[usize::from(digit - b'0')];
        for (row, bits) in shape.iter().enumerate() {
            for column in (0..5).filter(|c| bits >> (4 - c) & 1 == 1) {
                let x = left + (i as u32 * 6 + column) * DOT;
                let y = top + row as u32 * DOT;
                for (dx, dy) in (0..DOT * DOT).map(|d| (d % DOT, d / DOT)) {
                    if let Some(pixel) = sheet.get_pixel_mut_checked(x + dx, y + dy) {
                        *pixel = Rgb([255, 255, 255]);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_out_frames_with_a_number_under_each() {
        let frame = RgbImage::from_pixel(480, 270, Rgb([200, 0, 0]));
        let frames: Vec<_> = (0..5).map(|n| (n * 1000, frame.clone())).collect();
        let sheet = sheet(&frames);
        assert_eq!(sheet.dimensions(), (1920, 2 * (270 + LABEL_HEIGHT)));
        assert_eq!(sheet.get_pixel(485, 10), &Rgb([200, 0, 0]));
        let label = (0..480).flat_map(|x| (270..306).map(move |y| (x, y)));
        let white = |(x, y)| *sheet.get_pixel(x, y) == Rgb([255, 255, 255]);
        assert!(label.filter(|at| white(*at)).count() > 100);
    }
}
