//! Advisory checks on validated data. Never instantiate plugins or change events.
use daw_contract::{Clip, Event, Instrument, Project};
use daw_core::{RATE, frame};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Default, Serialize)]
pub struct Diagnosis<'a> {
    issues: Vec<Issue<'a>>,
}
#[derive(Serialize)]
struct Issue<'a> {
    track: &'a str,
    clip: Option<&'a str>,
    tick: u32,
    seconds: f64,
    severity: &'static str,
    #[serde(flatten)]
    kind: Kind<'a>,
}
#[derive(Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
enum Kind<'a> {
    MissingFile {
        path: &'a Path,
    },
    ExternalSoundfontRequired,
    BypassedInstrument,
    ZeroGain,
    ConflictingCc {
        controller: u8,
        values: BTreeSet<u8>,
    },
    DuplicateNote {
        key: u8,
        other_clip: &'a str,
    },
    OverlappingNote {
        key: u8,
        other_clip: &'a str,
        other_tick: u32,
    },
    ShortNote {
        key: u8,
        duration_frames: u64,
    },
}

/// Only direct file references are checked. Nested samples belong to the backend.
pub fn diagnose(p: &Project) -> Diagnosis<'_> {
    let mut report = Diagnosis::default();
    for track in &p.tracks {
        let mut emit = |clip, tick, kind| {
            let severity = match kind {
                Kind::MissingFile { .. } => "error",
                Kind::ExternalSoundfontRequired => "info",
                _ => "warning",
            };
            report.issues.push(Issue {
                track: &track.id,
                clip,
                tick,
                seconds: frame(p, tick) as f64 / f64::from(RATE),
                severity,
                kind,
            });
        };
        if track.gain == 0. {
            emit(None, 0, Kind::ZeroGain);
        }
        let mut notes = vec![];
        let mut controls = BTreeMap::new();
        let mut midi = false;
        for clip in &track.clips {
            match clip {
                Clip::Audio {
                    id, start, path, ..
                } if !path.is_file() => emit(Some(id.as_str()), *start, Kind::MissingFile { path }),
                Clip::Midi { id, start, events } => {
                    midi |= !events.is_empty();
                    for &event in events {
                        match event {
                            Event::Note {
                                tick,
                                key,
                                velocity,
                                duration,
                            } => notes.push((start + tick, key, duration, velocity, id.as_str())),
                            Event::Cc {
                                tick,
                                controller,
                                value,
                            } => {
                                let (_, values) = controls
                                    .entry((start + tick, controller))
                                    .or_insert_with(|| (id.as_str(), BTreeSet::new()));
                                values.insert(value);
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        let instrument = track
            .rack
            .as_ref()
            .and_then(|rack| rack.instrument.as_ref());
        match instrument {
            None if midi => emit(None, 0, Kind::ExternalSoundfontRequired),
            Some(i) if i.bypass() && midi => emit(None, 0, Kind::BypassedInstrument),
            Some(i) if !i.bypass() => {
                let path = match i {
                    Instrument::Sf2(v) => Some(&v.sf2),
                    Instrument::Sfz(v) => Some(&v.sfz),
                    Instrument::Exs(v) => Some(&v.exs),
                    Instrument::Plugin(_) => None,
                };
                if let Some(path) = path
                    && !path.is_file()
                {
                    emit(None, 0, Kind::MissingFile { path });
                }
            }
            _ => {}
        }
        for ((tick, controller), (clip, values)) in controls {
            if values.len() > 1 {
                emit(Some(clip), tick, Kind::ConflictingCc { controller, values });
            }
        }
        notes.sort_by_key(|&(tick, key, duration, velocity, _)| (tick, key, duration, velocity));
        let mut active = [None; 128];
        let mut previous = None;
        for (tick, key, duration, velocity, clip) in notes {
            let duration_frames = frame(p, tick + duration) - frame(p, tick);
            if duration_frames < u64::from(RATE) / 100 {
                emit(
                    Some(clip),
                    tick,
                    Kind::ShortNote {
                        key,
                        duration_frames,
                    },
                );
            }
            let signature = (tick, key, duration, velocity);
            if let Some((prior, other_clip)) = previous
                && prior == signature
            {
                emit(Some(clip), tick, Kind::DuplicateNote { key, other_clip });
                continue;
            }
            previous = Some((signature, clip));
            let slot = &mut active[usize::from(key)];
            if let Some((end, other_tick, other_clip)) = *slot
                && end > tick
            {
                emit(
                    Some(clip),
                    tick,
                    Kind::OverlappingNote {
                        key,
                        other_clip,
                        other_tick,
                    },
                );
                if end >= tick + duration {
                    continue;
                }
            }
            *slot = Some((tick + duration, tick, clip));
        }
    }
    report
}
