//! The Motion Blur section of the inspector.

use eframe::egui;
use rust_i18n::t;
use vv_core::{
    BlurAlgorithm, BlurKeep, BlurPreset, BlurSearch, BlurTuning, BlurWeighting, Clip, ClipSource,
    MotionBlur, Project, Timeline,
};

use crate::PanelTarget;
use crate::compressor_panel::preset_bar;
use crate::properties_panel::{
    BoxedCommand, RowResponse, drag_field, param_row, preview_combo, section_header,
    section_header_or, slider_field, target_effects, toggle_switch,
};
use crate::settings::Preset;

/// Whether motion blur does anything on `clip`: a moving picture, or a
/// compound clip, whose media take it.
pub(crate) fn applies_to(project: &Project, clip: &Clip) -> bool {
    let ClipSource::Media(media) = clip.source else {
        return false;
    };
    clip.freeze.is_none()
        && project
            .media_pool
            .get(media)
            .is_some_and(|item| item.meta.has_video && !item.meta.is_image())
}

fn builtin_presets() -> Vec<(&'static str, MotionBlur)> {
    BlurPreset::ALL
        .into_iter()
        .map(|preset| {
            let key = match preset {
                BlurPreset::Gameplay => "blur.preset_gameplay",
                BlurPreset::Natural => "blur.preset_natural",
                BlurPreset::Montage => "blur.preset_montage",
                BlurPreset::HighFps => "blur.preset_high_fps",
                BlurPreset::Quality => "blur.preset_quality",
            };
            (key, preset.settings())
        })
        .collect()
}

/// `own` with what changed from `before` to `after`: clips edited together
/// keep the values that were not touched.
pub(crate) fn carry(before: &MotionBlur, after: &MotionBlur, own: &MotionBlur) -> MotionBlur {
    let mut own = own.clone();
    macro_rules! carry {
        ($($field:ident),*) => {
            $(if before.$field != after.$field {
                own.$field = after.$field.clone();
            })*
        };
    }
    carry!(
        enabled,
        intensity,
        interpolate,
        target_fps,
        search,
        tuning,
        algorithm,
        weighting,
        custom_weights,
        gamma,
        half_analysis,
        accelerated,
        keep,
        hud_limit,
        still_limit,
        still_edge,
        still_tolerance,
        detect_cuts,
        skip_repeats
    );
    own
}

/// What was done in the section.
enum Edit {
    Remove,
    /// The whole of it: turned on, or a preset.
    Replace(MotionBlur),
    Change(MotionBlur),
}

fn commands(
    timeline: Option<&Timeline>,
    targets: &[&PanelTarget],
    shown: &Option<MotionBlur>,
    edit: &Edit,
) -> Vec<BoxedCommand> {
    targets
        .iter()
        .filter_map(|t| {
            let own = &target_effects(timeline, t)?.motion_blur;
            let new = match edit {
                Edit::Remove => None,
                Edit::Replace(new) => Some(new.clone()),
                Edit::Change(new) => {
                    let before = shown.clone().unwrap_or_default();
                    Some(carry(&before, new, &own.clone().unwrap_or_default()))
                }
            };
            (new != *own).then(|| -> BoxedCommand {
                Box::new(vv_core::set_clip_motion_blur(
                    t.timeline,
                    t.track_index,
                    t.clip_id,
                    new,
                ))
            })
        })
        .collect()
}

fn combo<T: Copy + PartialEq + Send + Sync + 'static>(
    ui: &mut egui::Ui,
    label: &str,
    id: &str,
    value: &mut T,
    all: &[T],
    name: impl Fn(T) -> &'static str,
) -> RowResponse {
    param_row(ui, label, None, |ui| {
        let items: Vec<_> = all
            .iter()
            .map(|&v| (v, t!(name(v)).into_owned(), true))
            .collect();
        let width = Some(ui.available_width());
        preview_combo(ui, id, value, &items, width, None, None)
    })
}

fn toggle(ui: &mut egui::Ui, label: &str, hint: &str, value: &mut bool) -> RowResponse {
    param_row(ui, label, None, |ui| {
        toggle_switch(ui, value).on_hover_text(hint).changed()
    })
}

/// "1, 2, 5"; `None` if something is not a weight.
pub(crate) fn parse_weights(text: &str) -> Option<Vec<f32>> {
    let weights: Vec<f32> = text
        .split([',', ';', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.parse::<f32>()
                .ok()
                .filter(|w| w.is_finite() && *w >= 0.0)
        })
        .collect::<Option<_>>()?;
    let fits = weights.len() <= MotionBlur::MAX_CUSTOM_WEIGHTS;
    (fits && weights.iter().any(|&w| w > 0.0)).then_some(weights)
}

