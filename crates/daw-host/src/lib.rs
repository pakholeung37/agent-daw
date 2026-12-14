//! File-backed instruments, catalog discovery and native plugin jobs.
use anyhow::Result;
use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::{fs::File, io::BufReader, path::Path, sync::Arc};

pub struct Bank(Arc<SoundFont>);
pub struct Instrument {
    synth: Synthesizer,
    preset_channel: Option<u8>,
}

impl Bank {
    pub fn load(path: &Path) -> Result<Self> {
        Ok(Self(Arc::new(SoundFont::new(&mut BufReader::new(
            File::open(path)?,
        ))?)))
    }
    pub fn preset(&self, rate: u32, slot: &daw_contract::Sf2) -> Result<Instrument> {
        anyhow::ensure!(
            self.0
                .get_presets()
                .iter()
                .any(|p| p.get_bank_number() == i32::from(slot.bank)
                    && p.get_patch_number() == i32::from(slot.program)),
            "SF2 preset not found in {} (bank {}, program {})",
            slot.sf2.display(),
            slot.bank,
            slot.program
        );
        let mut synth = self.instrument(rate)?;
        // RustySynth adds 128 to bank select on its percussion channel.
        let channel = if slot.bank >= 128 { 9 } else { 0 };
        synth.preset_channel = Some(channel);
        synth.send(channel, 0xb0, 0, slot.bank % 128);
        synth.send(channel, 0xc0, slot.program, 0);
        Ok(synth)
    }
    pub fn instrument(&self, rate: u32) -> Result<Instrument> {
        let mut settings = SynthesizerSettings::new(rate.try_into()?);
        settings.block_size = 16;
        Ok(Instrument {
            synth: Synthesizer::new(&self.0, &settings)?,
            preset_channel: None,
        })
    }
}

impl Instrument {
    pub fn send(&mut self, channel: u8, status: u8, a: u8, b: u8) {
        self.synth.process_midi_message(
            self.preset_channel.unwrap_or(channel).into(),
            status.into(),
            a.into(),
            b.into(),
        );
    }
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.synth.render(left, right);
    }
}

mod catalog;
pub use catalog::catalog;
mod worker;
pub use worker::{Job, Processed, describe, describe_exs, describe_sfz, scan};
