"""Generate a short, original test arrangement. All musical decisions live here."""
from pathlib import Path
import argparse
import agent_daw as daw

parser = argparse.ArgumentParser()
source = parser.add_mutually_exclusive_group()
source.add_argument("--sf2", type=Path)
source.add_argument("--au", action="store_true")
args = parser.parse_args()
out = Path("target/demo-au" if args.au else "target/demo")
out.mkdir(parents=True, exist_ok=True)

with daw.local() as session:
    with session.draft() as draft:
        draft.project["name"] = "Night Transit"
        draft.project["metadata"]["cue"] = {"tick": 7680, "label": "B"}
        keys = draft.add_track("Glass keys", 0, id="keys", gain=0.8, pan=-0.15).midi()
        keys.program(0, 4)
        bass = draft.add_track("Fretless", 1, id="bass").midi()
        bass.program(0, 35)
        pluck = draft.add_track("Nylon", 2, id="pluck", pan=0.24).midi()
        pluck.program(0, 24)
        kit = draft.add_track("Drums", 9, id="drums", gain=0.65).midi()
        for bar, (root, pitches) in enumerate([
            (38, [57, 60, 64, 65]), (43, [59, 62, 64, 69]),
            (36, [55, 59, 62, 64]), (41, [57, 60, 64, 67]),
        ]):
            start = 3840 * bar
            bass.note(start, root, 1900, 94)
            bass.note(start + 2400, root + 12, 680, 71)
            for i, pitch in enumerate(pitches):
                keys.note(start + i * 35, pitch, 3050, 72 - 3 * i)
            for i, step in enumerate([0, 2, 1, 3, 2, 0]):
                pluck.note(start + 480 * (i + 1), pitches[step] + 12, 390, 80 - i * 4)
            for i in range(8):
                kit.note(start + 480 * i, 42, 160, 60 if i % 2 else 42)
                if i in (0, 3, 5):
                    kit.note(start + 480 * i, 36, 240, 94)
                if i in (2, 6):
                    kit.note(start + 480 * i, 38, 240, 80)
        if args.au:
            # Use registered Apple AU identifiers. The space in "dls " is significant.
            for track in draft.project["tracks"]:
                draft.track(track["id"]).instrument("AudioUnit:Synths/aumu,dls ,appl")
            print(draft.render(out / "dry.wav"))
            nylon = draft.track("pluck")
            nylon.insert("AudioUnit:Effects/aufx,dely,appl",
                         parameters={"0": 0.28, "1": 0.125, "2": 0.63})
            nylon.rack["tail_seconds"] = 1.0
            draft.track("keys").insert("AudioUnit:Effects/aufx,lpas,appl",
                                       parameters={"0": 0.16})
            print(draft.render(out / "mix.wav"))
        print(draft.inspect())
        if args.sf2:
            print(draft.render(out / "mix.wav", soundfont=args.sf2))
    session.save(out / "session.daw.json")
    session.export_midi(out / "session.mid")

with daw.local() as reopened:
    reopened.open(out / "session.daw.json")
    assert reopened.snapshot()["project"] == draft.project
