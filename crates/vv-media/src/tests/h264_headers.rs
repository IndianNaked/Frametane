use super::*;

/// What `h264_vulkan` writes on an RX 9070 XT, for 256x256.
const SPS_DEFAULT: &[u8] = &[
    0x67, 0x64, 0x08, 0x15, 0xad, 0x00, 0x2c, 0xac, 0x10, 0x08, 0x69, 0xa8, 0x08, 0x08, 0x0a, 0x00,
    0x00, 0x03, 0x00, 0x02, 0x00, 0x00, 0x03, 0x00, 0xf1, 0x1e, 0x10, 0x08, 0x27,
];
const PPS: &[u8] = &[0x68, 0xee, 0x38, 0x80];

fn annex_b(nals: &[&[u8]]) -> Vec<u8> {
    nals.iter()
        .flat_map(|nal| [&[0, 0, 0, 1], *nal].concat())
        .collect()
}

#[test]
fn the_default_matrices_are_dropped_and_the_rest_is_kept() {
    let fixed = with_flat_scaling(&annex_b(&[SPS_DEFAULT, PPS])).unwrap();
    let pps = fixed.len() - PPS.len() - 4;
    assert_eq!(&fixed[pps..], annex_b(&[PPS]));

    let before = to_bits(&unescape(&SPS_DEFAULT[1..]));
    let after = to_bits(&unescape(&fixed[5..pps]));
    // 24 fixed bits, four one-bit codes (4:2:0 takes three), the bypass flag.
    let flag = 24 + 1 + 3 + 1 + 1 + 1;
    assert_eq!(before[..flag], after[..flag]);
    assert!(before[flag] && !after[flag]);
    let end = |bits: &[bool]| bits.iter().rposition(|&bit| bit).unwrap();
    assert_eq!(
        before[flag + 9..=end(&before)],
        after[flag + 1..=end(&after)]
    );
}

#[test]
fn a_stream_with_nothing_to_correct_is_left_alone() {
    let fixed = with_flat_scaling(&annex_b(&[SPS_DEFAULT, PPS])).unwrap();
    assert_eq!(with_flat_scaling(&fixed), None);
    assert_eq!(with_flat_scaling(&annex_b(&[PPS])), None);
    assert_eq!(with_flat_scaling(&[]), None);
    assert_eq!(with_flat_scaling(&annex_b(&[&SPS_DEFAULT[..6]])), None);
}

#[test]
fn escaping_keeps_start_codes_out_and_is_undone() {
    let data = [0, 0, 0, 0, 1, 0, 0, 3, 7, 0, 0];
    let escaped = escape(&data);
    assert!(!escaped.windows(3).any(|w| w[..2] == [0, 0] && w[2] < 3));
    assert_eq!(unescape(&escaped), data);
}
