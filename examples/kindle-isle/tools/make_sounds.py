#!/usr/bin/env python3
"""Makes the sounds of the Kindle Isle pack: PCM WAV files, standard library only.

    python3 examples/kindle-isle/tools/make_sounds.py

Writes assets/audio/*.wav (and their licence records, CC0) under the pack's root. Every sound
is summed from sines and a seeded noise, so the same bytes come out every time: a lantern
taken in the hands (a small bright clink), one set down (a knock) and one landing after a
throw (a duller knock), a throw (a whoosh), a brazier lit (a warm rising chime), a round won
(a jingle), one lost on time (a falling phrase) and a draw (two level notes). Plain and
synthetic on purpose: they stand in until a pack brings recorded ones. The recipes are
Tumble's (`examples/tumble/tools/make_sounds.py`).
"""

import json
import math
import os
import struct
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "assets", "audio")
RATE = 44100
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/"
          "examples/kindle-isle/tools/make_sounds.py")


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


def noise_burst(seconds, rate, seed, cutoff_hz, decay=0.001, attack=0.001, sweep=None):
    """A low-passed burst of seeded noise with an envelope; `sweep` moves the cut-off to that
    many times its own over the length (a whoosh rises, a thud stays)."""
    state = seed
    out = []
    y = 0.0
    for i in range(int(seconds * rate)):
        t = i / rate
        cut = cutoff_hz * ((sweep ** (t / seconds)) if sweep else 1.0)
        a = 1.0 - math.exp(-2.0 * math.pi * cut / rate)
        # xorshift64*
        x = state
        x ^= (x >> 12) & 0xFFFFFFFFFFFFFFFF
        x ^= (x << 25) & 0xFFFFFFFFFFFFFFFF
        x ^= (x >> 27) & 0xFFFFFFFFFFFFFFFF
        state = x
        n = ((x * 0x2545F4914F6CDD1D) >> 40) / 8388607.5 - 1.0
        y += (n - y) * a
        out.append(y * envelope(t, attack, decay, seconds))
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
    # A lantern taken in the hands: a small bright clink, glass and brass.
    write("take", normalise(mix(tone(note("e6"), 0.12, decay=0.001, partials=((1.0, 0.7), (2.76, 0.3))),
                                noise_burst(0.05, RATE, 0x9E3779B97F4A7C15, 3000.0))), RATE,
          "Take")
    # A lantern set down: a knock of wood on stone.
    write("drop", normalise(mix(tone(140.0, 0.2, partials=((1.0, 0.8), (2.7, 0.2)),
                                  attack=0.002, decay=0.001, sweep=0.7),
                                noise_burst(0.1, RATE, 0x2545F4914F6CDD1D, 900.0))), RATE,
          "Drop")
    # A lantern landing after a throw: the same knock, lower and with more rattle.
    write("land", normalise(mix(tone(110.0, 0.24, partials=((1.0, 0.7), (2.4, 0.25)),
                                   attack=0.002, decay=0.001, sweep=0.6),
                                 noise_burst(0.14, RATE, 0x123456789ABCDEF0, 1100.0))), RATE,
          "Land")
    # A throw: air that rises and dies over a third of a second.
    write("throw", normalise(noise_burst(0.3, RATE, 0xDEADBEEF01234567, 450.0, decay=0.01,
                                         attack=0.03, sweep=6.0)), RATE, "Throw")
    # A brazier lit: a warm chime that rises a fifth.
    lit = serial(*(tone(note(n), 0.5, decay=0.001, partials=((1.0, 0.6), (2.0, 0.2)))
                   for n in ["g4", "d5"]))
    fire = noise_burst(0.6, RATE, 0x0F1E2D3C4B5A6978, 600.0, decay=0.01, attack=0.05, sweep=3.0)
    write("lit", normalise(mix(lit, fire)), RATE, "Lit")
    won = serial(*(tone(note(n), 0.16, decay=0.02, partials=((1.0, 0.8), (2.0, 0.25)))
                   for n in ["c5", "g5", "e6", "g6"]))
    chord = mix(*(tone(note(n), 1.2, decay=0.001, partials=((1.0, 0.5), (2.0, 0.12)))
                  for n in ["c6", "g6", "e7"]))
    write("won", normalise(serial(won, chord)), RATE, "Won")
    # Lost on time: three notes that fall, then a low one.
    lost = serial(*(tone(note(n), 0.26, decay=0.02, partials=((1.0, 0.7), (1.01, 0.3),
                                                              (2.0, 0.15)),
                          attack=0.01, tremolo=(6.0, 0.3))
                    for n in ["e5", "c5", "a4"]))
    low = tone(note("a2"), 1.0, decay=0.001, partials=((1.0, 0.8), (2.0, 0.2)),
               attack=0.02, tremolo=(5.0, 0.4))
    write("lost", normalise(serial(lost, low)), RATE, "Lost")
    # A draw: two level notes, neither up nor down.
    draw = serial(*(tone(note(n), 0.4, decay=0.005, partials=((1.0, 0.7), (2.0, 0.15)))
                    for n in ["d5", "d5"]))
    write("draw", normalise(draw), RATE, "Draw")
    print("wrote", sorted(f for f in os.listdir(OUT) if f.endswith(".wav")))


if __name__ == "__main__":
    main()
