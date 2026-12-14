//! Native JSON is lossless. MIDI exports musical events only.
use anyhow::{Context, Result, ensure};
use daw_contract::Project;
use daw_core::{Message, messages, validate};
use midly::{
    Format, Header, MetaMessage as Meta, MidiMessage as Midi, PitchBend, Smf, Timing, TrackEvent,
    TrackEventKind as Kind,
};
use std::{fs::File, io::Write, path::Path};
use tempfile::NamedTempFile;

pub fn open(path: &Path) -> Result<Project> {
    let project = serde_json::from_reader(File::open(path)?)?;
    validate(&project)?;
    Ok(project)
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub fn save(p: &Project, path: &Path) -> Result<()> {
    validate(p)?;
    write(path, &serde_json::to_vec_pretty(p)?)
}

fn event(delta: u32, kind: Kind<'_>) -> Result<TrackEvent<'_>> {
    ensure!(
        delta <= 0x0fff_ffff,
        "delta exceeds MIDI variable-length limit"
    );
    Ok(TrackEvent {
        delta: delta.into(),
        kind,
    })
}

pub fn export_midi(p: &Project, path: &Path) -> Result<()> {
    validate(p)?;
    let mut smf = Smf::new(Header::new(
        Format::Parallel,
        Timing::Metrical(p.ppq.into()),
    ));
    let end = event(0, Kind::Meta(Meta::EndOfTrack))?;
    let mut conductor = vec![event(0, Kind::Meta(Meta::TrackName(p.name.as_bytes())))?];
    let mut last = 0;
    for tempo in &p.tempos {
        conductor.push(event(
            tempo.tick - last,
            Kind::Meta(Meta::Tempo(tempo.us_per_quarter.into())),
        )?);
        last = tempo.tick;
    }
    conductor.push(end);
    smf.tracks.push(conductor);
    for t in &p.tracks {
        let mut track = vec![event(0, Kind::Meta(Meta::TrackName(t.name.as_bytes())))?];
        last = 0;
        for Message(tick, status, a, b) in messages(t) {
            let message = match status {
                0x80 => Midi::NoteOff {
                    key: a.into(),
                    vel: b.into(),
                },
                0x90 => Midi::NoteOn {
                    key: a.into(),
                    vel: b.into(),
                },
                0xb0 => Midi::Controller {
                    controller: a.into(),
                    value: b.into(),
                },
                0xc0 => Midi::ProgramChange { program: a.into() },
                0xe0 => Midi::PitchBend {
                    bend: PitchBend((u16::from(a) + (u16::from(b) << 7)).into()),
                },
                _ => unreachable!(),
            };
            track.push(event(
                tick - last,
                Kind::Midi {
                    channel: t.channel.into(),
                    message,
                },
            )?);
            last = tick;
        }
        track.push(end);
        smf.tracks.push(track);
    }
    ensure!(smf.tracks.len() <= 65535, "too many tracks for MIDI");
    let mut bytes = vec![];
    smf.write_std(&mut bytes)?;
    write(path, &bytes)
}

/// Read the supported performance data from a type 0/1 MIDI file.
/// Split multi-channel tracks. Overlapping notes with the same key pair FIFO.
pub fn import_midi(path: &Path) -> Result<Project> {
    use daw_contract::{Clip, Event, Tempo, Track};
    use std::collections::{BTreeMap, VecDeque};
    let bytes = std::fs::read(path)?;
    let smf = Smf::parse(&bytes)?;
    let Timing::Metrical(ppq) = smf.header.timing else {
        anyhow::bail!("SMPTE timing unavailable")
    };
    ensure!(
        smf.header.format != Format::Sequential,
        "type 2 files have separate timelines"
    );
    let mut project = Project {
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        ppq: ppq.as_int(),
        ..Project::default()
    };
    let mut tempos = BTreeMap::from([(0, 500_000)]);
    for (i, source) in smf.tracks.iter().enumerate() {
        let mut tick = 0u32;
        let mut name = format!("Track {}", i + 1);
        let mut by_channel: BTreeMap<u8, Vec<Event>> = BTreeMap::new();
        let mut active: BTreeMap<(u8, u8), VecDeque<(u32, u8)>> = BTreeMap::new();
        for event in source {
            tick = tick
                .checked_add(event.delta.as_int())
                .context("MIDI tick overflow")?;
            match event.kind {
                Kind::Meta(Meta::TrackName(text)) => {
                    name = String::from_utf8_lossy(text).into_owned()
                }
                Kind::Meta(Meta::Tempo(value)) => {
                    tempos.insert(tick, value.as_int());
                }
                Kind::Meta(_) => {}
                Kind::Midi { channel, message } => {
                    let channel = channel.as_int();
                    let items = by_channel.entry(channel).or_default();
                    match message {
                        Midi::NoteOn { key, vel } if vel.as_int() > 0 => {
                            active
                                .entry((channel, key.as_int()))
                                .or_default()
                                .push_back((tick, vel.as_int()));
                        }
                        Midi::NoteOn { key, .. } | Midi::NoteOff { key, .. } => {
                            let key = key.as_int();
                            let (start, velocity) = active
                                .entry((channel, key))
                                .or_default()
                                .pop_front()
                                .context("unpaired note off")?;
                            items.push(Event::Note {
                                tick: start,
                                key,
                                velocity,
                                duration: tick - start,
                            });
                        }
                        Midi::Controller { controller, value } => items.push(Event::Cc {
                            tick,
                            controller: controller.as_int(),
                            value: value.as_int(),
                        }),
                        Midi::ProgramChange { program } => items.push(Event::Program {
                            tick,
                            program: program.as_int(),
                        }),
                        Midi::PitchBend { bend } => items.push(Event::Bend {
                            tick,
                            value: bend.as_int(),
                        }),
                        _ => anyhow::bail!("unsupported MIDI message {message:?}"),
                    }
                }
                _ => anyhow::bail!("SysEx or escape data unsupported"),
            }
        }
        ensure!(
            active.values().all(VecDeque::is_empty),
            "unfinished notes on {name}"
        );
        if i == 0 && by_channel.is_empty() {
            project.name = name.clone();
        }
        for (channel, mut events) in by_channel {
            events.sort_by_key(|e| match e {
                Event::Note { tick, .. }
                | Event::Cc { tick, .. }
                | Event::Program { tick, .. }
                | Event::Bend { tick, .. } => *tick,
            });
            project.tracks.push(Track {
                id: format!("track-{i}-{channel}"),
                name: name.clone(),
                channel,
                gain: 1.,
                pan: 0.,
                rack: None,
                clips: vec![Clip::Midi {
                    id: "midi".into(),
                    start: 0,
                    events,
                }],
                metadata: Default::default(),
            });
        }
    }
    project.tempos = tempos
        .into_iter()
        .map(|(tick, us_per_quarter)| Tempo {
            tick,
            us_per_quarter,
        })
        .collect();
    validate(&project)?;
    Ok(project)
}
