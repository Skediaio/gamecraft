#!/usr/bin/env python3
"""Makes the sounds of the Hollow Bell pack: PCM WAV files, standard library only.

    python3 examples/hollow-bell/tools/make_sounds.py

Writes assets/audio/*.wav (and their licence records, CC0) under this tool's pack. Every sound
is summed from sines and a seeded noise, so the same bytes come out every time: a hand bell
and the tails it leaves in a chamber and in a tunnel, the chimes, the echo of a bell off wet
stone, stone grinding aside, a footstep on rock, water dripping, the cave's air, and three
short drones for the music. Plain and synthetic on purpose: they stand in until a pack brings
recorded ones.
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
TAP_STEP = 14
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/"
          "examples/hollow-bell/tools/make_sounds.py")


class Noise:
    """xorshift64*: the same row of numbers every time."""

    def __init__(self, seed):
        self.state = seed

    def next(self):
        x = self.state
        x ^= (x >> 12) & 0xFFFFFFFFFFFFFFFF
        x ^= (x << 25) & 0xFFFFFFFFFFFFFFFF
        x ^= (x >> 27) & 0xFFFFFFFFFFFFFFFF
        self.state = x
        return ((x * 0x2545F4914F6CDD1D) >> 40) / 8388607.5 - 1.0


class LowPass:
    def __init__(self):
        self.y = 0.0

    def feed(self, x, cutoff_hz, rate):
        a = 1.0 - math.exp(-2.0 * math.pi * cutoff_hz / rate)
        self.y += (x - self.y) * a
        return self.y


def bell(partials, prime_hz, seconds, rate=RATE, strike=1.0):
    """Summed partials `[ratio, decay per second]` of a bell of `prime_hz`, each dying at its
    own rate; a click of noise at the start when `strike` is above 0."""
    phases = [0.0] * len(partials)
    noise = Noise(0x9E3779B97F4A7C15)
    click = LowPass()
    out = []
    for i in range(int(seconds * rate)):
        t = i / rate
        v = 0.0
        for (ratio, decay), phase in zip(partials, phases):
            phase += 2.0 * math.pi * prime_hz * ratio / rate
            v += math.sin(phase) * math.exp(-t * decay)
        v += click.feed(noise.next(), 3000.0, rate) * math.exp(-t * 200.0) * strike
        out.append(v)
    return out


def reverb(samples, seconds, rate=RATE, tone_hz=1800.0, seed=7):
    """`samples` followed by a tail: a noise impulse answer that dies out over `seconds`,
    low-passed to `tone_hz` (a stone room), folded back in."""
    length = int(seconds * rate)
    noise = Noise(seed)
    room = LowPass()
    answer = [room.feed(noise.next(), tone_hz, rate) * math.exp(-3.0 * i / length)
              for i in range(0, length, TAP_STEP)]
    out = [0.0] * (len(samples) + length)
    # Every fourth sample of the source feeds every fourteenth of the answer: a sparse
    # convolution, quick enough in plain Python and dense enough for a tail.
    for i in range(0, len(samples), 4):
        s = samples[i]
        if abs(s) > 2e-3:
            for j, a in enumerate(answer):
                out[i + j * TAP_STEP] += s * a * 0.35
    for i, s in enumerate(samples):
        out[i] += s
    return out


def hum(hz, seconds, rate=RATE):
    out = []
    for i in range(int(seconds * rate)):
        t = i / rate
        v = (math.sin(2 * math.pi * hz * t) + 0.5 * math.sin(2 * math.pi * 2.76 * hz * t)
             + 0.3 * math.sin(2 * math.pi * 5.4 * hz * t))
        v *= (0.6 + 0.4 * math.sin(2 * math.pi * 3.0 * t)) * math.sin(math.pi * t / seconds)
        out.append(v)
    return out


def grind(seconds, rate=RATE):
    noise = Noise(0x1234ABCDEF567890)
    body = LowPass()
    out = []
    for i in range(int(seconds * rate)):
        t = i / rate
        cutoff = 120.0 + 500.0 * (t / seconds)
        v = body.feed(noise.next(), cutoff, rate) * 4.0
        v += 0.4 * math.sin(2 * math.pi * (40.0 + 30.0 * math.sin(2 * math.pi * 0.7 * t)) * t)
        env = min(1.0, t / 0.3) * math.exp(-max(0.0, t - seconds + 0.8) * 4.0)
        out.append(v * env)
    return out


def step_on_rock(rate=RATE):
    noise = Noise(0x0F1E2D3C4B5A6978)
    body = LowPass()
    grit = LowPass()
    out = []
    for i in range(int(0.14 * rate)):
        t = i / rate
        v = body.feed(noise.next(), 900.0, rate) * math.exp(-t * 45.0)
        v += grit.feed(noise.next(), 4000.0, rate) * math.exp(-t * 120.0) * 0.5
        out.append(v)
    return out


def drips(seconds, rate=RATE):
    """Water dripping in a cave: a few drops, each a short high ping with a tail."""
    noise = Noise(0x55AA55AA55AA55AA)
    out = [0.0] * int(seconds * rate)
    for n, at in enumerate([0.4, 1.9, 3.1, 5.2, 6.0, 8.3, 9.1]):
        hz = 1800.0 + noise.next() * 600.0
        start = int(at * rate)
        for i in range(int(0.5 * rate)):
            t = i / rate
            out[start + i] += math.sin(2 * math.pi * hz * t) * math.exp(-t * 14.0) * 0.6
            out[start + i] += (math.sin(2 * math.pi * hz * 2.76 * t)
                               * math.exp(-t * 30.0) * 0.2)
    return reverb(out, 1.2, rate, tone_hz=3000.0, seed=11)


def air(seconds, rate=RATE):
    noise = Noise(0x0102030405060708)
    bed = LowPass()
    out = []
    for i in range(int(seconds * rate)):
        t = i / rate
        v = bed.feed(noise.next(), 160.0, rate) * 3.0
        v *= 0.7 + 0.3 * math.sin(2 * math.pi * t / seconds * 2.0)
        edge = min(1.0, t / 1.5, (seconds - t) / 1.5)
        out.append(v * edge)
    return out


def drone(hz, seconds, rate=MUSIC_RATE, brightness=1.0):
    """A loop of a cave's music: low sines that beat slowly, a fifth over, a shimmer above."""
    out = []
    for i in range(int(seconds * rate)):
        t = i / rate
        phase = 2 * math.pi * t / seconds
        v = math.sin(2 * math.pi * hz * t) + math.sin(2 * math.pi * (hz * 1.003) * t)
        v += 0.6 * math.sin(2 * math.pi * hz * 1.5 * t + math.sin(phase) * 0.5)
        v += 0.25 * brightness * math.sin(2 * math.pi * hz * 3.0 * t) * (0.5 + 0.5 * math.sin(phase * 3))
        v += 0.12 * brightness * math.sin(2 * math.pi * hz * 4.5 * t) * (0.5 + 0.5 * math.sin(phase * 5 + 1.0))
        out.append(v * 0.3)
    return out


