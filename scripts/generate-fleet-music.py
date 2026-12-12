#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12,<3.14"
# dependencies = ["numpy==2.3.2", "scipy==1.16.1"]
# ///
"""Original music for Vesper, Kestrel and Quiet Reach. Run with uv and FFmpeg.

Pitch is in MIDI semitones. Times and note lengths in the arrangements are
fractions of a bar. Each instrument is synthesized here, including the choir.
"""
from functools import lru_cache
from pathlib import Path
import re
import subprocess
import sys

import numpy as np
from scipy.signal import butter, sosfilt

RATE = 24000
TAU = np.pi * 2
OUT = Path(__file__).resolve().parents[1] / "assets/audio"


def noise(rng, size, lo, hi):
    bands = butter(2, [lo, hi], fs=RATE, btype="bandpass", output="sos")
    return sosfilt(bands, rng.standard_normal(size))


def rise(t, duration):
    return np.sin(np.clip(t / duration, 0, 1) * np.pi / 2) ** 2


@lru_cache(maxsize=256)
def voice(kind, key, length, variant):
    rng = np.random.default_rng(187 * key + 41 * variant)
    hz = 440 * 2 ** ((key - 69) / 12)
    t = np.arange(length) / RATE
    left = length / RATE - t
    p = TAU * hz * t
    a = rng.uniform(0, TAU)
    if kind in ("choir", "horn", "strings"):
        # Three singers or players. Pitch wander and vibrato start independently.
        s = np.zeros_like(t)
        for k in [-1, 0, 1]:
            phase = p * (1 + (0.0013 if kind == "horn" else 0.0028) * k)
            vibrato = np.sin(a + k * 2 + (30 + k) * t + 0.6 * np.sin(4.5 * t))
            phase += hz * (0.0007 * vibrato * rise(t, .37) + .0011 * np.sin(5*t + k))
            phase += hz * 0.0027 * np.exp(-t * 19) + rng.uniform(0, TAU)
            part = np.zeros_like(t)
            for n in range(1, min(25, int(7200 / hz))):
                f = hz * n
                if kind == "choir":
                    # Slowly opening "oo" to "ah" with a high, airy formant.
                    vowel = .5 + .5 * np.sin(a + 1.1*t + .17*k)
                    oo = np.exp(-((f-390)/135)**2) + .43*np.exp(-((f-880)/180)**2)
                    ah = np.exp(-((f-715)/190)**2) + .59*np.exp(-((f-1180)/220)**2)
                    air = .19 * np.exp(-((f-2650)/290)**2)
                    amp = (.1 + oo + (ah-oo)*vowel + air) / n**.82
                elif kind == "horn":
                    # The higher partials break through at the top of each swell.
                    swell = .14 + .86*rise(t, .19)*rise(left, .36)
                    amp = np.exp(-f/2100) * (1 if n < 3 else swell) / n**.88
                else:
                    amp = (1 + .4 * np.sin(n * 1.7)) * np.exp(-f/3200) / n**1.2
                part += amp * np.sin(n*phase)
            s += part * (1 + .12 * np.cos(3.2*t+k+a))
        attack, release = {"choir": (.9, 1.15), "horn": (.105, .2), "strings": (.32, .58)}[kind]
        if kind == "choir":
            s += .045 * noise(rng, length, 500, 2600)
        s *= rise(t, attack) * rise(left, release)
    elif kind == "organ":
        s = sum(g*np.sin(p*r+a) for g, r in [(1, 1), (.53, 2), (.32, 3), (.19, 4), (.08, 6)])
        s += .5 * np.sin(p * 2.003) + .17 * np.sin(p * 3.996)
        s *= rise(t, .15) * rise(left, .43)
    elif kind == "bell":
        s = sum(g * np.sin(p*r) * np.exp(-t*d) for r, g, d in [
            (.5, .64, .45), (1, 1, .55), (1.19, .43, .78), (1.50, .34, .55),
            (2.001, .63, .84), (2.58, .29, 1.23), (3.04, .19, 1.8), (4.13, .14, 3.2)])
    elif kind == "pluck":
        s = sum(np.sin(p*n*(1+.00024*n*n)) * np.exp(-t*(4+n)) / n**.84 for n in range(1, 8))
        s += .16 * noise(rng, length, 600, 4600) * np.exp(-t*85)
    elif kind == "halo":
        s = np.sin(p + .48*np.sin(2*p + .7*np.sin(2*t)))
        s += .65*np.sin(p*.9955 + np.sin(t*.77)) + .8*np.sin(p*1.004)
        s += .32*np.sin(2.002*p+a) + .18*np.sin(3*p+.5*np.cos(t))
        s *= rise(t, 1.16) * rise(left, 1.52)
    elif kind == "reed":
        breath = noise(rng, length, hz, 4*hz)
        s = np.sin(p + .31*np.sin(30*t)*rise(t, .29) + .17*breath)
        s += .18*np.sin(2*p + a) + .09*breath
        s *= rise(t, .19) * rise(left, .48)
    elif kind == "pearl":
        s = np.sin(p + np.sin(3.01*p) * 1.4 * np.exp(-t*9)) * np.exp(-t*2.5)
        s += .43*np.sin(2.007*p) * np.exp(-t*2.1) + .19*np.sin(5.013*p)*np.exp(-t*5)
    elif kind == "drum":
        s = (np.sin(p + 10*(1-np.exp(-36*t))) + .42*np.sin(1.54*p)) * np.exp(-4.7*t)
        s += .74 * noise(rng, length, 120, 1900) * np.exp(-22*t)
    elif kind == "snare":
        s = .35*np.sin(p + 4*(1-np.exp(-90*t))) * np.exp(-24*t)
        s += noise(rng, length, 400, 7350) * np.exp(-16*t)
    elif kind == "tick":
        s = noise(rng, length, 2450, 8400) * np.exp(-53*t)
    else:
        raise ValueError(kind)
    s *= rise(t, .005) * rise(left, .075)
    return (s / np.max(np.abs(s))).astype(np.float32)