fn weights_field(ui: &mut egui::Ui, weights: &mut Vec<f32>) -> bool {
    let id = ui.id().with("custom_weights");
    let saved = || {
        let parts: Vec<String> = weights.iter().map(f32::to_string).collect();
        parts.join(", ")
    };
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(saved);
    let parsed = parse_weights(&text);
    let mut edit = egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY);
    if parsed.is_none() {
        edit = edit.text_color(crate::theme::ERROR);
    }
    let response = ui.add(edit).on_hover_text(t!("blur.custom_weights_hint"));
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
        return false;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    match parse_weights(&text) {
        Some(new) if response.lost_focus() && new != *weights => {
            *weights = new;
            true
        }
        _ => false,
    }
}

/// The parameters of `blur`, edited in place.
fn parameters(ui: &mut egui::Ui, blur: &mut MotionBlur) -> bool {
    let base = MotionBlur::default();
    let mut changed = false;
    macro_rules! row {
        ($field:ident, $row:expr) => {{
            let row = $row;
            changed |= row.changed;
            if row.reset && blur.$field != base.$field {
                blur.$field = base.$field.clone();
                changed = true;
            }
        }};
    }
    row!(
        intensity,
        param_row(ui, &t!("blur.intensity"), None, |ui| slider_field(
            ui,
            &mut blur.intensity,
            MotionBlur::INTENSITY,
            0.01,
            2
        ))
    );
    row!(
        interpolate,
        toggle(
            ui,
            &t!("blur.interpolate"),
            &t!("blur.interpolate_hint"),
            &mut blur.interpolate
        )
    );
    if blur.interpolate {
        row!(
            target_fps,
            param_row(ui, &t!("blur.target_fps"), None, |ui| {
                let mut fps = f64::from(blur.target_fps);
                let (from, to) = MotionBlur::TARGET_FPS.into_inner();
                let range = f64::from(from)..=f64::from(to);
                let changed = ui
                    .scope(|ui| drag_field(ui, &mut fps, 10.0, range, 0, " fps"))
                    .inner;
                blur.target_fps = fps.round() as u32;
                changed
            })
        );
        row!(
            keep,
            combo(
                ui,
                &t!("blur.keep"),
                "blur_keep",
                &mut blur.keep,
                &BlurKeep::ALL,
                |v| match v {
                    BlurKeep::Nothing => "blur.keep_nothing",
                    BlurKeep::Hud => "blur.keep_hud",
                    BlurKeep::Still => "blur.keep_still",
                }
            )
        );
        match blur.keep {
            BlurKeep::Nothing => {}
            BlurKeep::Hud => row!(
                hud_limit,
                limit(ui, &t!("blur.hud_limit"), &mut blur.hud_limit)
            ),
            BlurKeep::Still => {
                row!(
                    still_limit,
                    limit(ui, &t!("blur.hud_limit"), &mut blur.still_limit)
                );
                row!(
                    still_edge,
                    limit(ui, &t!("blur.still_edge"), &mut blur.still_edge)
                );
                row!(
                    still_tolerance,
                    limit(ui, &t!("blur.still_tolerance"), &mut blur.still_tolerance)
                );
            }
        }
    }

    if section_header_or(ui, &t!("blur.advanced"), false, false).0 {
        row!(
            weighting,
            combo(
                ui,
                &t!("blur.weighting"),
                "blur_weighting",
                &mut blur.weighting,
                &BlurWeighting::ALL,
                |v| match v {
                    BlurWeighting::Equal => "blur.weighting_equal",
                    BlurWeighting::Gaussian => "blur.weighting_gaussian",
                    BlurWeighting::GaussianSym => "blur.weighting_gaussian_sym",
                    BlurWeighting::Pyramid => "blur.weighting_pyramid",
                    BlurWeighting::Ascending => "blur.weighting_ascending",
                    BlurWeighting::Descending => "blur.weighting_descending",
                    BlurWeighting::Vegas => "blur.weighting_vegas",
                    BlurWeighting::Custom => "blur.weighting_custom",
                }
            )
        );
        if blur.weighting == BlurWeighting::Custom {
            row!(
                custom_weights,
                param_row(ui, &t!("blur.custom_weights"), None, |ui| weights_field(
                    ui,
                    &mut blur.custom_weights
                ))
            );
        }
        row!(
            gamma,
            param_row(ui, &t!("blur.gamma"), None, |ui| slider_field(
                ui,
                &mut blur.gamma,
                MotionBlur::GAMMA,
                0.05,
                2
            ))
        );
        if blur.interpolate {
            row!(
                search,
                combo(
                    ui,
                    &t!("blur.search"),
                    "blur_search",
                    &mut blur.search,
                    &BlurSearch::ALL,
                    |v| match v {
                        BlurSearch::Medium => "blur.search_medium",
                        BlurSearch::Fast => "blur.search_fast",
                        BlurSearch::Faster => "blur.search_faster",
                        BlurSearch::Fastest => "blur.search_fastest",
                    }
                )
            );
            row!(
                tuning,
                combo(
                    ui,
                    &t!("blur.tuning"),
                    "blur_tuning",
                    &mut blur.tuning,
                    &BlurTuning::ALL,
                    |v| match v {
                        BlurTuning::Film => "blur.tuning_film",
                        BlurTuning::Weak => "blur.tuning_weak",
                        BlurTuning::Animation => "blur.tuning_animation",
                    }
                )
            );
            row!(
                algorithm,
                combo(
                    ui,
                    &t!("blur.algorithm"),
                    "blur_algorithm",
                    &mut blur.algorithm,
                    &BlurAlgorithm::ALL,
                    |v| match v {
                        BlurAlgorithm::Sharp => "blur.algorithm_sharp",
                        BlurAlgorithm::Standard => "blur.algorithm_standard",
                        BlurAlgorithm::Smooth => "blur.algorithm_smooth",
                    }
                )
            );
            row!(
                half_analysis,
                toggle(
                    ui,
                    &t!("blur.half_analysis"),
                    &t!("blur.half_analysis_hint"),
                    &mut blur.half_analysis
                )
            );
            row!(
                accelerated,
                toggle(
                    ui,
                    &t!("blur.accelerated"),
                    &t!("blur.accelerated_hint"),
                    &mut blur.accelerated
                )
            );
            row!(
                skip_repeats,
                toggle(
                    ui,
                    &t!("blur.skip_repeats"),
                    &t!("blur.skip_repeats_hint"),
                    &mut blur.skip_repeats
                )
            );
        }
        row!(
            detect_cuts,
            toggle(
                ui,
                &t!("blur.detect_cuts"),
                &t!("blur.detect_cuts_hint"),
                &mut blur.detect_cuts
            )
        );
    }
    changed
}

