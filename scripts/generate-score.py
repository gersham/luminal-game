#!/usr/bin/env python3
"""Original music and shipboard chimes. Render with Python 3, standard library only.

The existing 56 second ambient cue moves from A minor to C to F. The two new
parts share its clock. Delays wrap at the bar line and one-shots decay to zero.
"""
from array import array
from functools import lru_cache
from math import exp, pi, sin, sqrt, tau
from pathlib import Path
import random
import sys
import wave

RATE = 24_000
BAR = 3.5
OUT = Path(__file__).resolve().parents[1] / "assets/audio"


@lru_cache(maxsize=None)
def voice(kind, key):
    hz = 440 * 2 ** ((key - 69) / 12)
    duration = {"glass": 3.8, "bow": 5.3, "pulse": 0.61, "drum": 0.91, "tick": 0.18}[kind]
    tone = array("f")
    noise = random.Random(30 + key)
    last = 0
    for i in range(int(RATE * duration)):
        t = i / RATE
        phase = tau * hz * t
        if kind == "glass":
            # Soft felt attack, a bright inharmonic strike and a slowly beating body.
            body = sin(phase) + 0.48 * sin(phase * 1.003)
            body += 0.45 * exp(-3*t)*sin(phase * 2.007) + 0.22 * exp(-6*t)*sin(phase * 4.15)
            v = body * min(1, t * 105) * exp(-1.8*t)
        elif kind == "bow":
            vibrato = 0.075 * sin(29*t)
            body = sin(phase + vibrato) + 0.61*sin(0.997*phase) + 0.46*sin(1.004*phase)
            v = (body + 0.22*sin(phase*2 + vibrato)) * sin(pi*t/duration)**2
        elif kind == "pulse":
            v = min(1, t*180)*exp(-8*t)*(sin(phase) + 0.48*sin(2*phase) + 0.25*sin(3*phase))
        elif kind == "drum":
            phase += 8.5*(1-exp(-46*t))
            v = min(1, t*225)*exp(-6*t)*(sin(phase) + 0.25*sin(1.52*phase))
        else:
            n = noise.uniform(-1, 1)
            v = (n-last)*min(1,t*800)*exp(-45*t)
            last = n
        tone.append(v*min(1,(duration-t)*40))
    return tone


class Track:
    def __init__(self, length, loop=False):
        self.n = round(length*RATE)
        self.loop = loop
        self.left, self.right = (array("f", [0])*self.n for _ in range(2))

    def play(self, at, kind, key, level, pan=0):
        start = round(at*RATE)
        samples = voice(kind, key)
        for channel, side in [(self.left, -1), (self.right, 1)]:
            gain = level*sqrt(1+side*pan)
            for i, v in enumerate(samples):
                k = start + i
                if k >= self.n and not self.loop:
                    break
                channel[k % self.n] += v*gain

    def save(self, name, peak):
        # A short diffuse reflection and rhythmic echoes exchanging sides.
        for source, dest, shift in [(self.left[:],self.right,1), (self.right[:],self.left,-1)]:
            for delay, gain in [(0.037+shift*0.006,.15), (.086,.09), (BAR*3/16,.21), (BAR*5/16,.105), (BAR*9/16,.055)]:
                offset = int(RATE*delay)
                limit = self.n if self.loop else self.n-offset
                for k in range(limit):
                    dest[(k+offset) % self.n] += source[k]*gain
        scale = peak*32767/max(max(map(abs,ch)) for ch in (self.left,self.right))
        pcm = array("h")
        for i,(l,r) in enumerate(zip(self.left,self.right)):
            g = scale if self.loop else scale*min(1, (self.n-i)/(RATE*0.32))
            pcm.extend([round(l*g),round(r*g)])
        if sys.byteorder != "little":
            pcm.byteswap()
        with wave.open(str(OUT/(name+".wav")), "wb") as out:
            out.setparams((2, 2, RATE, 0, "NONE", ""))
            out.writeframes(pcm.tobytes())
        print(f"{name}   peak {peak:.3f}   RMS {sqrt(sum(x*x for x in pcm)/len(pcm))/32768:.4f}")


def score():
    # A five-note figure passed between two glass voices and rising strings.
    t = Track(16*BAR, loop=True)
    chords = [(45,52,60,64,71)]*5 + [(48,55,60,64,74)]*5 + [(41,48,57,64,72)]*6
    for bar,(bass,fifth,third,upper,ninth) in enumerate(chords):
        start = bar*BAR
        t.play(start-.92, "bow", bass, .32, -.24)
        t.play(start-.65, "bow", fifth, .17, .38)
        pattern = [
            [(0,third), (3,upper), (6,ninth), (13,upper)],
            [(2,third), (6,fifth+12), (11,upper)],
            [(0,upper), (4,ninth), (7,third+12), (10,ninth)],
            [(1,third), (9,fifth+12)],
        ][bar%4]
        for j,(step,note) in enumerate(pattern):
            t.play(start+BAR*step/16, "glass", note, .44*(.8**j), (-1)**(bar+j)*.43)
    t.save("drift", .137)
    # A low ostinato with a syncopated second heartbeat and fine metal ticks.
    t = Track(4*BAR, loop=True)
    for bar in range(4):
        start = bar*BAR
        for step,level in [(0,1.0),(3,.38),(8,.78),(10,.34)]:
            t.play(start+BAR*step/16, "drum", 33, level)
        for step in range(0,16,2):
            key = [45,52,57,52,45,52,60,52][step//2]
            t.play(start+BAR*step/16, "pulse", key, .33 if step%4==0 else .22, .24*(-1)**(step//2))
        for step in ([3,7,11,12,15] if bar==3 else [3,7,11]):
            t.play(start+BAR*step/16,"tick",65,.055,.65*(-1)**bar)
    t.save("undertow", .15)


def chimes():
    for name, notes, length, peak in [
        ("depart", [45,52,60,64], 2.35, .18),
        ("transfer", [69,76,81], 1.75, .18),
        ("victory", [48,55,64,67,74,76], 4.6, .21),
        ("defeat", [57,52,48,47,45], 4.5, .18),
    ]:
        t = Track(length)
        for j, key in enumerate(notes):
            t.play(j*length/18, "glass", key, 1.0-j*.055, -.30+.6*j/len(notes))
            if length>3:
                t.play(j*.08, "bow", key-12, .32, .3*(-1)**j)
        t.save(name, peak)


if __name__ == "__main__":
    chimes()
    score()
