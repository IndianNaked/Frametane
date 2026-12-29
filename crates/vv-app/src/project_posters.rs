//! A picture and the details of each recent project, made in the background
//! from its file and kept in the cache.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::SystemTime;

use vv_core::{FrameIdx, Project, Rational, Timeline, TimelineFormat, TimelineId};

use crate::worker::Worker;

pub(crate) const POSTER_WIDTH: u32 = 480;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Details {
    pub format: TimelineFormat,
    pub seconds: f64,
}

pub(crate) struct Poster {
    /// `None` without a timeline, or if the file does not read.
    pub details: Option<Details>,
    pub picture: Option<egui::ColorImage>,
}

pub(crate) struct Posters {
    worker: Worker<PathBuf>,
    rx: mpsc::Receiver<(PathBuf, Poster)>,
    stop: Arc<AtomicBool>,
}

impl Posters {
    pub(crate) fn spawn(ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let worker = Worker::spawn(move |jobs: mpsc::Receiver<PathBuf>| {
            let mut compositor = None;
            while let Ok(path) = jobs.recv() {
                if stopped.load(Ordering::Relaxed) {
                    return;
                }
                let poster = poster_of(&path, &mut compositor);
                if tx.send((path, poster)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self { worker, rx, stop }
    }

    pub(crate) fn enqueue(&self, path: PathBuf) {
        self.worker.send(path);
    }

    pub(crate) fn drain(&self, into: &mut HashMap<PathBuf, Poster>) {
        into.extend(self.rx.try_iter());
    }
}

impl Drop for Posters {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn poster_of(path: &Path, compositor: &mut Option<vv_render::Compositor>) -> Poster {
    let project = vv_core::load_project(path).ok();
    let shown = project.as_ref().and_then(shown_timeline);
    let details = shown.map(|(_, timeline, _)| Details {
        format: TimelineFormat::of(timeline),
        seconds: timeline.total_frames() as f64 / timeline.fps.as_f64().max(1.0),
    });
    let picture = cached(path).or_else(|| {
        let (project, (id, timeline, frame)) = (project.as_ref()?, shown?);
        timeline.visible_video_clips().next()?;
        let image = render(project, id, frame, compositor)?;
        if let Err(e) = store(path, &image) {
            eprintln!("[project_posters] {}: {e}", path.display());
        }
        Some(image)
    });
    Poster { details, picture }
}

/// The timeline the project opens on and the frame that represents it.
fn shown_timeline(project: &Project) -> Option<(TimelineId, &Timeline, FrameIdx)> {
    let id = project
        .view
        .active_timeline
        .filter(|id| project.timelines.contains_key(*id))
        .or_else(|| project.timelines.keys().next())?;
    let timeline = &project.timelines[id];
    let playhead = project.view.playheads.get(&id).copied().unwrap_or(0);
    let first = timeline
        .visible_video_clips()
        .map(|(_, clip)| clip.timeline_start)
        .min();
    let frame = if timeline.active_video_clips_at(playhead).is_empty() {
        first.unwrap_or(0)
    } else {
        playhead
    };
    Some((id, timeline, frame))
}

fn render(
    project: &Project,
    id: TimelineId,
    frame: FrameIdx,
    compositor: &mut Option<vv_render::Compositor>,
) -> Option<egui::ColorImage> {
    let mut project = project.clone();
    // Not seen at this size, and slow to start for one frame.
    for timeline in project.timelines.values_mut() {
        for clip in timeline.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            clip.effects.motion_blur = None;
        }
    }
    let (width, height) = project.timelines[id].resolution;
    let poster_height = u64::from(POSTER_WIDTH) * u64::from(height) / u64::from(width.max(1));
    let size = (POSTER_WIDTH, (poster_height as u32).clamp(16, 1024));
    let compositor = compositor.get_or_insert_with(vv_render::Compositor::new_headless);
    let rgba = vv_session::export::render_frame_rgba(&project, id, frame, size, compositor)
        .inspect_err(|e| eprintln!("[project_posters] {e:?}"))
        .ok()?;
    let size = [size.0 as usize, size.1 as usize];
    Some(egui::ColorImage::from_rgba_premultiplied(size, &rgba))
}

fn poster_path(project: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    project.hash(&mut hasher);
    vv_media::disk_cache::default_dir("posters").join(format!("{:016x}.png", hasher.finish()))
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|m| m.modified()).ok()
}

fn cached(project: &Path) -> Option<egui::ColorImage> {
    let poster = poster_path(project);
    if modified(&poster)? < modified(project)? {
        return None;
    }
    let file = std::io::BufReader::new(std::fs::File::open(&poster).ok()?);
    let mut reader = png::Decoder::new(file).read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    (info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight).then(|| {
        let size = [info.width as usize, info.height as usize];
        egui::ColorImage::from_rgba_premultiplied(size, &buf[..info.buffer_size()])
    })
}

fn store(project: &Path, image: &egui::ColorImage) -> Result<(), Box<dyn std::error::Error>> {
    let path = poster_path(project);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, image.size[0] as u32, image.size[1] as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(image.as_raw())?;
    Ok(())
}

/// The picture kept for a project no longer listed.
pub(crate) fn forget(project: &Path) {
    let _ = std::fs::remove_file(poster_path(project));
}

pub(crate) fn details_text(details: &Details) -> String {
    let (width, height) = details.format.resolution;
    let total = details.seconds.round() as u64;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    let duration = if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    };
    let fps: Rational = details.format.fps;
    let fps = crate::timeline_format_ui::fps_label(fps);
    format!("{width}×{height} · {fps} fps · {duration}")
}
