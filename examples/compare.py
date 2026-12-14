"""Preview a passage and compare against the same time in a reference recording."""
import argparse
import json
from pathlib import Path

import agent_daw as daw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path)
    parser.add_argument("reference", type=Path)
    parser.add_argument("--start", type=float, default=0)
    parser.add_argument("--end", type=float)
    parser.add_argument("--tracks", nargs="+")
    parser.add_argument("--soundfont", type=Path)
    args = parser.parse_args()
    output = Path("target/comparison")
    output.mkdir(parents=True, exist_ok=True)
    preview = output / "preview.wav"
    if preview.resolve() in {args.reference.resolve(), args.project.resolve()}:
        parser.error("Choose inputs outside the preview destination")
    with daw.local() as session:
        session.open(args.project)
        diagnostics = session.diagnose()
        render = session.render(preview, tracks=args.tracks, start=args.start, end=args.end,
                                soundfont=args.soundfont)
        comparison = session.compare_audio(args.reference, preview, start=args.start,
                                           candidate_start=0, window=.1)
    report = dict(diagnostics=diagnostics, render=render, comparison=comparison)
    (output / "report.json").write_text(json.dumps(report, indent=2, allow_nan=False))
    print(f"{len(diagnostics['issues'])} issues, {render['clipped_samples']} clipped samples")
    print("Candidate minus reference (LU)", comparison["delta"]["integrated_lufs"])
    print(output.resolve())


if __name__ == "__main__":
    main()
