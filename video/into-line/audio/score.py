"""python score.py -> mix.wav   Original score and effects for Into Line, all synthesised here.

120 BPM, one bar = 2 s. While the pile is a mess every slat that lands plays a clashing note off the
beat. At the drop the same notes line up on the grid. The chords stay unresolved until "done."
Picture times come from cues_*.json, which the shots write themselves."""
import functools, json, os
import numpy as np
from scipy.signal import butter, sosfilt, fftconvolve
from scipy.ndimage import maximum_filter1d, uniform_filter1d
from scipy.io import wavfile

HERE = os.path.dirname(os.path.abspath(__file__))
SR, DUR = 48000, 38.0
N = int(SR * DUR)
rng = np.random.default_rng(12)
Q = {n: json.load(open(os.path.join(HERE, f"cues_{n}.json"))) for n in ("pile", "stacks", "weeks")}
SAME, STACK, ASK, WEEK = 10.0, 14.0, 18.0, 26.0

hz = lambda m: 440 * 2 ** ((m - 69) / 12)
tt = lambda d: np.arange(int(d * SR)) / SR
noise = lambda d: rng.standard_normal(int(d * SR))
def filt(x, kind, f, order=2): return sosfilt(butter(order, f, kind, fs=SR, output="sos"), x)
lo = lambda x, f, o=2: filt(x, "low", f, o)
hi = lambda x, f, o=2: filt(x, "high", f, o)
band = lambda x, a, b, o=2: filt(x, "band", [a, b], o)
def env(t, a, d): return np.minimum(1, t / max(a, 1e-4)) * np.exp(-np.maximum(0, t - a) / d)
unit = lambda x: x / (np.abs(x).max() + 1e-9)

class Bus:
    def __init__(s): s.x = np.zeros((2, N + 4 * SR))
    def add(s, y, t, g=1.0, pan=0.0):
        """y is mono or (left, right); t is where it starts."""
        y = np.atleast_2d(y); i = int(round(t * SR))
        if i < 0: y = y[:, -i:]; i = 0
        y = y[:, :s.x.shape[1] - i]
        a = (pan + 1) * np.pi / 4
        s.x[0, i:i + y.shape[1]] += y[0] * g * np.cos(a) * 1.414
        s.x[1, i:i + y.shape[1]] += y[-1] * g * np.sin(a) * 1.414
    def hit(s, y, t, g=1.0, pan=0.0):
        """Same, but t is where the sound's own peak lands."""
        y = unit(np.asarray(y)); s.add(y, t - np.abs(np.atleast_2d(y)).max(0).argmax() / SR, g, pan)

drums, bass, keys, pads, fx, room = (Bus() for _ in range(6))

# ---------------------------------------------------------------- instruments
def kick(d=0.42):
    t = tt(d); f = 47 + 120 * np.exp(-t / 0.028)
    return np.sin(2 * np.pi * np.cumsum(f) / SR) * env(t, 0.001, 0.13) + 0.12 * hi(noise(d), 2500) * np.exp(-t / 0.004)
def clap():
    t = tt(0.3); e = sum(np.exp(-np.maximum(0, t - o) / 0.007) * (t >= o) for o in (0, .011, .021)) + 1.3 * np.exp(-np.maximum(0, t - .03) / 0.07) * (t >= .03)
    return band(noise(0.3), 900, 5200) * e
def hat(d=0.03): t = tt(0.16); return hi(noise(0.16), 7500) * env(t, 0.001, d)
def wood(m, d=0.34, hard=1.0):
    """A struck wooden bar: the film's one instrument."""
    t = tt(d * 4); f = hz(m)
    y = np.sin(2 * np.pi * f * t) * env(t, 0.002, d) + 0.32 * hard * np.sin(2 * np.pi * f * 3.93 * t) * env(t, 0.001, d * 0.22)
    y += 0.12 * hard * np.sin(2 * np.pi * f * 9.2 * t) * env(t, 0.001, d * 0.06) + 0.05 * hard * band(noise(d * 4), 700, 4000) * np.exp(-t / 0.006)
    return y
@functools.lru_cache(None)
def saws(m, d, bright, cents=0, decay=0.0):
    """Additive saw; `bright` sets how many partials speak, `decay` closes it like a filter."""
    t = tt(d); f = hz(m) * 2 ** (cents / 1200); y = np.zeros_like(t); ph = rng.uniform(0, 6.28)
    for n in range(1, min(40, int(9000 / f)) + 1):
        y += np.sin(2 * np.pi * f * n * t + ph * n) / n * np.exp(-(n - 1) / bright - (n - 1) * decay * t)
    return y
