use super::*;

const SIZE: (usize, usize) = (320, 180);

/// A textured picture panned by `x`, unlike any of another `seed`.
fn picture(seed: usize, x: usize) -> Signature {
    let luma: Vec<u8> = (0..SIZE.0 * SIZE.1)
        .map(|i| {
            let (px, py) = (i % SIZE.0 + x, i / SIZE.0);
            let cell = (px / 40).wrapping_mul(7919) ^ (py / 40).wrapping_mul(104_729) ^ seed;
            (cell.wrapping_mul(2_654_435_761) >> 13) as u8
        })
        .collect();
    Signature::of(&luma, SIZE.0, SIZE.1)
}

#[test]
fn a_cut_is_found_and_a_pan_is_not() {
    let shot = |x| Some(picture(1, x));
    let other = |x| Some(picture(99, x));
    assert!(is_cut([shot(0), shot(3), other(0), other(3)]));
    assert!(!is_cut([shot(0), shot(3), shot(6), shot(9)]));
    assert!(!is_cut([shot(0), shot(25), shot(50), shot(75)]));
}

#[test]
fn a_flash_is_not_a_cut() {
    let shot = Some(picture(1, 0));
    let white = Some(Signature([[255; GRID]; GRID]));
    assert!(!is_cut([shot, shot, white, shot]));
    assert!(!is_cut([shot, white, shot, shot]));
}

#[test]
fn a_cut_next_to_the_end_of_the_media_is_found() {
    let (a, b) = (Some(picture(1, 0)), Some(picture(99, 0)));
    assert!(is_cut([None, a, b, None]));
    assert!(!is_cut([a, a, None, None]));
}
