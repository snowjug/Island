"""The sound of docs/show.py, made from scratch: a quiet bed at 100 beats a minute and a small noise for what happens on screen."""
import wave
import numpy as np

SR = 48000
BAR = 2.4
rng = np.random.default_rng(3)
CLICKS = [2.35, 10.0, 12.2, 13.5, 15.3, 16.75, 17.75, 20.7, 21.6, 22.5, 25.45, 27.1]
CHORDS = [(41, (57, 60, 64, 67)), (45, (55, 60, 64, 67)), (36, (55, 59, 64, 67)), (43, (55, 59, 62, 69))]
hz = lambda n: 440 * 2 ** ((n - 69) / 12)


def filtered(x, low=None, high=None):
    """Gentle slopes, done on the spectrum."""
    f = np.fft.rfftfreq(len(x), 1 / SR)
    g = np.ones_like(f)
    if low:
        g /= np.sqrt(1 + (f / low) ** 4)
    if high:
        g *= (f / high) ** 2 / np.sqrt(1 + (f / high) ** 4)
    return np.fft.irfft(np.fft.rfft(x) * g, len(x))


def reverb(x, seconds=2.2):
    n = int(seconds * SR)
    out = []
    for c in x:
        r = filtered(rng.standard_normal(n) * np.exp(-np.arange(n) / SR * 6.9 / seconds), 5200, 220)
        m = 1 << int(np.ceil(np.log2(len(c) + n)))
        y = np.fft.irfft(np.fft.rfft(c, m) * np.fft.rfft(r / np.sqrt((r ** 2).sum()), m), m)
        out.append(y[:len(c)])
    return np.array(out)


def turning():
    """When the ring passes a minute mark: the same spring as on screen."""
    out, v, s, last = [], 25.0, 0.0, 25
    w, dt, t = 2 * np.pi / 0.75, 1 / 480, 17.8
    while t < 20.0:
        s += (w * w * ((50 if t < 18.9 else 10) - v) - 2 * w * s) * dt
        v += s * dt
        t += dt
        if int(v) // 2 != last // 2 and (not out or t - out[-1] > 0.028):
            out.append(t)
        last = int(v)
    return out


