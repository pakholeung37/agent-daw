"""Client-side measurements. Optional dependencies stay out of the transport."""
import math
from pathlib import Path

import numpy as np
import pyloudnorm as pyln
import soundfile as sf
from scipy.signal import welch


def _finite(x):
    return float(x) if math.isfinite(x) else None


def _db(x):
    return 20 * math.log10(x) if x > 0 else None


def _diff(a, b):
    return None if a is None or b is None else b - a


def _bands(data, rate):
    # Welch PSD, averaged across channels rather than summing potentially anti-phase audio.
    freqs, power = welch(data, fs=rate, nperseg=min(4096, len(data)), axis=0, detrend=False)
    power = power.mean(axis=1)
    total = float(power.sum())
    bands = {"below_250": (0, 250), "250_to_2000": (250, 2000), "above_2000": (2000, math.inf)}
    return {name: float(power[(freqs >= low) & (freqs < high)].sum()) / total if total else None
            for name, (low, high) in bands.items()}


def analyze(path, *, start=0, end=None, window=0.5, silence_db=-60):
    """Read the requested mono/stereo interval. Undefined measurements become None."""
    if not math.isfinite(start) or start < 0 or (end is not None and not math.isfinite(end)):
        raise ValueError("Invalid analysis time")
    if not math.isfinite(window) or window <= 0 or not math.isfinite(silence_db):
        raise ValueError("Invalid window or silence threshold")
    with sf.SoundFile(Path(path).expanduser()) as file:
        rate = file.samplerate
        if file.channels not in (1, 2) or rate < 8000:
            raise ValueError("Expected mono or stereo at 8 kHz or higher")
        first = round(start * rate)
        stop = file.frames if end is None else min(file.frames, round(end * rate))
        if first >= stop or window * rate < 1:
            raise ValueError("Empty analysis range or sub-sample window")
        file.seek(first)
        data = file.read(stop - first, always_2d=True)
    if len(data) != stop - first or not np.isfinite(data).all():
        raise ValueError("Short read or non-finite audio")
    peak = float(np.abs(data).max())
    rms = math.sqrt(float(np.mean(data ** 2)))
    phase = width = integrated = lra = None
    if data.shape[1] == 2 and rms:
        left, right = data.T
        norm = np.linalg.norm(left) * np.linalg.norm(right)
        if norm:
            phase = float(np.clip((left @ right) / norm, -1, 1))
        width = float(np.sqrt(np.mean((left - right) ** 2))) / (2 * rms)
    if len(data) >= math.ceil(rate * 0.4) and peak:
        meter = pyln.Meter(rate)
        with np.errstate(divide="ignore", invalid="ignore"):
            integrated = _finite(meter.integrated_loudness(data))
            if integrated is not None and len(data) >= 3 * rate:
                lra = _finite(meter.loudness_range(data))
    windows, silence = [], []
    i = 0
    while i < len(data):
        j = min(len(data), round((len(windows) + 1) * window * rate))
        block = data[i:j]
        level = _db(math.sqrt(float(np.mean(block ** 2))))
        a, b = (first + i) / rate, (first + j) / rate
        windows.append({"start": a, "end": b, "rms_dbfs": level, "peak": float(np.abs(block).max())})
        if level is None or level <= silence_db:
            if silence and silence[-1]["end"] == a:
                silence[-1]["end"] = b
            else:
                silence.append({"start": a, "end": b})
        i = j
    return dict(sample_rate=rate, channels=data.shape[1], start=first/rate, end=stop/rate,
                frames=len(data), peak=peak, peak_dbfs=_db(peak), rms=rms, rms_dbfs=_db(rms),
                integrated_lufs=integrated, loudness_range_lu=lra, phase_correlation=phase,
                stereo_width=width, band_fractions=_bands(data, rate),
                windows=windows, silence_ranges=silence)


def compare_audio(reference, candidate, *, start=0, end=None, candidate_start=None, window=0.5):
    """Measure the common interval at native rates. No alignment or gain correction."""
    def duration(path):
        with sf.SoundFile(Path(path).expanduser()) as file:
            return file.frames / file.samplerate

    if candidate_start is None:
        candidate_start = start
    if any(not math.isfinite(t) or t < 0 for t in (start, candidate_start)):
        raise ValueError("Invalid comparison start")
    stop = min(duration(reference), start + (duration(candidate) - candidate_start))
    if end is not None:
        if not math.isfinite(end):
            raise ValueError("Invalid analysis time")
        stop = min(stop, end)
    a = analyze(reference, start=start, end=stop, window=window)
    b = analyze(candidate, start=candidate_start, end=candidate_start + (stop - start), window=window)
    delta = {k: _diff(a[k], b[k]) for k in ("integrated_lufs", "loudness_range_lu",
             "peak_dbfs", "rms_dbfs", "phase_correlation", "stereo_width")}
    delta["band_fractions"] = {k: _diff(x, b["band_fractions"][k])
                               for k, x in a["band_fractions"].items()}
    delta["window_rms_db"] = [_diff(l["rms_dbfs"], r["rms_dbfs"])
                              for l, r in zip(a["windows"], b["windows"])]
    return dict(reference=a, candidate=b, delta=delta)
