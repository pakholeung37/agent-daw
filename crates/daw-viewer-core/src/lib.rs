//! Read-only timeline projection in seconds. The GUI never owns a session.
use daw_contract::{Clip, Event, Project};
use daw_core::{RATE, frame};
use daw_observe::inspect;

pub struct Timeline {
    pub name: String,
    pub seconds: f32,
    pub lanes: Vec<Lane>,
}
pub struct Lane {
    pub name: String,
    pub channel: u8,
    pub devices: String,
    pub notes: usize,
    pub clips: usize,
    pub items: Vec<Item>,
}
pub struct Item {
    pub start: f32,
    pub duration: f32,
    pub pitch: Option<f32>,
    pub velocity: f32,
}
fn seconds(frames: u64) -> f32 {
    frames as f32 / RATE as f32
}

impl Timeline {
    pub fn new(p: &Project) -> Self {
        let summary = inspect(p);
        let mut lanes = vec![];
        for (track, row) in p.tracks.iter().zip(summary.tracks) {
            let mut items = vec![];
            for clip in &track.clips {
                match clip {
                    Clip::Audio { start, frames, .. } => items.push(Item {
                        start: seconds(frame(p, *start)),
                        duration: seconds(u64::from(*frames)),
                        pitch: None,
                        velocity: 1.,
                    }),
                    Clip::Midi { start, events, .. } => {
                        for event in events {
                            if let Event::Note {
                                tick,
                                key,
                                velocity,
                                duration,
                            } = *event
                            {
                                let first = frame(p, start + tick);
                                let (lo, hi) = row.key_range.unwrap_or((0, 127));
                                let height = f32::from(hi - lo).max(8.);
                                let pitch = 0.5
                                    + (f32::from(key) - (f32::from(lo) + f32::from(hi)) * 0.5)
                                        / height;
                                items.push(Item {
                                    start: seconds(first),
                                    duration: seconds(frame(p, start + tick + duration) - first),
                                    pitch: Some(pitch),
                                    velocity: f32::from(velocity) / 127.,
                                });
                            }
                        }
                    }
                }
            }
            lanes.push(Lane {
                name: track.name.clone(),
                channel: track.channel,
                devices: {
                    let mut info = String::new();
                    if let Some(id) = &row.instrument {
                        info.push_str(if id.starts_with("sfz:") {
                            "    SFZ"
                        } else if id.starts_with("exs:") {
                            "    EXS"
                        } else if id.starts_with("sf2:") {
                            "    SF2"
                        } else if id.starts_with("AudioUnit:") {
                            "    AU"
                        } else {
                            "    VST3"
                        });
                    }
                    if !row.effects.is_empty() {
                        info.push_str(&format!("    {} FX", row.effects.len()));
                    }
                    info
                },
                notes: row.notes,
                clips: row.audio_clips,
                items,
            });
        }
        Self {
            name: p.name.clone(),
            seconds: seconds(summary.render_frames),
            lanes,
        }
    }
}

/// Position on a shared score ruler. A shorter attached mix ends before the score does.
pub fn seek_seconds(x: f32, width: f32, span: f32) -> f32 {
    if width <= 0. {
        return 0.;
    }
    (x / width).clamp(0., 1.) * span
}

/// Choose whole-second labels with enough room at the current viewport width.
pub fn ruler_step(seconds: f32, width: f32) -> u32 {
    let minimum = seconds / (width / 76.).floor().max(1.);
    [1, 2, 5, 10, 15, 20, 30, 60, 120, 300, 600, 900, 1800, 3600]
        .into_iter()
        .find(|&step| step as f32 >= minimum)
        .unwrap_or_else(|| (minimum / 3600.).ceil() as u32 * 3600)
}

pub fn clock(seconds: f32) -> String {
    let cs = (seconds * 100.).round() as u64;
    format!("{:02}:{:02}.{:02}", cs / 6000, cs / 100 % 60, cs % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruler_position_clamps_and_scales_with_window() {
        assert_eq!(seek_seconds(-4., 700., 205.), 0.);
        assert_eq!(seek_seconds(350., 700., 205.), 102.5);
        assert_eq!(seek_seconds(500., 1000., 205.), 102.5);
        assert_eq!(seek_seconds(702., 700., 205.), 205.);
        assert_eq!(seek_seconds(300., 0., 205.), 0.);
    }

    #[test]
    fn ruler_uses_readable_intervals() {
        assert_eq!(ruler_step(205.2, 875.), 20);
        assert_eq!(ruler_step(205.2, 600.), 30);
        assert_eq!(ruler_step(9.7, 875.), 1);
    }

    #[test]
    fn clock_rounds_across_minutes() {
        assert_eq!(clock(59.999), "01:00.00");
        assert_eq!(clock(205.23), "03:25.23");
    }
}