class Part:
    def __init__(self, bar, bars, seed):
        self.bar = bar
        self.rng = np.random.default_rng(seed)
        self.frames = round(RATE * bars * bar)
        self.audio = np.zeros((self.frames, 2), dtype=np.float32)

    def note(self, at, kind, pitch, length, level, pan=0):
        # Let every release, including the last measure, sound across the loop.
        start = round(RATE * (at*self.bar + self.rng.uniform(-.012, .012))) % self.frames
        v = voice(kind, pitch, round(RATE * length * self.bar), self.rng.integers(3))
        gain = level * self.rng.uniform(.94, 1.06)
        stereo = v[:, None] * (gain * np.sqrt([1-pan, 1+pan]))
        n = min(self.frames-start, len(v))
        self.audio[start:start+n] += stereo[:n]
        self.audio[:len(v)-n] += stereo[n:]

    def save(self, name, lufs, hall, wet, delay=0):
        # A circular stereo convolution keeps the room alive through the seam.
        s = self.audio
        if delay:
            for i in range(1, 4):
                s += .34**i * np.roll(self.audio[:, ::-1].copy(), round(i*RATE*delay*self.bar), axis=0)
        dry = s.copy()
        for ch in range(2):
            t = np.arange(round(RATE*hall)) / RATE
            ir = noise(self.rng, len(t), 180, 5200) * rise(t, .07) * np.exp(-6.9*t/hall)
            ir /= np.linalg.norm(ir)
            send = dry[:, ch] + .52*dry[:, 1-ch]
            s[:, ch] += wet * np.fft.irfft(np.fft.rfft(send) * np.fft.rfft(ir, self.frames))
        # Tame drum hits and set the same perceptual level across all three fleets.
        rms = np.sqrt(np.mean(s*s))
        s = np.tanh(s / (5*rms))
        ff = ["ffmpeg", "-nostdin", "-hide_banner", "-f", "f32le", "-ar", str(RATE),
              "-ac", "2", "-i", "pipe:0"]
        meter = subprocess.run(ff + ["-af", "ebur128=peak=true", "-f", "null", "-"],
                               input=s.astype("<f4").tobytes(), capture_output=True, check=True)
        measured = float(re.findall(rb"I:\s+(-?[.0-9]+) LUFS", meter.stderr)[-1])
        s *= min(10**((lufs-measured)/20), .155 / np.max(np.abs(s)))
        # Place every loop boundary 30 ms ahead of the downbeat, clear of
        # the slightly early attacks. All parts keep the same relative phase.
        s = np.roll(s, round(.03 * RATE), axis=0)
        output = OUT / (name+".flac")
        subprocess.run(ff + ["-loglevel", "error", "-sample_fmt", "s16", "-compression_level", "8",
                             "-y", str(output)], input=s.astype("<f4").tobytes(), check=True)
        print(f"{name:<21} {self.frames/RATE:5.1f}s   peak {np.max(np.abs(s)):.3f}", flush=True)


