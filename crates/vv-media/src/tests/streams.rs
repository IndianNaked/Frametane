use super::*;
use StreamKind::{Mix, Own, Repeat, Silent};

const SECS: usize = 20;

/// Noise only between the `from` and `to` seconds.
fn noise(seed: u32, volume: f32, (from, to): (usize, usize)) -> Vec<f32> {
    let mut state = seed;
    (0..SECS * RATE as usize)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let sample = (state >> 16) as f32 / 32768.0 - 1.0;
            let heard = (from * RATE as usize..to * RATE as usize).contains(&i);
            if heard { sample * volume } else { 0.0 }
        })
        .collect()
}

fn sum(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

fn uses(streams: &[&[f32]]) -> Vec<StreamUse> {
    let mut pending: Vec<VecDeque<f32>> = streams
        .iter()
        .map(|s| s.iter().copied().collect())
        .collect();
    let mut blocks = Blocks {
        streams: streams.len(),
        grams: Vec::new(),
    };
    while !pending[0].is_empty() {
        blocks.push(&mut pending);
    }
    blocks.uses()
}

fn kinds(uses: &[StreamUse]) -> Vec<StreamKind> {
    uses.iter().map(|u| u.kind).collect()
}

fn used(uses: &[StreamUse]) -> Vec<usize> {
    (0..uses.len()).filter(|&i| uses[i].used).collect()
}

#[test]
fn a_recording_with_its_mix_first_keeps_only_the_parts() {
    let game = noise(1, 0.3, (0, SECS));
    let voice = noise(2, 0.02, (4, 9));
    let louder: Vec<f32> = voice.iter().map(|s| s * 10.0).collect();
    let nothing = vec![0.0; game.len()];
    let mix = sum(&game, &voice);

    let found = uses(&[&mix, &game, &louder, &voice, &nothing]);
    assert_eq!(kinds(&found), [Mix, Own, Repeat, Own, Silent]);
    assert_eq!(used(&found), [1, 3]);
}

#[test]
fn a_mix_with_a_voice_no_other_stream_has_is_kept() {
    let game = noise(1, 0.3, (0, SECS));
    let mix = sum(&game, &noise(2, 0.2, (4, 9)));
    assert_eq!(used(&uses(&[&mix, &game])), [0, 1]);
}

#[test]
fn unrelated_streams_all_stay() {
    let streams = [1, 2, 3].map(|seed| noise(seed, 0.2, (0, SECS)));
    let found = uses(&[&streams[0], &streams[1], &streams[2]]);
    assert_eq!(used(&found), [0, 1, 2]);
}

#[test]
fn a_single_word_is_not_silence() {
    let game = noise(1, 0.3, (0, SECS));
    let word = noise(2, 0.05, (7, 8));
    assert_eq!(used(&uses(&[&game, &word])), [0, 1]);
}

#[test]
fn of_only_silent_streams_the_first_stays() {
    let nothing = vec![0.0; SECS * RATE as usize];
    assert_eq!(used(&uses(&[&nothing, &nothing])), [0]);
}
