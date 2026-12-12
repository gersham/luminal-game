#!/usr/bin/env python3
"""Generate the contact, signal loss and launch flash chimes."""
import math
from pathlib import Path
import struct
import wave

rate = 24000


def write_cue(name, samples, peak):
    scale = peak / max(abs(x) for x in samples)
    path = Path(__file__).resolve().parents[1] / 'assets/audio' / name
    with wave.open(str(path), 'wb') as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(rate)
        out.writeframes(b''.join(struct.pack('<h', round(x * scale * 32767)) for x in samples))


length = 1.8
samples = []
for i in range(int(length * rate)):
    t = i / rate
    signal = 0.0
    for start, frequency in [(0.0, 196.0), (0.42, 146.83)]:
        age = t - start
        if age < 0:
            continue
        envelope = min(1.0, age / 0.012) * math.exp(-3.0 * age)
        # Low bell fundamental, slightly inharmonic metal partials, no siren.
        tone = (math.sin(2 * math.pi * frequency * age)
                + 0.32 * math.sin(2 * math.pi * frequency * 2.01 * age)
                + 0.12 * math.sin(2 * math.pi * frequency * 3.93 * age))
        signal += envelope * tone
    samples.append(signal * min(1.0, (length - t) / 0.12))
write_cue("contact.wav", samples, 0.24)

# A softer, single falling note for contact loss, resolving to the lower
# bell of the acquisition motif. The upper partials die away first.
samples = []
length = 0.95
for i in range(int(length * rate)):
    t = i / rate
    phase = 2 * math.pi * 146.83 * (t + 0.085 * (1 - math.exp(-t / 0.085)))
    envelope = min(1., t / 0.018) * math.exp(-4.5 * t) * min(1., (length - t) / 0.16)
    tone = (math.sin(phase) + 0.24 * math.exp(-5 * t) * math.sin(2.02 * phase)
            + 0.13 * math.exp(-11 * t) * math.sin(3.9 * phase))
    samples.append(envelope * tone)
write_cue("contact-lost.wav", samples, 0.18)

# Two quick rising notes for a launch flash. Leave the longer alarm for
# the moment a closing group actually appears on the plot.
samples = []
length = 0.56
for i in range(int(length * rate)):
    t = i / rate
    sample = 0.
    for start, frequency in [(0., 392.), (0.115, 587.33)]:
        age = t - start
        if age < 0:
            continue
        phase = 2 * math.pi * frequency * age
        envelope = min(1., age / 0.008) * math.exp(-10 * age)
        sample += envelope * (math.sin(phase) + 0.22 * math.sin(2.01 * phase))
    samples.append(sample * min(1., (length - t) / 0.08))
write_cue("launch-flash.wav", samples, 0.20)
