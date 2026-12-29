use super::*;

fn gray(y: u8) -> Arc<FrameYuv420> {
    Arc::new(FrameYuv420 {
        width: 4,
        height: 2,
        y: vec![y; 8],
        chroma: Chroma::Interleaved(vec![y; 4]),
        chroma_width: 2,
        chroma_height: 1,
        matrix: vv_core::ColorMatrix::Bt709,
        full_range: false,
        alpha: None,
    })
}

#[test]
fn a_frame_half_exposed_counts_half() {
    let blur = MotionBlur::default();
    // 120 fps on a timeline at 60: two source frames to each.
    let shares = exposure(&blur, Rational::new(1, 2), 10);
    let frames: Vec<_> = shares.iter().map(|s| s.0).collect();
    assert_eq!(frames, [19, 20, 21]);
    assert!((shares[1].1 - 0.5).abs() < 0.03, "{shares:?}");
    assert!((shares[0].1 - shares[2].1).abs() < 0.04, "{shares:?}");
}

#[test]
fn blending_averages_and_keeps_a_flat_picture() {
    let half = blend(&[(gray(100), 0.5), (gray(200), 0.5)], 1.0);
    assert_eq!(half.y, [150; 8]);
    assert!(matches!(&half.chroma, Chroma::Interleaved(uv) if uv == &[150; 4]));
    let linear = blend(&[(gray(0), 0.5), (gray(200), 0.5)], 2.2);
    assert!(linear.y[0] > 130, "{}", linear.y[0]);
    let flat = blend(&[(gray(77), 0.3), (gray(77), 0.7)], 2.2);
    assert_eq!(flat.y, [77; 8]);
}

#[test]
fn every_frame_of_fast_footage_counts_the_same_on_a_slower_timeline() {
    let blur = MotionBlur {
        weighting: vv_core::BlurWeighting::Equal,
        ..MotionBlur::default()
    };
    for (footage, timeline) in [
        (120, 60),
        (144, 60),
        (240, 60),
        (240, 30),
        (480, 60),
        (240, 24),
    ] {
        let per_frame = f64::from(footage) / f64::from(timeline);
        for frame in [100, 101, 102] {
            let shares = exposure(&blur, Rational::new(timeline, footage), frame);
            let context = format!("{footage} fps at {timeline}, frame {frame}: {shares:?}");
            assert!(shares.windows(2).all(|w| w[1].0 == w[0].0 + 1), "{context}");
            let inside = &shares[1..shares.len() - 1];
            assert!(
                inside
                    .iter()
                    .all(|s| (s.1 - 1.0 / per_frame).abs() < 0.08 / per_frame),
                "{context}"
            );
            assert!((shares.iter().map(|s| s.1).sum::<f64>() - 1.0).abs() < 1e-6);
            let middle: f64 = shares.iter().map(|s| s.0 as f64 * s.1).sum();
            assert!((middle - frame as f64 * per_frame).abs() < 0.1, "{context}");
        }
    }
}
