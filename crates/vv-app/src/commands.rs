//! What each keyboard command does.

use vv_core::{Clip, ClipColor, ClipSource, CommandLabel, FadeEdge, TrackFlag, TrimEdge};

use super::*;
use crate::settings::PreviewResolution;
use timeline_ui::PendingAction;

type ClipKey = (usize, ClipId);

/// Volume change of a key press, in dB.
const VOLUME_STEP: f32 = 1.0;
const VIEWER_ZOOM_STEP: f32 = 1.25;
const PLAY_AROUND_SECS: f64 = 2.0;

impl VenturiApp {
    /// The commands `handle_shortcuts` does not do itself. Not to be called
    /// inside `Context::input`, whose lock some of them take.
    pub(crate) fn run_command(&mut self, ctx: &egui::Context, action: Action) {
        use Action::*;
        match action {
            Pause => {
                if self.is_timeline_playing() {
                    self.toggle_playback();
                }
            }
            PlayFromStart => self.play_from(0),
            PlayAround => {
                let back = (self.shown_fps() * PLAY_AROUND_SECS).round() as FrameIdx;
                self.play_from(self.shown_frame() - back);
            }
            Speed1x => self.play_at_speed(1.0),
            Speed2x => self.play_at_speed(2.0),
            Speed4x => self.play_at_speed(4.0),
            Speed8x => self.play_at_speed(8.0),
            ToggleScrubAudio => self.scrub_audio ^= true,

            Back5Frames => self.seek(self.shown_frame() - 5),
            Forward5Frames => self.seek(self.shown_frame() + 5),
            Back1Second => self.seek_by_seconds(-1.0),
            Forward1Second => self.seek_by_seconds(1.0),
            Back5Seconds => self.seek_by_seconds(-5.0),
            Forward5Seconds => self.seek_by_seconds(5.0),
            GoToStart => self.seek(0),
            GoToEnd => self.seek(FrameIdx::MAX),
            PreviousCut => self.seek_to_nearest(self.cuts(), false),
            NextCut => self.seek_to_nearest(self.cuts(), true),
            PreviousMarker => self.seek_to_nearest(self.marker_starts(), false),
            NextMarker => self.seek_to_nearest(self.marker_starts(), true),
            GoToIn => self.seek_to_mark(true),
            GoToOut => self.seek_to_mark(false),
            GoToSelectionStart => {
                if let Some((start, _)) = self.extent(&self.selected_clips()) {
                    self.seek(start);
                }
            }
            GoToSelectionEnd => {
                if let Some((_, end)) = self.extent(&self.selected_clips()) {
                    self.seek(end);
                }
            }

            MarkSelection => {
                if self.browsing.is_none()
                    && let Some((start, end)) = self.extent(&self.target_clips())
                {
                    let marks = &mut self.timeline_state.export_marks;
                    (marks.mark_in, marks.mark_out) = (Some(start), Some(end));
                }
            }
            DeleteMarker => self.delete_marker_at_playhead(),

            RazorTool => self.timeline_state.tool = timeline_ui::TimelineTool::Razor,
            ToggleSnapping => self.snapping_enabled ^= true,
            ToggleSelectionFollows => self.selection_follows_playhead ^= true,

            SplitAll => {
                if let Some(timeline) = self.timeline_id {
                    vv_core::edit::split_clips(
                        &mut self.session.project,
                        &mut self.session.history,
                        timeline,
                        self.timeline_state.playhead,
                        None,
                    );
                }
            }
            TrimStartToPlayhead => self.trim_to_playhead(TrimEdge::Start),
            TrimEndToPlayhead => self.trim_to_playhead(TrimEdge::End),
            RippleTrimStart => self.ripple_trim_to_playhead(TrimEdge::Start),
            RippleTrimEnd => self.ripple_trim_to_playhead(TrimEdge::End),
            CloseGap => self.close_gap(),
            RemoveSilences => {
                self.timeline_state.silence_dialog_requested = self.selected_media();
            }

            Duplicate => self.duplicate_selected(),
            SavePreset => {
                let clips = self.selected_clips();
                if !clips.is_empty() {
                    self.open_save_preset_dialog(&clips);
                }
            }

            Deselect => self.timeline_state.clear_selection(),
            InvertSelection => {
                let selected = self.timeline_state.selected.clone();
                self.select_clips(|clip| !selected.iter().any(|&(_, id)| id == clip.id));
            }
            SelectAtPlayhead => {
                let playhead = self.timeline_state.playhead;
                self.select_clips(|clip| covers(clip, playhead));
            }
            SelectToPlayhead => {
                let playhead = self.timeline_state.playhead;
                self.select_clips(|clip| clip.timeline_start < playhead);
            }
            SelectNextClip => self.select_neighbor(true),
            SelectPreviousClip => self.select_neighbor(false),
            SelectTrack => self.select_whole_tracks(),

            NudgeLeft => self.nudge(-1),
            NudgeRight => self.nudge(1),
            NudgeLeft10 => self.nudge(-10),
            NudgeRight10 => self.nudge(10),
            MoveToTrackAbove => self.move_to_track(true),
            MoveToTrackBelow => self.move_to_track(false),
            ToggleLink => self.toggle_link(),
            MakeCompound => {
                let clips = self.selected_clips();
                if !clips.is_empty() {
                    self.apply_to_timeline(PendingAction::MakeCompound(clips));
                }
            }
            ShowInPool => {
                let media =
                    self.selected_clips()
                        .iter()
                        .find_map(|&key| match self.clip(key)?.source {
                            ClipSource::Media(media) => Some(media),
                            _ => None,
                        });
                self.timeline_state.reveal_in_pool_requested =
                    media.filter(|&m| self.session.project.media_pool.contains_key(m));
            }

            SpeedDialog => self.timeline_state.speed_dialog_requested = self.selected_media(),
            ClipSpeed25 => self.set_clip_speed(25.0),
            ClipSpeed50 => self.set_clip_speed(50.0),
            ClipSpeed75 => self.set_clip_speed(75.0),
            ClipSpeed100 => self.set_clip_speed(100.0),
            ClipSpeed150 => self.set_clip_speed(150.0),
            ClipSpeed200 => self.set_clip_speed(200.0),
            ClipSpeed400 => self.set_clip_speed(400.0),
            FreezeFrame => {
                if let Some(clips) = self.selected_media() {
                    self.apply_to_timeline(PendingAction::SetFreeze {
                        clips,
                        at: Some(self.timeline_state.playhead),
                    });
                }
            }

            ToggleMotionBlur => self.toggle_motion_blur(),
            FadeInToPlayhead => self.fade_to_playhead(FadeEdge::In),
            FadeOutFromPlayhead => self.fade_to_playhead(FadeEdge::Out),
            ClearFades => {
                let clips = self.target_clips();
                self.edit_clips(CommandLabel::Fade, &clips, |timeline, (track, id), clip| {
                    [(FadeEdge::In, clip.fade_in), (FadeEdge::Out, clip.fade_out)]
                        .into_iter()
                        .filter(|&(_, frames)| frames > 0)
                        .map(|(edge, _)| -> BoxedCommand {
                            Box::new(vv_core::SetClipFade::new(timeline, track, id, edge, 0))
                        })
                        .collect()
                });
            }
            DissolveAtStart => self.add_dissolve(FadeEdge::In),
            DissolveAtEnd => self.add_dissolve(FadeEdge::Out),
            VolumeUp => self.set_volume(|db| db + VOLUME_STEP),
            VolumeDown => self.set_volume(|db| db - VOLUME_STEP),
            VolumeReset => self.set_volume(|_| 0.0),
            NormalizeVolume => {
                self.timeline_state.normalize_requested = self.selected_media();
            }

            ColorNone => self.color_clips(None),
            ColorRed => self.color_clips(Some(ClipColor::Red)),
            ColorOrange => self.color_clips(Some(ClipColor::Orange)),
            ColorYellow => self.color_clips(Some(ClipColor::Yellow)),
            ColorGreen => self.color_clips(Some(ClipColor::Green)),
            ColorCyan => self.color_clips(Some(ClipColor::Cyan)),
            ColorBlue => self.color_clips(Some(ClipColor::Blue)),
            ColorIndigo => self.color_clips(Some(ClipColor::Indigo)),
            ColorPurple => self.color_clips(Some(ClipColor::Purple)),
            ColorMagenta => self.color_clips(Some(ClipColor::Magenta)),
            ColorRose => self.color_clips(Some(ClipColor::Rose)),
            ColorSlate => self.color_clips(Some(ClipColor::Slate)),
            ColorGray => self.color_clips(Some(ClipColor::Gray)),

            AddVideoTrack => self.apply_to_timeline(PendingAction::AddTrack(TrackKind::Video)),
            AddAudioTrack => self.apply_to_timeline(PendingAction::AddTrack(TrackKind::Audio)),
            MuteTracks => self.toggle_selected_tracks(TrackFlag::Muted),
            SoloTracks => self.toggle_selected_tracks(TrackFlag::Solo),
            MuteV1 => self.toggle_track(TrackKind::Video, 1, TrackFlag::Muted),
            MuteV2 => self.toggle_track(TrackKind::Video, 2, TrackFlag::Muted),
            MuteV3 => self.toggle_track(TrackKind::Video, 3, TrackFlag::Muted),
            MuteV4 => self.toggle_track(TrackKind::Video, 4, TrackFlag::Muted),
            MuteA1 => self.toggle_track(TrackKind::Audio, 1, TrackFlag::Muted),
            MuteA2 => self.toggle_track(TrackKind::Audio, 2, TrackFlag::Muted),
            MuteA3 => self.toggle_track(TrackKind::Audio, 3, TrackFlag::Muted),
            MuteA4 => self.toggle_track(TrackKind::Audio, 4, TrackFlag::Muted),
            SoloA1 => self.toggle_track(TrackKind::Audio, 1, TrackFlag::Solo),
            SoloA2 => self.toggle_track(TrackKind::Audio, 2, TrackFlag::Solo),
            SoloA3 => self.toggle_track(TrackKind::Audio, 3, TrackFlag::Solo),
            SoloA4 => self.toggle_track(TrackKind::Audio, 4, TrackFlag::Solo),
            LockV1 => self.toggle_track(TrackKind::Video, 1, TrackFlag::Locked),
            LockV2 => self.toggle_track(TrackKind::Video, 2, TrackFlag::Locked),
            LockV3 => self.toggle_track(TrackKind::Video, 3, TrackFlag::Locked),
            LockV4 => self.toggle_track(TrackKind::Video, 4, TrackFlag::Locked),
            LockA1 => self.toggle_track(TrackKind::Audio, 1, TrackFlag::Locked),
            LockA2 => self.toggle_track(TrackKind::Audio, 2, TrackFlag::Locked),
            LockA3 => self.toggle_track(TrackKind::Audio, 3, TrackFlag::Locked),
            LockA4 => self.toggle_track(TrackKind::Audio, 4, TrackFlag::Locked),

            ZoomToFit => self.timeline_state.fit_requested = true,
            ShowPlayhead => self.timeline_state.reveal_playhead = true,
            TallerTracks => self.timeline_state.taller_tracks(),
            ShorterTracks => self.timeline_state.shorter_tracks(),

            ViewerZoomIn => self.zoom_viewer(ctx, |scale| scale * VIEWER_ZOOM_STEP),
            ViewerZoomOut => self.zoom_viewer(ctx, |scale| scale / VIEWER_ZOOM_STEP),
            ViewerZoom50 => self.zoom_viewer(ctx, |_| 0.5),
            ViewerZoom200 => self.zoom_viewer(ctx, |_| 2.0),
            ToggleTransformHandles => self.show_transform_overlay ^= true,
            PreviewAuto => self.set_preview_resolution(PreviewResolution::Auto),
            PreviewFull => self.set_preview_resolution(PreviewResolution::Full),
            PreviewHalf => self.set_preview_resolution(PreviewResolution::Half),
            PreviewQuarter => self.set_preview_resolution(PreviewResolution::Quarter),
            ToggleProxies => {
                self.settings.proxy_enabled ^= true;
                self.apply_proxy_settings();
                self.persist_settings();
            }

            ToggleMediaPool => self.settings.panels.media_pool_open ^= true,
            ToggleEffects => self.settings.panels.effects_open ^= true,
            ToggleCurves => self.settings.panels.keyframe_editor_open ^= true,
            ToggleMixer => self.settings.panels.mixer_open ^= true,
            ToggleColor => self.settings.panels.color_window_open ^= true,
            ToggleProperties => self.settings.panels.inspector_open ^= true,
            ToggleAudioMeter => self.audiometer_enabled ^= true,
            VideoTab => self.show_properties_tab(PropertiesTab::Video),
            AudioTab => self.show_properties_tab(PropertiesTab::Audio),
            TranscriptTab => self.show_properties_tab(PropertiesTab::Transcript),
            SelectionTab => self.show_properties_tab(PropertiesTab::Selection),
            ProjectMedia => self.show_pool_tab(library_ui::PoolTab::Project),
            LibraryMedia => self.show_pool_tab(library_ui::PoolTab::Library),

            ProjectManager => self.request_project_switch(ProjectSwitch::Manager),
            ImportOtio => self.import_otio_dialog(),
            ExportOtio => {
                if self.timeline_id.is_some() {
                    self.export_otio_dialog();
                }
            }
            NewTimeline => self.open_new_timeline_dialog(),
            ProjectSettings => self.open_project_settings(),
            OpenShortcuts => self.open_settings(settings_dialog::Section::Shortcuts),
            Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),

            TogglePlayback | FastPlayback | StepBackward | StepForward | MarkIn | MarkOut
            | ClearIn | ClearOut | ClearInOut | AddMarker | SelectTool | SlipTool | Split
            | Delete | RippleDelete | Undo | Redo | Copy | Cut | Paste | PasteAttributes
            | SelectAll | SelectFromPlayhead | ToggleDisabled | OpenCompound | ExitCompound
            | RetimeControls | ZoomIn | ZoomOut | FullscreenViewer | ViewerZoomFit
            | ViewerZoomActual | Rename | NewProject | OpenProject | SaveProject
            | SaveProjectAs | ImportMedia | Export | OpenSettings => {}
        }
    }

    /// The playhead of what the viewer shows: a previewed media or the timeline.
    fn shown_frame(&self) -> FrameIdx {
        match self.browsing {
            Some(_) => self.browse_playhead,
            None => self.timeline_state.playhead,
        }
    }

    fn shown_fps(&self) -> f64 {
        match (self.browsing.is_some(), self.timeline_id) {
            (false, Some(timeline)) => self.session.project.timelines[timeline].fps.as_f64(),
            _ => self.browse_fps(),
        }
    }

    fn seek(&mut self, frame: FrameIdx) {
        if self.browsing.is_some() {
            self.seek_browse(frame);
            return;
        }
        let Some(timeline) = self.timeline_id else {
            return;
        };
        let end = self.session.project.timelines[timeline].total_frames();
        self.timeline_state.playhead = frame.clamp(0, end.max(0));
        self.timeline_state.reveal_playhead = true;
        self.ensure_active_clip_matches_playhead(true);
        self.sync_selection_to_playhead();
        if !self.is_timeline_playing() {
            self.play_scrub_audio();
        }
    }

    fn seek_by_seconds(&mut self, secs: f64) {
        let frames = (self.shown_fps() * secs).round() as FrameIdx;
        self.seek(self.shown_frame() + frames);
    }

    fn seek_to_nearest(&mut self, frames: Vec<FrameIdx>, forward: bool) {
        if self.browsing.is_some() {
            return;
        }
        let playhead = self.timeline_state.playhead;
        let target = if forward {
            frames.into_iter().filter(|&f| f > playhead).min()
        } else {
            frames.into_iter().filter(|&f| f < playhead).max()
        };
        if let Some(target) = target {
            self.seek(target);
        }
    }

    fn cuts(&self) -> Vec<FrameIdx> {
        self.timeline().map_or(Vec::new(), |timeline| {
            timeline
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .flat_map(|c| [c.timeline_start, c.timeline_end()])
                .collect()
        })
    }

    fn marker_starts(&self) -> Vec<FrameIdx> {
        self.timeline().map_or(Vec::new(), |timeline| {
            timeline.markers.iter().map(|m| m.start).collect()
        })
    }

    fn seek_to_mark(&mut self, is_in: bool) {
        if let Some(target) = self.mark_target() {
            let (mark_in, out) = target.marks.resolve(target.total);
            // The out point is after its last frame.
            self.seek(if is_in { mark_in } else { out - 1 });
        }
    }

    fn play_from(&mut self, frame: FrameIdx) {
        self.seek(frame);
        if !self.is_timeline_playing() {
            self.toggle_playback();
        }
    }

    fn play_at_speed(&mut self, speed: f64) {
        if !self.is_timeline_playing() {
            self.toggle_playback();
        }
        // The previews play at 1x only.
        if self.browsing.is_none() && self.is_timeline_playing() {
            self.request_playback_speed(speed);
        }
    }

    fn timeline(&self) -> Option<&vv_core::Timeline> {
        self.session.project.timelines.get(self.timeline_id?)
    }

    fn clip(&self, (track, id): ClipKey) -> Option<&Clip> {
        self.timeline()?.clip(track, id)
    }

    fn selected_clips(&self) -> Vec<ClipKey> {
        let Some(timeline) = self.timeline() else {
            return Vec::new();
        };
        self.timeline_state
            .selected
            .iter()
            .copied()
            .filter(|&(track, id)| !timeline.is_locked(track) && timeline.clip(track, id).is_some())
            .collect()
    }

    /// The selected clips or, without a selection, those at the playhead.
    fn target_clips(&self) -> Vec<ClipKey> {
        let selected = self.selected_clips();
        if selected.is_empty() {
            self.clips_at_playhead()
        } else {
            selected
        }
    }

    fn clips_at_playhead(&self) -> Vec<ClipKey> {
        let Some(timeline) = self.timeline() else {
            return Vec::new();
        };
        let playhead = self.timeline_state.playhead;
        timeline
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| !track.locked)
            .flat_map(|(index, track)| track.clips.iter().map(move |clip| (index, clip)))
            .filter(|(_, clip)| covers(clip, playhead))
            .map(|(index, clip)| (index, clip.id))
            .collect()
    }

    /// `None` instead of nothing, as the dialogs asked for them want.
    fn selected_media(&self) -> Option<Vec<ClipKey>> {
        let clips: Vec<ClipKey> = self
            .selected_clips()
            .into_iter()
            .filter(|&key| {
                self.clip(key)
                    .is_some_and(|c| matches!(c.source, ClipSource::Media(_)))
            })
            .collect();
        (!clips.is_empty()).then_some(clips)
    }

    fn extent(&self, clips: &[ClipKey]) -> Option<(FrameIdx, FrameIdx)> {
        let clips = || clips.iter().filter_map(|&key| self.clip(key));
        Some((
            clips().map(|c| c.timeline_start).min()?,
            clips().map(Clip::timeline_end).max()?,
        ))
    }

    fn apply_to_timeline(&mut self, action: PendingAction) {
        if let Some(timeline) = self.timeline_id {
            timeline_ui::apply_pending_action(
                &mut self.session.project,
                &mut self.session.history,
                &mut self.timeline_state,
                timeline,
                action,
            );
        }
    }

    /// The commands of `edit` for every clip of `clips`, as one undo step.
    fn edit_clips(
        &mut self,
        label: CommandLabel,
        clips: &[ClipKey],
        edit: impl Fn(TimelineId, ClipKey, &Clip) -> Vec<BoxedCommand>,
    ) {
        let Some(timeline) = self.timeline_id else {
            return;
        };
        let commands: Vec<BoxedCommand> = clips
            .iter()
            .filter_map(|&key| Some(edit(timeline, key, self.clip(key)?)))
            .flatten()
            .collect();
        if !commands.is_empty() {
            self.session
                .apply(Box::new(vv_core::CompositeCommand::new(label, commands)));
        }
    }

    fn delete_marker_at_playhead(&mut self) {
        let playhead = self.timeline_state.playhead;
        let marker = self.timeline().and_then(|timeline| {
            timeline
                .markers
                .iter()
                .filter(|m| (m.start..=m.start + m.duration).contains(&playhead))
                .max_by_key(|m| m.start)
                .map(|m| m.id)
        });
        if let (Some(timeline), Some(marker)) = (self.timeline_id, marker) {
            self.session
                .apply(Box::new(vv_core::SetMarker::remove(timeline, marker)));
        }
    }

    fn trim_to_playhead(&mut self, edge: TrimEdge) {
        let Some(timeline) = self.timeline_id else {
            return;
        };
        let playhead = self.timeline_state.playhead;
        let project = &self.session.project;
        let clips: Vec<ClipKey> = self
            .target_clips()
            .into_iter()
            .filter(|&key| {
                self.clip(key).is_some_and(|clip| {
                    let (min, max) = vv_core::edit::trim_range(project, clip, edge);
                    let now = match edge {
                        TrimEdge::Start => clip.timeline_start,
                        TrimEdge::End => clip.timeline_end(),
                    };
                    (min..=max).contains(&playhead) && now != playhead
                })
            })
            .collect();
        if clips.is_empty() {
            return;
        }
        let snip = self
            .clip(clips[0])
            .map(|clip| (clips[0].0, timeline_ui::snip_start(clip, edge, playhead)));
        let mark = self.session.history.begin_group();
        for clip in clips {
            vv_core::edit::trim_clip(
                &mut self.session.project,
                &mut self.session.history,
                timeline,
                clip,
                edge,
                playhead,
            );
        }
        self.session
            .history
            .end_group_as(mark, CommandLabel::TrimClips);
        if let Some(snip) = snip {
            self.timeline_state
                .remember_snip(&self.session.history, timeline, snip);
        }
    }

    /// The hole to close is the selected gap or, in this order, the one the
    /// last edit left, the one after the selection, the one at the playhead.
    pub(crate) fn close_gap(&mut self) {
        let Some(timeline_id) = self.timeline_id else {
            return;
        };
        let holes: Vec<(usize, FrameIdx)> =
            if let Some((track, start, _)) = self.timeline_state.selected_gap {
                vec![(track, start)]
            } else {
                self.timeline_state
                    .last_snip(&self.session.history, timeline_id)
                    .into_iter()
                    .chain(self.hole_after_selection())
                    .chain(self.holes_at_playhead())
                    .collect()
            };
        for (track, start) in holes {
            if vv_core::edit::close_gap(
                &mut self.session.project,
                &mut self.session.history,
                timeline_id,
                track,
                start,
            ) {
                // Nothing is left selected: pressed again, it would close the
                // next gap too.
                self.timeline_state.clear_selection();
                self.move_playhead_to_closed_gap(timeline_id, start);
                return;
            }
        }
    }

    fn hole_after_selection(&self) -> Option<(usize, FrameIdx)> {
        self.selected_clips()
            .into_iter()
            .filter_map(|key| Some((key.0, self.clip(key)?.timeline_end())))
            .max_by_key(|&(_, end)| end)
    }

    fn holes_at_playhead(&self) -> Vec<(usize, FrameIdx)> {
        if !self.timeline_state.selected.is_empty() {
            return Vec::new();
        }
        let playhead = self.timeline_state.playhead;
        let tracks = self.timeline().map_or(&[][..], |t| &t.tracks);
        tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| !track.clips.iter().any(|c| c.contains(playhead)))
            .map(|(index, track)| {
                let ends = track.clips.iter().map(Clip::timeline_end);
                (
                    index,
                    ends.filter(|&end| end <= playhead).max().unwrap_or(0),
                )
            })
            .collect()
    }

    /// Removes from the nearest edge of the clips at the playhead to it, on
    /// every track, and closes the gap.
    fn ripple_trim_to_playhead(&mut self, edge: TrimEdge) {
        let Some(timeline) = self.timeline_id else {
            return;
        };
        let playhead = self.timeline_state.playhead;
        let mut targets = self.clips_at_playhead();
        let selected = &self.timeline_state.selected;
        if targets.iter().any(|key| selected.contains(key)) {
            targets.retain(|key| selected.contains(key));
        }
        let clips = targets.iter().filter_map(|&key| self.clip(key));
        let range = match edge {
            TrimEdge::Start => clips.map(|c| c.timeline_start).max().map(|s| (s, playhead)),
            TrimEdge::End => clips.map(Clip::timeline_end).min().map(|e| (playhead, e)),
        };
        let Some(range) = range.filter(|(start, end)| end > start) else {
            return;
        };
        vv_core::edit::delete_ranges(
            &mut self.session.project,
            &mut self.session.history,
            timeline,
            &[range],
            &vv_core::edit::RangeDelete::Ripple,
        );
        self.timeline_state.clear_selection();
        self.seek(range.0);
    }

    fn move_selected(&mut self, duplicate: bool, delta: FrameIdx) {
        let clips = self.selected_clips();
        let moves = clips
            .iter()
            .filter_map(|&(track, id)| {
                let start = self.clip((track, id))?.timeline_start + delta;
                let track_to = timeline_ui::EffectiveTrack::Existing(track);
                Some((id, track, track_to, start))
            })
            .collect::<Vec<_>>();
        if moves.is_empty() || moves.iter().any(|&(.., start)| start < 0) {
            return;
        }
        self.apply_to_timeline(PendingAction::Move {
            new_video_tracks: 0,
            new_audio_tracks: 0,
            moves,
            duplicate,
            markers: Vec::new(),
            marker_delta: 0,
        });
    }

    fn duplicate_selected(&mut self) {
        if let Some((start, end)) = self.extent(&self.selected_clips()) {
            self.move_selected(true, end - start);
        }
    }

    /// Stops at the start of the timeline.
    fn nudge(&mut self, frames: FrameIdx) {
        if let Some((start, _)) = self.extent(&self.selected_clips())
            && frames.max(-start) != 0
        {
            self.move_selected(false, frames.max(-start));
        }
    }

    /// With video and audio selected the video moves: up is not the same way
    /// for the two.
    fn move_to_track(&mut self, up: bool) {
        let (Some(timeline_id), Some(timeline)) = (self.timeline_id, self.timeline()) else {
            return;
        };
        let clips = self.selected_clips();
        let kind_of = |track: usize| timeline.tracks[track].kind;
        let kind = if clips.iter().any(|&(t, _)| kind_of(t) == TrackKind::Video) {
            TrackKind::Video
        } else {
            TrackKind::Audio
        };
        let tracks: Vec<usize> = (0..timeline.tracks.len())
            .filter(|&t| kind_of(t) == kind)
            .collect();
        // V2 is over V1, A2 under A1.
        let to_higher_number = up == (kind == TrackKind::Video);
        let moves: Option<Vec<_>> = clips
            .iter()
            .filter(|&&(track, _)| kind_of(track) == kind)
            .map(|&(track, id)| {
                let number = tracks.iter().position(|&t| t == track)?;
                let number = if to_higher_number {
                    number + 1
                } else {
                    number.checked_sub(1)?
                };
                let to = *tracks.get(number)?;
                let start = timeline.clip(track, id)?.timeline_start;
                (!timeline.is_locked(to)).then_some((id, track, to, start))
            })
            .collect();
        let Some(moves) = moves.filter(|moves| !moves.is_empty()) else {
            return;
        };
        let selected = clips
            .iter()
            .map(|&(track, id)| {
                let moved = moves.iter().find(|m| m.0 == id && m.1 == track);
                (moved.map_or(track, |m| m.2), id)
            })
            .collect();
        vv_core::edit::move_clips(
            &mut self.session.project,
            &mut self.session.history,
            timeline_id,
            moves,
        );
        self.timeline_state.set_selection(selected, None);
    }

    fn toggle_link(&mut self) {
        let clips = self.selected_clips();
        let mut groups = std::collections::HashSet::new();
        let linked: Vec<ClipKey> = clips
            .iter()
            .copied()
            .filter(|&key| {
                self.clip(key)
                    .and_then(|c| c.linked_group)
                    .is_some_and(|group| groups.insert(group))
            })
            .collect();
        if !linked.is_empty() {
            let mark = self.session.history.begin_group();
            for (track, id) in linked {
                self.apply_to_timeline(PendingAction::Unlink(track, id));
            }
            self.session
                .history
                .end_group_as(mark, CommandLabel::UnlinkClips);
        } else if clips.len() >= 2 {
            self.apply_to_timeline(PendingAction::Link(clips));
        }
    }

    fn select_neighbor(&mut self, forward: bool) {
        let Some(timeline) = self.timeline() else {
            return;
        };
        let current = self
            .timeline_state
            .selected
            .iter()
            .filter_map(|&key| Some((key.0, self.clip(key)?)))
            .max_by_key(|(track, _)| (timeline.tracks[*track].kind == TrackKind::Video, *track));
        let (track, from) = match current {
            Some((track, clip)) => (track, clip.timeline_start),
            None => {
                let shown = self.active_video_clip_at(self.timeline_state.playhead);
                (shown.map_or(0, |(t, _)| t), self.timeline_state.playhead)
            }
        };
        let Some(on) = timeline.tracks.get(track).filter(|t| !t.locked) else {
            return;
        };
        let next = if forward {
            on.clips.iter().find(|c| c.timeline_start > from)
        } else {
            on.clips.iter().rev().find(|c| c.timeline_start < from)
        };
        if let Some(id) = next.map(|c| c.id) {
            let mut selected = BTreeSet::from([(track, id)]);
            selected.extend(timeline.linked_members(track, id));
            self.timeline_state
                .set_selection(selected, Some((track, id)));
        }
    }

    fn select_whole_tracks(&mut self) {
        let Some(timeline) = self.timeline() else {
            return;
        };
        let tracks: BTreeSet<usize> = self.selected_clips().iter().map(|&(t, _)| t).collect();
        let selected: BTreeSet<ClipKey> = tracks
            .into_iter()
            .flat_map(|t| timeline.tracks[t].clips.iter().map(move |c| (t, c.id)))
            .collect();
        if !selected.is_empty() {
            self.timeline_state.set_selection(selected, None);
        }
    }

    fn set_clip_speed(&mut self, percent: f64) {
        let Some(clips) = self.selected_media() else {
            return;
        };
        let pitch_correction = self.clip(clips[0]).is_none_or(|c| c.pitch_correction);
        self.apply_to_timeline(PendingAction::SetSpeed {
            clips,
            speed: vv_core::Rational::from_percent(percent),
            pitch_correction,
            resize_to: None,
        });
    }

    fn toggle_motion_blur(&mut self) {
        let project = &self.session.project;
        let clips: Vec<ClipKey> = self
            .target_clips()
            .into_iter()
            .filter(|&key| {
                let video = self
                    .timeline()
                    .is_some_and(|t| t.tracks[key.0].kind == TrackKind::Video);
                video
                    && self
                        .clip(key)
                        .is_some_and(|clip| motion_blur_panel::applies_to(project, clip))
            })
            .collect();
        let on = clips.iter().any(|&key| {
            self.clip(key)
                .is_some_and(|c| c.effects.active_motion_blur().is_none())
        });
        self.edit_clips(
            CommandLabel::MotionBlur,
            &clips,
            |timeline, (track, id), clip| {
                let mut blur = clip.effects.motion_blur.clone().unwrap_or_default();
                blur.enabled = on;
                vec![Box::new(vv_core::set_clip_motion_blur(
                    timeline,
                    track,
                    id,
                    Some(blur),
                ))]
            },
        );
    }

    fn fade_to_playhead(&mut self, edge: FadeEdge) {
        let playhead = self.timeline_state.playhead;
        let clips = self.target_clips();
        self.edit_clips(CommandLabel::Fade, &clips, |timeline, (track, id), clip| {
            if !covers(clip, playhead) {
                return Vec::new();
            }
            let frames = match edge {
                FadeEdge::In => playhead - clip.timeline_start,
                FadeEdge::Out => clip.timeline_end() - playhead,
            };
            vec![Box::new(vv_core::SetClipFade::new(
                timeline, track, id, edge, frames,
            ))]
        });
    }

    fn add_dissolve(&mut self, edge: FadeEdge) {
        let Some(timeline) = self.timeline() else {
            return;
        };
        let clips: Vec<ClipKey> = self
            .target_clips()
            .into_iter()
            .filter(|&(track, _)| timeline.tracks[track].kind == TrackKind::Video)
            .collect();
        if clips.is_empty() {
            return;
        }
        let mark = self.session.history.begin_group();
        for (track_index, clip_id) in clips {
            self.apply_to_timeline(PendingAction::ApplyTransition {
                track_index,
                clip_id,
                edge,
                kind: vv_core::TransitionKind::CrossDissolve,
            });
        }
        self.session
            .history
            .end_group_as(mark, CommandLabel::Transition);
    }

    /// Of the audio clips whose volume has no keyframes.
    fn set_volume(&mut self, change: impl Fn(f32) -> f32) {
        let Some(timeline) = self.timeline() else {
            return;
        };
        let clips: Vec<ClipKey> = self
            .target_clips()
            .into_iter()
            .filter(|&(track, _)| timeline.tracks[track].kind == TrackKind::Audio)
            .collect();
        self.edit_clips(CommandLabel::Gain, &clips, |timeline, (track, id), clip| {
            let gain = &clip.effects.gain_db;
            let new = change(gain.default).clamp(vv_core::GAIN_DB_MIN, vv_core::GAIN_DB_MAX);
            if !gain.is_constant() || new == gain.default {
                return Vec::new();
            }
            vec![Box::new(vv_core::set_clip_gain(timeline, track, id, new))]
        });
    }

    fn color_clips(&mut self, color: Option<ClipColor>) {
        let clips = self.selected_clips();
        if !clips.is_empty() {
            self.apply_to_timeline(PendingAction::SetDisplayColor(clips, color));
        }
    }

    fn toggle_track(&mut self, kind: TrackKind, number: usize, flag: TrackFlag) {
        if let Some(track) = self
            .timeline()
            .and_then(|t| t.track_of_kind_numbered(kind, number))
        {
            self.toggle_tracks(&[track], flag);
        }
    }

    fn toggle_selected_tracks(&mut self, flag: TrackFlag) {
        let tracks: BTreeSet<usize> = self
            .timeline_state
            .selected
            .iter()
            .map(|&(track, _)| track)
            .collect();
        self.toggle_tracks(&tracks.into_iter().collect::<Vec<_>>(), flag);
    }

    fn toggle_tracks(&mut self, tracks: &[usize], flag: TrackFlag) {
        let Some(timeline) = self.timeline() else {
            return;
        };
        let is_on = |track: usize| match flag {
            TrackFlag::Muted => timeline.tracks[track].muted,
            TrackFlag::Solo => timeline.tracks[track].solo,
            TrackFlag::Locked => timeline.tracks[track].locked,
            TrackFlag::Armed => timeline.tracks[track].armed,
        };
        let on = !tracks.iter().all(|&track| is_on(track));
        for &track in tracks {
            self.apply_to_timeline(PendingAction::SetTrackFlag(track, flag, on));
        }
    }

    fn zoom_viewer(&mut self, ctx: &egui::Context, change: impl Fn(f32) -> f32) {
        if let Some((area, frame_px)) = self.viewer_geometry {
            let ppp = ctx.pixels_per_point();
            let scale = change(self.viewer_zoom.scale(area, frame_px, ppp));
            self.viewer_zoom.set_scale(scale, area, frame_px, ppp);
        }
    }

    fn set_preview_resolution(&mut self, resolution: PreviewResolution) {
        self.settings.preview_resolution = resolution;
        self.apply_preview_resolution();
        self.persist_settings();
    }

    fn show_properties_tab(&mut self, tab: PropertiesTab) {
        self.properties_tab = tab;
        self.settings.panels.inspector_open = true;
    }

    fn show_pool_tab(&mut self, tab: library_ui::PoolTab) {
        self.library_ui.tab = tab;
        self.settings.panels.media_pool_open = true;
    }
}

fn covers(clip: &Clip, frame: FrameIdx) -> bool {
    (clip.timeline_start..clip.timeline_end()).contains(&frame)
}

#[cfg(test)]
#[path = "tests/commands.rs"]
mod tests;
