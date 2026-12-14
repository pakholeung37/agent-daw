"""Audition a local SFZ map without opening a plugin editor."""
import argparse
from pathlib import Path

import agent_daw as daw

parser = argparse.ArgumentParser()
parser.add_argument("instrument", type=Path)
parser.add_argument("--key", type=int, default=60)
args = parser.parse_args()
out = Path("target/demo-sfz")
out.mkdir(parents=True, exist_ok=True)

with daw.local() as session:
    print(session.describe_sfz(args.instrument))
    with session.draft() as draft:
        draft.project["name"] = args.instrument.stem
        track = draft.add_track("SFZ", id="preview")
        track.sfz(args.instrument)
        notes = track.midi()
        for i, velocity in enumerate((35, 64, 88, 108)):
            notes.note(i * 1440, args.key, 960, velocity)
        print(draft.inspect())
        report = draft.render(out / "mix.wav")
        print(report)
        if not report["peak"]:
            print("Silent preview. Try a mapped key, keyswitch or CC for this instrument.")
    session.save(out / "session.daw.json")
