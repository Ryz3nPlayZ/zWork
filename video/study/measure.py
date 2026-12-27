"""Read the motion out of a finished video, frame by frame, at full size.

  measure.py sheet   ref.mp4 3.60 4.40 -o out.png [--crop x,y,w,h] [--step 1]    every frame, numbered
  measure.py edge    ref.mp4 3.60 4.30 --line x0,y0,x1,y1 [--pick last] [--band 9] one edge's path, and its curve
  measure.py path    ref.mp4 3.60 4.30 --box x,y,w,h --colour r,g,b                where a small thing goes (cursor, label), and its curves
  measure.py level   ref.mp4 3.60 4.30 --box x,y,w,h                              colour of a box over time, and its curve
  measure.py size    ref.mp4 3.60 --box x,y,w,h                                   exact place, size and colour of what is in a box
  measure.py compare ref.mp4 mine.mp4 [--at 28.4] [--dur 1.2] [--crop x,y,w,h] -o out.png   our rebuild against the original

Times are seconds in the reference. Needs ffmpeg, numpy, scipy, pillow.
"""
import argparse, json, subprocess, sys
import numpy as np
from PIL import Image, ImageDraw
from scipy.optimize import least_squares


def probe(f):
    o = json.loads(subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
        "stream=width,height,avg_frame_rate,r_frame_rate,color_space:format=duration", "-of", "json", f], capture_output=True, text=True, check=True).stdout)
    s = o["streams"][0]; n, d = map(int, s["avg_frame_rate"].split("/")); rn, rd = map(int, s["r_frame_rate"].split("/"))
    if abs(n / d - rn / rd) > 0.01: print(f"warning: uneven frame rate ({n/d:.3f} average, {rn/rd:.3f} nominal); make a constant-rate copy first", file=sys.stderr)
    return s["width"], s["height"], n / d, float(o["format"]["duration"])


