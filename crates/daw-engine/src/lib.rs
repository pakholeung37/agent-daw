//! Block-based offline rendering. Each MIDI track has independent instrument state.
use anyhow::{Context, Result, ensure};
use daw_contract::{Clip, Instrument as Slot, Project, Track};
use daw_core::{Message, RATE, frame, messages, validate};
use daw_host::{Bank, Instrument};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use std::{
    collections::VecDeque,
    fs::File,
    io::{BufReader, Read, Write},
    path::Path,
};

const BLOCK: usize = 1024;

struct Audio {
    start: u64,
    end: u64,
    reader: WavReader<BufReader<File>>,
}
impl Audio {
    fn open(path: &Path, start: u64, offset: u32, frames: u32) -> Result<Self> {
        let mut reader = WavReader::open(path)?;
        let spec = reader.spec();
        ensure!(
            spec.sample_rate == RATE
                && matches!(spec.channels, 1 | 2)
                && matches!(
                    (spec.sample_format, spec.bits_per_sample),
                    (SampleFormat::Int, 16 | 24 | 32) | (SampleFormat::Float, 32)
                ),
            "expected 48 kHz mono/stereo WAV with 16/24/32-bit PCM or float32"
        );
        ensure!(
            offset + frames <= reader.duration(),
            "clip extends beyond WAV"
        );
        reader.seek(offset)?;
        Ok(Self {
            start,
            end: start + u64::from(frames),
            reader,
        })
    }
    fn mix(&mut self, at: u64, left: &mut [f32], right: &mut [f32]) -> Result<()> {
        let spec = self.reader.spec();
        for f in at.max(self.start)..self.end.min(at + left.len() as u64) {
            let i = (f - at) as usize;
            let mut sample = || -> Result<f32> {
                Ok(match spec.sample_format {
                    SampleFormat::Float => {
                        self.reader.samples::<f32>().next().context("short WAV")??
                    }
                    SampleFormat::Int => {
                        self.reader.samples::<i32>().next().context("short WAV")?? as f32
                            / (1u32 << (spec.bits_per_sample - 1)) as f32
                    }
                })
            };
            let l = sample()?;
            left[i] += l;
            right[i] += if spec.channels == 1 { l } else { sample()? };
        }
        Ok(())
    }
}

struct Lane<'a> {
    track: &'a Track,
    events: VecDeque<(u64, Message)>,
    synth: Option<Instrument>,
    audio: Vec<Audio>,
    processed: Option<daw_host::Processed>,
}

