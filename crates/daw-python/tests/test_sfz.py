import math
import os
import struct
import tempfile
import unittest
import wave
from pathlib import Path

import agent_daw as daw


class SfzContract(unittest.TestCase):
    def test_slot_and_offline_open(self):
        with daw.local() as s:
            draft = s.begin()
            t = draft.add_track("SFZ")
            t.sfz("wrong.wav")
            with self.assertRaisesRegex(daw.DawError, "sfz"):
                draft.commit()
            slot = t.sfz("uninstalled.SFZ")
            draft.commit()
            self.assertEqual(s.inspect()["tracks"][0]["instrument"], "sfz:" + slot["sfz"])
            t.instrument("other")
            self.assertNotIn("sfz", t.rack["instrument"])


@unittest.skipUnless(os.environ.get("DAW_TEST_PLUGINS")
                     or Path(daw.runtime_path()).with_name("daw-plugin-worker").exists(),
                     "build native host with tools/dev.py plugins")
class SfzPlayback(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.session = self.enterContext(daw.local())
        self.map = self.root / "音色 test.sfz"
        self.wav = self.root / "render.wav"
        samples = self.root / "audio"
        samples.mkdir()
        self.sample = samples / "tone.wav"
        with wave.open(str(self.sample), "wb") as out:
            out.setparams((1, 2, 48000, 0, "NONE", ""))
            out.writeframes(b"".join(struct.pack("<h", int(8000 * math.cos(0.05*i)))
                                     for i in range(12000)))
        self.map.write_text(
            "<control> default_path=audio/\nlabel_cc1=Vibrato\n"
            "<region> key=60 sample=tone.wav\n", encoding="utf-8")
        self.d = self.session.begin()
        self.t = self.d.add_track("Piano", id="p")
        self.slot = self.t.sfz(self.map)
        self.c = self.t.midi()
        self.c.note(21, 60, 200, 110)  # frame 525, inside the second block

    def test_range_replays_sustained_note_and_controllers(self):
        self.c.cc(1, 11, 95)
        self.c.bend(40, 240)
        self.c.cc(48, 64, 127)
        self.c.cc(330, 64, 0)
        self.d.render(self.wav)
        with wave.open(str(self.wav)) as w:
            w.setpos(2603)
            expected = w.readframes(4100)
        stats = self.d.render(self.wav, start=2603/48000, end=6703/48000)
        self.assertGreater(stats["peak"], 0)
        with wave.open(str(self.wav)) as w:
            self.assertEqual(w.readframes(w.getnframes()), expected)

    def test_inspect_timing_bypass_and_reopen(self):
        info = self.session.describe_sfz(self.map)
        self.assertEqual(info["regions"], 1)
        self.assertEqual(info["preloaded_samples"], 1)
        self.assertIn({"number": 1, "label": "Vibrato"}, info["controllers"])
        self.c.cc(0, 1, 45)
        self.c.program(0, 0)
        self.c.bend(22, 800)
        self.slot["bypass"] = True
        self.assertEqual(self.d.render(self.wav)["peak"], 0)
        self.slot["bypass"] = False
        report = self.d.render(self.wav, track="p")
        self.assertGreater(report["rms"], 0.0001)
        self.assertEqual(report["frames"], self.d.inspect()["render_frames"])
        with wave.open(str(self.wav)) as f:
            self.assertEqual(f.readframes(525), bytes(4*525))
            self.assertNotEqual(f.readframes(32), bytes(4*32))
        self.d.commit()
        project = self.root / "test.json"
        self.session.save(project)
        with daw.local() as other:
            other.open(project)
            self.assertEqual(other.snapshot()["project"], self.d.project)
            self.assertGreater(other.render(self.wav)["rms"], 0)

    def test_missing_assets_preserve_output(self):
        self.wav.write_bytes(b"valid previous result")
        self.sample.unlink()
        with self.assertRaisesRegex(daw.DawError, "SFZ"):
            self.d.render(self.wav)
        self.map.unlink()
        with self.assertRaisesRegex(daw.DawError, "file not found"):
            self.session.describe_sfz(self.map)
        self.assertEqual(self.wav.read_bytes(), b"valid previous result")
        self.assertEqual(self.session.snapshot()["revision"], 0)

    @unittest.skipUnless(os.environ.get("DAW_TEST_PLUGINS"), "requires VST3 fixture")
    def test_sfz_and_vst3(self):
        baseline = self.d.render(self.wav)
        gain = next(p for p in self.session.scan_plugins()["plugins"] if p["name"] == "HostTestGain")
        self.t.insert(gain["id"])
        wet = self.d.render(self.wav)
        self.assertAlmostEqual(wet["rms"], baseline["rms"]/2, places=5)
