//! Technical invariants, MIDI scheduling and tick-to-frame conversion.
use anyhow::{Result, ensure};
use daw_contract::{Clip, Event, Project, Track};
use std::collections::HashSet;

pub const RATE: u32 = 48_000;

/// End of the bounce including the instrument release and extra processing tail.
pub fn render_end(track: &Track, last_midi: Option<u64>, last_audio: u64) -> u64 {
    let end = last_audio.max(last_midi.map_or(0, |frame| frame + u64::from(RATE)));
    if end == 0 {
        return 0;
    }
    end + track.rack.as_ref().map_or(0, |rack| {
        (rack.tail_seconds * f64::from(RATE)).round() as u64
    })
}

pub fn validate_sfz(path: &std::path::Path) -> Result<()> {
    validate_map(path, "sfz")
}

pub fn validate_map(path: &std::path::Path, extension: &str) -> Result<()> {
    ensure!(
        path.is_absolute()
            && path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case(extension))
            && !path.as_os_str().as_encoded_bytes().contains(&0),
        "expected an absolute .{extension} file path"
    );
    Ok(())
}

pub fn validate_plugin(plugin: &daw_contract::Plugin) -> Result<()> {
    use base64::Engine;
    ensure!(
        !plugin.id.is_empty() && !plugin.id.contains('\0'),
        "invalid plugin id"
    );
    for (key, value) in &plugin.parameters {
        ensure!(
            !key.is_empty() && (0.0..=1.0).contains(value),
            "invalid normalized parameter {key} for {}",
            plugin.id
        );
    }
    if let Some(state) = &plugin.state {
        ensure!(
            !state.is_empty()
                && base64::engine::general_purpose::STANDARD
                    .decode(state)
                    .is_ok(),
            "invalid plugin state"
        );
    }
    Ok(())
}

pub fn validate(p: &Project) -> Result<()> {
    ensure!(p.format == 1, "unsupported project format {}", p.format);
    ensure!((1..=32767).contains(&p.ppq), "PPQ must be 1..32767");
    ensure!(
        p.tempos.first().is_some_and(|t| t.tick == 0)
            && p.tempos.windows(2).all(|w| w[0].tick < w[1].tick)
            && p.tempos
                .iter()
                .all(|t| (1..=0xffffff).contains(&t.us_per_quarter)),
        "expected ordered MIDI tempos starting at tick 0"
    );
    let mut tracks = HashSet::new();
    for t in &p.tracks {
        ensure!(
            !t.id.is_empty() && tracks.insert(&t.id),
            "missing or duplicate track id {:?}",
            t.id
        );
        ensure!(
            t.channel < 16 && t.gain.is_finite() && t.gain >= 0. && (-1.0..=1.0).contains(&t.pan),
            "invalid channel, gain or pan on {}",
            t.id
        );
        if let Some(rack) = &t.rack {
            ensure!(
                (0.0..=3600.0).contains(&rack.tail_seconds),
                "invalid tail on {}",
                t.id
            );
            match &rack.instrument {
                Some(daw_contract::Instrument::Sfz(slot)) => validate_sfz(&slot.sfz)?,
                Some(daw_contract::Instrument::Exs(slot)) => validate_map(&slot.exs, "exs")?,
                Some(daw_contract::Instrument::Sf2(slot)) => {
                    validate_map(&slot.sf2, "sf2")?;
                    ensure!(slot.program < 128, "invalid SF2 program");
                }
                Some(daw_contract::Instrument::Plugin(plugin)) => validate_plugin(plugin)?,
                None => {}
            }
            for plugin in &rack.effects {
                validate_plugin(plugin)?;
            }
        }
        let mut clips = HashSet::new();
        for clip in &t.clips {
            let id = match clip {
                Clip::Audio {
                    id,
                    path,
                    frames,
                    offset_frames,
                    ..
                } => {
                    ensure!(
                        path.is_absolute()
                            && *frames > 0
                            && offset_frames.checked_add(*frames).is_some(),
                        "invalid WAV reference on {id}"
                    );
                    id
                }
                Clip::Midi { id, start, events } => {
                    for &event in events {
                        let (tick, len, valid) = match event {
                            Event::Note {
                                tick,
                                key,
                                velocity,
                                duration,
                            } => (
                                tick,
                                duration,
                                key < 128 && (1..128).contains(&velocity) && duration > 0,
                            ),
                            Event::Cc {
                                tick,
                                controller,
                                value,
                            } => (tick, 0, controller < 128 && value < 128),
                            Event::Program { tick, program } => (tick, 0, program < 128),
                            Event::Bend { tick, value } => {
                                (tick, 0, (-8192..=8191).contains(&value))
                            }
                        };
                        ensure!(
                            valid
                                && start
                                    .checked_add(tick)
                                    .and_then(|n| n.checked_add(len))
                                    .is_some(),
                            "invalid MIDI event in {id}: {event:?}"
                        );
                    }
                    id
                }
            };
            ensure!(
                !id.is_empty() && clips.insert(id),
                "missing or duplicate clip id {id:?} on {}",
                t.id
            );
        }
    }
    Ok(())
}

