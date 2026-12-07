#!/usr/bin/env python3
"""Makes the sounds of the Lamplighter Drift pack: PCM WAV files, standard library only.

    python3 examples/lamplighter-drift/tools/make_sounds.py

Writes assets/audio/*.wav (and their licence records, CC0) under the pack's project. Every
sound is summed from sines and a seeded noise, so the same bytes come out every time: a
lamp's warm chime, the thud of a crash, a short jingle for a win and one for a loss, and a
looping piece for the evening air (two chords, a pad that swells, a slow bass and a few high
notes like chimes in the wind). Plain and synthetic on purpose: they stand in until a pack
brings recorded ones.
"""

import json
import math
import os
import struct
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "project", "assets", "audio")
RATE = 44100
MUSIC_RATE = 22050
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/"
          "examples/lamplighter-drift/tools/make_sounds.py")

SEMITONES = {"c": -9, "d": -7, "e": -5, "f": -4, "g": -2, "a": 0, "b": 2}


def hertz(name):
    """The frequency of a note written `a3`, `e4`, `b4` (octaves from C)."""
    return 440.0 * 2.0 ** ((SEMITONES[name[0]] + (int(name[1:]) - 4) * 12) / 12.0)


def swell(t, seconds, attack, release):
    """Rises from 0 to 1 over `attack`, stays, and falls to 0 over the last `release`."""
    if t < attack:
        return t / attack
    if t > seconds - release:
        return max(0.0, (seconds - t) / release)
    return 1.0


def bell(freq, seconds, rate=RATE, decay=0.0005):
    """A struck glass: the note, its second and third partials, fading fast."""
    n = int(seconds * rate)
    out = []
    p1 = p2 = p3 = 0.0
    for i in range(n):
        t = i / rate
        p1 += 2.0 * math.pi * freq / rate
        p2 += 2.0 * math.pi * freq * 2.0 / rate
        p3 += 2.0 * math.pi * freq * 3.01 / rate
        k = math.log(decay) / seconds
        fade = math.exp(k * t) * min(1.0, t / 0.003)
        out.append(fade * (math.sin(p1) + 0.35 * math.sin(p2) + 0.12 * math.sin(p3)))
    return out


def thud(freq, seconds, rate=RATE, seed=0x9E3779B97F4A7C15, cutoff_hz=300.0):
    """A blow on wood and tile: a low tone that drops, and a low-passed burst of noise."""
    n = int(seconds * rate)
    state = seed
    y = 0.0
    a = 1.0 - math.exp(-2.0 * math.pi * cutoff_hz / rate)
    out = []
    p = 0.0
    for i in range(n):
        t = i / rate
        state ^= (state >> 12) & 0xFFFFFFFFFFFFFFFF
        state ^= (state << 25) & 0xFFFFFFFFFFFFFFFF
        state ^= (state >> 27) & 0xFFFFFFFFFFFFFFFF
        # xorshift64*: the product is taken modulo 2^64, then its middle bits are the sample.
        noise = (((state * 0x2545F4914F6CDD1D) & 0xFFFFFFFFFFFFFFFF) >> 40) / 8388607.5 - 1.0
        y += (noise - y) * a
        f = freq * (1.0 + 0.6 * math.exp(-t * 30.0))
        p += 2.0 * math.pi * f / rate
        fade = math.exp(-t * 14.0) * min(1.0, t / 0.002)
        out.append(fade * (math.sin(p) + 1.6 * y))
    return out


def pad(freqs, seconds, rate=MUSIC_RATE, attack=3.0, release=3.0, detune=0.004):
    """A chord held as a pad: each note twice, a little apart in pitch, swelling in and out."""
    n = int(seconds * rate)
    out = [0.0] * n
    for k, f in enumerate(freqs):
        p = (k * 0.37) * 2.0 * math.pi
        q = (k * 0.61) * 2.0 * math.pi
        for i in range(n):
            t = i / rate
            p += 2.0 * math.pi * f * (1.0 - detune) / rate
            q += 2.0 * math.pi * f * (1.0 + detune) / rate
            out[i] += (math.sin(p) + math.sin(q)) * swell(t, seconds, attack, release)
    return out


