import json
import math
from pathlib import Path
import tempfile
import unittest
import wave

import numpy as np
import soundfile as sf

import agent_daw as daw


class Iteration(unittest.TestCase):
    def setUp(self):
        self.s = self.enterContext(daw.local())
        self.d = self.s.begin()
        self.t = self.d.add_track("Strings", id="strings")
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def test_time_map_and_live_notes(self):
        self.d.project["tempos"].append(dict(tick=960, us_per_quarter=1000000))
        time = self.d.time
        self.assertEqual(time.beats_to_ticks(1.5), 1440)
        self.assertEqual(time.ticks_to_seconds(1440), 1)
        for tick in [0, 1, 959, 960, 961, 1440, 500000]:
            self.assertEqual(time.seconds_to_ticks(time.ticks_to_seconds(tick)), tick)
        b = self.t.midi(960, id="late")
        a = self.t.midi(480, id="early")
        second = b.note(0, "Db4", 480, 100)
        first = a.note(1, "C#4", 479, 89)
        a.note(2, 76, 25, 90)
        self.assertEqual(self.t.notes(481, 961, key_range=(60, 61)), [first, second])
        self.t.notes(960, 1440)[0]["velocity"] = 110
        self.assertEqual(second["velocity"], 110)
        self.assertEqual(self.d.inspect()["frames"], 48000)
        self.assertEqual([daw.midi_key(x) for x in ["C-1", "C4", "G9"]], [0, 60, 127])
        with self.assertRaises(ValueError):
            b.note(480, "H0", 480, 90)
        self.d.commit()
        clip = self.s.begin().track("strings").midi_clip("early")
        self.assertEqual(clip.data, a.data)
        self.d.project["tempos"].reverse()
        with self.assertRaises(ValueError):
            _ = self.d.time

    def test_curve_and_batch_edits(self):
        c = self.t.midi(100)
        c.cc_curve(11, [(0, 10), (5, 60), (9, 20)], resolution=3)
        self.assertEqual([(e["tick"], e["value"]) for e in c.data["events"]],
                         [(0, 10), (3, 40), (5, 60), (8, 30), (9, 20)])
        n = c.note(0, 60, 48, 110)
        c.note(45, 119, 48, 3)
        before = json.dumps(c.data)
        for fn in [lambda: c.transpose(10), lambda: c.shift(-1),
                   lambda: c.cc_curve(11, [(0, 3), (5, 5), (5, 6)]),
                   lambda: c.cc_curve(11, [(0, 1)], resolution=0)]:
            with self.assertRaises(ValueError):
                fn()
            self.assertEqual(json.dumps(c.data), before)
        c.transpose(-5)
        c.shift(20)
        c.scale_velocity(1.25)
        self.assertEqual((n["tick"], n["key"], n["velocity"]), (20, 55, 127))
        self.assertEqual(c.data["events"][0]["tick"], 20)

    def test_diagnose_cross_clip_no_mutation(self):
        self.d.project["tempos"].append(dict(tick=960, us_per_quarter=1000000))
        a = self.t.midi(960, id="first")
        b = self.t.midi(1440, id="second")
        a.cc(480, 11, 92)
        b.cc(0, 11, 86)
        b.cc(0, 11, 86)
        a.note(0, 66, 480, 90)
        a.note(1, 60, 900, 90)
        b.note(0, 60, 90, 99)
        b.note(0, 66, 90, 99)
        b.note(0, 66, 90, 99)
        b.note(0, 72, 1, 75)
        self.d.add_track("Off", gain=0).sfz(self.root / "missing.sfz")
        before = json.dumps(self.d.project)
        issues = self.d.diagnose()["issues"]
        self.assertEqual(before, json.dumps(self.d.project))
        self.assertEqual(self.s.diagnose()["issues"], [])
        self.assertCountEqual([i["code"] for i in issues], [
            "conflicting_cc", "duplicate_note", "overlapping_note", "short_note",
            "external_soundfont_required", "zero_gain", "missing_file"])
        cc = next(i for i in issues if i["code"] == "conflicting_cc")
        self.assertEqual((cc["tick"], cc["seconds"], cc["values"]), (1440, 1, [86, 92]))
        self.d.commit()
        self.assertEqual(self.s.diagnose()["issues"], issues)

    def test_range_and_group(self):
        src = self.root / "wave.wav"
        out = self.root / "mix.wav"
        sf.write(src, np.r_[np.ones(1100)*.99, np.linspace(0, .1, 2000)], 48000)
        self.t.audio(src, 0, 3000, offset_frames=100)
        self.d.add_track("B", id="b").audio(src, 0, 3100)
        self.d.commit()
        self.assertGreater(self.s.render(out)["clipped_samples"], 0)
        with wave.open(str(out)) as w:
            w.setpos(1103)
            expected = w.readframes(1090)
        self.d.add_track("No soundfont").midi().note(0, 60, 480, 96)
        report = self.d.render(out, start=1103/48000, end=2193/48000, tracks=["b", "strings"])
        self.assertEqual((report["start_frame"], report["frames"]), (1103, 1090))
        self.assertEqual(report["clipped_samples"], 0)
        self.assertEqual([m["id"] for m in report["tracks"]], ["strings", "b"])
        self.assertLess(report["tracks"][0]["peak"], .1)
        with wave.open(str(out)) as w:
            self.assertEqual(w.readframes(w.getnframes()), expected)
        prev = out.read_bytes()
        for options in [dict(start=-1), dict(start=1), dict(end=0), dict(start=.1, end=.02),
                        dict(track="b", tracks=["b"]), dict(tracks=[]),
                        dict(tracks=["b", "unknown"]), dict(tracks=["b", "b"])]:
            with self.assertRaises(daw.DawError):
                self.s.render(out, **options)
            self.assertEqual(out.read_bytes(), prev)
        self.assertEqual(self.s.render(out, track="b", end=2)["frames"], 3100)

    def test_analysis(self):
        ref, test = self.root / "a.wav", self.root / "b.wav"
        for path, rate, gain in [(ref, 44100, .25), (test, 48000, .125)]:
            signal = np.sin(np.arange(4*rate) * (math.tau * 440/rate)) * gain
            signal[:rate] = 0
            sf.write(path, np.column_stack([signal, -signal]), rate, subtype="FLOAT")
        comparison = self.s.compare_audio(ref, test, start=.5, end=3.75, window=.25)
        json.dumps(comparison, allow_nan=False)
        report = comparison["reference"]
        self.assertEqual(report["silence_ranges"], [dict(start=.5, end=1)])
        self.assertAlmostEqual(report["phase_correlation"], -1)
        self.assertAlmostEqual(report["stereo_width"], 1)
        self.assertGreater(report["band_fractions"]["250_to_2000"], .99)
        self.assertAlmostEqual(comparison["delta"]["integrated_lufs"], -6.02, delta=.05)
        self.assertEqual(len(comparison["delta"]["window_rms_db"]), 13)
        self.assertIsNone(comparison["delta"]["window_rms_db"][0])
        excerpt = self.root / "preview.wav"
        data, rate = sf.read(ref, start=44100, frames=22050)
        sf.write(excerpt, data, rate, subtype="FLOAT")
        diff = self.s.compare_audio(ref, excerpt, start=1, candidate_start=0, window=.1)
        self.assertEqual(diff["delta"]["window_rms_db"], [0.0]*5)
        self.assertEqual(diff["candidate"]["start"], 0)
        self.assertEqual(diff["reference"]["end"], 1.5)
        short = self.d.analyze(test, end=.1)
        self.assertIsNone(short["integrated_lufs"])
        self.assertIsNone(short["rms_dbfs"])
        json.dumps(short, allow_nan=False)
        for opts in [dict(window=0), dict(start=4), dict(start=.2, end=.1)]:
            with self.assertRaises(ValueError):
                self.s.analyze(test, **opts)