def pad(ms, d, bright=4.0, att=0.25, rel=0.5):
    t = tt(d + rel); e = np.minimum(1, t / att) * np.where(t > d, np.exp(-(t - d) / (rel / 4)), 1)
    return np.stack([sum(saws(m, d + rel, bright, c) for m in ms for c in cs) for cs in ((-7, 3), (-3, 7))]) * e / len(ms)
def stab(ms, d=0.5):
    t = tt(d); return np.stack([sum(saws(m, d, 9, c, 5.0) for m in ms for c in cs) for cs in ((-8, 4), (-4, 8))]) * env(t, 0.003, 0.17) / len(ms)
def bassnote(m, d):
    t = tt(d); e = env(t, 0.005, 0.5) * np.clip((d - t) / 0.02, 0, 1)
    return (0.9 * np.sin(2 * np.pi * hz(m) * t) + 0.45 * saws(m, d, 4, 0, 6)) * e

def paper(size=1.0, thump=0.0):
    """A sheet slapped down: crackled noise, and a table under it if it is heavy."""
    d = 0.10 + 0.10 * size; t = tt(d); c = np.abs(lo(noise(d), 260)); c = 0.4 + c / c.max()
    y = unit(band(noise(d), 500 + 500 / size, 6500) * c * env(t, 0.0015, 0.018 + 0.02 * size))
    if thump:
        t2 = tt(0.4); b = np.sin(2 * np.pi * np.cumsum(52 + 90 * np.exp(-t2 / 0.03)) / SR) * env(t2, 0.002, 0.09)
        b[:len(y)] += 0.55 * y / thump; y = b
    return y
def click(f=2100, d=0.007):
    t = tt(0.05); return np.sin(2 * np.pi * f * t) * env(t, 0.0004, d) + 0.5 * hi(noise(0.05), 3000) * env(t, 0.0003, 0.003)
def press():
    y = np.zeros(int(0.16 * SR)); a, b = click(1500, 0.006), click(2600, 0.004) * 0.55
    y[:len(a)] += a; o = int(0.062 * SR); y[o:o + len(b)] += b; return y
def whoosh(d, peak=0.7, a=300, b=4000, sharp=2.2):
    """Air going past: a band that opens to the peak, then falls away."""
    n = int(d * SR); p = np.linspace(0, 1, n); e = np.where(p < peak, (p / peak) ** sharp, np.clip((1 - p) / (1 - peak), 0, 1) ** 1.6)
    x = noise(d); k = 14; out = np.zeros(n); cs = np.geomspace(a, b, k); pos = e * (k - 1)
    for i, c in enumerate(cs): out += band(x, c * 0.75, c * 1.33, 1) * np.clip(1 - np.abs(pos - i) / 1.6, 0, 1)
    return out * e
def boom(d=1.6, f=41):
    t = tt(d); return np.sin(2 * np.pi * np.cumsum(f + 70 * np.exp(-t / 0.05)) / SR) * env(t, 0.003, 0.42) + 0.25 * lo(noise(d), 500) * env(t, 0.002, 0.09)
def bell(m, d=1.2):
    t = tt(d * 2.5); f = hz(m); return sum(a * np.sin(2 * np.pi * f * r * t) * env(t, 0.003, d * q) for r, a, q in ((1, 1, 1), (2, .4, .6), (3.01, .16, .35), (5.4, .06, .12)))

# ---------------------------------------------------------------- 0-8 s: the pile
CLASH = [50, 51, 56, 57, 61, 62, 63, 68, 69, 74, 75, 80]
for f, x, slam in sorted(Q["pile"]["land"]):
    t, p = max(0.03, f / 60), float(np.clip((x - 960) / 1100, -0.8, 0.8))
    if slam:
        fx.hit(paper(1.5, 1.0), t, 0.52, p * 0.4); keys.hit(wood(rng.choice(CLASH[:5]), 0.4), t, 0.18, p)
    else:
        fx.hit(paper(rng.uniform(0.5, 1.0)), t, rng.uniform(0.10, 0.18), p); keys.hit(wood(rng.choice(CLASH), 0.16), t, rng.uniform(0.05, 0.12), p)
