"""Draft-local MIDI operations. Note and curve times are clip-relative."""
import math
import re
from bisect import bisect_right
from itertools import pairwise


def midi_key(name: str) -> int:
    """Scientific pitch notation, C4 = 60."""
    match = re.fullmatch(r"([A-Ga-g])([#b]?)(-?\d+)", name)
    if not match:
        raise ValueError(f"Invalid pitch {name!r}")
    letter, accidental, octave = match.groups()
    pitch = {"C": 0, "D": 2, "E": 4, "F": 5, "G": 7, "A": 9, "B": 11}[letter.upper()]
    pitch += {"": 0, "#": 1, "b": -1}[accidental]
    return _int(12 * (int(octave) + 1) + pitch, 0, 127)


def _int(value, lo, hi):
    if type(value) is not int or not lo <= value <= hi:
        raise ValueError(f"Expected an integer in [{lo}, {hi}], got {value!r}")
    return value


def _positive(value):
    if not math.isfinite(value) or value < 0:
        raise ValueError("Expected a finite non-negative number")
    return value


class TimeMap:
    """Snapshot of a draft tempo map. Beats here mean quarter notes."""

    def __init__(self, project):
        self.ppq = _int(project["ppq"], 1, 32767)
        self._ticks, self._units, self._tempos = [], [], []
        for change in project["tempos"]:
            tick = _int(change["tick"], 0, 0xFFFFFFFF)
            if self._ticks and tick <= self._ticks[-1]:
                raise ValueError("Tempo ticks must increase")
            units = self._to_units(tick) if self._ticks else 0
            self._ticks.append(tick)
            self._units.append(units)
            self._tempos.append(_int(change["us_per_quarter"], 1, 0xFFFFFF))
        if not self._ticks or self._ticks[0] != 0:
            raise ValueError("Tempo map must start at tick 0")

    def _to_units(self, tick):
        i = bisect_right(self._ticks, tick) - 1
        return self._units[i] + (tick - self._ticks[i]) * self._tempos[i]

    def ticks_to_seconds(self, ticks):
        return self._to_units(_int(ticks, 0, 0xFFFFFFFF)) / (self.ppq * 1_000_000)

    def seconds_to_ticks(self, seconds):
        units = _positive(seconds) * (self.ppq * 1_000_000)
        i = bisect_right(self._units, units) - 1
        offset = (units - self._units[i]) / self._tempos[i]
        return _int(self._ticks[i] + math.floor(offset + 0.5), 0, 0xFFFFFFFF)

    def beats_to_ticks(self, beats):
        return _int(math.floor(_positive(beats) * self.ppq + 0.5), 0, 0xFFFFFFFF)


class MidiClip:
    def __init__(self, data):
        self.data = data

    def _event(self, kind, tick, **fields):
        event = dict(kind=kind, tick=tick, **fields)
        self.data["events"].append(event)
        return event

    def note(self, tick: int, key: int | str, duration: int, velocity: int):
        if isinstance(key, str):
            key = midi_key(key)
        return self._event("note", tick, key=key, duration=duration, velocity=velocity)

    def cc(self, tick: int, controller: int, value: int):
        return self._event("cc", tick, controller=controller, value=value)

    def program(self, tick: int, program: int):
        return self._event("program", tick, program=program)

    def bend(self, tick: int, value: int):
        return self._event("bend", tick, value=value)

    def transpose(self, semitones):
        _int(semitones, -127, 127)
        changes = [(e, _int(e["key"] + semitones, 0, 127))
                   for e in self.data["events"] if e["kind"] == "note"]
        for event, key in changes:
            event["key"] = key

    def shift(self, ticks):
        """Move all clip events together without moving the clip origin."""
        _int(ticks, -0xFFFFFFFF, 0xFFFFFFFF)
        events = self.data["events"]
        times = [_int(e["tick"] + ticks, 0, 0xFFFFFFFF - self.data["start"] - e.get("duration", 0))
                 for e in events]
        for event, tick in zip(events, times):
            event["tick"] = tick

    def scale_velocity(self, factor):
        """Round and saturate at playable MIDI velocities 1..127."""
        _positive(factor)
        for event in self.data["events"]:
            if event["kind"] == "note":
                event["velocity"] = round(min(127, max(1, event["velocity"] * factor)))

    def cc_curve(self, controller, points, *, resolution=24, interpolation="linear"):
        """Append points at most resolution ticks apart. Keep all knots exactly once."""
        _int(controller, 0, 127)
        _int(resolution, 1, 0xFFFFFFFF)
        if interpolation != "linear":
            raise ValueError("Only linear interpolation is supported")
        points = [(_int(t, 0, 0xFFFFFFFF - self.data["start"]), _int(v, 0, 127))
                  for t, v in points]
        if not points or any(a[0] >= b[0] for a, b in pairwise(points)):
            raise ValueError("Expected strictly increasing CC points")
        for (a, x), (b, y) in pairwise(points):
            for tick in range(a, b, resolution):
                self.cc(tick, controller, round(x + (y - x) * (tick - a) / (b - a)))
        self.cc(points[-1][0], controller, points[-1][1])
