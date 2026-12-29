//! Temporal motion blur of a clip: its settings, and how the frames around
//! the one shown weigh in it. The processing is in `vv_session::motion_blur`.

use serde::{Deserialize, Serialize};

/// How finely the motion is searched, the most careful first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BlurSearch {
    Medium,
    Fast,
    #[default]
    Faster,
    Fastest,
}

impl BlurSearch {
    pub const ALL: [Self; 4] = [Self::Medium, Self::Fast, Self::Faster, Self::Fastest];
}

/// What kind of footage the motion search is tuned for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BlurTuning {
    #[default]
    Film,
    /// Fewer artifacts, less motion followed.
    Weak,
    Animation,
}

impl BlurTuning {
    pub const ALL: [Self; 3] = [Self::Film, Self::Weak, Self::Animation];
}

/// How interpolated frames are drawn along the motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BlurAlgorithm {
    Sharp,
    #[default]
    Standard,
    Smooth,
}

impl BlurAlgorithm {
    pub const ALL: [Self; 3] = [Self::Sharp, Self::Standard, Self::Smooth];
}

/// How the frames of the exposure weigh, from the earliest to the latest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BlurWeighting {
    #[default]
    Equal,
    /// Most on the latest frame.
    Gaussian,
    /// Most on the middle one.
    GaussianSym,
    Pyramid,
    Ascending,
    Descending,
    /// Half on the first and last, like Vegas' resampling.
    Vegas,
    /// `MotionBlur::custom_weights`.
    Custom,
}

impl BlurWeighting {
    pub const ALL: [Self; 8] = [
        Self::Equal,
        Self::GaussianSym,
        Self::Gaussian,
        Self::Pyramid,
        Self::Ascending,
        Self::Descending,
        Self::Vegas,
        Self::Custom,
    ];
}

/// What stays sharp although the picture around it moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BlurKeep {
    Nothing,
    /// A HUD, translucent too, learned from the frames around.
    #[default]
    Hud,
    /// Pixels that do not change from a frame to the next.
    Still,
}

impl BlurKeep {
    pub const ALL: [Self; 3] = [Self::Hud, Self::Still, Self::Nothing];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionBlur {
    pub enabled: bool,
    /// Exposure in timeline frames: 1 is a 360° shutter.
    pub intensity: f32,
    /// Off: only the frames of the source are blended.
    pub interpolate: bool,
    /// Frames per second interpolated before blending.
    pub target_fps: u32,
    pub search: BlurSearch,
    pub tuning: BlurTuning,
    pub algorithm: BlurAlgorithm,
    pub weighting: BlurWeighting,
    pub custom_weights: Vec<f32>,
    /// Above 1, bright pixels leave stronger trails.
    pub gamma: f32,
    /// Motion searched on a half-size frame.
    pub half_analysis: bool,
    /// The approximate GPU path; off: exact, and slower.
    pub accelerated: bool,
    pub keep: BlurKeep,
    /// `BlurKeep::Hud`: 8-bit difference a pixel of the HUD may have.
    pub hud_limit: f32,
    /// `BlurKeep::Still`: the same between two frames.
    pub still_limit: f32,
    pub still_edge: f32,
    pub still_tolerance: f32,
    /// No blending across the cuts found inside the clip.
    pub detect_cuts: bool,
    /// Frames repeated by the recording are skipped.
    pub skip_repeats: bool,
}

impl Default for MotionBlur {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: 1.0,
            interpolate: true,
            target_fps: 960,
            search: BlurSearch::default(),
            tuning: BlurTuning::default(),
            algorithm: BlurAlgorithm::default(),
            weighting: BlurWeighting::default(),
            custom_weights: vec![1.0, 2.0, 5.0],
            gamma: 1.0,
            half_analysis: true,
            accelerated: true,
            keep: BlurKeep::default(),
            hud_limit: 6.0,
            still_limit: 4.5,
            still_edge: 5.0,
            still_tolerance: 30.0,
            detect_cuts: true,
            skip_repeats: true,
        }
    }
}

/// The settings Frametane comes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlurPreset {
    /// Half a frame of exposure: a 180° shutter.
    Natural,
    Gameplay,
    /// Longer than a frame, fading at both ends.
    Montage,
    /// Only the frames of a recording that already has many.
    HighFps,
    Quality,
}

impl BlurPreset {
    pub const ALL: [Self; 5] = [
        Self::Gameplay,
        Self::Natural,
        Self::Montage,
        Self::HighFps,
        Self::Quality,
    ];