impl Lane<'_> {
    fn process(&mut self, frames: u64, tempos: &[[u64; 2]]) -> Result<()> {
        let Some(rack) = self.track.rack.as_ref() else {
            return Ok(());
        };
        let instrument = rack.native_instrument().is_some();
        if !instrument && rack.effects.iter().all(|p| p.bypass) {
            return Ok(());
        }
        let events = if instrument {
            self.events
                .drain(..)
                .map(|(time, Message(_, status, a, b))| {
                    [
                        time,
                        (status | self.track.channel).into(),
                        a.into(),
                        b.into(),
                    ]
                })
                .collect()
        } else {
            vec![]
        };
        let job = daw_host::Job::create()?;
        let mut dry = job.input()?;
        for at in (0..frames).step_by(BLOCK) {
            let mut block = [[0.; 2]; BLOCK];
            let out = &mut block[..BLOCK.min((frames - at) as usize)];
            self.source(at, out)?;
            dry.write_all(bytemuck::cast_slice(out))?;
        }
        drop(dry);
        self.processed = Some(job.process(rack, events, tempos, frames)?);
        Ok(())
    }

    fn source(&mut self, at: u64, mix: &mut [[f32; 2]]) -> Result<()> {
        if let Some(processed) = &mut self.processed {
            processed.file.read_exact(bytemuck::cast_slice_mut(mix))?;
            return Ok(());
        }
        let n = mix.len();
        let (mut l, mut r) = ([0.; BLOCK], [0.; BLOCK]);
        if let Some(synth) = &mut self.synth {
            let mut cursor = 0;
            while let Some(&(time, Message(_, status, a, b))) = self.events.front() {
                if time >= at + n as u64 {
                    break;
                }
                let end = (time - at) as usize;
                if cursor < end {
                    synth.render(&mut l[cursor..end], &mut r[cursor..end]);
                }
                synth.send(self.track.channel, status, a, b);
                self.events.pop_front();
                cursor = end;
            }
            synth.render(&mut l[cursor..n], &mut r[cursor..n]);
        }
        for clip in &mut self.audio {
            clip.mix(at, &mut l[..n], &mut r[..n])?;
        }
        for i in 0..n {
            mix[i] = [l[i], r[i]];
        }
        Ok(())
    }

    fn mix(
        &mut self,
        at: u64,
        mix: &mut [[f32; 2]],
        keep: std::ops::Range<usize>,
        meter: &mut Meter,
    ) -> Result<()> {
        let n = mix.len();
        let mut raw = [[0.; 2]; BLOCK];
        self.source(at, &mut raw[..n])?;
        let t = self.track;
        let gains = [
            (t.gain * (1. - t.pan.max(0.))) as f32,
            (t.gain * (1. + t.pan.min(0.))) as f32,
        ];
        for i in keep {
            for (ch, gain) in gains.iter().enumerate() {
                let v = raw[i][ch] * gain;
                meter.add(v)?;
                mix[i][ch] += v;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Meter {
    pub peak: f32,
    pub clipped_samples: u64,
    sum: f64,
}
impl Meter {
    fn add(&mut self, v: f32) -> Result<()> {
        ensure!(v.is_finite(), "non-finite audio sample");
        self.peak = self.peak.max(v.abs());
        self.sum += f64::from(v).powi(2);
        self.clipped_samples += u64::from(v.abs() > 1.);
        Ok(())
    }
    pub fn rms(&self, frames: u64) -> f64 {
        (self.sum / (2 * frames) as f64).sqrt()
    }
}
pub struct Report {
    pub frames: u64,
    pub start_frame: u64,
    pub tracks: Vec<(String, Meter)>,
    pub peak: f32,
    pub rms: f64,
    pub clipped_samples: u64,
}

pub fn render(p: &Project, path: &Path, sf2: Option<&Path>, solo: Option<&str>) -> Result<Report> {
    let ids = solo.map(|id| [id.to_owned()]);
    render_range(p, path, sf2, ids.as_ref().map(|v| v.as_slice()), 0., None)
}

/// Render a half-open interval in seconds. Replay from zero to preserve instrument and FX state.
pub fn render_range(
    p: &Project,
    path: &Path,
    sf2: Option<&Path>,
    tracks: Option<&[String]>,
    start: f64,
    end: Option<f64>,
) -> Result<Report> {
    validate(p)?;
    let to_frame = |seconds: f64| -> Result<u64> {
        ensure!(
            seconds.is_finite() && seconds >= 0.,
            "render time must be finite and non-negative"
        );
        Ok((seconds * f64::from(RATE)).round() as u64)
    };
    let start = to_frame(start)?;
    let stop = end.map(to_frame).transpose()?;
    ensure!(stop.is_none_or(|end| end > start), "empty render range");
    if let Some(ids) = tracks {
        let mut seen = std::collections::HashSet::new();
        for id in ids {
            ensure!(seen.insert(id), "duplicate track {id}");
            ensure!(
                p.tracks.iter().any(|t| &t.id == id),
                "no matching tracks for {id}"
            );
        }
    }
    let mut banks = std::collections::HashMap::new();
    let mut lanes = vec![];
    let mut frames = 0;
    for t in &p.tracks {
        if tracks.is_some_and(|ids| !ids.contains(&t.id)) {
            continue;
        }
        let events: VecDeque<_> = messages(t)
            .into_iter()
            .map(|m| (frame(p, m.0), m))
            .collect();
        let mut end = 0;
        let source = t.rack.as_ref().and_then(|r| r.instrument.as_ref());
        let synth = if !events.is_empty()
            && matches!(source, None | Some(Slot::Sf2(_)))
            && !source.is_some_and(|s| s.bypass())
        {
            let preset = match source {
                Some(Slot::Sf2(slot)) => Some(slot),
                _ => None,
            };
            let path = preset
                .map(|s| s.sf2.as_path())
                .or(sf2)
                .context("provide a SoundFont (.sf2) for MIDI tracks")?;
            let bank = match banks.entry(path) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                    Bank::load(path).with_context(|| format!("loading {}", path.display()))?,
                ),
            };
            Some(match preset {
                Some(slot) => bank.preset(RATE, slot)?,
                None => bank.instrument(RATE)?,
            })
        } else {
            None
        };
        let mut audio = vec![];
        for clip in &t.clips {
            if let Clip::Audio {
                start,
                path: source,
                frames: len,
                offset_frames,
                ..
            } = clip
            {
                let clip = Audio::open(source, frame(p, *start), *offset_frames, *len)
                    .with_context(|| format!("reading {}", source.display()))?;
                end = end.max(clip.end);
                audio.push(clip);
            }
        }
        frames = frames.max(daw_core::render_end(t, events.back().map(|e| e.0), end));
        lanes.push(Lane {
            processed: None,
            track: t,
            events,
            synth,
            audio,
        });
    }
    ensure!(!lanes.is_empty(), "no matching tracks");
    let end = stop.unwrap_or(frames).min(frames);
    ensure!(
        start < end,
        "empty render range or start past selected tracks"
    );
    // Keep the same block boundaries as full renders, even at the right cut.
    let process_end = frames.min(end.next_multiple_of(BLOCK as u64));
    let frames = end - start;
    ensure!(
        process_end <= (u64::from(u32::MAX) - 100) / 4,
        "empty render or WAV too large"
    );
    let tempos: Vec<_> = p
        .tempos
        .iter()
        .map(|t| [frame(p, t.tick), u64::from(t.us_per_quarter)])
        .collect();
    for lane in &mut lanes {
        lane.process(process_end, &tempos)
            .with_context(|| format!("processing track {}", lane.track.id))?;
    }
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    let spec = WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::new(std::io::BufWriter::new(temp.as_file_mut()), spec)?;
    let mut total = Meter::default();
    let mut meters: Vec<_> = lanes
        .iter()
        .map(|l| (l.track.id.clone(), Meter::default()))
        .collect();
    for at in (0..process_end).step_by(BLOCK) {
        let mut buf = [[0.; 2]; BLOCK];
        let n = BLOCK.min((process_end - at) as usize);
        let out = &mut buf[..n];
        let keep = (start.saturating_sub(at) as usize).min(n)..((end - at) as usize).min(n);
        for (lane, (_, meter)) in lanes.iter_mut().zip(&mut meters) {
            lane.mix(at, out, keep.clone(), meter)?;
        }
        for &v in out[keep].as_flattened() {
            total.add(v)?;
            writer.write_sample((v.clamp(-1., 1.) * 32767.).round() as i16)?;
        }
    }
    writer.finalize()?;
    temp.persist(path)?;
    Ok(Report {
        frames,
        start_frame: start,
        tracks: meters,
        peak: total.peak,
        rms: total.rms(frames),
        clipped_samples: total.clipped_samples,
    })
}
