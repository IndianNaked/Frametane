use super::*;

#[test]
fn clips_edited_together_keep_the_settings_that_were_not_touched() {
    let shown = MotionBlur::default();
    let edited = MotionBlur {
        intensity: 2.0,
        ..shown.clone()
    };
    let own = MotionBlur {
        target_fps: 480,
        keep: BlurKeep::Nothing,
        enabled: false,
        ..MotionBlur::default()
    };
    let result = carry(&shown, &edited, &own);
    assert_eq!(
        result,
        MotionBlur {
            intensity: 2.0,
            ..own
        }
    );
}

#[test]
fn custom_weights_are_read_only_if_all_make_sense() {
    assert_eq!(parse_weights("1, 2,5"), Some(vec![1.0, 2.0, 5.0]));
    assert_eq!(parse_weights("0.5 1"), Some(vec![0.5, 1.0]));
    for wrong in ["", "0, 0", "1, x", "-1, 2", "nan"] {
        assert_eq!(parse_weights(wrong), None, "{wrong}");
    }
    assert_eq!(parse_weights(&"1,".repeat(65)), None);
}

#[test]
fn every_preset_has_a_translated_name() {
    for (key, _) in builtin_presets() {
        assert_ne!(t!(key), key);
    }
}
