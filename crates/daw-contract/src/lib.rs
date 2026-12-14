//! File and operation shapes. Musical interpretation belongs to clients.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub type Metadata = std::collections::BTreeMap<String, serde_json::Value>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub format: u32,
    pub name: String,
    pub ppq: u16,
    pub tempos: Vec<Tempo>,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub metadata: Metadata,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            format: 1,
            name: "Untitled".into(),
            ppq: 960,
            tempos: vec![Tempo {
                tick: 0,
                us_per_quarter: 500_000,
            }],
            tracks: vec![],
            metadata: Metadata::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Tempo {
    pub tick: u32,
    pub us_per_quarter: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    pub id: String,
    #[serde(default)]
    pub parameters: std::collections::BTreeMap<String, f64>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub bypass: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sfz {
    pub sfz: PathBuf,
    #[serde(default)]
    pub bypass: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exs {
    pub exs: PathBuf,
    #[serde(default)]
    pub bypass: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sf2 {
    pub sf2: PathBuf,
    pub bank: u8,
    pub program: u8,
    #[serde(default)]
    pub bypass: bool,
}

/// A slot is either an installed plugin or a file-backed instrument.
/// Existing plugin objects keep their original v1 serialization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Instrument {
    Plugin(Plugin),
    Sfz(Sfz),
    Exs(Exs),
    Sf2(Sf2),
}
impl Instrument {
    pub fn bypass(&self) -> bool {
        match self {
            Self::Plugin(p) => p.bypass,
            Self::Sfz(p) => p.bypass,
            Self::Exs(p) => p.bypass,
            Self::Sf2(p) => p.bypass,
        }
    }
    pub fn identifier(&self) -> String {
        match self {
            Self::Plugin(p) => p.id.clone(),
            Self::Exs(p) => format!("exs:{}", p.exs.display()),
            Self::Sf2(p) => format!("sf2:{}#{}:{}", p.sf2.display(), p.bank, p.program),
            Self::Sfz(p) => format!("sfz:{}", p.sfz.display()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rack {
    pub instrument: Option<Instrument>,
    #[serde(default)]
    pub effects: Vec<Plugin>,
    #[serde(default)]
    pub tail_seconds: f64,
}

impl Rack {
    /// SF2 is already mixed into the dry stream before native inserts run.
    pub fn native_instrument(&self) -> Option<&Instrument> {
        self.instrument
            .as_ref()
            .filter(|p| !p.bypass() && !matches!(p, Instrument::Sf2(_)))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub channel: u8,
    pub gain: f64,
    pub pan: f64,
    pub clips: Vec<Clip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rack: Option<Rack>,
    #[serde(default)]
    pub metadata: Metadata,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Clip {
    Midi {
        id: String,
        start: u32,
        events: Vec<Event>,
    },
    Audio {
        id: String,
        start: u32,
        path: PathBuf,
        offset_frames: u32,
        frames: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Note {
        tick: u32,
        key: u8,
        velocity: u8,
        duration: u32,
    },
    Cc {
        tick: u32,
        controller: u8,
        value: u8,
    },
    Program {
        tick: u32,
        program: u8,
    },
    Bend {
        tick: u32,
        value: i16,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Schema,
    ScanPlugins,
    ScanInstruments {
        roots: Option<Vec<PathBuf>>,
        formats: Option<Vec<String>>,
        #[serde(default)]
        query: String,
    },
    DescribeExs {
        path: PathBuf,
    },
    DescribeSfz {
        path: PathBuf,
    },
    DescribePlugin {
        plugin: Plugin,
        #[serde(default)]
        capture: bool,
    },
    Snapshot,
    ImportMidi {
        path: PathBuf,
    },
    Commit {
        base: u64,
        project: Project,
    },
    Undo {
        base: u64,
    },
    Redo {
        base: u64,
    },
    Open {
        base: u64,
        path: PathBuf,
    },
    Save {
        base: u64,
        path: PathBuf,
    },
    Inspect {
        project: Option<Project>,
    },
    Diagnose {
        project: Option<Project>,
    },
    ExportMidi {
        project: Option<Project>,
        path: PathBuf,
    },
    Render {
        project: Option<Project>,
        path: PathBuf,
        soundfont: Option<PathBuf>,
        track: Option<String>,
        tracks: Option<Vec<String>>,
        start: Option<f64>,
        end: Option<f64>,
    },
}
