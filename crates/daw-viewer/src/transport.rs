//! Review transport. Seeking never changes the project or writes a preview.
use anyhow::{Context as _, Result, ensure};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::{fs::File, io::BufReader, path::PathBuf, time::Duration};

pub type Wav = Decoder<BufReader<File>>;

pub struct Transport {
    path: Option<PathBuf>,
    pub duration: f32,
    // Start of the current decoder, or the stationary playhead when paused.
    offset: f32,
    player: Option<Player>,
    device: Option<MixerDeviceSink>,
    resume_after_drag: Option<bool>,
}

impl Transport {
    pub fn new(seconds: f32, path: Option<PathBuf>) -> Self {
        Self {
            path,
            duration: seconds,
            offset: 0.,
            player: None,
            device: None,
            resume_after_drag: None,
        }
    }

    pub fn attached(&self) -> bool {
        self.path.is_some()
    }

    pub fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| !p.empty())
    }

    pub fn time(&self) -> f32 {
        match self.player.as_ref() {
            Some(p) if p.empty() => self.duration,
            Some(p) => (self.offset + p.get_pos().as_secs_f32()).min(self.duration),
            None => self.offset,
        }
    }

    fn decoder(&self) -> Result<Wav> {
        let file = File::open(self.path.as_ref().context("No preview attached")?)?;
        Ok(Decoder::try_from(file)?)
    }

    pub fn load(&mut self) -> Result<Wav> {
        let source = self.decoder()?;
        let duration = source.total_duration().context("Unknown WAV length")?;
        ensure!(!duration.is_zero(), "Empty preview");
        self.duration = duration.as_secs_f32();
        Ok(source)
    }

    fn play(&mut self) -> Result<()> {
        let mut source = self.load()?;
        // Seek before connecting to the mixer. No leading audio from time zero
        // and no blocking seek command sent to a paused/finished audio thread.
        if self.offset >= self.duration {
            self.offset = 0.;
        }
        if self.offset > 0. {
            source.try_seek(Duration::from_secs_f32(self.offset))?;
        }
        if self.device.is_none() {
            self.device = Some(DeviceSinkBuilder::open_default_sink()?);
        }
        let player = Player::connect_new(self.device.as_ref().unwrap().mixer());
        player.append(source);
        self.player = Some(player);
        Ok(())
    }

    fn pause(&mut self) {
        self.offset = self.time();
        self.player = None;
    }

    pub fn toggle(&mut self) -> Result<()> {
        let was_playing = self.playing();
        self.pause();
        if !was_playing {
            self.play()?;
        }
        Ok(())
    }

    pub fn reset(&mut self) {
        self.player = None;
        self.offset = 0.;
        self.resume_after_drag = None;
    }

    pub fn dragging(&self) -> bool {
        self.resume_after_drag.is_some()
    }

    pub fn begin_drag(&mut self, seconds: f32) {
        self.resume_after_drag = Some(self.playing());
        self.player = None;
        self.drag_to(seconds);
    }

    pub fn drag_to(&mut self, seconds: f32) {
        self.offset = seconds.clamp(0., self.duration);
    }

    pub fn release(&mut self) -> Result<()> {
        if self.resume_after_drag.take() == Some(true) && self.offset < self.duration {
            self.play()?;
        }
        Ok(())
    }

    pub fn jump(&mut self, delta: f32) -> Result<()> {
        self.begin_drag(self.time() + delta);
        self.release()
    }
}

/// Bounded overview for drawing at any window width, independent of file length.
pub fn waveform(source: Wav) -> Vec<f32> {
    const BINS: usize = 4096;
    let rate = f64::from(source.sample_rate().get()) * f64::from(source.channels().get());
    let samples = (source.total_duration().unwrap_or_default().as_secs_f64() * rate).round() as u64;
    let mut bins = vec![0_f32; samples.clamp(1, BINS as u64) as usize];
    for (i, value) in source.enumerate() {
        let bin = (i as u64 * bins.len() as u64 / samples.max(1)) as usize;
        if let Some(peak) = bins.get_mut(bin) {
            *peak = peak.max(value.abs().min(1.));
        }
    }
    bins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_drag_and_jump_do_not_open_an_audio_device() {
        let mut t = Transport::new(24., None);
        t.begin_drag(8.);
        t.drag_to(16.);
        t.release().unwrap();
        assert_eq!(t.time(), 16.);
        assert!(!t.playing());
        t.jump(10.).unwrap();
        assert_eq!(t.time(), 24.);
        t.jump(-30.).unwrap();
        assert_eq!(t.time(), 0.);
        t.begin_drag(19.);
        t.reset();
        assert!(!t.dragging());
        assert_eq!(t.time(), 0.);
    }
}