def frames(f, a, b, crop=None, size=None):
    """RGB frames whose number is in [a*fps, b*fps], as (first frame number, fps, array)."""
    W, H, fps, _ = probe(f); i, j = round(a * fps), round(b * fps)
    vf, w, h = [], W, H
    if crop: x, y, w, h = crop; vf.append(f"crop={w}:{h}:{x}:{y}:exact=1")
    if size: w, h = size
    # ffmpeg's quick path to RGB reads 2 or 3 levels dark, which spoils colour matching
    vf.append(f"scale={w}:{h}:flags=area+accurate_rnd+full_chroma_int+full_chroma_inp,format=rgb24")
    # seek a little early, then drop to the exact frame: -ss alone can land one frame off
    lead = min(i, round(fps)); vf = [f"trim=start_frame={lead}:end_frame={lead + j - i + 1}"] + vf
    p = subprocess.run(["ffmpeg", "-v", "error", "-ss", f"{(i - lead - 0.5) / fps if i > lead else 0:.6f}", "-i", f, "-vf", ",".join(vf),
        "-fps_mode", "passthrough", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"], capture_output=True, check=True).stdout
    return i, fps, np.frombuffer(p, np.uint8).reshape(-1, h, w, 3)


# ── curves ────────────────────────────────────────────────────────────────────────────────────────
def spring(t, w, z):
    t = np.maximum(t, 0)
    if z >= 0.999: return 1 - np.exp(-w * t) * (1 + w * t)
    d = w * np.sqrt(1 - z * z); return 1 - np.exp(-z * w * t) * (np.cos(d * t) + z * w / d * np.sin(d * t))


def bezier(u, x1, y1, x2, y2):
    u = np.clip(u, 0, 1); s = np.linspace(0, 1, 400); k = 1 - s
    return np.interp(u, 3 * k * k * s * x1 + 3 * k * s * s * x2 + s ** 3, 3 * k * k * s * y1 + 3 * k * s * s * y2 + s ** 3)


def fit(t, v):
    """Best spring and best cubic-bezier through v(t). The shutter's blur is already averaged by the edge finder."""
    a, b = np.median(v[:3]), np.median(v[-3:]); span = b - a; robust = dict(loss="soft_l1", f_scale=max(abs(span) * .01, .2))
    if abs(span) < 1.5: return print(f"  no real change ({span:+.2f})")
    moving = np.flatnonzero(np.abs(v - a) > 0.02 * abs(span)); t0 = t[max(moving[0] - 1, 0)]; dur = max(t[-1] - t0, 0.05)
    out = []
    for w in (8, 15, 30):
        for z in (0.6, 0.85, 0.99):
            r = least_squares(lambda p: p[3] + p[4] * spring(t - p[0], p[1], p[2]) - v, [t0, w, z, a, span],
                bounds=([t[0] - .1, 1, .15, -1e5, -1e5], [t[-1], 120, 1, 1e5, 1e5]), x_scale=[.01, 5, .1, 5, 5], **robust); out.append(("spring", r))
    for c in ((.25, .1, .25, 1), (.42, 0, .58, 1), (.16, 1, .3, 1), (.7, 0, .84, 0)):
        for f in (.5, 1):
            r = least_squares(lambda p: p[6] + p[7] * bezier((t - p[0]) / p[1], *p[2:6]) - v, [t0, dur * f, *c, a, span],
                bounds=([t[0] - .1, .02, 0, -1, 0, -1, -1e5, -1e5], [t[-1], 5, 1, 2, 1, 2.5, 1e5, 1e5]), x_scale=[.01, .1, .2, .2, .2, .2, 5, 5], **robust); out.append(("bezier", r))
    for kind in ("spring", "bezier"):
        r = min((r for k, r in out if k == kind), key=lambda r: r.cost); p = r.x; e = np.sqrt(np.mean(r.fun ** 2)); best = min(e, best) if kind == "bezier" else e
        if kind == "spring":
            over = np.exp(-np.pi * p[2] / np.sqrt(1 - p[2] ** 2)) * 100 if p[2] < .999 else 0
            print(f"  spring  starts {p[0]:.3f} s   w {p[1]:.1f}  z {p[2]:.2f}  (stiffness {p[1]**2:.0f}, damping {2*p[1]*p[2]:.1f}, mass 1; overshoot {over:.1f}%)   {p[3]:.1f} -> {p[3]+p[4]:.1f}   off by {e:.2f}")
        else: print(f"  bezier  starts {p[0]:.3f} s   {p[1]:.3f} s  cubic-bezier({p[2]:.2f}, {p[3]:.2f}, {p[4]:.2f}, {p[5]:.2f})   {p[6]:.1f} -> {p[6]+p[7]:.1f}   off by {e:.2f}")
    if best > .04 * abs(span): print(f"  DO NOT TRUST: off by {best/abs(span)*100:.0f}% of the move. Something else crosses the line, or there are two moves. Look at -v and move the line.")
    if np.abs(np.diff(v[:4])).max() > .02 * abs(span): print("  note: already moving at the start, so the start time is a guess; begin earlier")


# ── commands ──────────────────────────────────────────────────────────────────────────────────────
def sheet(o):
    i, fps, v = frames(o.ref, o.a, o.b, o.crop); v = v[::o.step]; cols = min(len(v), o.cols); w = o.width // cols; h = round(w * v.shape[1] / v.shape[2])
    im = Image.new("RGB", (cols * (w + 4), -(-len(v) // cols) * (h + 18)), (30, 30, 30)); d = ImageDraw.Draw(im)
    for k, f in enumerate(v):
        x, y = k % cols * (w + 4), k // cols * (h + 18); im.paste(Image.fromarray(f).resize((w, h), Image.LANCZOS), (x, y + 16)); n = i + k * o.step
        d.text((x + 2, y + 2), f"{n}  {n/fps:.3f}", fill=(255, 210, 90))
    im.save(o.out); print(o.out, len(v), "frames")


def edge(o):
    x0, y0, x1, y1 = o.line; L = int(np.hypot(x1 - x0, y1 - y0)); ux, uy = (x1 - x0) / L, (y1 - y0) / L; h = o.band // 2
    horizontal = abs(ux) > .5
    assert min(abs(ux), abs(uy)) < 1e-6, "the line must be level or upright"
    crop = (min(x0, x1), y0 - h, L, 2 * h + 1) if horizontal else (x0 - h, min(y0, y1), 2 * h + 1, L)
    i, fps, v = frames(o.ref, o.a, o.b, crop); g = v.astype(float).mean(1 if horizontal else 2)     # frame, along, rgb
    if ux + uy < 0: g = g[:, ::-1]
    ref = g[:, :3].mean((0, 1)) if not o.colour else np.array(o.colour, float)
    # distance from the colour at the start of the line; an edge is where it crosses half of its peak
    m = np.linalg.norm(g - ref, axis=2); pos = []
    for r in m:
        lv = np.percentile(r, 95) * .5 if not o.level else o.level; on = r > lv; k = np.flatnonzero(on[1:] != on[:-1])
        if len(k) == 0: pos.append(np.nan); continue
        k = k[{"first": 0, "last": -1}.get(o.pick, 0) if o.pick in ("first", "last") else int(o.pick)]
        pos.append(k + .5 + (lv - r[k]) / (r[k + 1] - r[k]))
    pos = np.array(pos); base = x0 if horizontal else y0; s = ux + uy; val = base + s * pos; t = (i + np.arange(len(v))) / fps; ok = ~np.isnan(val)
    if o.verbose: print("  " + "  ".join(f"{n+i}:{x:.1f}" for n, x in enumerate(val)))
    print(f"edge at {'x' if horizontal else 'y'}, {ok.sum()} of {len(ok)} frames"); fit(t[ok], val[ok])


def path(o):
    i, fps, v = frames(o.ref, o.a, o.b, o.box); m = np.linalg.norm(v.astype(float) - np.array(o.colour, float), axis=3) < o.near; t = (i + np.arange(len(v))) / fps
    n = m.sum((1, 2)); ok = n > .3 * np.median(n[n > 0]) if n.any() else n > 0
    if ok.sum() < 6: return print("that colour is hardly in the box; check it with size")
    x = np.array([np.nonzero(a)[1].mean() if k else np.nan for a, k in zip(m, ok)]) + o.box[0] + .5; y = np.array([np.nonzero(a)[0].mean() if k else np.nan for a, k in zip(m, ok)]) + o.box[1] + .5
    if o.verbose: print("  " + "  ".join(f"{i+k}:{p:.1f},{q:.1f}" for k, (p, q) in enumerate(zip(x, y))))
    print(f"middle of that colour, {ok.sum()} of {len(ok)} frames")
    for name, q in (("x", x), ("y", y)): print(f" {name}"); fit(t[ok], q[ok])


def size(o):
    x, y, w, h = o.box; _, _, v = frames(o.ref, o.a, o.a, o.box); g = v[0].astype(float); rim = np.concatenate([g[0], g[-1], g[:, 0], g[:, -1]]); bg = np.median(rim, 0)
    m = np.linalg.norm(g - bg, axis=2); lv = (o.level or .5 * np.percentile(m[m > 6], 90)) if (m > 6).any() else 0
    if not lv: return print("nothing but background in the box")
    def ends(p, o0):
        k = np.flatnonzero(p > lv); a, b = k[0], k[-1]; cut = lambda i, j: (lv - p[i]) / (p[j] - p[i])
        return o0 + a + .5 - (1 - cut(a - 1, a) if a else 0), o0 + b + .5 + (cut(b, b + 1) if b + 1 < len(p) else 0)
    l, r = ends(m.max(0), x); t, b = ends(m.max(1), y); ink = np.median(g[m > .8 * m.max()], 0); hx = lambda c: "#" + "".join(f"{int(round(q)):02x}" for q in c)
    print(f"x {l:.1f} to {r:.1f} ({r-l:.1f} wide)   y {t:.1f} to {b:.1f} ({b-t:.1f} high)   centre {(l+r)/2:.1f}, {(t+b)/2:.1f}   colour {hx(ink)} on {hx(bg)}")


def level(o):
    i, fps, v = frames(o.ref, o.a, o.b, o.box); c = np.median(v.reshape(len(v), -1, 3), 1) if o.median else v.reshape(len(v), -1, 3).mean(1); t = (i + np.arange(len(v))) / fps
    hx = lambda c: "#" + "".join(f"{int(round(x)):02x}" for x in c); print(f"colour {hx(c[0])} -> {hx(c[-1])}")
    d = c[-1] - c[0]; n = np.linalg.norm(d)
    if n < 3: return print("  no real change")
    fit(t, (c - c[0]) @ d / n / n * 100)


def compare(o):
    _, _, fps, D = probe(o.mine); dur = min(o.dur or D, D); S = (480, 270)
    if o.crop: S = (480, round(480 * o.crop[3] / o.crop[2] / 2) * 2)
    _, _, r = frames(o.ref, o.at, o.at + dur - 1 / fps, o.crop, S); _, _, m = frames(o.mine, 0, dur - 1 / fps, o.crop, S); n = min(len(r), len(m)); r, m = r[:n].astype(float), m[:n].astype(float)
    mot = lambda v: np.abs(np.diff(v, axis=0)).mean((1, 2, 3)); a, b = mot(r), mot(m); lag = {}
    for k in range(-6, 7):
        x, y = a[max(0, k):len(a) + min(0, k)], b[max(0, -k):len(b) + min(0, -k)]; lag[k] = np.abs(x - y).mean()
    k = min(lag, key=lag.get); err = np.abs(r - m).mean((1, 2, 3)) / 255 * 100
    print(f"{n} frames; average difference {err.mean():.2f}%, worst {err.max():.2f}% at frame {err.argmax()} ({o.at + err.argmax()/fps:.3f} s in the original)")
    print(f"timing: {'lined up' if k == 0 else f'ours is {abs(k)} frame(s) ' + ('early' if k > 0 else 'late')}; motion curve match {np.corrcoef(a, b)[0,1]:.3f}")
    pick = sorted({int(x) for x in np.linspace(0, n - 1, 5)} | {int(err.argmax())}); im = Image.new("RGB", (len(pick) * 484, 3 * (S[1] + 4)), (30, 30, 30))
    for c, q in enumerate(pick):
        for row, f in enumerate((r[q], m[q], np.clip(np.abs(r[q] - m[q]) * 4, 0, 255))): im.paste(Image.fromarray(f.astype(np.uint8)), (c * 484, row * (S[1] + 4)))
    im.save(o.out); print(o.out, "rows: original, ours, difference x4; frames", pick)


nums = lambda s: [int(x) for x in s.split(",")]
P = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter); S = P.add_subparsers(dest="c", required=True)
p = S.add_parser("sheet"); p.add_argument("--crop", type=nums); p.add_argument("--step", type=int, default=1); p.add_argument("--cols", type=int, default=8); p.add_argument("--width", type=int, default=1920)
q = S.add_parser("edge"); q.add_argument("--line", type=nums, required=True); q.add_argument("--pick", default="first"); q.add_argument("--band", type=int, default=9); q.add_argument("--colour", type=nums); q.add_argument("--level", type=float); q.add_argument("-v", "--verbose", action="store_true")
l = S.add_parser("level"); l.add_argument("--box", type=nums, required=True); l.add_argument("--median", action="store_true")
h = S.add_parser("path"); h.add_argument("--box", type=nums, required=True); h.add_argument("--colour", type=nums, required=True); h.add_argument("--near", type=float, default=60); h.add_argument("-v", "--verbose", action="store_true")
for x in (p, q, l, h): x.add_argument("ref"); x.add_argument("a", type=float); x.add_argument("b", type=float)
c = S.add_parser("compare"); c.add_argument("ref"); c.add_argument("mine"); c.add_argument("--at", type=float, default=0); c.add_argument("--dur", type=float); c.add_argument("--crop", type=nums)
z = S.add_parser("size"); z.add_argument("ref"); z.add_argument("a", type=float); z.add_argument("--box", type=nums, required=True); z.add_argument("--level", type=float)
for x in (p, c): x.add_argument("-o", "--out", required=True)
o = P.parse_args(); globals()[o.c](o)
