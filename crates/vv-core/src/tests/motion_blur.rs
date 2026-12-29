use super::*;

#[test]
fn weights_are_odd_and_sum_to_one() {
    for weighting in BlurWeighting::ALL {
        for (intensity, per_frame) in [(1.0, 16.0), (0.5, 16.0), (0.05, 16.0), (2.5, 3.2)] {
            let blur = MotionBlur {
                intensity,
                weighting,
                ..Default::default()
            };
            let weights = blur.weights(per_frame);
            assert_eq!(weights.len() % 2, 1, "{weighting:?}");
            let total: f64 = weights.iter().sum();
            assert!((total - 1.0).abs() < 1e-9, "{weighting:?}: {total}");
        }
    }
}

#[test]
fn weighting_shapes() {
    let of = |weighting| {
        MotionBlur {
            weighting,
            custom_weights: vec![0.0, 1.0],
            ..Default::default()
        }
        .weights(8.0)
    };
    let gaussian = of(BlurWeighting::GaussianSym);
    assert_eq!(gaussian.len(), 9);
    assert!((gaussian[0] - gaussian[8]).abs() < 1e-12 && gaussian[4] > gaussian[3]);
    assert!(of(BlurWeighting::Gaussian).is_sorted());
    assert!(of(BlurWeighting::Ascending).is_sorted());
    assert!(of(BlurWeighting::Descending).is_sorted_by(|a, b| a >= b));
    let vegas = of(BlurWeighting::Vegas);
    assert!((vegas[0] * 2.0 - vegas[1]).abs() < 1e-12);
    let custom = of(BlurWeighting::Custom);
    assert!(custom[..4].iter().all(|&w| w == 0.0) && custom[5] > 0.0);
}

#[test]
fn broken_values_are_brought_back_in_range() {
    let blur = MotionBlur {
        intensity: f32::NAN,
        target_fps: 0,
        gamma: 0.0,
        custom_weights: vec![-1.0, f32::NAN],
        ..Default::default()
    }
    .sanitized();
    assert_eq!(blur.intensity, 1.0);
    assert_eq!(blur.target_fps, 120);
    assert_eq!(blur.gamma, 1.0);
    assert_eq!(blur.custom_weights, [1.0]);
}

#[test]
fn an_effect_stack_without_it_still_loads() {
    let mut stack = crate::EffectStack::default();
    let mut text = ron::to_string(&stack).unwrap();
    text = text.replace(",motion_blur:None", "");
    assert!(!text.contains("motion_blur"));
    assert!(
        ron::from_str::<crate::EffectStack>(&text)
            .unwrap()
            .motion_blur
            .is_none()
    );
    stack.motion_blur = Some(BlurPreset::Montage.settings());
    let back: crate::EffectStack = ron::from_str(&ron::to_string(&stack).unwrap()).unwrap();
    assert_eq!(back.motion_blur, stack.motion_blur);
}
