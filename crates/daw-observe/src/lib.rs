//! Factual readback shared by the agent and the desktop viewer.
use daw_contract::{Clip, Event, Project};
use daw_core::{RATE, frame};
use serde::Serialize;

#[derive(Serialize)]
pub struct Summary {
    pub tracks: Vec<TrackSummary>,
    pub frames: u64,
    pub render_frames: u64,
    pub sample_rate: u32,
}
#[derive(Serialize)]
pub struct TrackSummary {
    pub id: String,
    pub notes: usize,
    pub audio_clips: usize,
    pub key_range: Option<(u8, u8)>,
    pub end_frame: u64,
    pub render_frames: u64,
    pub instrument: Option<String>,
    pub effects: Vec<String>,
}
pub fn inspect(p: &Project) -> Summary {
    let mut tracks = vec![];
    for track in &p.tracks {
        let mut row = TrackSummary {
            id: track.id.clone(),
            notes: 0,
            audio_clips: 0,
            key_range: None,
            end_frame: 0,
            render_frames: 0,
            instrument: track
                .rack
                .as_ref()
                .and_then(|r| r.instrument.as_ref())
                .filter(|slot| !slot.bypass())
                .map(|slot| slot.identifier()),
            effects: track
                .rack
                .iter()
                .flat_map(|r| &r.effects)
                .filter(|slot| !slot.bypass)
                .map(|slot| slot.id.clone())
                .collect(),
        };
        for clip in &track.clips {
            match clip {
                Clip::Audio { start, frames, .. } => {
                    row.audio_clips += 1;
                    row.end_frame = row.end_frame.max(frame(p, *start) + u64::from(*frames));
                }
                Clip::Midi { events, .. } => {
                    for event in events {
                        if let Event::Note { key, .. } = *event {
                            row.notes += 1;
                            let (lo, hi) = row.key_range.unwrap_or((key, key));
                            row.key_range = Some((lo.min(key), hi.max(key)));
                        }
                    }
                }
            }
        }
        let last = daw_core::messages(track).last().map(|m| frame(p, m.0));
        row.render_frames = daw_core::render_end(track, last, row.end_frame);
        row.end_frame = row.end_frame.max(last.unwrap_or(0));
        tracks.push(row);
    }
    Summary {
        frames: tracks.iter().map(|t| t.end_frame).max().unwrap_or(0),
        render_frames: tracks.iter().map(|t| t.render_frames).max().unwrap_or(0),
        sample_rate: RATE,
        tracks,
    }
}

mod diagnostics;
pub use diagnostics::{Diagnosis, diagnose};