def pluck(freq, seconds, rate=MUSIC_RATE, decay=6.0):
    n = int(seconds * rate)
    out = []
    p = 0.0
    for i in range(n):
        t = i / rate
        p += 2.0 * math.pi * freq / rate
        out.append(math.sin(p) * math.exp(-t * decay) * min(1.0, t / 0.004))
    return out


def overlay(base, part, at_s, rate):
    """Adds `part` to `base` from `at_s` seconds on (a list long enough already)."""
    start = int(at_s * rate)
    for i, v in enumerate(part):
        j = start + i
        if j >= len(base):
            break
        base[j] += v
    return base


def join(*tracks):
    out = []
    for track in tracks:
        out += track
    return out


def normalise(samples, peak=0.7):
    top = max(1e-9, max(abs(v) for v in samples))
    return [v * peak / top for v in samples]


def write(name, samples, rate, title):
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, name + ".wav")
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        frames = b"".join(struct.pack("<h", int(max(-1.0, min(1.0, v)) * 32767.0))
                          for v in samples)
        w.writeframes(frames)
    with open(path + ".license.json", "w", encoding="utf-8") as f:
        json.dump({"license": "CC0-1.0", "author": "The GameCraft project",
                   "source_url": SOURCE, "title": title}, f, indent=2)
        f.write("\n")


def sounds():
    """The four short sounds."""
    # A lamp lights: the glass struck twice, a fifth up, the second softer.
    lamp = join(bell(hertz("e5"), 0.35),
                [v * 0.6 for v in bell(hertz("b5"), 0.7)])
    write("lamp", normalise(lamp, 0.6), RATE, "A lamp lit: a chime")
    # A crash on the roofs: low, short, dry.
    write("crash", normalise(thud(95.0, 0.5), 0.85), RATE, "A crash: a thud")
    # The town is lit: three notes up, the last held.
    won = join(bell(hertz("g4"), 0.3), bell(hertz("c5"), 0.3), bell(hertz("e5"), 1.1, decay=0.002))
    write("won", normalise(won, 0.6), RATE, "The town is lit: a jingle")
    # The lamp goes out: two notes down, the second low and long.
    lost = join(bell(hertz("e4"), 0.4, decay=0.002), thud(165.0, 1.2, cutoff_hz=500.0))
    write("lost", normalise(lost, 0.7), RATE, "The lamp goes out: two notes down")


def music():
    """The evening air, sixteen seconds that loop: two chords of eight (C with an added ninth,
    A minor with one), a pad that swells, a bass that pulses slowly and five high notes far
    apart. The loop joins where the pad is at its quietest."""
    seconds = 16.0
    chords = [["c3", "g3", "e4", "d4"], ["a2", "e3", "c4", "b3"]]
    out = [0.0] * int(seconds * MUSIC_RATE)
    for k, chord in enumerate(chords):
        out = overlay(out, pad([hertz(n) for n in chord], 8.0, attack=2.5, release=2.5),
                      8.0 * k, MUSIC_RATE)
    for k, bass in enumerate(["c2", "g2", "a1", "e2"]):
        out = overlay(out, pluck(hertz(bass), 3.0, decay=1.2), 4.0 * k, MUSIC_RATE)
    for at, note in [(1.0, "e5"), (3.5, "g5"), (6.0, "d5"), (9.0, "c5"), (12.5, "e5"), (14.5, "a5")]:
        out = overlay(out, [v * 0.5 for v in bell(hertz(note), 2.2, rate=MUSIC_RATE, decay=0.001)],
                      at, MUSIC_RATE)
    write("music-air", normalise(out, 0.6), MUSIC_RATE, "The evening air: a loop")


if __name__ == "__main__":
    sounds()
    music()
    print("wrote", sorted(f for f in os.listdir(OUT) if f.endswith(".wav")))