def write(name, samples, rate=RATE, title=""):
    peak = max((abs(s) for s in samples), default=0.0)
    scale = 0.85 / peak if peak > 0 else 1.0
    path = os.path.join(OUT, name)
    with wave.open(path, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        frames = bytearray()
        for s in samples:
            frames += struct.pack("<h", int(max(-1.0, min(1.0, s * scale)) * 32767))
        w.writeframes(bytes(frames))
    with open(path + ".license.json", "w", encoding="utf-8") as f:
        json.dump({"license": "CC0-1.0", "author": "The GameCraft project",
                   "source_url": SOURCE, "title": title or name}, f, indent=2)
        f.write("\n")
    return os.path.getsize(path)


def main():
    os.makedirs(OUT, exist_ok=True)
    hand = [(1.0, 2.4), (2.76, 4.0), (5.4, 7.0), (8.9, 12.0)]
    chime = [(0.5, 0.9), (1.0, 1.2), (2.0, 2.0), (2.76, 2.6), (5.4, 4.5)]
    sizes = {
        "bell-ring.wav": write("bell-ring.wav", bell(hand, 1200.0, 1.4), title="Hand bell"),
        "bell-tail-chamber.wav": write("bell-tail-chamber.wav", reverb(bell(hand, 1200.0, 1.0, strike=0.0), 2.6, tone_hz=1500.0), title="Hand bell, the tail in a chamber"),
        "bell-tail-tunnel.wav": write("bell-tail-tunnel.wav", reverb(bell(hand, 1200.0, 1.0, strike=0.0), 1.0, tone_hz=700.0, seed=9), title="Hand bell, the tail in a tunnel"),
        "chime-ring.wav": write("chime-ring.wav", bell(chime, 620.0, 3.4), title="Bronze chime"),
        "chime-hum.wav": write("chime-hum.wav", hum(220.0, 2.4), title="A chime humming"),
        "gate-open.wav": write("gate-open.wav", grind(2.6), title="Stone grinding aside"),
        "echo.wav": write("echo.wav", bell([(1.0, 10.0), (2.76, 16.0)], 900.0, 0.4, strike=0.0), title="An echo off wet stone"),
        "echo-tail-chamber.wav": write("echo-tail-chamber.wav", reverb(bell([(1.0, 10.0)], 700.0, 0.3, strike=0.0), 1.8, tone_hz=1200.0, seed=5), title="An echo, the tail in a chamber"),
        "echo-tail-tunnel.wav": write("echo-tail-tunnel.wav", reverb(bell([(1.0, 10.0)], 700.0, 0.3, strike=0.0), 0.7, tone_hz=600.0, seed=3), title="An echo, the tail in a tunnel"),
        "step-rock.wav": write("step-rock.wav", step_on_rock(), title="A footstep on rock"),
        "amb-drips.wav": write("amb-drips.wav", drips(10.0), title="Water dripping"),
        "amb-air.wav": write("amb-air.wav", air(10.0), title="The air of a tunnel"),
        "music-cave-dark.wav": write("music-cave-dark.wav", drone(55.0, 12.0), rate=MUSIC_RATE, title="Cave, dark"),
        "music-cave-found.wav": write("music-cave-found.wav", drone(65.4, 12.0, brightness=1.4), rate=MUSIC_RATE, title="Cave, a chime found"),
        "music-cave-open.wav": write("music-cave-open.wav", drone(82.4, 12.0, brightness=2.0), rate=MUSIC_RATE, title="Cave, the way out open"),
    }
    total = sum(sizes.values())
    for name, size in sizes.items():
        print(f"{name}: {size / 1024:.0f} KiB")
    print(f"total {total / 1024 / 1024:.2f} MiB")


if __name__ == "__main__":
    main()
