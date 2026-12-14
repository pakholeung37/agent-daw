import os
import struct
import sys
import tempfile
import unittest
import wave
from pathlib import Path
from unittest.mock import patch

import agent_daw as daw


class PluginContract(unittest.TestCase):
    def test_missing_worker_and_validation(self):
        with patch.dict(os.environ, DAW_PLUGIN_WORKER="/nonexistent/worker"), daw.local() as s:
            with self.assertRaisesRegex(daw.DawError, "worker missing"):
                s.scan_plugins()
            with self.assertRaisesRegex(daw.DawError, "normalized"):
                with s.draft() as d:
                    d.add_track("x").insert("id", parameters={"gain": 2.0})
            self.assertEqual(s.snapshot()["revision"], 0)

    @unittest.skipUnless(sys.platform == "darwin", "macOS worker exit test")
    def test_bad_worker_does_not_kill_runtime(self):
        with patch.dict(os.environ, DAW_PLUGIN_WORKER="/usr/bin/false"), daw.local() as s:
            with self.assertRaisesRegex(daw.DawError, "worker exited"):
                s.scan_plugins()
            self.assertEqual(s.snapshot()["revision"], 0)


@unittest.skipUnless(os.getenv("DAW_TEST_PLUGINS"), "run tools/dev.py plugins --fixture")
class PluginAudio(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with daw.local() as session:
            result = session.scan_plugins()
            cls.ids = {d["name"]: d["id"] for d in result["plugins"]}
            cls.failures = result["failures"]

    def setUp(self):
        self.s = self.enterContext(daw.local())
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.wav = self.root / "preview.wav"

    def test_vst3_gain_state_and_bypass(self):
        gain = self.ids["HostTestGain"]
        desc = self.s.describe_plugin(gain)
        key = next(p["id"] for p in desc["parameters"] if p["name"] == "Gain")
        source = self.root / "source.wav"
        with wave.open(str(source), "wb") as out:
            out.setparams((1, 2, 48000, 0, "NONE", ""))
            out.writeframes(struct.pack("<h", 16384) * 1537)
        with self.s.draft() as d:
            t = d.add_track("PCM")
            t.audio(source, 0, 1537)
            fx = t.insert(gain, parameters={key: 0.25})
            first = d.render(self.wav)
            self.assertAlmostEqual(first["rms"], 0.125, places=5)
            self.assertEqual(first["frames"], 1537)
            fx["bypass"] = True
            self.assertAlmostEqual(d.render(self.wav)["rms"], 0.5)
            fx["bypass"] = False
            fx["state"] = self.s.describe_plugin(fx, capture=True)["state"]
            fx["parameters"].clear()
        project = self.root / "test.json"
        self.s.save(project)
        with daw.local() as other:
            other.open(project)
            self.assertAlmostEqual(other.render(self.wav)["rms"], 0.125, places=5)

    def test_vst3_instrument_and_insert(self):
        with self.s.draft() as d:
            t = d.add_track("Synth")
            t.instrument(self.ids["HostTestSynth"])
            t.midi().note(1, 60, 240, 100)
            baseline = d.render(self.wav)
            self.assertGreater(baseline["peak"], 0.001)
            t.insert(self.ids["HostTestGain"])
            effect = d.render(self.wav)
            self.assertAlmostEqual(effect["peak"], baseline["peak"] * 0.5, places=4)
            with wave.open(str(self.wav)) as src:
                self.assertEqual(src.readframes(25), bytes(25*4))

    @unittest.skipUnless(sys.platform == "darwin", "Apple AU")
    def test_apple_instrument_and_delay(self):
        d = self.s.begin()
        t = d.add_track("DLS")
        t.instrument(self.ids["DLSMusicDevice"])
        t.midi().note(0, 60, 480, 100)
        delay = t.insert(self.ids["AUDelay"], parameters={"0": 0.24})
        captured = self.s.describe_plugin(delay, capture=True)
        self.assertTrue(captured["state"])
        self.assertAlmostEqual(captured["parameters"][0]["value"], 0.24, places=5)
        t.rack["tail_seconds"] = 0.5
        report = d.render(self.wav)
        self.assertGreater(report["rms"], 0.0001)
        self.assertEqual(report["frames"], 84000)
        self.assertEqual(self.s.snapshot()["revision"], 0)

    def test_failure_preserves_file_and_revision(self):
        self.wav.write_bytes(b"old")
        d = self.s.begin()
        t = d.add_track("Missing")
        t.midi().note(0, 60, 480, 100)
        t.instrument("missing")
        with self.assertRaisesRegex(daw.DawError, "Plugin not found"):
            d.render(self.wav)
        t.instrument(self.ids["HostTestGain"])
        with self.assertRaisesRegex(daw.DawError, "requires an instrument"):
            d.render(self.wav)
        self.assertEqual(self.wav.read_bytes(), b"old")
        self.assertEqual(self.s.snapshot()["revision"], 0)