mess = pad([38, 45, 50, 51], 5.97, 3.0, 2.5, 0.06)
pads.add(mess * np.linspace(0, 1, mess.shape[1]) ** 1.7, 0, 0.30)
for k in range(24): bass.add(bassnote(26 + 12 * (k % 2 == 1), 0.2), k * 0.25, 0.10 + 0.30 * (k / 24) ** 1.3)
for k in range(8, 24): drums.hit(hat(0.012), k * 0.25, 0.02 + 0.08 * (k - 8) / 16)
fx.add(whoosh(2.4, 0.98, 250, 5200, 2.8), 3.62, 0.24)
# the message box shoves the pile open: the noise stops, and there is room to speak
fx.hit(whoosh(0.5, 0.25, 200, 1800, 1.0), 6.05, 0.34); fx.hit(boom(0.9, 46), 6.03, 0.50)
pads.add(pad([50, 57, 64], 1.55, 2.0, 0.3, 0.12), 6.1, 0.15)
for w, m in zip(Q["pile"]["words"], (62, 64, 65, 69, 72, 76)):
    keys.hit(wood(m, 0.2, 0.7), w / 60 + 0.02, 0.20); room.hit(wood(m, 0.2, 0.4), w / 60 + 0.02, 0.10)
fx.add(unit(press()), 449 / 60 + 0.01, 0.42)
fx.hit(whoosh(0.34, 0.8, 500, 7000, 1.6), 7.80, 0.22)          # the box closes to a line, then nothing

# ---------------------------------------------------------------- chords, one bar each unless said
#        start  len  root  voices             what is on screen
BARS = [( 8.0, 2.0, 38, [57, 60, 64, 65]),  # Dm9   the rows line up
        (10.0, 2.5, 34, [58, 62, 65, 69]),  # Bbmaj7 same day, same shop
        (12.5, 1.5, 36, [58, 60, 65, 67]),  # C7sus twice
        (14.0, 2.0, 38, [57, 60, 64, 65]),  # Dm9   stacks
        (16.0, 2.0, 31, [58, 62, 65, 69]),  # Gm9
        (18.0, 2.0, 34, [57, 60, 62, 65]),  # Bbmaj9 the report
        (20.0, 2.0, 36, [57, 60, 62, 67]),  # C6
        (26.0, 2.0, 29, [57, 60, 64, 69]),  # Fmaj7 sent
        (28.0, 2.0, 28, [55, 60, 64, 67]),  # C/E   week, week, week
        (30.0, 1.0, 26, [57, 60, 65, 69]),  # Dm7   all year
        (31.0, 1.0, 36, [58, 60, 65, 70])]  # C7sus gathering
def arp(ms): return [ms[0] + 12, ms[2] + 12, ms[1] + 12, ms[3] + 12, ms[2] + 12, ms[1] + 24, ms[3] + 12, ms[2] + 12]
kicks = []
def beat(t0, t1, snare=True, hats=1.0, skip=()):
    for k in range(int(round((t1 - t0) * 2))):
        t = t0 + k * 0.5
        if t in skip: continue
        drums.hit(kick(), t + 0.004, 0.80); kicks.append(t)
        if snare and k % 2: drums.hit(clap(), t + 0.012, 0.36); room.hit(clap(), t + 0.012, 0.10)
        for j, g in enumerate((0.05, 0.08, 0.22, 0.08)):
            drums.hit(hat(0.035 if j == 2 else 0.012), t + j * 0.125, g * hats, 0.25 * (-1) ** j)
