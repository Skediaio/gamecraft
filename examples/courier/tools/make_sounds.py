#!/usr/bin/env python3
"""Makes the sounds of the Courier pack: PCM WAV files, standard library only.

    python3 examples/courier/tools/make_sounds.py

Writes assets/audio/*.wav (and their licence records, CC0) under this tool's pack. Every sound
is summed from sines and a seeded noise, so the same bytes come out every time: a footstep on
cobblestones, the rustle of a parcel picked up, its knock on a doorstep, a sigh for one lost,
the watch's whistle when it catches the courier, a chime for a won shift and a low drone for a
lost one, and the town's air with a few birds. Plain and synthetic on purpose: they stand in
until a pack brings recorded ones.
"""

import json
import math
import os
import struct
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "project", "assets", "audio")
RATE = 44100
AMBIENCE_RATE = 22050   # the long loop of the air is half that, as a music track is
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/"
          "examples/courier/tools/make_sounds.py")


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


def tone(hz, seconds, decay, rate=RATE, attack=0.002):
    """A sine of `hz` that fades at `decay` per second, with a short attack."""
    out = []
    for i in range(int(seconds * rate)):
        t = i / rate
        v = math.sin(2 * math.pi * hz * t) * math.exp(-t * decay)
        out.append(v * min(1.0, t / attack))
    return out


def mix(*tracks):
    """Sums tracks of different lengths into one."""
    out = [0.0] * max(len(t) for t in tracks)
    for track in tracks:
        for i, v in enumerate(track):
            out[i] += v
    return out


def shifted(track, seconds, rate=RATE):
    return [0.0] * int(seconds * rate) + track


def step_on_cobble(rate=RATE):
    """A footstep on cobblestones: a low body with a short click of grit."""
    noise = Noise(0x0F1E2D3C4B5A6978)
    body = LowPass()
    grit = LowPass()
    out = []
    for i in range(int(0.12 * rate)):
        t = i / rate
        v = body.feed(noise.next(), 700.0, rate) * math.exp(-t * 50.0)
        v += grit.feed(noise.next(), 3500.0, rate) * math.exp(-t * 160.0) * 0.6
        out.append(v)
    return out


def rustle(rate=RATE):
    """Paper and string: crackling noise, swelling and dying within a third of a second."""
    noise = Noise(0x2545F4914F6CDD1D)
    band = LowPass()
    out = []
    for i in range(int(0.35 * rate)):
        t = i / rate
        crackle = noise.next() if noise.next() > 0.3 else 0.0
        v = band.feed(crackle, 2600.0, rate)
        v *= math.sin(math.pi * t / 0.35) ** 2
        out.append(v)
    return out


def knock(rate=RATE):
    """A parcel set down on a stone doorstep: a wooden thud with a short ring."""
    noise = Noise(0x1616161616161616)
    thud = LowPass()
    out = []
    for i in range(int(0.4 * rate)):
        t = i / rate
        v = thud.feed(noise.next(), 400.0, rate) * math.exp(-t * 40.0)
        out.append(v)
    return mix(out, [v * 0.25 for v in tone(190.0, 0.4, 30.0, rate)],
               [v * 0.12 for v in tone(520.0, 0.15, 50.0, rate)])


def sigh(rate=RATE):
    """A parcel lost: a soft tone falling a fifth."""
    out = []
    phase = 0.0
    for i in range(int(0.7 * rate)):
        t = i / rate
        hz = 440.0 - 150.0 * min(1.0, t / 0.5)
        phase += 2 * math.pi * hz / rate
        v = math.sin(phase) * math.exp(-t * 5.0) * 0.5
        out.append(v)
    return out


def whistle(rate=RATE):
    """The watch's whistle: two shrill notes, each with a tremolo, a breath between them."""
    def note(hz, seconds):
        out = []
        for i in range(int(seconds * rate)):
            t = i / rate
            tremolo = 0.75 + 0.25 * math.sin(2 * math.pi * 22.0 * t)
            edge = min(1.0, t / 0.02, (seconds - t) / 0.05)
            out.append(math.sin(2 * math.pi * hz * t) * tremolo * edge)
        return out
    return mix(note(2100.0, 0.28), shifted(note(2600.0, 0.45), 0.34))


def chime(rate=RATE):
    """A won shift: three notes rising, each a bell of three partials."""
    notes = []
    for k, hz in enumerate([523.25, 659.25, 783.99]):
        notes.append(shifted(mix(tone(hz, 1.2, 4.0, rate),
                                 [v * 0.4 for v in tone(hz * 2.76, 0.8, 8.0, rate)],
                                 [v * 0.2 for v in tone(hz * 5.4, 0.4, 14.0, rate)]), 0.22 * k))
    return mix(*notes)


def drone(rate=RATE):
    """A lost shift: a low tone sinking a minor third, with a slow beat under it."""
    out = []
    phase = 0.0
    for i in range(int(1.8 * rate)):
        t = i / rate
        hz = 130.81 - 10.0 * min(1.0, t / 1.4)
        phase += 2 * math.pi * hz / rate
        v = math.sin(phase)
        v += 0.5 * math.sin(2 * math.pi * (hz - 1.5) * t)
        edge = min(1.0, t / 0.05, (1.8 - t) / 0.6)
        out.append(v * 0.5 * edge)
    return out


def town(seconds, rate=RATE):
    """The town's air: a soft wind with a few birds far away."""
    noise = Noise(0x0102030405060708)
    wind = LowPass()
    out = [0.0] * int(seconds * rate)
    for i in range(len(out)):
        t = i / rate
        v = wind.feed(noise.next(), 240.0, rate) * 2.2
        v *= 0.7 + 0.3 * math.sin(2 * math.pi * t / seconds * 3.0)
        edge = min(1.0, t / 2.0, (seconds - t) / 2.0)
        out[i] = v * edge
    bird = Noise(0x55AA55AA55AA55AA)
    for at in [1.8, 5.1, 6.3, 9.7, 12.2, 13.0, 13.8]:
        hz = 2400.0 + bird.next() * 500.0
        start = int(at * rate)
        for i in range(int(0.18 * rate)):
            t = i / rate
            sweep = hz * (1.0 + 0.25 * math.sin(2 * math.pi * 18.0 * t))
            out[start + i] += (math.sin(2 * math.pi * sweep * t)
                               * math.exp(-((t - 0.06) / 0.05) ** 2) * 0.12)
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
    for name, samples, title in [
        ("step-cobble.wav", step_on_cobble(), "Footstep on cobblestones"),
        ("parcel-pick.wav", rustle(), "A parcel picked up"),
        ("parcel-drop.wav", knock(), "A parcel set down on a doorstep"),
        ("parcel-lost.wav", sigh(), "A parcel lost"),
        ("caught.wav", whistle(), "The watch's whistle"),
        ("win.wav", chime(), "A won shift"),
        ("lose.wav", drone(), "A lost shift"),
        ("amb-town.wav", town(16.0, AMBIENCE_RATE), "The town's air"),
    ]:
        rate = AMBIENCE_RATE if name == "amb-town.wav" else RATE
        print(f"{name}: {write(name, samples, rate, title=title)} bytes")


if __name__ == "__main__":
    main()