fn limit(ui: &mut egui::Ui, label: &str, value: &mut f32) -> RowResponse {
    param_row(ui, label, None, |ui| {
        slider_field(ui, value, MotionBlur::LIMIT, 0.1, 1)
    })
}

/// `primary`: the clip whose values are shown. The commands go to all the
/// `targets` that can be blurred; nothing is drawn if none can.
pub(crate) fn section(
    ui: &mut egui::Ui,
    project: &Project,
    timeline: Option<&Timeline>,
    primary: &PanelTarget,
    targets: &[PanelTarget],
    presets: &mut Vec<Preset<MotionBlur>>,
    notice: Option<String>,
) -> Vec<BoxedCommand> {
    let blurrable = |t: &&PanelTarget| {
        timeline
            .and_then(|tl| tl.clip(t.track_index, t.clip_id))
            .is_some_and(|clip| applies_to(project, clip))
    };
    let targets: Vec<&PanelTarget> = targets.iter().filter(blurrable).collect();
    let Some(first) = targets.first() else {
        return Vec::new();
    };
    let shown_on = if blurrable(&primary) { primary } else { *first };
    let shown = target_effects(timeline, shown_on).and_then(|e| e.motion_blur.clone());

    ui.add_space(6.0);
    let (open, reset) = section_header(ui, &t!("blur.title"), shown.is_some());
    let mut edit = reset.then_some(Edit::Remove);
    if open {
        let mut on = shown.as_ref().is_some_and(|b| b.enabled);
        let mut remove = false;
        let row = param_row(ui, &t!("blur.enabled"), None, |ui| {
            let changed = toggle_switch(ui, &mut on).changed();
            if shown.is_some() {
                remove = ui.small_button(t!("blur.remove")).clicked();
            }
            changed
        });
        if row.changed {
            edit = Some(match &shown {
                None => Edit::Replace(MotionBlur::default()),
                Some(blur) => Edit::Change(MotionBlur {
                    enabled: on,
                    ..blur.clone()
                }),
            });
        } else if remove || row.reset {
            edit = Some(Edit::Remove);
        }
        if let Some(notice) = notice {
            ui.colored_label(crate::theme::ERROR, notice);
        }
        if let Some(blur) = &shown {
            let mut new = blur.clone();
            ui.add_enabled_ui(blur.enabled, |ui| {
                let name_id = egui::Id::new("motion_blur_preset_name");
                let mut name = ui
                    .data(|d| d.get_temp::<String>(name_id))
                    .unwrap_or_default();
                let builtin = builtin_presets();
                if preset_bar(
                    ui,
                    "motion_blur_preset",
                    &mut new,
                    &builtin,
                    &mut name,
                    presets,
                ) {
                    edit = Some(Edit::Replace(new.clone()));
                }
                ui.data_mut(|d| d.insert_temp(name_id, name));
                if parameters(ui, &mut new) {
                    edit = Some(Edit::Change(new));
                }
            });
        }
    }
    edit.map_or_else(Vec::new, |edit| commands(timeline, &targets, &shown, &edit))
}

#[cfg(test)]
#[path = "tests/motion_blur_panel.rs"]
mod tests;
