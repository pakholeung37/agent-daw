//! One JSON request and response per line, over stdio or a private Unix socket.
use anyhow::{Context, Result, ensure};
use daw_contract::Request;
use daw_sdk::Session;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    sync::Mutex,
};

fn execute(session: &Mutex<Session>, request: Request) -> Result<Value> {
    use Request::*;
    let mut s = session
        .lock()
        .map_err(|_| anyhow::anyhow!("session unavailable"))?;
    let snapshot = s.snapshot();
    let revision = s.revision();
    let result = match request {
        ScanInstruments {
            roots,
            formats,
            query,
        } => {
            drop(s);
            daw_host::catalog(roots, formats, &query)?
        }
        DescribeExs { path } => {
            drop(s);
            daw_core::validate_map(&path, "exs")?;
            daw_host::describe_exs(&path)?
        }
        DescribeSfz { path } => {
            drop(s);
            daw_core::validate_map(&path, "sfz")?;
            daw_host::describe_sfz(&path)?
        }
        ScanPlugins => {
            drop(s);
            daw_host::scan()?
        }
        DescribePlugin { plugin, capture } => {
            drop(s);
            daw_core::validate_plugin(&plugin)?;
            daw_host::describe(&plugin, capture)?
        }
        Schema => json!(schemars::schema_for!(Request)),
        ImportMidi { path } => {
            drop(s);
            json!(daw_project::import_midi(&path)?)
        }
        Snapshot => json!({"revision":revision,"project":*snapshot}),
        Commit { base, project } => {
            s.commit(base, project)?;
            json!({"revision":s.revision()})
        }
        Undo { base } => {
            s.undo(base)?;
            json!({"revision":s.revision()})
        }
        Redo { base } => {
            s.redo(base)?;
            json!({"revision":s.revision()})
        }
        Open { path, base } => {
            s.check(base)?;
            s.commit(base, daw_project::open(&path)?)?;
            json!({"revision":s.revision()})
        }
        Save { path, base } => {
            s.check(base)?;
            daw_project::save(&snapshot, &path)?;
            json!({"revision":revision})
        }
        Inspect { project } => {
            drop(s);
            let p = project.as_ref().unwrap_or(&snapshot);
            daw_core::validate(p)?;
            json!(daw_observe::inspect(p))
        }
        Diagnose { project } => {
            drop(s);
            let p = project.as_ref().unwrap_or(&snapshot);
            daw_core::validate(p)?;
            serde_json::to_value(daw_observe::diagnose(p))?
        }
        ExportMidi { path, project } => {
            drop(s);
            daw_project::export_midi(project.as_ref().unwrap_or(&snapshot), &path)?;
            json!({"path":path})
        }
        Render {
            path,
            soundfont,
            project,
            track,
            tracks,
            start,
            end,
        } => {
            drop(s);
            let p = project.as_ref().unwrap_or(&snapshot);
            ensure!(
                track.is_none() || tracks.is_none(),
                "specify track or tracks, not both"
            );
            let tracks = tracks.or_else(|| track.map(|id| vec![id]));
            let report = daw_engine::render_range(
                p,
                &path,
                soundfont.as_deref(),
                tracks.as_deref(),
                start.unwrap_or(0.),
                end,
            )?;
            render_report(&path, report)
        }
    };
    Ok(result)
}

fn render_report(path: &std::path::Path, report: daw_engine::Report) -> Value {
    let mut tracks = Vec::with_capacity(report.tracks.len());
    for (id, meter) in report.tracks {
        tracks.push(json!({
            "id": id,
            "peak": meter.peak,
            "rms": meter.rms(report.frames),
            "clipped_samples": meter.clipped_samples,
        }));
    }
    json!({
        "path": path, "sample_rate": daw_core::RATE,
        "frames": report.frames, "start_frame": report.start_frame,
        "tracks": tracks, "peak": report.peak,
        "rms": report.rms, "clipped_samples": report.clipped_samples,
    })
}

fn serve(input: impl BufRead, mut output: impl Write, session: &Mutex<Session>) -> Result<()> {
    for line in input.lines() {
        let request = serde_json::from_str(&line?).context("invalid request");
        let response = match request.and_then(|r| execute(session, r)) {
            Ok(result) => json!({"result":result}),
            Err(err) => json!({"error":format!("{err:#}")}),
        };
        writeln!(output, "{response}")?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(unix)]
fn listen(path: &std::path::Path) -> Result<()> {
    use std::{
        os::unix::{fs::PermissionsExt, net::UnixListener},
        sync::Arc,
    };
    let dir = path
        .parent()
        .context("expected a path in a private directory")?;
    ensure!(
        dir.metadata()?.permissions().mode() & 0o077 == 0,
        "socket directory must be private (chmod 700)"
    );
    let listener = UnixListener::bind(path)?;
    let session = Arc::new(Mutex::new(Session::default()));
    for stream in listener.incoming() {
        let stream = stream?;
        let session = session.clone();
        std::thread::spawn(move || {
            if let Err(e) = serve(io::BufReader::new(&stream), &stream, &session) {
                eprintln!("{e}");
            }
        });
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(unix)]
    if let [flag, path] = args.as_slice()
        && flag == "--socket"
    {
        return listen(path.as_ref());
    }
    ensure!(
        args.is_empty(),
        "usage: daw-runtime [--socket /private/dir/name.sock]"
    );
    serve(
        io::stdin().lock(),
        io::stdout().lock(),
        &Mutex::new(Session::default()),
    )
}