/// Absolute tick, status without channel, data bytes. Requires a validated project.
#[derive(Debug, Clone, Copy)]
pub struct Message(pub u32, pub u8, pub u8, pub u8);

pub fn messages(track: &Track) -> Vec<Message> {
    let mut out = vec![];
    for clip in &track.clips {
        if let Clip::Midi { start, events, .. } = clip {
            for &event in events {
                match event {
                    Event::Note {
                        tick,
                        key,
                        velocity,
                        duration,
                    } => {
                        out.push(Message(start + tick, 0x90, key, velocity));
                        out.push(Message(start + tick + duration, 0x80, key, 0));
                    }
                    Event::Cc {
                        tick,
                        controller,
                        value,
                    } => out.push(Message(start + tick, 0xb0, controller, value)),
                    Event::Program { tick, program } => {
                        out.push(Message(start + tick, 0xc0, program, 0))
                    }
                    Event::Bend { tick, value } => {
                        let bend = (value + 8192) as u16;
                        out.push(Message(
                            start + tick,
                            0xe0,
                            (bend & 127) as u8,
                            (bend >> 7) as u8,
                        ));
                    }
                }
            }
        }
    }
    // Release before retrigger. Keep controller ordering stable for bank select.
    out.sort_by_key(|m| {
        (
            m.0,
            match m.1 {
                0x80 => 0,
                0x90 => 2,
                _ => 1,
            },
        )
    });
    out
}

/// Integrate before rounding so tempo changes don't accumulate sample drift.
pub fn frame(p: &Project, tick: u32) -> u64 {
    let mut units = 0_u128;
    for (i, t) in p.tempos.iter().enumerate() {
        if t.tick >= tick {
            break;
        }
        let end = p.tempos.get(i + 1).map_or(tick, |next| tick.min(next.tick));
        units += u128::from(end - t.tick) * u128::from(t.us_per_quarter);
    }
    let denom = u128::from(p.ppq) * 1_000_000;
    ((units * u128::from(RATE) + denom / 2) / denom) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use daw_contract::Tempo;
    #[test]
    fn tempo_boundaries() {
        let mut p = Project::default();
        p.tempos.push(Tempo {
            tick: 960,
            us_per_quarter: 250000,
        });
        assert_eq!(frame(&p, 960), 24000);
        assert_eq!(frame(&p, 1440), 30000);
        p.tempos[1].tick = 0;
        assert!(validate(&p).is_err());
    }
    #[test]
    fn release_before_retrigger() {
        let note = |tick| Event::Note {
            tick,
            key: 60,
            duration: 1,
            velocity: 90,
        };
        let track = Track {
            id: "a".into(),
            name: String::new(),
            channel: 0,
            gain: 1.,
            pan: 0.,
            rack: None,
            metadata: Default::default(),
            clips: vec![Clip::Midi {
                id: "b".into(),
                start: 2,
                events: vec![note(1), note(0)],
            }],
        };
        let events = messages(&track);
        assert_eq!(
            events.iter().map(|m| (m.0, m.1)).collect::<Vec<_>>(),
            [(2, 144), (3, 128), (3, 144), (4, 128)]
        );
    }
}
