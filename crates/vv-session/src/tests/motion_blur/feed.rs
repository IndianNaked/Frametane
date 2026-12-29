use super::*;

#[test]
fn a_clip_plays_back_and_forth_past_its_edges() {
    let at = |n| mirrored(n, (10, 14));
    let shown: Vec<_> = (6..18).map(at).collect();
    assert_eq!(shown, [12, 13, 12, 11, 10, 11, 12, 13, 12, 11, 10, 11]);
    assert_eq!(mirrored(-5, (3, 4)), 3);
}

#[test]
fn the_frames_around_a_cut_are_kept_longer() {
    use super::super::tests::{Shot, footage};
    let mut shots = [Shot::Dark; 60];
    shots[20..].fill(Shot::Bright);
    let (_dir, path) = footage("blur-kept", &shots);
    let source = BlurSource {
        path,
        hw: Vec::new(),
        hw_priority: vv_media::HwPriority::Normal,
        max_size: None,
    };
    let feed = Feed::open(&source, Arc::default(), Arc::default(), 4).unwrap();
    for n in 0..60 {
        feed.get(n).unwrap();
    }
    let kept: Vec<_> = feed.state().around_cuts.keys().copied().collect();
    assert_eq!(kept, (16..24).collect::<Vec<_>>());
}
