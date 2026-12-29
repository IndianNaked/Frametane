use super::super::tests::{Shot, footage, needs_library};
use super::*;
use vv_core::{BlurKeep, MediaId, MotionBlur, Rational};

fn job(settings: &MotionBlur, frame: FrameIdx, bounds: (FrameIdx, FrameIdx)) -> BlurJob {
    BlurJob {
        stream: StreamKey {
            media: media_id(),
            settings: settings.clone(),
            rate: Rational::one(),
            fps: Rational::new(60, 1),
        },
        frame,
        bounds,
        last: bounds.1 - 1,
    }
}

fn media_id() -> MediaId {
    vv_core::Project::default()
        .media_pool
        .insert(super::super::tests::item(60))
}

fn source(path: &std::path::Path) -> BlurSource {
    BlurSource {
        path: path.to_owned(),
        hw: Vec::new(),
        hw_priority: vv_media::HwPriority::Normal,
        max_size: None,
    }
}

fn settings() -> MotionBlur {
    MotionBlur {
        keep: BlurKeep::Nothing,
        ..Default::default()
    }
}

fn make(
    pool: &mut BlurPool,
    job: &BlurJob,
    path: &std::path::Path,
    step: FrameIdx,
) -> Arc<FrameYuv420> {
    pool.frame(job, &source(path), 60, 0, step, job.last)
        .unwrap()
}

/// Columns of the middle row neither background nor box.
fn smeared(frame: &FrameYuv420) -> usize {
    let row = &frame.y[(frame.height / 2 * frame.width) as usize..][..frame.width as usize];
    row.iter().filter(|&&v| (60..190).contains(&v)).count()
}

fn difference(a: &FrameYuv420, b: &FrameYuv420) -> f64 {
    let sum: u64 =
        a.y.iter()
            .zip(&b.y)
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
    sum as f64 / a.y.len() as f64
}

#[test]
fn what_moves_is_smeared_and_as_much_at_the_edges_of_the_clip() {
    if needs_library() {
        return;
    }
    let (_dir, path) = footage("blur-smear", &[Shot::BoxMoving; 60]);
    let mut pool = BlurPool::new(Arc::default());
    let bounds = (10, 40);
    let sharp = Feed::open(&source(&path), Arc::default(), Arc::default(), 0).unwrap();
    assert!(smeared(&sharp.get(25).unwrap()) <= 4);
    let inside = smeared(&make(&mut pool, &job(&settings(), 25, bounds), &path, 1));
    assert!(inside >= 10, "{inside}");
    for edge in [10, 39] {
        let there = smeared(&make(&mut pool, &job(&settings(), edge, bounds), &path, 1));
        assert!(there * 3 >= inside, "frame {edge}: {there} of {inside}");
    }
}

#[test]
fn nothing_past_a_trim_or_a_cut_gets_in() {
    if needs_library() {
        return;
    }
    let shots: Vec<Shot> = (0..60)
        .map(|n| if n < 30 { Shot::Dark } else { Shot::Bright })
        .collect();
    let (_dir, path) = footage("blur-cuts", &shots);
    let mean = |frame: &FrameYuv420| {
        frame.y.iter().map(|&v| f64::from(v)).sum::<f64>() / frame.y.len() as f64
    };
    for interpolate in [true, false] {
        let on = MotionBlur {
            interpolate,
            intensity: 3.0,
            ..settings()
        };
        let mut pool = BlurPool::new(Arc::default());
        let (dark, bright) = (
            mean(&make(&mut pool, &job(&on, 10, (0, 60)), &path, 1)),
            mean(&make(&mut pool, &job(&on, 50, (0, 60)), &path, 1)),
        );
        assert!(bright - dark > 50.0);
        for frame in 26..34 {
            // Trimmed there, and in one piece with the cut found.
            let trimmed = if frame < 30 { (0, 30) } else { (30, 60) };
            for bounds in [trimmed, (0, 60)] {
                let got = mean(&make(&mut pool, &job(&on, frame, bounds), &path, 1));
                let want = if frame < 30 { dark } else { bright };
                assert!(
                    (got - want).abs() < 3.0,
                    "{interpolate} {frame} {bounds:?}: {got}"
                );
            }
        }
        let blind = MotionBlur {
            detect_cuts: false,
            interpolate: false,
            ..on
        };
        let mixed = mean(&make(&mut pool, &job(&blind, 30, (0, 60)), &path, 1));
        assert!(mixed < bright - 10.0, "{mixed}");
    }
}

#[test]
fn a_frame_is_the_same_however_it_is_reached() {
    if needs_library() {
        return;
    }
    let (_dir, path) = footage("blur-order", &[Shot::BoxMoving; 60]);
    let on = MotionBlur::default();
    let mut played = BlurPool::new(Arc::default());
    let in_order: Vec<_> = (0..60)
        .map(|n| make(&mut played, &job(&on, n, (0, 60)), &path, 1))
        .collect();
    let mut scrubbed = BlurPool::new(Arc::default());
    for n in [47, 3, 31, 0, 59, 30] {
        let there = make(&mut scrubbed, &job(&on, n, (0, 60)), &path, 0);
        let off = difference(&there, &in_order[n as usize]);
        assert!(off == 0.0, "frame {n}: {off}");
    }
}

#[test]
fn a_cancelled_frame_is_made_when_asked_again() {
    if needs_library() {
        return;
    }
    let (_dir, path) = footage("blur-cancel", &[Shot::BoxMoving; 60]);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut pool = BlurPool::new(cancel.clone());
    let on = settings();
    let near = job(&on, 5, (0, 60));
    pool.frame(&near, &source(&path), 60, 0, 0, 5).unwrap();
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    let far = job(&on, 45, (0, 60));
    let refused = pool.frame(&far, &source(&path), 60, 0, 1, 59);
    // It may still have been made in time.
    let refused = refused.map_or_else(|e| e == BlurError::Cancelled, |f| smeared(&f) >= 10);
    assert!(refused);
    cancel.store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(smeared(&make(&mut pool, &far, &path, 1)) >= 10);
}

#[test]
fn a_media_shorter_than_it_says_holds_its_last_frame() {
    let (_dir, path) = footage("blur-short", &[Shot::BoxMoving; 60]);
    let feed = Feed::open(&source(&path), Arc::default(), Arc::default(), 0).unwrap();
    let last = feed.get(59).unwrap();
    assert_eq!(feed.get(400).unwrap().y, last.y);
    assert_ne!(feed.get(3).unwrap().y, last.y);
    let fresh = Feed::open(&source(&path), Arc::default(), Arc::default(), 0).unwrap();
    assert_eq!(fresh.get(400).unwrap().y, last.y);
}

#[test]
fn an_edge_is_made_from_the_frames_next_to_it() {
    assert_eq!(nearest(3, (0, 600), 20), (0, 20));
    assert_eq!(nearest(598, (0, 600), 20), (580, 600));
    assert_eq!(nearest(5, (0, 12), 20), (0, 12));
}
