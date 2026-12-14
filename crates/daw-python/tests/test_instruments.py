import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import agent_daw as daw


class Library(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.out = self.root / "preview.wav"

    def test_discovery_query_duplicates_and_failures(self):
        folder = self.root / "Keys"
        folder.mkdir()
        a = folder / "大钢琴.EXS"
        b = folder / "Warm.sfz"
        for path in (a, b, self.root / "bad.sf2", self.root / "not-a-map.wav"):
            path.touch()
        with patch.dict(os.environ, DAW_PLUGIN_WORKER="/no/worker"), daw.local() as s:
            result = s.scan_instruments(roots=[self.root, folder, a, self.root / "missing"])
            self.assertEqual(len(result["failures"]), 3)
            self.assertEqual([i["name"] for i in result["instruments"]], ["大钢琴", "Warm"])
            item = s.scan_instruments("钢琴", formats="exs", roots=self.root)["instruments"][0]
            self.assertEqual(item["path"], str(a.resolve()))
            self.assertEqual(s.scan_instruments("kEys", roots=folder, formats=["SFZ"])["instruments"][0]["name"], "Warm")
            self.assertEqual(s.scan_instruments(roots=[], formats=["EXS"])["instruments"], [])
            with self.assertRaisesRegex(daw.DawError, "format"):
                s.scan_instruments(formats="unknown")
            self.assertEqual(s.snapshot()["revision"], 0)

    def test_paths_bypass_and_missing_worker(self):
        with patch.dict(os.environ, DAW_PLUGIN_WORKER="/no/worker"), daw.local() as s:
            d = s.begin()
            track = d.add_track("Track")
            track.midi().note(0, 60, 120, 92)
            track.exs("bad.sfz")
            with self.assertRaisesRegex(daw.DawError, "exs"):
                d.commit()
            track.sf2("bad.sf2", program=128)
            with self.assertRaisesRegex(daw.DawError, "program"):
                d.commit()
            slot = track.exs(self.root / "later.exs", bypass=True)
            self.assertEqual(d.render(self.out)["peak"], 0)
            slot["bypass"] = False
            d.commit()
            self.assertTrue(s.inspect()["tracks"][0]["instrument"].startswith("exs:"))
            self.out.write_bytes(b"previous")
            with self.assertRaisesRegex(daw.DawError, "worker missing"):
                s.render(self.out)
            self.assertEqual(self.out.read_bytes(), b"previous")

    @unittest.skipUnless(os.getenv("DAW_SF2"), "set DAW_SF2 to a GM SoundFont")
    def test_preset_and_fallback(self):
        path = os.environ["DAW_SF2"]
        with daw.local() as s:
            rows = s.scan_instruments(formats="SF2", roots=path)["instruments"]
            self.assertGreater(len(rows), 1)
            item = next(r for r in rows if r["bank"] == 0 and r["program"] != 0)
            self.assertEqual(s.describe_instrument(item), item)
            self.assertGreater(s.audition(item, self.out)["rms"], 0)
            d = s.begin()
            t = d.add_track("Keys", id="a")
            t.midi().note(0, 60, 960, 100)
            slot = t.use_instrument(item)
            a = d.render(self.out)["rms"]
            t.rack["instrument"] = None
            clip = t.midi()
            clip.program(0, item["program"])
            self.assertAlmostEqual(d.render(self.out, soundfont=path)["rms"], a)
            t.rack["instrument"] = slot
            slot["bypass"] = True
            self.assertEqual(d.render(self.out)["peak"], 0)
            slot.update(bypass=False, bank=255, program=127)
            with self.assertRaisesRegex(daw.DawError, "preset not found"):
                d.render(self.out)
            self.assertEqual(s.snapshot()["revision"], 0)

    @unittest.skipUnless(os.getenv("DAW_TEST_PLUGINS"), "requires native fixtures")
    def test_instrument_plugins_only(self):
        with daw.local() as s:
            rows = s.scan_instruments("hosttest", roots=[], formats="VST3")["instruments"]
            self.assertEqual([row["name"] for row in rows], ["HostTestSynth"])
            self.assertGreater(s.audition(rows[0], self.out)["peak"], 0)
            self.assertEqual(s.snapshot()["revision"], 0)

    @unittest.skipUnless(sys.platform == "darwin" and os.getenv("DAW_EXS"), "set DAW_EXS to a playable EXS")
    def test_exs_native_roundtrip(self):
        with daw.local() as s:
            row = s.scan_instruments(roots=os.environ["DAW_EXS"], formats="EXS")["instruments"][0]
            self.assertGreater(s.describe_instrument(row)["sample_references"], 0)
            self.assertGreater(s.audition(row, self.out, keys=[60, 64])["rms"], 0)
            self.assertEqual(s.snapshot()["revision"], 0)
            with s.draft() as d:
                track = d.add_track("Piano", channel=3)
                slot = track.use_instrument(row)
                self.assertNotIn("state", slot)
                track.midi().note(0, 60, 480, 96)
                dry = d.render(self.out)
                self.assertGreater(dry["rms"], 0)
                if os.getenv("DAW_TEST_PLUGINS"):
                    gain = s.scan_plugins()["plugins"]
                    track.insert(next(p["id"] for p in gain if p["name"] == "HostTestGain"))
                    self.assertAlmostEqual(d.render(self.out)["rms"], dry["rms"] / 2, delta=0.002)
            s.save(self.root / "session.json")
        with daw.local() as s:
            s.open(self.root / "session.json")
            self.assertEqual(s.snapshot()["project"], d.project)
            self.assertGreater(s.render(self.out)["rms"], 0)
            bad = s.begin()
            bad.track(track.data["id"]).exs(self.root / "missing.exs")
            previous = self.out.read_bytes()
            with self.assertRaisesRegex(daw.DawError, "EXS file not found"):
                bad.render(self.out)
            self.assertEqual(self.out.read_bytes(), previous)