    pub fn settings(self) -> MotionBlur {
        let base = MotionBlur::default();
        match self {
            Self::Gameplay => base,
            Self::Natural => MotionBlur {
                intensity: 0.5,
                ..base
            },
            Self::Montage => MotionBlur {
                intensity: 1.6,
                weighting: BlurWeighting::GaussianSym,
                ..base
            },
            Self::HighFps => MotionBlur {
                interpolate: false,
                ..base
            },
            Self::Quality => MotionBlur {
                search: BlurSearch::Fast,
                half_analysis: false,
                accelerated: false,
                ..base
            },
        }
    }
}

impl MotionBlur {
    pub const INTENSITY: std::ops::RangeInclusive<f32> = 0.05..=4.0;
    pub const TARGET_FPS: std::ops::RangeInclusive<u32> = 120..=3840;
    pub const GAMMA: std::ops::RangeInclusive<f32> = 1.0..=10.0;
    pub const LIMIT: std::ops::RangeInclusive<f32> = 0.0..=60.0;
    pub const MAX_CUSTOM_WEIGHTS: usize = 64;

    /// With every value in its range: files and presets are not checked.
    pub fn sanitized(&self) -> Self {
        let within = |v: f32, range: std::ops::RangeInclusive<f32>, default: f32| {
            if v.is_finite() {
                v.clamp(*range.start(), *range.end())
            } else {
                default
            }
        };
        let base = Self::default();
        let mut custom_weights: Vec<f32> = self
            .custom_weights
            .iter()
            .map(|&w| if w.is_finite() { w.max(0.0) } else { 0.0 })
            .take(Self::MAX_CUSTOM_WEIGHTS)
            .collect();
        if !custom_weights.iter().any(|&w| w > 0.0) {
            custom_weights = vec![1.0];
        }
        Self {
            intensity: within(self.intensity, Self::INTENSITY, base.intensity),
            target_fps: self
                .target_fps
                .clamp(*Self::TARGET_FPS.start(), *Self::TARGET_FPS.end()),
            gamma: within(self.gamma, Self::GAMMA, base.gamma),
            hud_limit: within(self.hud_limit, Self::LIMIT, base.hud_limit),
            still_limit: within(self.still_limit, Self::LIMIT, base.still_limit),
            still_edge: within(self.still_edge, Self::LIMIT, base.still_edge),
            still_tolerance: within(self.still_tolerance, Self::LIMIT, base.still_tolerance),
            custom_weights,
            ..self.clone()
        }
    }

    /// The weights, summing to 1, of the frames blended into one, `per_frame`
    /// of them to a timeline frame: an odd number, the middle one being the
    /// frame shown.
    pub fn weights(&self, per_frame: f64) -> Vec<f64> {
        let exposed = per_frame * f64::from(self.intensity);
        if exposed.round() <= 1.0 {
            return vec![1.0];
        }
        let count = exposed.round() as usize | 1;
        let last = (count - 1) as f64;
        let spread = |from: f64, to: f64| move |i: usize| from + (to - from) * i as f64 / last;
        let gaussian = |mean: f64, at: f64| (-(at - mean).powi(2) / 2.0).exp();
        let weight = |i: usize| match self.weighting {
            BlurWeighting::Equal => 1.0,
            BlurWeighting::Gaussian => gaussian(2.0, spread(0.0, 2.0)(i)),
            BlurWeighting::GaussianSym => gaussian(0.0, spread(-2.0, 2.0)(i)),
            BlurWeighting::Pyramid => last / 2.0 - (i as f64 - last / 2.0).abs() + 1.0,
            BlurWeighting::Ascending => (i + 1) as f64,
            BlurWeighting::Descending => (count - i) as f64,
            BlurWeighting::Vegas if i == 0 || i + 1 == count => 0.5,
            BlurWeighting::Vegas => 1.0,
            BlurWeighting::Custom => {
                let len = self.custom_weights.len();
                let at = (i * len / count).min(len.saturating_sub(1));
                self.custom_weights
                    .get(at)
                    .map_or(1.0, |&w| f64::from(w.max(0.0)))
            }
        };
        let weights: Vec<f64> = (0..count).map(weight).collect();
        let total: f64 = weights.iter().sum();
        if total.is_nan() || total <= 0.0 {
            return vec![1.0 / count as f64; count];
        }
        weights.into_iter().map(|w| w / total).collect()
    }
}

#[cfg(test)]
#[path = "tests/motion_blur.rs"]
mod tests;
