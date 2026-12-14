"""Low-level tools for an Agent DAW runtime. Event times are ticks. Render bounds are seconds."""

import json
import os
import shutil
import socket
import subprocess
import threading
from contextlib import contextmanager
from pathlib import Path
from uuid import uuid4

from .editing import MidiClip, TimeMap, midi_key


class DawError(RuntimeError):
    """Request rejected by the Rust host."""


def _path(value):
    return str(Path(value).expanduser().resolve())


def _id(value):
    return uuid4().hex if value is None else value


def plugin(id: str, *, parameters=None, state=None, bypass=False):
    """A serializable slot. Keys are stable parameter ids, values are normalized."""
    return dict(id=id, parameters={str(k): v for k, v in (parameters or {}).items()},
                state=state, bypass=bypass)


class Track:
    def __init__(self, data):
        self.data = data

    @property
    def rack(self):
        return self.data.setdefault("rack", dict(instrument=None, effects=[], tail_seconds=0.0))

    def instrument(self, id: str, **settings):
        slot = plugin(id, **settings)
        self.rack["instrument"] = slot
        return slot

    def sfz(self, path, *, bypass=False):
        """Use a local SFZ map. Keep its samples and includes beside it."""
        slot = dict(sfz=_path(path), bypass=bypass)
        self.rack["instrument"] = slot
        return slot

    def exs(self, path, *, bypass=False):
        """Load an external EXS instrument into a dedicated macOS AUSampler."""
        slot = dict(exs=_path(path), bypass=bypass)
        self.rack["instrument"] = slot
        return slot

    def sf2(self, path, *, bank=0, program=0, bypass=False):
        """Select a per-track SoundFont preset. Later MIDI changes still apply."""
        slot = dict(sf2=_path(path), bank=bank, program=program, bypass=bypass)
        self.rack["instrument"] = slot
        return slot

    def use_instrument(self, item, *, bypass=False):
        """Assign an entry returned by Session.scan_instruments."""
        match item["format"]:
            case "EXS":
                return self.exs(item["path"], bypass=bypass)
            case "SFZ":
                return self.sfz(item["path"], bypass=bypass)
            case "SF2":
                return self.sf2(item["path"], bank=item["bank"], program=item["program"], bypass=bypass)
            case "AudioUnit" | "VST3":
                return self.instrument(item["id"], bypass=bypass)
            case _:
                raise ValueError(f"Unknown instrument format {item['format']}")

    def insert(self, id: str, **settings):
        slot = plugin(id, **settings)
        self.rack["effects"].append(slot)
        return slot

    def midi(self, start=0, *, id=None) -> MidiClip:
        clip = dict(kind="midi", id=_id(id), start=start, events=[])
        self.data["clips"].append(clip)
        return MidiClip(clip)

    def midi_clip(self, id) -> MidiClip:
        for clip in self.data["clips"]:
            if clip["kind"] == "midi" and clip["id"] == id:
                return MidiClip(clip)
        raise KeyError(id)

    def notes(self, start=0, end=None, *, key_range=(0, 127)):
        """Live event dictionaries sorted by onset in [start, end) project ticks.

        Key bounds are inclusive. Each dictionary retains its clip-relative tick.
        """
        low, high = key_range
        matches = []
        for clip in self.data["clips"]:
            if clip["kind"] != "midi":
                continue
            for e in clip["events"]:
                if e["kind"] == "note" and low <= e["key"] <= high:
                    at = clip["start"] + e["tick"]
                    if start <= at and (end is None or at < end):
                        matches.append((at, e))
        matches.sort(key=lambda pair: pair[0])
        return [e for _, e in matches]

    def audio(self, path, start, frames, *, offset_frames=0, id=None):
        clip = dict(kind="audio", id=_id(id), path=_path(path), start=start,
                    frames=frames, offset_frames=offset_frames)
        self.data["clips"].append(clip)
        return clip


class Source:
    @staticmethod
    def analyze(path, **options):
        """Measure a local file. Requires the optional analysis extra."""
        from .analysis import analyze
        return analyze(path, **options)

    @staticmethod
    def compare_audio(reference, candidate, **options):
        """Compare the common interval of two local files, candidate minus reference."""
        from .analysis import compare_audio
        return compare_audio(reference, candidate, **options)

    def inspect(self):
        return self._read("inspect")

    def diagnose(self):
        """Check event and file references without instantiating any instruments."""
        return self._read("diagnose")

    def export_midi(self, path):
        return self._read("export_midi", path=_path(path))

    def render(self, path, *, soundfont=None, track=None, tracks=None, start=None, end=None):
        """Render selected tracks over [start, end) seconds, replaying all prior state."""
        if isinstance(tracks, str):
            raise TypeError("Pass track=id or tracks=[id, ...]")
        return self._read("render", path=_path(path), track=track,
                          tracks=list(tracks) if tracks is not None else None, start=start, end=end,
                          soundfont=_path(soundfont) if soundfont is not None else None)


