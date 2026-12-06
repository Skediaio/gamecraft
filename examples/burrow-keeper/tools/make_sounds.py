#!/usr/bin/env python3
"""Makes the sounds of the Burrow Keeper pack: PCM WAV files, standard library only.

    python3 examples/burrow-keeper/tools/make_sounds.py

Writes assets/audio/*.wav (and their licence records, CC0) under the pack's project. Every
sound is summed from sines and a seeded noise, so the same bytes come out every time: a
block dug out (a crunch with a thump under it), a root brought to the store (a pop), a meal
the store came up short of (a tone that sinks), a short jingle for a year won and one for a
burrow lost. Plain and synthetic on purpose: they stand in until a pack brings recorded ones.
"""

import json
import math
import os
import struct
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "project", "assets", "audio")
RATE = 44100
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/"
          "examples/burrow-keeper/tools/make_sounds.py")


def note(name):
    """The frequency of a note written as `c4`, `a4`, `fis5` (sharps end in `is`)."""
    semis = {"c": -9, "d": -7, "e": -5, "f": -4, "g": -2, "a": 0, "b": 2}
    letter = name[0]
    rest = name[1:]
    sharp = 0
    if rest.startswith("is"):
        sharp = 1
        rest = rest[2:]
    octave = int(rest)
    return 440.0 * (2.0 ** ((semis[letter] + sharp + (octave - 4) * 12) / 12.0))


def envelope(t, attack, decay, seconds):
    """Linear up over `attack`, then exponential to `decay` at `seconds`."""
    if t < attack:
        return t / attack
    k = math.log(decay) / max(seconds - attack, 1e-6)
    return math.exp(k * (t - attack))


def tone(freq, seconds, rate=RATE, partials=((1.0, 1.0),), attack=0.004, decay=0.001,
         sweep=None, tremolo=None):
    """Summed sine partials `[ratio, share]` of a tone at `freq`, with an envelope; `sweep`
    bends the frequency to that many times its own over the length; `tremolo` is
    `(rate_hz, depth)`."""
    n = int(seconds * rate)
    out = []
    phase = [0.0] * len(partials)
    for i in range(n):
        t = i / rate
        f = freq * ((sweep ** (t / seconds)) if sweep else 1.0)
        v = 0.0
        for k, (ratio, share) in enumerate(partials):
            phase[k] += 2.0 * math.pi * f * ratio / rate
            v += share * math.sin(phase[k])
        if tremolo:
            v *= 1.0 - tremolo[1] * (0.5 - 0.5 * math.cos(2.0 * math.pi * tremolo[0] * t))
        out.append(v * envelope(t, attack, decay, seconds))
    return out


def silence(seconds, rate=RATE):
    return [0.0] * int(seconds * rate)


def mix(*tracks):
    """Overlays tracks; `None` is silence."""
    out = []
    for tr in tracks:
        for i, v in enumerate(tr):
            if i >= len(out):
                out.append(v)
            else:
                out[i] += v
    return out


def serial(*tracks):
    out = []
    for tr in tracks:
        out += tr
    return out


def noise_burst(seconds, rate, seed, cutoff_hz, decay=0.001):
    """A low-passed burst of seeded noise with an envelope (a thud's body)."""
    state = seed
    out = []
    y = 0.0
    a = 1.0 - math.exp(-2.0 * math.pi * cutoff_hz / rate)
    for i in range(int(seconds * rate)):
        # xorshift64*
        x = state
        x ^= (x >> 12) & 0xFFFFFFFFFFFFFFFF
        x ^= (x << 25) & 0xFFFFFFFFFFFFFFFF
        x ^= (x >> 27) & 0xFFFFFFFFFFFFFFFF
        state = x
        n = ((x * 0x2545F4914F6CDD1D) >> 40) / 8388607.5 - 1.0
        y += (n - y) * a
        out.append(y * envelope(i / rate, 0.001, decay, seconds))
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


def main():
    # A block dug out: two bursts of noise, the second lower, and a thump under them.
    crunch = serial(noise_burst(0.09, RATE, 0x9E3779B97F4A7C15, 900, 0.02),
                    noise_burst(0.14, RATE, 0x632BE59BD9B4E019, 500, 0.01))
    thump = tone(90.0, 0.16, partials=((1.0, 1.0), (2.0, 0.3)), attack=0.002, decay=0.001,
                 sweep=0.6)
    write("dug", normalise(mix(crunch, thump)), RATE, "Dug")
    # A root in the store: a short pop, two tones up.
    pop = serial(tone(660.0, 0.07, attack=0.002, decay=0.01),
                 tone(990.0, 0.10, attack=0.002, decay=0.001))
    write("stored", normalise(pop, 0.55), RATE, "Stored")
    # The store came up short: a low tone that sinks.
    sink = tone(220.0, 0.5, partials=((1.0, 1.0), (1.5, 0.25)), attack=0.01, decay=0.001,
                sweep=0.5)
    write("starved", normalise(sink, 0.6), RATE, "Short")
    # The year won: three notes up. The burrow lost: two notes down.
    won = serial(tone(note("c5"), 0.14), tone(note("e5"), 0.14), tone(note("g5"), 0.34))
    write("won", normalise(won, 0.6), RATE, "Won")
    lost = serial(tone(note("e4"), 0.22), tone(note("c4"), 0.45))
    write("lost", normalise(lost, 0.6), RATE, "Lost")
    print("wrote", OUT)


if __name__ == "__main__":
    main()