def vesper():
    """Iron Litany. Two eight-bar verses in D with a Phrygian inflection."""
    nave, chant, march = [Part(4, n, seed) for n, seed in [(16, 14), (16, 15), (4, 16)]]
    # Pedal, tenor, alto, and an answering voice.
    harmony = [
        (38, 45, 50, 53), (38, 45, 52, 57), (39, 46, 51, 55), (38, 45, 50, 53),
        (34, 41, 50, 53), (36, 43, 48, 52), (31, 43, 50, 58), (33, 45, 49, 52),
        (38, 45, 50, 57), (36, 43, 48, 55), (34, 41, 50, 53), (31, 46, 50, 55),
        (39, 46, 51, 55), (38, 45, 50, 53), (33, 43, 50, 52), (33, 45, 49, 52),
    ]
    for b, (pedal, tenor, alto, top) in enumerate(harmony):
        nave.note(b-.04, "organ", pedal, 1.16, .72)
        nave.note(b-.22, "choir", tenor, 1.53, .85, -.37)
        nave.note(b-.17, "choir", alto, 1.52, .81, .32)
        nave.note(b-.12, "choir", top, 1.37, .68, -.08)
        if b in (0, 4, 8, 12, 14):
            nave.note(b+.045, "bell", pedal+24, 1.94, 1.45 if b % 8 == 0 else .93, .3*(-1)**(b//4))
        if b in (2, 6, 11, 13):
            nave.note(b+.54, "bell", alto+12, 1.46, .51, -.42)
        chant.note(b, "organ", tenor, .84, .46, .24)
        chant.note(b+.52, "organ", pedal+12, .48, .29, -.23)
    # A high cantor descends in the first verse. The second answers a fifth above.
    for at, pitch, length in [
        (0, 62, 1.32), (1, 64, .76), (1.5, 65, .79), (2, 63, 1.26), (3, 62, 1.13),
        (4, 58, 1.19), (5, 60, 1.24), (6, 62, .9), (6.6, 58, .62), (7, 57, 1.2),
        (8, 69, 1.29), (9, 67, 1.25), (10, 65, .9), (10.65, 62, .63), (11, 58, 1.2),
        (12, 63, 1.3), (13, 62, 1.8), (14.5, 64, .75), (15, 61, 1.28),
    ]:
        chant.note(at-.16, "choir", pitch, length, 1, -.25)
        chant.note(at-.07, "choir", pitch-12, length, .56, .45)
    for b in range(4):
        for step, key, strength in [(0, 38, 1), (3, 45, .35), (6, 38, .49), (8, 33, .86), (14, 45, .41)]:
            march.note(b+step/16, "drum", key, .35, strength, -.09)
        for step in (4, 12):
            march.note(b+step/16, "bell", 50 if b % 2 else 45, .54, .3, .32)
        if b == 3:
            for j in range(5):
                march.note(b+.68+j*.06, "drum", 45, .19, .25+j*.095, .18)
    nave.save("vesper-nave", -30.5, 5.8, .61)
    chant.save("vesper-chant", -29.5, 6.1, .73)
    march.save("vesper-march", -31, 4, .49)


def kestrel():
    """The Meridian Run. A 12/8 patrol march in G, with a quieter middle eight."""
    watch, rigging, drums = [Part(3, n, seed) for n, seed in [(24, 21), (24, 22), (4, 23)]]
    g, c, d = (43, 50, 55, 59), (36, 48, 55, 64), (38, 50, 57, 66)
    em, am, f = (40, 47, 55, 64), (45, 52, 57, 60), (41, 48, 57, 60)
    chords = [g, d, em, c, g, am, c, d, em, c, g, d, em, f, c, d, g, c, em, d, c, am, d, d]
    # A horn call and its inversion. Each entry gives an eighth-note offset
    # and a pitch. Rests between calls leave space for the plucked answers.
    tune = [
        [(0,55),(3,62),(5,64),(6,67)], [(0,66),(4,62),(6,57),(9,62)],
        [(0,59),(3,62),(6,64),(9,67)], [(0,64),(6,60)],
        [(0,55),(3,59),(5,62),(6,67),(9,71)], [(0,69),(6,64),(9,60)],
        [(0,67),(4,64),(6,60),(9,64)], [(0,62)],
        [(3,59),(6,55),(9,52)], [(0,55),(6,60)], [(0,59),(6,55)], [(0,54),(6,57)],
        [(0,59),(3,62),(6,64)], [(0,65),(5,64),(6,60)], [(0,55),(6,60),(9,64)],
        [(0,62),(6,57),(9,54)], [(0,55),(3,62),(5,64),(6,67),(9,71)],
        [(0,72),(4,71),(6,67),(9,64)], [(0,67),(3,66),(6,64),(9,59)],
        [(0,62),(6,57),(9,62)], [(0,64),(4,62),(6,60),(9,55)],
        [(0,57),(3,60),(6,64),(9,69)], [(0,67),(5,66),(6,62)], [(0,57),(6,54),(9,50)],
    ]
    for b, (chord, phrase) in enumerate(zip(chords, tune, strict=True)):
        bass, low, mid, high = chord
        watch.note(b-.07, "strings", bass, 1.22, .81)
        watch.note(b-.13, "strings", mid, 1.23, .46, .4)
        watch.note(b-.08, "strings", high, 1.18, .33, -.54)
        for (step, pitch), (end, _) in zip(phrase, phrase[1:]+[(12, 0)]):
            length = (end-step)/12
            watch.note(b+step/12, "horn", pitch, length+.03, .88 if 8 <= b < 16 else 1.15, -.23)
            if b >= 16 or (step == 0 and b < 8):
                watch.note(b+step/12+.01, "horn", pitch-12, length+.02, .51, .34)
        for step, pitch in enumerate([bass, mid, high, low, mid, high, bass+12, high, mid, low, high, mid]):
            if step in (1, 4, 10) and b % 4 != 3:
                continue
            level = .85 if step % 3 == 0 else .46
            rigging.note(b+step/12, "pluck", pitch, .33, level, .44*(-1)**step)
        for step, pitch in [(0, bass), (6, low)]:
            rigging.note(b+step/12, "strings", pitch, .46, .68, -.1)
        if b in [3, 7, 11, 15, 19, 23]:
            for j, pitch in enumerate([mid, high, mid+12]):
                rigging.note(b+.75+j/12, "pluck", pitch, .25, .7, .33)
    for b in range(4):
        for step, strength in [(0, 1), (5, .42), (6, .74), (9, .33)]:
            drums.note(b+step/12, "drum", 38 if step else 31, .35, strength)
        for step in [3, 8.6, 9, 11]:
            drums.note(b+step/12, "snare", 56, .14, .47 if step in (3, 9) else .18, -.23)
        for step in range(12):
            drums.note(b+step/12, "tick", 72, .06, .19 if step%3 == 0 else .09, .41)
        if b == 3:
            for j in range(8):
                drums.note(b+2/3+j/24, "snare", 55+j%2, .15, .12+j*.047, -.19+.04*j)
    watch.save("kestrel-watch", -30.5, 2.9, .34)
    rigging.save("kestrel-rigging", -29, 1.9, .35)
    drums.save("kestrel-drums", -31, 2.1, .38)


def reach():
    """The Long Afternoon. Shimmering Lydian harmony, five beats grouped 3+2."""
    sky, harp, tide = [Part(3, n, seed) for n, seed in [(24, 30), (24, 31), (8, 32)]]
    # Bass, fifth, and three open treble voices. The last note is a drifting solo.
    fields = [
        (41, 48, 57, 64, 71, 76), (40, 47, 55, 62, 69, 74),
        (36, 43, 52, 59, 67, 71), (43, 50, 57, 62, 71, 69),
        (45, 52, 60, 67, 71, 76), (38, 45, 53, 60, 67, 72),
        (41, 48, 57, 64, 71, 69), (48, 55, 59, 62, 67, 74),
        (46, 53, 57, 62, 69, 77), (41, 48, 57, 64, 67, 76),
        (40, 47, 55, 62, 69, 71), (43, 50, 57, 60, 67, 74),
    ]
    for i, (bass, fifth, third, seventh, color, solo) in enumerate(fields):
        b = 2*i
        sky.note(b-.31, "halo", bass, 2.74, .74, .08)
        for j, pitch in enumerate((fifth, third, seventh, color)):
            sky.note(b-.53+.13*j, "halo", pitch, 2.8, .49-.07*j, .54*(-1)**j)
        sky.note(b+.11, "pearl", color, 1.12, .75, .46)
        sky.note(b+.39, "pearl", third+12, 1.23, .38, -.55)
        if i%3 != 2:
            sky.note(b+.6, "reed", solo, .83, .23, -.3)
            sky.note(b+1.34, "reed", color, .52, .17, .32)
        # Stagger two scales in stereo. Leave a whole beat open every other bar.
        scale = [fifth, third, seventh, color, fifth+24, third+24]
        for pos, index in enumerate([0, 2, 3, 4, 1, 3, 5, 4, 2, 3]):
            step = [0, 2, 3, 6, 8, 10, 12, 13, 16, 17][pos]
            if (pos+i)%7 == 4:
                continue
            note = scale[index] if i%2 == 0 else scale[(index+2)%6]
            harp.note(b+step/10, "pearl", note, .84, .43 if step%3 else .73, .63*(-1)**pos)
    for b in range(8):
        for step, gain in [(0, .94), (5, .31), (6, .67), (9, .32)]:
            tide.note(b+step/10, "drum", 33, .24, gain)
        for step in [1, 3.5, 4, 7, 8.5]:
            tide.note(b+step/10, "tick", 67, .057, .16, .5*(-1)**int(step))
        for j in range(3 if b%2 == 0 else 5):
            tide.note(b+(2+.5*j)/10, "pearl", [64, 67, 72, 74, 79][j], .14, .21, .2*j-.4)
    sky.save("reach-sky", -30.5, 5.5, .68, .3)
    harp.save("reach-harp", -29, 4.1, .52, .15)
    tide.save("reach-tide", -31, 1.5, .27, .15)


if __name__ == "__main__":
    pieces = {"vesper": vesper, "kestrel": kestrel, "reach": reach}
    for piece in sys.argv[1:] or pieces:
        pieces[piece]()