for t0, d, root, ms in BARS:
    late = t0 >= 26
    pads.add(pad(ms, d - 0.04, 5.5 if late else 4.2, 0.04, 0.22), t0, 0.26 if late else 0.20)
    steps = int(round(d * 4))
    if 10 <= t0 < 14:                                            # stop-time: one chord per hit, then air
        for h in ((10.0, 11.25) if t0 == 10 else (12.5,)): bass.add(bassnote(root, 0.7), h, 0.55); keys.add(stab(ms, 0.9), h, 0.30); room.add(stab(ms, 0.9), h, 0.16)
        continue
    for k in range(steps):                                       # bass pushes on the off-beats
        bass.add(bassnote(root + (12 if k % 4 == 3 else 0), 0.23), t0 + k * 0.25, 0.42 if k % 2 else 0.30)
    for k in (0, 3, 6, 10, 13)[:3 if d < 1.9 else 5]:
        if k * 0.125 < d: keys.add(stab([m + 12 * (late and i == 3) for i, m in enumerate(ms)]), t0 + k * 0.125, 0.17 if k else 0.24)
    quiet = 18 <= t0 < 22
    for k in range(int(round(d * 8))):                           # the pile's notes, now in order
        m = arp(ms)[k % 8]; g = (0.055 if quiet else 0.12) * (1.25 if k % 4 == 0 else 1)
        keys.add(wood(m, 0.13, 0.8), t0 + k * 0.125, g, 0.55 * (-1) ** k); room.add(wood(m, 0.13, 0.5), t0 + k * 0.125, g * 0.35, -0.5 * (-1) ** k)
beat(8.0, 10.0);  beat(14.0, 18.0); beat(18.0, 21.5, True, 0.7)
beat(26.0, 31.5, True, 1.15)
for k in range(8): drums.hit(clap(), 31.0 + k * 0.125 * (1 if k < 4 else 1), 0.07 + 0.022 * k)

# drop 1: the line snaps, rows fall in either side of it
fx.hit(boom(1.5), 8.005, 0.95); fx.hit(paper(1.6, 0.8), 8.0, 0.4)
for f, k in Q["pile"]["line"][1:]:
    for s in (-1, 1): fx.hit(paper(0.4), f / 60, 0.16 * 0.95 ** k, 0.1 * s + 0.045 * k * s)
fx.add(whoosh(0.62, 0.92, 200, 4500, 2.4), 9.42, 0.42)
# same day, same shop, same charge. Twice.
for k in range(16, 32): drums.hit(hat(0.012), 6 + k * 0.25, 0.10 if k % 2 else 0.05, 0.2)
for k in range(8): drums.hit(clap(), 13.5 + k * 0.0625, 0.04 + 0.02 * k)
for t, g in ((10.0, .7), (11.25, .7), (12.5, .8)):
    fx.hit(paper(1.6, 0.9), t + 0.03, g); drums.hit(kick(), t + 0.004, 0.75); kicks.append(t)
for t in (11.05, 12.3): fx.add(whoosh(0.24, 0.85, 500, 5000, 1.5), t - 0.02, 0.18)
fx.hit(paper(0.8), 12.60, 0.34, 0.3)
for j, t in enumerate((12.93, 13.055)): keys.hit(wood(77, 0.25), t, 0.34, 0.35 * (-1) ** j); room.hit(wood(77, 0.25), t, 0.16)
fx.add(whoosh(0.55, 0.6, 250, 2600, 1.6), 13.4, 0.26)
# every dollar in its place: each category has its own note, and the slab's size is its weight
SCALE = [50, 53, 57, 60, 62, 65, 67, 69, 72, 74]
top = max(c for _, _, c in Q["stacks"]["land"])
for f, c, cents in Q["stacks"]["land"]:
    w = (cents / top) ** 0.5; t = STACK + f / 60
    fx.hit(paper(0.4 + 0.8 * w, 1.0 if w > 0.7 else 0), t, 0.08 + 0.22 * w, -0.6 + 0.13 * c)
for c, f in enumerate(Q["stacks"]["done"]): keys.hit(wood(SCALE[c] + 12, 0.28), STACK + f / 60, 0.20, -0.5 + 0.11 * c)
fx.add(whoosh(0.72, 0.96, 180, 4800, 2.6), 17.29, 0.42)
# the report
fx.hit(boom(0.8, 48), 18.01, 0.40)
t = 0.0; k = 0
while t < 0.80: fx.hit(click(1700 + 40 * k, 0.004), ASK + t, 0.12); t += 0.028 + 0.055 * (t / 0.8) ** 2; k += 1
fx.hit(wood(81, 0.3), ASK + 0.82, 0.22); fx.add(whoosh(0.6, 0.45, 220, 2000, 1.3), ASK + 0.84, 0.16)
for k in range(6): fx.hit(paper(0.35), ASK + 1.22 + k * 0.14, 0.12, -0.2)
fx.add(whoosh(0.55, 0.5, 250, 2200, 1.3), ASK + 2.02, 0.16)
for k in range(11): fx.hit(click(rng.uniform(900, 1300), 0.005), ASK + 2.44 + k * 0.048, rng.uniform(0.16, 0.24), rng.uniform(-.2, .2))
fx.add(unit(press()), ASK + 3.10, 0.42); fx.add(whoosh(0.3, 0.6, 400, 2500, 1.2), ASK + 3.34, 0.14)
fx.add(whoosh(0.46, 0.93, 250, 6500, 2.6), ASK + 3.56, 0.5)

