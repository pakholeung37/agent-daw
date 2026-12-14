import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import unittest
import wave

import agent_daw as daw


class Workflow(unittest.TestCase):
    def setUp(self):
        self.s = self.enterContext(daw.local())
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def test_abort_invalid_and_undo(self):
        before = self.s.snapshot()
        with self.assertRaisesRegex(RuntimeError, "abort"):
            with self.s.draft() as d:
                d.add_track("discarded")
                raise RuntimeError("abort")
        with self.assertRaisesRegex(daw.DawError, "invalid MIDI"):
            with self.s.draft() as d:
                d.add_track("invalid").midi().note(0, 128, 12, 90)
        self.assertEqual(self.s.snapshot(), before)
        with self.s.draft() as d:
            d.add_track("publish")
        self.s.undo()
        self.assertEqual(self.s.snapshot()["project"], before["project"])
        self.s.redo()
        self.assertEqual(self.s.snapshot()["project"], d.project)
        with self.assertRaisesRegex(daw.DawError, "stale"):
            d.commit()

    def test_format_and_midi(self):
        self.assertIn("Request", str(self.s.request("schema")))
        with self.s.draft() as d:
            d.project["metadata"]["custom"] = {"anything": [False, "和声", 7]}
            d.project["tempos"].append({"tick": 960, "us_per_quarter": 1000000})
            c = d.add_track("A", 3, gain=0.8, pan=-0.15).midi(start=480)
            c.program(0, 16)
            c.cc(0, 7, 106)
            c.bend(0, -8192)
            c.note(0, 61, 480, 100)
            c.note(480, 61, 960, 127)
            c.bend(1360, 8191)
            self.assertEqual(d.inspect()["frames"], 72000)
            self.assertEqual(self.s.inspect()["tracks"], [])
        path = self.root / "project.json"
        self.s.save(path)
        self.s.undo()
        self.s.open(path)
        self.assertEqual(self.s.snapshot()["project"], d.project)
        midi = self.root / "song.mid"
        self.s.export_midi(midi)
        imported = self.s.import_midi(midi)
        self.assertEqual(imported.inspect()["frames"], 72000)
        track = imported.project["tracks"][0]
        self.assertEqual(track["channel"], 3)
        self.assertEqual(track["clips"][0]["events"],
                         [dict(e, tick=e["tick"] + 480) for e in c.data["events"]])
        self.assertEqual(self.s.snapshot()["project"], d.project)

    def test_wav_mix_and_stem(self):
        src = self.root / "source.wav"
        with wave.open(str(src), "wb") as w:
            w.setparams((1, 2, 48000, 0, "NONE", ""))
            w.writeframes(struct.pack("<4h", 0, 8192, -8192, 16384))
        d = self.s.begin()
        for name, pan in [("left", -1), ("right", 1)]:
            d.add_track(name, id=name, pan=pan).audio(src, 960, 2, offset_frames=1)
        mix = self.root / "mix.wav"
        stats = d.render(mix)
        self.assertEqual(stats["frames"], 24002)
        self.assertEqual(stats["peak"], 0.25)
        with wave.open(str(mix)) as w:
            w.setpos(23999)
            self.assertEqual(struct.unpack("<6h", w.readframes(3)),
                             (0, 0, 8192, 8192, -8192, -8192))
        d.render(mix, track="right")
        with wave.open(str(mix)) as w:
            w.setpos(24000)
            self.assertEqual(struct.unpack("<4h", w.readframes(2)), (0, 8192, 0, -8192))
        before = mix.read_bytes()
        d.add_track("bad").audio(src, 0, 5)
        with self.assertRaises(daw.DawError):
            d.render(mix)
        self.assertEqual(mix.read_bytes(), before)

    @unittest.skipUnless(os.getenv("DAW_SF2"), "set DAW_SF2 to an external SoundFont")
    def test_sf2(self):
        d = self.s.begin()
        d.add_track("midi").midi().note(0, 60, 960, 100)
        stats = d.render(self.root / "test.wav", soundfont=os.environ["DAW_SF2"])
        self.assertGreater(stats["rms"], 0)
        self.assertEqual(stats["frames"], 72000)
        self.assertEqual(self.s.snapshot()["revision"], 0)

    @unittest.skipUnless(os.name == "posix", "Unix socket")
    def test_connected(self):
        with tempfile.TemporaryDirectory(dir="/tmp") as root:
            path = Path(root) / "host.sock"
            host = subprocess.Popen([daw.runtime_path(), "--socket", path])
            try:
                for _ in range(200):
                    if path.exists():
                        break
                    time.sleep(0.01)
                with daw.connect(path) as a, daw.connect(path) as b:
                    old = b.begin()
                    with a.draft() as fresh:
                        fresh.add_track("new")
                    with self.assertRaisesRegex(daw.DawError, "stale"):
                        old.commit()
                    self.assertEqual(a.snapshot(), b.snapshot())
            finally:
                host.terminate()
                host.wait(timeout=5)
