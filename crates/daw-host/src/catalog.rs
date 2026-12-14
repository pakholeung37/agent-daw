//! Discovery never instantiates EXS/SFZ instruments. A SoundFont has multiple
//! presets, so enumerate its metadata through the same library used for playback.
use super::Bank;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{collections::HashSet, env, path::PathBuf};
use walkdir::WalkDir;

fn default_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = env::home_dir() {
        for relative in [
            "Music/SFZ",
            "Music/SF2",
            "Music/SoundFonts",
            "Music/Audio Music Apps/Sampler Instruments",
            "Library/Audio/Sounds/Banks",
        ] {
            roots.push(home.join(relative));
        }
    }
    if cfg!(target_os = "macos") {
        roots.extend([
            "/Library/Application Support/GarageBand/Instrument Library/Sampler/Sampler Instruments",
            "/Library/Application Support/Logic/Sampler Instruments",
            "/Library/Audio/Sounds/Banks",
        ].map(PathBuf::from));
    }
    roots.retain(|p| p.exists());
    if let Some(paths) = env::var_os("DAW_INSTRUMENT_PATH") {
        roots.extend(env::split_paths(&paths).filter(|p| !p.as_os_str().is_empty()));
    }
    if let Some(path) = env::var_os("DAW_SF2") {
        roots.push(path.into());
    }
    roots
}

pub fn catalog(
    roots: Option<Vec<PathBuf>>,
    formats: Option<Vec<String>>,
    query: &str,
) -> Result<Value> {
    let known = ["EXS", "SFZ", "SF2", "AudioUnit", "VST3"];
    let selected = formats.unwrap_or_else(|| known.map(String::from).to_vec());
    for fmt in &selected {
        ensure!(
            known.iter().any(|name| name.eq_ignore_ascii_case(fmt)),
            "unknown instrument format {fmt}"
        );
    }
    let wants = |name: &str| selected.iter().any(|fmt| fmt.eq_ignore_ascii_case(name));
    let mut rows = vec![];
    let mut failures = vec![];
    let mut seen = HashSet::new();
    if known[..3].iter().any(|fmt| wants(fmt)) {
        for root in roots.unwrap_or_else(default_roots) {
            ensure!(
                root.is_absolute(),
                "expected absolute instrument root: {}",
                root.display()
            );
            for item in WalkDir::new(&root).follow_links(false) {
                let entry = match item {
                    Ok(v) => v,
                    Err(e) => {
                        failures
                            .push(json!({"path":e.path().unwrap_or(&root),"error":e.to_string()}));
                        continue;
                    }
                };
                let file = entry.path();
                let Some(ext) = file.extension().and_then(|s| s.to_str()) else {
                    continue;
                };
                let fmt = ext.to_ascii_uppercase();
                if !matches!(fmt.as_str(), "EXS" | "SFZ" | "SF2") || !wants(&fmt) || !file.is_file()
                {
                    continue;
                }
                let path = match file.canonicalize() {
                    Ok(p) => p,
                    Err(e) => {
                        failures.push(json!({"path":file,"error":e.to_string()}));
                        continue;
                    }
                };
                if !seen.insert(path.clone()) {
                    continue;
                }
                let id = format!("{}:{}", fmt.to_ascii_lowercase(), path.display());
                if fmt == "SF2" {
                    match Bank::load(&path) {
                        Err(e) => failures.push(json!({"path":path, "error":e.to_string()})),
                        Ok(bank) => {
                            for preset in bank.0.get_presets() {
                                let bank = preset.get_bank_number();
                                let program = preset.get_patch_number();
                                if !(0..=255).contains(&bank) || !(0..=127).contains(&program) {
                                    failures.push(json!({"path":path, "error":format!("unsupported SF2 bank {bank}, program {program}")}));
                                    continue;
                                }
                                rows.push(json!({"format":fmt,"path":path,"id":format!("{id}#{bank}:{program}"),
                                "name":preset.get_name(),"bank":bank,"program":program}));
                            }
                        }
                    }
                } else {
                    rows.push(json!({"format":fmt,"path":path,"id":id,
                        "name":path.file_stem().unwrap_or_default().to_string_lossy()}));
                }
            }
        }
    }
    if wants("AudioUnit") || wants("VST3") {
        match super::worker::scan_formats(wants("VST3")) {
            Ok(catalog) => {
                if let Some(entries) = catalog["plugins"].as_array() {
                    rows.extend(
                        entries
                            .iter()
                            .filter(|p| {
                                p["kind"] == "instrument" && p["format"].as_str().is_some_and(wants)
                            })
                            .cloned(),
                    );
                }
                if let Some(errors) = catalog["failures"].as_array() {
                    failures.extend_from_slice(errors);
                }
            }
            Err(e) => failures.push(json!({"source":"plugins","error":e.to_string()})),
        }
    }
    let needle = query.to_lowercase();
    rows.retain(|row| {
        ["name", "id"].iter().any(|k| {
            row[k]
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
                .contains(&needle)
        })
    });
    rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    rows.dedup_by(|a, b| a["id"] == b["id"]);
    Ok(json!({"instruments":rows,"failures":failures}))
}