# ---------------------------------------------------------------- 22-26 s: it stops, and asks
fx.hit(boom(1.8, 38), 22.10, 0.95); fx.hit(paper(1.2, 0.7), 22.10, 0.30); room.hit(boom(0.5, 60), 22.10, 0.25)
t = tt(3.55); hold = pad([45, 52, 57, 59], 3.5, 1.6, 1.4, 0.05)
pads.add(hold, 22.45, 0.15)
fx.add(whoosh(0.6, 0.55, 180, 1200, 1.2), 22.48, 0.12)
for t0, m in ((23.22, 69), (23.40, 71), (23.58, 76)): keys.hit(bell(m, 0.8), t0, 0.11); room.hit(bell(m, 0.8), t0, 0.12)
for t0 in (22.5, 23.5, 24.5, 25.0): drums.hit(kick(0.3), t0, 0.16); drums.hit(kick(0.3), t0 + 0.17, 0.10)
fx.add(unit(press()), 25.565, 0.60)
fx.add(whoosh(0.40, 0.97, 200, 7000, 2.4), 25.59, 0.46)

# ---------------------------------------------------------------- 26-38 s: sent, every week, done
fx.hit(boom(1.9), 26.005, 1.0); fx.add(whoosh(0.7, 0.12, 300, 6000, 1.0), 25.97, 0.30)
for k, m in enumerate((72, 76, 81)): keys.hit(bell(m, 0.9), 26.0 + 0.09 * k, 0.13); room.hit(bell(m, 0.9), 26.0 + 0.09 * k, 0.12)
fx.add(whoosh(0.5, 0.5, 300, 2600, 1.3), WEEK + 74 / 60, 0.20)
for k in range(12): fx.hit(paper(0.35), WEEK + (87 + 2 * k) / 60, 0.10, -0.7 + 0.12 * k)
def ratchet(g): y = np.zeros(int(0.12 * SR)); a = click(1250, 0.009); b = click(760, 0.02); y[:len(a)] += a * 0.6; o = int(0.018 * SR); y[o:o + len(b)] += b; return y * g
PENTA = [65, 67, 69, 72, 74, 77, 79, 81, 84, 86, 89]
for i, f in enumerate(Q["weeks"]["tick"][1:]):
    t = WEEK + f / 60; slow = i < 3
    fx.hit(ratchet(1), t, 0.46 if slow else 0.15, 0 if slow else 0.6 * np.sin(i / 48 * 6.28))
    keys.hit(wood((72, 76, 79)[i] if slow else PENTA[i * len(PENTA) // 52], 0.3 if slow else 0.1), t, 0.30 if slow else 0.13, 0 if slow else 0.6 * np.sin(i / 48 * 6.28))
fx.add(whoosh(1.98, 0.99, 220, 6500, 2.6), 30.0, 0.42)
# the mark lands on IV, the wordmark slides out on V, "done." is home
pads.add(pad([58, 62, 65, 69, 74], 1.0, 5.5, 0.01, 0.2), 32.0, 0.34); pads.add(pad([58, 60, 65, 67, 72], 1.52, 4.0, 0.05, 0.25), 33.0, 0.28)
bass.add(bassnote(34, 1.0), 32.0, 0.5); bass.add(bassnote(36, 1.55), 33.0, 0.6)
fx.hit(boom(1.3, 41), 32.005, 0.62); keys.add(stab([58, 62, 65, 69, 74], 0.9), 32.0, 0.42); drums.hit(clap(), 32.01, 0.24); room.hit(clap(), 32.01, 0.22)
fx.add(whoosh(0.45, 0.4, 300, 3000, 1.2), 32.60, 0.16)
for k, m in enumerate((74, 77, 81, 82)): keys.hit(bell(m, 0.7), 32.5 + 0.25 * k, 0.09, 0.3 * (-1) ** k); room.hit(bell(m, 0.7), 32.5 + 0.25 * k, 0.09)
fx.add(whoosh(0.4, 0.5, 250, 2200, 1.2), 33.62, 0.12)
for t0, m in ((33.95, 79), (34.07, 81)): keys.hit(wood(m, 0.3), t0, 0.20); room.hit(wood(m, 0.3), t0, 0.12)
DONE = WEEK + 516 / 60 + 0.03
end = pad([53, 57, 60, 64, 67, 72], 2.0, 4.5, 0.02, 2.2); pads.add(end, DONE, 0.32)
t = tt(3.6); bass.add(np.sin(2 * np.pi * hz(29) * t) * env(t, 0.01, 1.1), DONE, 0.55)
fx.hit(boom(1.6, 43), DONE + 0.005, 0.55); keys.hit(bell(84, 1.3), DONE, 0.20); room.hit(bell(84, 1.3), DONE, 0.24); keys.hit(wood(72, 0.4), DONE, 0.22)
for k, m in enumerate((72, 76, 79, 84, 79, 88)): keys.hit(wood(m, 0.3, 0.6), 35.5 + k * 0.25, 0.10 * 0.88 ** k, 0.4 * (-1) ** k); room.hit(wood(m, 0.3, 0.6), 35.5 + k * 0.25, 0.11 * 0.88 ** k)

# ---------------------------------------------------------------- mix
L = drums.x.shape[1]; T = np.arange(L) / SR
duck = np.ones(L)
for k in kicks:
    i = int(k * SR); n = int(0.26 * SR); duck[i:i + n] = np.minimum(duck[i:i + n], 0.38 + 0.62 * np.linspace(0, 1, n) ** 1.4)
def ir(d, f):
    n = int(d * 3 * SR); e = np.exp(-np.arange(n) / SR / (d / 2.2)); e[:int(0.012 * SR)] *= np.linspace(0, 1, int(0.012 * SR))
    h = np.stack([hi(lo(rng.standard_normal(n), f), 250) * e for _ in "lr"]); return h / np.sqrt((h ** 2).sum(1, keepdims=True))
def gate(x, stops):
    """Hard stops, so the silences are really silent."""
    g = np.ones(L)
    for a, b in stops:
        i, j = int(a * SR), int(b * SR); r = int(0.02 * SR); g[i:j] = 0; g[i - r:i] = np.minimum(g[i - r:i], np.linspace(1, 0, r))
    return x * g
send = room.x + 0.10 * pads.x + 0.16 * keys.x + 0.07 * fx.x
wet = np.stack([fftconvolve(send[c], ir(1.5, 5200)[c])[:L] for c in (0, 1)]) * 0.55
music = np.stack([lo(hi(c, 130), 9500) for c in pads.x]) * duck * 0.9 + keys.x * (0.35 + 0.65 * duck) + bass.x * duck + drums.x
music = gate(music, [(7.95, 7.995)]); wet = gate(wet, [(7.90, 7.995), (21.995, 22.03)])
stems = {"music": music, "fx": fx.x, "wet": wet}
if __name__ == "__main__":
    x = (music + fx.x + wet)[:, :N]
    x = np.stack([hi(c, 28) for c in x])
    fade = np.clip((DUR - T[:N]) / 0.9, 0, 1) ** 1.5; x *= fade
    x = x + np.stack([1.1 * hi(c, 3200, 1) + 0.35 * band(c, 700, 3000, 1) for c in x]) - 0.22 * np.stack([lo(c, 110, 1) for c in x])   # open the top, ease the bottom
    x = np.tanh(x * 0.58)
    def limit(x, ceil):
        w = int(0.004 * SR); pk = maximum_filter1d(np.abs(x).max(0), 2 * w + 1); g = np.minimum(1, ceil / np.maximum(pk, 1e-9))
        g = uniform_filter1d(-maximum_filter1d(-g, 2 * w + 1), w); return x * np.minimum(g, 1)
    x = limit(x * float(os.environ.get("GAIN", 1.0)), 0.80)
    wavfile.write(os.path.join(HERE, "mix.wav"), SR, (x.T * 32767).astype(np.int16))
    if os.environ.get("STEMS"):
        for k, v in stems.items(): wavfile.write(os.path.join(HERE, f"stem_{k}.wav"), SR, (v[:, :N].T * 12000).clip(-32767, 32767).astype(np.int16))
    print("peak %.2f dBFS" % (20 * np.log10(np.abs(x).max())))
