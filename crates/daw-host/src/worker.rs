//! Process isolation for native plugins. Temporary PCM uses native-endian float stereo.
use anyhow::{Context, Result, bail, ensure};
use daw_contract::{Plugin, Rack};
use serde_json::{Value, json};
use std::{
    env,
    fs::{self, File},
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;
use wait_timeout::ChildExt;

fn executable() -> Result<PathBuf> {
    let path = if let Some(override_path) = env::var_os("DAW_PLUGIN_WORKER") {
        PathBuf::from(override_path)
    } else {
        env::current_exe()?
            .parent()
            .context("missing runtime directory")?
            .join(format!("daw-plugin-worker{}", env::consts::EXE_SUFFIX))
    };
    path.canonicalize()
        .context("plugin worker missing, run uv run --locked python tools/dev.py plugins")
}

pub struct Job(TempDir);

impl Job {
    pub fn create() -> Result<Self> {
        Ok(Self(tempfile::tempdir()?))
    }
    pub fn input(&self) -> Result<File> {
        Ok(File::create(self.0.path().join("dry.f32"))?)
    }
    fn run(&self, req: Value, seconds: u64) -> Result<Value> {
        let dir = self.0.path();
        fs::write(dir.join("request.json"), serde_json::to_vec(&req)?)?;
        // sfizz may accept the map but fail on the first streamed sample.
        // Keep diagnostics in this job so a worker cannot fill a pipe and stall.
        let sfz = req["op"] == "describe_sfz" || req["instrument"]["sfz"].is_string();
        let log = dir.join("sfizz.log");
        let errors = if sfz {
            Stdio::from(File::create(&log)?)
        } else {
            Stdio::null()
        };
        let mut child = Command::new(executable()?)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors)
            .spawn()
            .context("launching JUCE worker")?;
        match child.wait_timeout(Duration::from_secs(seconds)) {
            Ok(Some(status)) => ensure!(status.success(), "plugin worker exited with {status}"),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                other?;
                bail!("plugin worker timed out after {seconds}s");
            }
        }
        let mut value: Value = serde_json::from_reader(File::open(dir.join("response.json"))?)?;
        if let Some(error) = value["error"].as_str() {
            bail!("{error}");
        }
        ensure!(value.get("result").is_some(), "incomplete worker reply");
        if sfz {
            for line in BufReader::new(File::open(log)?).split(b'\n') {
                let bytes = line?;
                let line = String::from_utf8_lossy(&bytes);
                if line.contains("[sfizz] reading the file errored")
                    || line.contains("File not found, could not resolve")
                {
                    bail!(
                        "SFZ sample unavailable or undecodable: {line}. Check the sample paths and encoding (use WAV or FLAC for Opus sources)."
                    );
                }
            }
        }
        Ok(value["result"].take())
    }
    pub fn process(
        self,
        rack: &Rack,
        events: Vec<[u64; 4]>,
        tempos: &[[u64; 2]],
        frames: u64,
    ) -> Result<Processed> {
        let req = json!({"op":"render","instrument":rack.native_instrument(),
            "effects":rack.effects.iter().filter(|p| !p.bypass).collect::<Vec<_>>(),
            "frames":frames,"events":events,"tempos":tempos});
        self.run(req, 60 + frames / 24000)?;
        let file = File::open(self.0.path().join("wet.f32"))?;
        ensure!(
            file.metadata()?.len() == frames * 8,
            "incorrect plugin output length"
        );
        Ok(Processed { file, _dir: self.0 })
    }
}

pub struct Processed {
    pub file: File,
    _dir: TempDir,
}

pub fn scan() -> Result<Value> {
    scan_formats(true)
}

pub(super) fn scan_formats(vst3: bool) -> Result<Value> {
    let mut catalog = Job::create()?.run(json!({"op":"list"}), 15)?;
    let mut rows = catalog["plugins"].take();
    let plugins = rows.as_array_mut().context("invalid catalog")?;
    let mut failures = vec![];
    if !vst3 {
        return Ok(json!({"plugins":rows,"failures":failures}));
    }
    for path in catalog["bundles"]
        .as_array()
        .context("missing VST3 bundle list")?
    {
        match Job::create()?.run(json!({"op":"probe","path":path}), 20) {
            Ok(Value::Array(entries)) => plugins.extend(entries),
            Ok(_) => bail!("invalid probe response"),
            Err(error) => failures.push(json!({"path":path,"error":error.to_string()})),
        }
    }
    Ok(json!({"plugins":rows,"failures":failures}))
}

pub fn describe(plugin: &Plugin, capture: bool) -> Result<Value> {
    Job::create()?.run(
        json!({"op":"describe","plugin":plugin,"capture":capture}),
        20,
    )
}

pub fn describe_exs(path: &std::path::Path) -> Result<Value> {
    Job::create()?.run(json!({"op":"describe_exs","path":path}), 60)
}

pub fn describe_sfz(path: &std::path::Path) -> Result<Value> {
    Job::create()?.run(json!({"op":"describe_sfz","path":path}), 60)
}
