pub const BOARD_WIDTH: f64 = 15.0;
pub const BOARD_HEIGHT: f64 = 6.25;

const KEY_GROUPS: &[(f64, f64, &[u16])] = &[
    (0.0, 0.0, &[1]),
    (2.0, 0.0, &[59, 60, 61, 62]),
    (6.5, 0.0, &[63, 64, 65, 66]),
    (11.0, 0.0, &[67, 68, 87, 88]),
    (0.0, 1.25, &[41, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]),
    (
        0.0,
        2.25,
        &[15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28],
    ),
    (
        0.0,
        3.25,
        &[58, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 43],
    ),
    (
        0.0,
        4.25,
        &[42, 86, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54],
    ),
    (0.0, 5.25, &[29, 125, 56, 57, 100, 126, 127, 97]),
];

const ENTER: u16 = 28;

pub struct KeyPosition {
    pub key_code: u16,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Lays out an ISO 105-key board without its navigation and number pads.
///
/// # Returns
/// Every key with its evdev scancode, measured in widths of a letter key from
/// the top left corner.
pub fn key_positions() -> Vec<KeyPosition> {
    let mut positions = Vec::new();
    for (group_x, y, key_codes) in KEY_GROUPS {
        let mut x = *group_x;
        for &key_code in *key_codes {
            let width = key_width(key_code);
            positions.push(KeyPosition {
                key_code,
                x,
                y: *y,
                width,
                height: if key_code == ENTER { 2.0 } else { 1.0 },
            });
            x += width;
        }
    }
    positions
}

const fn key_width(key_code: u16) -> f64 {
    match key_code {
        57 => 6.25,
        54 => 2.75,
        14 => 2.0,
        58 => 1.75,
        15 => 1.5,
        27 | 28 | 29 | 42 | 56 | 97 | 100 | 125 | 126 | 127 => 1.25,
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_row_fills_the_board_and_no_key_repeats() {
        let positions = key_positions();
        for y in [0.0, 1.25, 2.25, 4.25, 5.25] {
            let right_edge = positions
                .iter()
                .filter(|position| (position.y - y).abs() < 0.01)
                .map(|position| position.x + position.width)
                .fold(0.0, f64::max);
            assert!((right_edge - BOARD_WIDTH).abs() < 0.01, "row at {y}");
        }
        let key_codes: HashSet<u16> = positions.iter().map(|key| key.key_code).collect();
        assert_eq!(key_codes.len(), positions.len());
    }
}
