"""Search the local EXS library by name or path and render a review project."""
import argparse
from pathlib import Path

import agent_daw as daw

parser = argparse.ArgumentParser()
parser.add_argument("query", help="EXS name, substring or path")
parser.add_argument("--keys", nargs="+", type=int, default=[60, 64, 67, 71, 72])
args = parser.parse_args()
path = Path(args.query).expanduser()
with daw.local() as session:
    if path.is_file():
        scan = session.scan_instruments(roots=path, formats="EXS")
    else:
        scan = session.scan_instruments(args.query, formats="EXS")
    items = scan["instruments"]
    if len(items) != 1:
        for item in items:
            print(item["path"])
        for failure in scan["failures"]:
            print(failure)
        raise SystemExit(f"Found {len(items)} matches. Specify one EXS file or a unique name.")
    item = items[0]
    print(session.describe_instrument(item))
    out = Path("target/demo-exs")
    out.mkdir(parents=True, exist_ok=True)
    with session.draft() as draft:
        draft.project["name"] = item["name"]
        track = draft.add_track(item["name"], id="preview", gain=0.65)
        track.use_instrument(item)
        clip = track.midi()
        for i, key in enumerate(args.keys):
            clip.note(720 * i, key, 650, 90)
        report = draft.render(out / "mix.wav")
        print(report)
        if not report["peak"]:
            print("Silent preview. Check the key mapping and try --keys with other notes.")
    session.save(out / "session.daw.json")
