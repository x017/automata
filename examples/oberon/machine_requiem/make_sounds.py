#!/usr/bin/env python3
"""Synthesises Machine Requiem's sound effects into ``sounds/``.

    python examples/oberon/machine_requiem/make_sounds.py

No audio is recorded: each effect is a short shape of noise and tones
written as a plain 44.1 kHz mono WAV, so the game stays self-contained.
"""

import math
import os
import random
import struct
import wave

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "sounds")
RATE = 44100


def write(name, samples, volume=0.8):
    """Clamps and writes float samples (-1..1) as a 16-bit mono WAV."""
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, name)
    with wave.open(path, "w") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(RATE)
        frames = bytearray()
        for value in samples:
            value = max(-1.0, min(1.0, value * volume))
            frames += struct.pack("<h", int(value * 32767))
        wav.writeframes(bytes(frames))
    print(f"wrote {path}")


def noise(n, seed=1):
    rng = random.Random(seed)
    return [rng.uniform(-1.0, 1.0) for _ in range(n)]


def lowpassed(samples, k):
    """One-pole low pass; k in 0..1, smaller is darker."""
    out, value = [], 0.0
    for sample in samples:
        value += (sample - value) * k
        out.append(value)
    return out


def envelope(n, attack=0.01, decay=0.2, power=2.0):
    a = max(1, int(attack * RATE))
    out = []
    for i in range(n):
        if i < a:
            env = i / a
        else:
            env = max(0.0, 1.0 - (i - a) / max(1, int(decay * RATE))) ** power
        out.append(env)
    return out


def mix(a, b):
    return [x + y for x, y in zip(a, b)]


def tone(n, start, end, kind="sine"):
    """A frequency sweep from start to end Hz."""
    out, phase = [], 0.0
    for i in range(n):
        f = start + (end - start) * (i / n)
        phase += 2.0 * math.pi * f / RATE
        if kind == "square":
            out.append(1.0 if math.sin(phase) > 0 else -1.0)
        else:
            out.append(math.sin(phase))
    return out


def whoosh(duration=0.18, seed=3, cutoff=0.25):
    n = int(duration * RATE)
    body = lowpassed(noise(n, seed), cutoff)
    env = envelope(n, attack=0.03, decay=duration * 0.8, power=1.5)
    return [x * e for x, e in zip(body, env)]


def metallic(duration=0.25, base=880.0, seed=5):
    n = int(duration * RATE)
    body = lowpassed(noise(n, seed), 0.6)
    ring = tone(n, base, base * 0.6)
    env = envelope(n, attack=0.002, decay=duration * 0.6, power=2.5)
    return [(b * 0.6 + r * 0.5) * e for b, r, e in zip(body, ring, env)]


def boom(duration=0.7, seed=9):
    n = int(duration * RATE)
    body = lowpassed(noise(n, seed), 0.08)
    sub = tone(n, 110.0, 38.0)
    env = envelope(n, attack=0.004, decay=duration * 0.7, power=2.0)
    return [(b * 0.9 + s * 0.7) * e for b, s, e in zip(body, sub, env)]


def laser(duration=0.12):
    n = int(duration * RATE)
    sweep = tone(n, 1800.0, 400.0, kind="square")
    env = envelope(n, attack=0.001, decay=duration * 0.5, power=2.0)
    return [x * e for x, e in zip(sweep, env)]


def blip(duration=0.10):
    n = int(duration * RATE)
    sweep = tone(n, 300.0, 700.0)
    env = envelope(n, attack=0.002, decay=duration * 0.5, power=2.0)
    return [x * e for x, e in zip(sweep, env)]


def roar(duration=1.1):
    n = int(duration * RATE)
    body = lowpassed(noise(n, 21), 0.05)
    growl = tone(n, 70.0, 45.0, kind="square")
    wobble = [0.5 + 0.5 * math.sin(i / RATE * 30.0) for i in range(n)]
    env = envelope(n, attack=0.08, decay=duration * 0.8, power=1.2)
    return [(b * 0.8 + g * 0.25 * w) * e
            for b, g, w, e in zip(body, growl, wobble, env)]


def main():
    write("swing.wav", whoosh(0.16, seed=3, cutoff=0.18), 0.5)
    write("slash.wav", metallic(0.22, 980.0), 0.55)
    write("heavy.wav", mix(metallic(0.26, 620.0, seed=6), boom(0.26, seed=7)), 0.7)
    write("pod.wav", laser(0.11), 0.45)
    write("dodge.wav", whoosh(0.20, seed=11, cutoff=0.35), 0.5)
    write("jump.wav", blip(0.09), 0.35)
    write("explode.wav", boom(0.55, seed=13), 0.75)
    write("boss_roar.wav", roar(1.1), 0.8)
    write("boss_die.wav", boom(1.4, seed=17), 0.9)
    write("slam.wav", boom(0.5, seed=19), 0.85)


if __name__ == "__main__":
    main()
