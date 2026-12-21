#!/usr/bin/env python3
"""Makes the sounds of the Spoilbank pack: PCM WAV files, standard library only.

    python3 examples/spoilbank/tools/make_sounds.py

Writes assets/audio/*.wav (and their licence records, CC0) under the pack's root. Every sound
is summed from sines and a seeded noise, so the same bytes come out every time: a bucket of
gravel scooped (a scrape and a rattle), a load dumped (a long rattle that settles), a blade
levelling the ground (a short scrape), a job paid (a bright chime) and the better dumper
bought (a low horn under a chime). Plain and synthetic on purpose: they stand in until a pack
brings recorded ones. The recipes are Kindle Isle's (`examples/kindle-isle/tools/make_sounds.py`).
The engines of the machines are loops these recipes synthesise too (docs/design/sound.md,
*Engines* crossfades and pitches them by the engine's speed): one diesel for the five
machines, at 700, 1300 and 1900 rpm, off load and on load.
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
          "examples/spoilbank/tools/make_sounds.py")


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


def clicks(seconds, rate, seed, per_s, decay=0.004):
    """A rattle: short bright ticks, about `per_s` a second at the start and thinning out
    over the length."""
    state = seed or 1
    n = int(seconds * rate)
    out = [0.0] * n
    step = 0.002
    i = int(0.02 * rate)
    while i < n:
        t = i / rate
        state ^= (state >> 12) & 0xFFFFFFFFFFFFFFFF
        state ^= (state << 25) & 0xFFFFFFFFFFFFFFFF
        state ^= (state >> 27) & 0xFFFFFFFFFFFFFFFF
        draw = ((state * 0x2545F4914F6CDD1D) >> 11) / float(1 << 53)
        if draw < per_s * step * (1.0 - t / seconds):
            length = int(0.012 * rate)
            for k in range(length):
                if i + k < n:
                    out[i + k] += math.sin(2.0 * math.pi * 2600.0 * k / rate) * \
                        math.exp(-k / (decay * rate))
        i += int(step * rate)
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


def periodic_noise(cycles, seconds, rate, seed, low_hz=20.0, high_hz=4000.0, tilt=1.0,
                   partials=72):
    """A noise that repeats exactly every `seconds` (so a WAV of it loops seamlessly): a sum
    of sines at whole multiples of 1 / `seconds` between `low_hz` and `high_hz`, spread evenly
    over the octaves, each with a seeded phase and an amplitude falling as 1 / f ** (tilt / 2).
    At most `partials` of them, so the recipe stays cheap."""
    n = int(seconds * rate)
    base = 1.0 / seconds
    state = seed
    waves = []
    for k in range(partials):
        f = low_hz * ((high_hz / low_hz) ** (k / max(1, partials - 1)))
        f = max(base, round(f / base) * base)
        if f >= high_hz or (k and f <= waves[-1][0]):
            continue
        state ^= (state >> 12) & 0xFFFFFFFFFFFFFFFF
        state ^= (state << 25) & 0xFFFFFFFFFFFFFFFF
        state ^= (state >> 27) & 0xFFFFFFFFFFFFFFFF
        phase = ((state >> 11) / float(1 << 53)) * 2.0 * math.pi
        waves.append((f, math.pow(f / low_hz, -0.5 * tilt), phase))
    out = []
    for i in range(n):
        t = i / rate
        out.append(sum(share * math.sin(2.0 * math.pi * f * t + phase) for f, share, phase in waves))
    return out


def engine_loop(rpm, on_load, rate=RATE):
    """A six-cylinder diesel at `rpm` for a second or so, as a seamless loop: the firing
    pulses (three a turn) with their harmonics, a rasp of exhaust noise that repeats with the
    loop, and on load more of both."""
    firing_hz = rpm / 20.0
    periods = max(8, int(round(firing_hz)))          # about a second, a whole number of periods
    seconds = periods / firing_hz
    n = int(round(seconds * rate))
    out = []
    # The harmonics of the firing pulse: strong and many on load, fewer off load.
    shares_on = [1.0, 0.75, 0.6, 0.5, 0.42, 0.34, 0.28, 0.22, 0.18, 0.14, 0.11, 0.09]
    shares_off = [1.0, 0.6, 0.35, 0.22, 0.14, 0.09, 0.06, 0.04]
    shares = shares_on if on_load else shares_off
    rasp = periodic_noise(0, seconds, rate, 0x51ED270B + rpm + (7 if on_load else 0),
                          low_hz=300.0, high_hz=5000.0, tilt=1.0)
    rumble = periodic_noise(0, seconds, rate, 0xABCDEF01 + rpm, low_hz=20.0, high_hz=200.0,
                            tilt=0.5)
    rumble_top = max(1e-9, max(abs(v) for v in rumble))
    rasp_top = max(1e-9, max(abs(v) for v in rasp))
    for i in range(n):
        t = i / rate
        v = 0.0
        for k, share in enumerate(shares, start=1):
            # A pulse: the harmonics in phase at the firing, like a knock.
            v += share * math.sin(2.0 * math.pi * firing_hz * k * t)
        pulse = max(0.0, math.sin(math.pi * firing_hz * t)) ** 2
        v = v / sum(shares)
        v += (0.22 if on_load else 0.12) * rasp[i] / rasp_top * (0.4 + 0.6 * pulse)
        v += 0.35 * rumble[i] / rumble_top
        out.append(v)
    return normalise(out, 0.8)


def main():
    # A bucket of gravel scooped: a steel scrape under stones that rattle for half a second.
    scrape = noise_burst(0.7, RATE, 0x9E3779B97F4A7C15, 1400.0, decay=0.01, attack=0.03,
                         sweep=2.5)
    write("scoop", normalise(mix(scrape, clicks(0.7, RATE, 0x2545F4914F6CDD1D, 90.0))), RATE,
          "Scoop")
    # A load dumped: a longer, deeper rattle that settles, with the thud of the pile.
    thud = tone(70.0, 0.5, partials=((1.0, 0.8), (2.2, 0.2)), attack=0.01, decay=0.001,
                sweep=0.6)
    write("dump", normalise(mix(thud, noise_burst(1.1, RATE, 0x123456789ABCDEF0, 900.0,
                                                  decay=0.005, attack=0.02, sweep=0.4),
                               clicks(1.1, RATE, 0xDEADBEEF01234567, 110.0))), RATE, "Dump")
    # A blade or a bucket levelling the ground: a short, dry scrape.
    write("level", normalise(noise_burst(0.5, RATE, 0x0F1E2D3C4B5A6978, 1100.0, decay=0.01,
                                         attack=0.02, sweep=0.6)), RATE, "Level")
    # A job paid: a bright chime that rises a third and a fifth.
    write("cash", normalise(serial(*(tone(note(n), 0.2, decay=0.01, partials=((1.0, 0.7), (3.0, 0.2)))
                                    for n in ["c5", "e5", "g5"]),
                                   tone(note("c6"), 0.7, decay=0.001,
                                        partials=((1.0, 0.6), (2.0, 0.25), (3.0, 0.1))))), RATE,
          "Cash")
    # The better dumper bought: a low double horn under the chime.
    horn = serial(tone(note("e3"), 0.22, decay=0.1, partials=((1.0, 0.7), (2.0, 0.2), (3.0, 0.1)),
                       attack=0.01),
                  silence(0.06),
                  tone(note("a3"), 0.5, decay=0.005, partials=((1.0, 0.7), (2.0, 0.2), (3.0, 0.1)),
                       attack=0.01))
    chime = serial(silence(0.1), *(tone(note(n), 0.18, decay=0.01, partials=((1.0, 0.7), (2.0, 0.2)))
                                  for n in ["a5", "e6"]))
    write("bought", normalise(mix(horn, chime)), RATE, "Bought")
    # The engines of the machines (`tools/machines.py` names these loops): a six-cylinder
    # diesel at three speeds, off load and on load, as seamless loops; the starter that cranks
    # it and the clunk of a gear change; the tyres on gravel and on any other ground.
    for rpm in (700, 1300, 1900):
        for on_load, name in ((False, "off"), (True, "on")):
            write(f"engine-{rpm}-{name}", engine_loop(rpm, on_load), RATE,
                  f"Diesel at {rpm} rpm, {'on' if on_load else 'off'} load")
    crank = serial(*(tone(380.0 + 40.0 * math.sin(2.0 * math.pi * 9.0 * t / RATE), 1.0 / RATE,
                          partials=((1.0, 0.6), (2.0, 0.3)), attack=0.002, decay=0.3)
                     for t in range(int(0.9 * RATE))))
    catch = tone(90.0, 0.3, partials=((1.0, 0.8), (2.0, 0.3)), attack=0.004, decay=0.01,
                 sweep=1.6)
    write("starter", normalise(serial(crank, catch)), RATE, "Starter")
    write("shift", normalise(mix(tone(120.0, 0.18, partials=((1.0, 0.8), (2.4, 0.3)),
                                      attack=0.002, decay=0.001, sweep=0.8),
                                noise_burst(0.12, RATE, 0x13579BDF2468ACE0, 1500.0))), RATE,
          "Gear change")
    write("tyres-gravel", normalise(periodic_noise(0, 1.0, RATE, 0x2468ACE013579BDF,
                                                   low_hz=40.0, high_hz=3500.0, tilt=0.6)), RATE,
          "Tyres on gravel")
    write("tyres", normalise(periodic_noise(0, 1.0, RATE, 0x0FEDCBA987654321,
                                            low_hz=30.0, high_hz=1200.0, tilt=0.8)), RATE,
          "Tyres")
    print("wrote", sorted(f for f in os.listdir(OUT) if f.endswith(".wav")))


if __name__ == "__main__":
    main()