class Draft(Source):
    """Detached project data. Arbitrary batch edits can use project directly."""

    def __init__(self, session, snapshot):
        self.session = session
        self.base = snapshot["revision"]
        self.project = snapshot["project"]

    def _read(self, op, **fields):
        return self.session.request(op, project=self.project, **fields)

    @property
    def time(self):
        return TimeMap(self.project)

    def add_track(self, name, channel=0, *, gain=1.0, pan=0.0, id=None) -> Track:
        track = dict(id=_id(id), name=name, channel=channel,
                     gain=gain, pan=pan, metadata={}, clips=[])
        self.project["tracks"].append(track)
        return Track(track)

    def track(self, id) -> Track:
        for track in self.project["tracks"]:
            if track["id"] == id:
                return Track(track)
        raise KeyError(id)

    def commit(self):
        return self.session.request("commit", base=self.base, project=self.project)


class Session(Source):
    def __init__(self, reader, writer):
        self._reader, self._writer = reader, writer
        self._lock = threading.Lock()

    def request(self, op, **fields):
        payload = json.dumps(dict(op=op, **fields), allow_nan=False)
        with self._lock:
            self._writer.write((payload + "\n").encode())
            self._writer.flush()
            data = self._reader.readline()
        if not data:
            raise ConnectionError("runtime disconnected")
        response = json.loads(data)
        if "error" in response:
            raise DawError(response["error"])
        return response["result"]

    _read = request

    def scan_plugins(self):
        """Return installed instruments and effects, plus per-bundle scan failures."""
        return self.request("scan_plugins")

    def scan_instruments(self, query="", *, roots=None, formats=None):
        """Find instruments by name or ID. Discovery does not imply playability.

        Explicit roots replace the file defaults. An empty list requests no files.
        Use formats to restrict plugin scanning or enumerate file types only.
        """
        if isinstance(roots, (str, os.PathLike)):
            roots = [roots]
        if isinstance(formats, str):
            formats = [formats]
        return self.request("scan_instruments", query=query, formats=formats,
                            roots=None if roots is None else [_path(root) for root in roots])

    def describe_exs(self, path):
        """Check AUSampler loading and report its sample reference count."""
        return self.request("describe_exs", path=_path(path))

    def describe_instrument(self, item):
        """Query a catalog item through its corresponding backend."""
        match item["format"]:
            case "EXS":
                return self.describe_exs(item["path"])
            case "SFZ":
                return self.describe_sfz(item["path"])
            case "SF2":
                result = self.scan_instruments(roots=[item["path"]], formats=["SF2"])
                for preset in result["instruments"]:
                    if (preset["bank"], preset["program"]) == (item["bank"], item["program"]):
                        return preset
                errors = result["failures"]
                raise DawError(errors[0]["error"] if errors else "SF2 preset not found")
            case "AudioUnit" | "VST3":
                return self.describe_plugin(item["id"])
            case _:
                raise ValueError(f"Unknown instrument format {item['format']}")

    def audition(self, item, path, *, keys=(60,), velocity=96, duration=960):
        """Render an isolated preview without reading or committing the current project."""
        preview = Draft(self, {"revision": 0, "project": {
            "format": 1, "name": "Audition", "ppq": 960,
            "tempos": [{"tick": 0, "us_per_quarter": 500000}], "tracks": [],
        }})
        track = preview.add_track(item["name"])
        track.use_instrument(item)
        clip = track.midi()
        for index, key in enumerate(keys):
            clip.note(index * duration, key, duration, velocity)
        return preview.render(path)

    def describe_sfz(self, path):
        """Load an SFZ with sfizz and query its regions, labels and unknown opcodes."""
        return self.request("describe_sfz", path=_path(path))

    def describe_plugin(self, slot, *, capture=False):
        """Inspect a plugin id or configured slot. Capture returns its base64 state."""
        if isinstance(slot, str):
            slot = plugin(slot)
        return self.request("describe_plugin", plugin=slot, capture=capture)

    def import_midi(self, path) -> Draft:
        """Load as an isolated replacement draft. Commit explicitly to publish."""
        draft = self.begin()
        draft.project = self.request("import_midi", path=_path(path))
        return draft

    def snapshot(self):
        return self.request("snapshot")

    def begin(self) -> Draft:
        return Draft(self, self.snapshot())

    @contextmanager
    def draft(self):
        candidate = self.begin()
        yield candidate
        candidate.commit()

    def _current(self, op, base, **kwargs):
        if base is None:
            base = self.snapshot()["revision"]
        return self.request(op, base=base, **kwargs)

    def undo(self, *, base=None):
        return self._current("undo", base)

    def redo(self, *, base=None):
        return self._current("redo", base)

    def save(self, path, *, base=None):
        return self._current("save", base, path=_path(path))

    def open(self, path, *, base=None):
        return self._current("open", base, path=_path(path))


def runtime_path():
    name = "daw-runtime.exe" if os.name == "nt" else "daw-runtime"
    explicit = os.environ.get("DAW_RUNTIME")
    if explicit:
        return explicit
    for root in Path(__file__).resolve().parents:
        if (root / "crates/daw-runtime").is_dir():
            binary = root / "target/debug" / name
            if binary.is_file():
                return binary
    if found := shutil.which(name):
        return found
    raise FileNotFoundError("run cargo build --locked -p daw-runtime or set DAW_RUNTIME")


@contextmanager
def local():
    """Start an isolated headless runtime, closed on context exit."""
    with subprocess.Popen([runtime_path()], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE) as process:
        yield Session(process.stdout, process.stdin)


@contextmanager
def connect(endpoint):
    """Attach to a running local host via its Unix socket."""
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.connect(os.fspath(endpoint))
        with sock.makefile("rb") as reader, sock.makefile("wb") as writer:
            yield Session(reader, writer)