def write(path, length):
    n = int(length * SR)
    dry, wet = np.zeros((2, n)), np.zeros((2, n))

    def put(to, at, x, gain, pan=0.0):
        i = int(at * SR)
        if i < 0:
            x, i = x[-i:], 0
        x = x[:max(n - i, 0)]
        to[0, i:i + len(x)] += x * gain * np.sqrt((1 - pan) / 2)
        to[1, i:i + len(x)] += x * gain * np.sqrt((1 + pan) / 2)

    time = lambda s: np.arange(int(s * SR)) / SR
    bars = int(round(length / BAR))
    for b in range(bars):
        bass, notes = CHORDS[b % 4] if b < bars - 1 else CHORDS[2]
        at = b * BAR
        # soft pad: a few harmonics, slightly apart left and right
        t = time(BAR + 1.0)
        shape = np.minimum(t / 0.5, 1) * np.clip((BAR + 1.0 - t) / 1.0, 0, 1)
        for k in notes:
            for side in (-1, 1):
                f = hz(k) * (1 + side * 0.0016)
                x = sum(np.sin(2 * np.pi * f * h * t + h * side) / h ** 2.1 for h in (1, 2, 3, 4))
                put(wet, at, x * shape * (1 + 0.12 * np.sin(2 * np.pi * 0.4 * (t + at))), 0.030, side * 0.7)
        if b >= 1:
            t = time(0.62)
            for beat, g in ((0, 1), (1.5, 0.6), (2.5, 0.75)) if b < bars - 1 else ((0, 1),):
                f = hz(bass)
                put(dry, at + beat * 0.6, (np.sin(2 * np.pi * f * t) + 0.25 * np.sin(4 * np.pi * f * t)) * np.exp(-t * 4.2) * np.minimum(t / 0.008, 1), 0.17 * g)
        # a light arpeggio, resting where the pictures ask for it
        if b < bars - 1:
            steps = [0, 2, 1, 3, 2, 1, 3, 2]
            for i, s in enumerate(steps):
                if b == 0 and i < 2 or (b * 5 + i * 3) % 7 == 0:
                    continue
                t = time(0.9)
                f = hz(notes[s] + 12)
                x = (np.sin(2 * np.pi * f * t) + 0.35 * np.sin(4 * np.pi * f * t) * np.exp(-t * 9) + 0.1 * np.sin(6 * np.pi * f * t) * np.exp(-t * 16)) * np.exp(-t * 5.5) * np.minimum(t / 0.004, 1)
                g = 0.034 * (1.15 if i % 2 == 0 else 0.8)
                for echo in range(3):
                    put(wet if echo else dry, at + 0.3 * i + 0.45 * echo, x, g * 0.45 ** echo, (0.35 if (i + echo) % 2 else -0.35))
        if 2 <= b < bars - 2:
            for i in range(4):
                t = time(0.3)
                put(dry, at + 0.6 * i, np.sin(2 * np.pi * (46 * t + 70 / 30 * (1 - np.exp(-t * 30)))) * np.exp(-t * 13), 0.16 if i % 2 == 0 else 0.10)
                t = time(0.07)
                put(dry, at + 0.6 * i + 0.3, filtered(rng.standard_normal(len(t)), None, 7000) * np.exp(-t * 70), 0.020, 0.2)

    def click(at, g=1.0):
        t = time(0.05)
        put(dry, at, filtered(rng.standard_normal(len(t)) * np.exp(-t * 420), 6500, 900) + 0.4 * np.sin(2 * np.pi * 1500 * t) * np.exp(-t * 260), 0.17 * g)
        put(dry, at + 0.075, filtered(rng.standard_normal(len(t)) * np.exp(-t * 520), 7500, 1500), 0.07 * g)

    def whoosh(at, long, g, a=0.0, b=0.0):
        t = time(long)
        x = rng.standard_normal(len(t))
        dark, bright = filtered(x, 700, 150), filtered(x, 3200, 500)
        k = t / long
        put(wet, at, dark * np.sin(np.pi * k) ** 2 * 0.55 * g * 0.2, np.sqrt(0.5), 0)
        env = np.sin(np.pi * k ** 0.7) ** 2.4
        for half, pan in ((1 - k, a), (k, b)):
            put(dry, at, bright * env * half, 0.05 * g, pan)

    def bell(at, notes, g, gap=0.09):
        for i, k in enumerate(notes):
            t = time(1.3)
            f = hz(k)
            x = (np.sin(2 * np.pi * f * t) + 0.3 * np.sin(2 * np.pi * f * 2.76 * t) * np.exp(-t * 14)) * np.exp(-t * 5) * np.minimum(t / 0.003, 1)
            put(dry, at + gap * i, x, g * 0.6)
            put(wet, at + gap * i, x, g * 0.5)

    def drop(at, g=1.0, up=False):
        """The glass opening or closing: a soft, round note that bends."""
        t = time(0.28)
        f0, f1 = (210, 330) if up else (330, 190)
        put(dry, at, np.sin(2 * np.pi * (f1 * t + (f0 - f1) / 16 * (1 - np.exp(-t * 16)))) * np.exp(-t * 13) * np.minimum(t / 0.006, 1), 0.12 * g)

    for at in CLICKS:
        click(at)
    bell(0.0, (76, 81), 0.085)                      # it needs you
    bell(2.45, (79, 84), 0.055, 0.07)               # allowed
    bell(5.8, (72, 76, 79), 0.07)                   # finished
    for at, up in ((2.5, False), (7.35, True), (10.0, True), (12.25, True), (28.6, False)):
        drop(at, up=up)
    whoosh(9.7, 0.8, 0.5); whoosh(16.9, 0.9, 0.6); whoosh(20.9, 0.8, 0.5); whoosh(21.7, 0.8, 0.5); whoosh(28.5, 1.3, 1.1)
    whoosh(14.3, 0.45, 1.5, 0.0, 0.9); whoosh(15.5, 0.4, 1.5, 0.0, -0.9)
    for i, at in enumerate(turning()):
        t = time(0.03)
        put(dry, at, np.sin(2 * np.pi * (2300 + 60 * (i % 2)) * t) * np.exp(-t * 330) + 0.5 * rng.standard_normal(len(t)) * np.exp(-t * 900), 0.05)
    t = time(0.35)                                  # the bar stretches, then lets go
    put(dry, 22.95, np.sin(2 * np.pi * (180 * t + 160 * t * t)) * np.sin(np.pi * t / 0.35) ** 2, 0.06)
    bell(30.0, (72, 79, 84), 0.075, 0.12)

    # long notes pile up in the reverb: it goes in low, so that the small noises stay in front
    mix = dry + 0.10 * reverb(wet + 0.25 * dry) + 0.50 * wet
    k = np.arange(n) / SR
    mix *= np.minimum(k / 0.02, 1) * np.clip((length - k) / 2.2, 0, 1) ** 1.3
    mix = np.array([filtered(c, 15000, 32) for c in mix])
    mix = np.tanh(mix / np.abs(mix).max() * 1.3) / np.tanh(1.3) * 0.80
    with wave.open(path, "wb") as f:
        f.setnchannels(2); f.setsampwidth(2); f.setframerate(SR)
        f.writeframes((mix.T * 32767).astype("<i2").tobytes())
