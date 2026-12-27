"""Bars 1-5. Rows slam down, bury the headline, get shoved apart by the message box, then line up."""
import math, random
from kit import *
from data import rows

DUR, DROP = 600, 480
MW, MH = 830, 84            # a messy slat
CW, CH, PITCH = 604, 30, 35 # a clean one
NEAT = "#E3E0D5"
R = random.Random(8)
ROWS = rows()               # 87, in date order
heroes = [i for i, o in enumerate(ROWS) if o.get("hero")]

# the tidy sheet: three columns of 29, read down then across
def slot(i):
    c, r = divmod(i, 29)
    return 960 + (c - 1) * 632, 540 + (r - 14) * PITCH

# ---- where each messy slat lands (wide view, screen pixels) ----
slam_ids = [heroes[0], 4, 40, 70, heroes[1], 22, 55, 63]
slam_pose = [(960, 262, -3.0), (925, 172, 2.4), (1010, 352, 4.2), (820, 268, -7.5),
             (1075, 150, 5.6), (890, 392, -2.2), (1120, 300, -9.0), (930, 96, 3.4)]
slam_t = [-3, 30, 60, 75, 90, 97, 105, 112]
pose, land = {}, {}
for i, p, t in zip(slam_ids, slam_pose, slam_t):
    pose[i], land[i] = p, t
rest = [i for i in range(87) if i not in pose]
# an even scatter: a loose grid, jittered, that hangs over every edge
cells = [(c, r) for r in range(16) for c in range(5)]
R.shuffle(cells)
spots = []
for k, (c, r) in enumerate(cells[:79]):
    x = 60 + c * 450 + (225 if r % 2 else 0) - 112 + R.uniform(-60, 60)
    y = 10 + r * 71 + R.uniform(-22, 22)
    spots.append((x, y, R.choice([-1, 1]) * R.uniform(1.5, 13)))
def over_title(p):
    return 470 < p[1] < 980 and 100 < p[0] < 1820
edge = [p for p in spots if not over_title(p)]
mid = [p for p in spots if over_title(p)]
mid.sort(key=lambda p: abs(p[1] - 715) * -1 + R.uniform(-120, 120))   # edges of the title go first
order = edge + mid
n1, n2 = len(edge), len(mid)
times = [122 + 130 * (k / n1) ** 0.8 for k in range(n1)] + [256 + 78 * (k / n2) ** 0.75 for k in range(n2)]
# nearest free slot, so nothing has to cross the whole frame when it lines up
free = set(rest)
for p, t in sorted(zip(order, times), key=lambda q: abs(q[0][1] - 540)):
    best = min(free, key=lambda i: abs(slot(i)[1] - p[1]) * 2.2 + abs(slot(i)[0] - p[0]))
    free.discard(best)
    pose[best], land[best] = p, round(t)

# ---- the camera: close on the slams, then it drops back ----
def cam(f):
    a = inout((f - 108) / 66, 4)
    s = math.exp(lerp(math.log(2.22), 0, a))
    cx, cy = lerp(960, 960, a), lerp(252, 540, a)
    s *= 1 + 0.02 * out((f - 0) / 108, 2) * (1 - a)
    kick = 0
    for t in slam_t:
        d = f - (t + 5)
        if 0 <= d < 14:
            kick = max(kick, 0.022 * math.exp(-d / 3.5))
    s *= 1 + kick
    if f > DROP:
        s *= 1 + 0.035 * out((f - DROP) / 170, 2)
        b = inn((f - 572) / 28, 3)                   # dives at the two matching rows; the cut lands mid-dive
        s *= math.exp(1.15 * b)
        cx, cy = lerp(cx, slot(heroes[0])[0], b), lerp(cy, slot(heroes[0])[1] + PITCH / 2, b)
    return [960 - cx * s, 540 - cy * s], s

# ---- the shove, when the message box opens ----
SHOVE = 360
def shoved(p, f):
    x, y, r = p
    dy = y - 540
    sg = 1 if dy >= 0 else -1
    a = spring(f - SHOVE - min(abs(dy) / 90, 6), 26, 0.1)
    b = inn((f - 462) / 18, 3)                       # falls back in as the box thins
    push = 128 + abs(dy) * 0.78
    ny = lerp(dy, sg * push, a)
    ny = lerp(ny, dy * 0.97 + sg * 6, b)
    return x, 540 + ny, r * lerp(1, 0.55, a)

# ---- the line ----
def reach(f):
    """How far from the middle the line has got."""
    p = clamp((f - DROP) / 72)
    return 566 * (1 - (1 - p) ** 1.9)
def crossed(i):
    d = abs(slot(i)[1] - 540)
    f = DROP
    while reach(f) < d:
        f += 0.25
    c = (i // 29)
    return f + [0, -1.5, 0][c] + 0.5

world = {"id": "world", "pivot": True, "position": [0, 0],
         "anim": {"position": bake(lambda f: cam(f)[0], 0, DUR), "scale": bake(lambda f: cam(f)[1], 0, DUR, nd=4)}}
layers = [ground(PAPER), world]
layers += [
    text("ask-1", "Someone has to", f"{SERIF} 218", INK, 960, 672, "center", parent="world", span="60f-345f", check={"offscreen": "intended"}, style={"tracking": -18}),
    text("ask-2", "sort this out.", f"{SERIF} 218", INK, 960, 872, "center", parent="world", span="60f-345f", check={"offscreen": "intended"}, style={"tracking": -18})]

OK = {"offscreen": "intended", "unsafe": "intended"}
mess, neat = [], []
for i in sorted(land, key=lambda i: land[i]):
    o, (px, py, pr), t0 = ROWS[i], pose[i], land[i]
    tc = crossed(i)
    tone = INKS[i % 4]
    ang = R.uniform(-9, 9)
    dx, dy = R.uniform(-90, 90), R.uniform(-70, 30)
    big = i in slam_ids
    n = 6 if big else 8

    def P(f):
        x, y, r = shoved((px, py, pr), f)
        k = 1 - out((f - t0) / n, 2.2)
        return [x + dx * k * (0.35 if big else 1), y + dy * k * (0.35 if big else 1)], r + ang * k * (0.3 if big else 1), 1 + (0.55 if big else 0.95) * k

    a0, a1 = max(t0, 0), int(math.ceil(tc)) + 1
    ks = lambda j, lo, hi, nd=2: bake(lambda f: P(f)[j], lo, hi, nd=nd)
    def track(j, nd=2):
        ks_ = bake(lambda f: P(f)[j], a0, min(a0 + n + 1, a1), nd=nd)
        if a1 > SHOVE:
            lo = max(SHOVE, a0 + n + 2)
            if lo < a1:
                ks_ += bake(lambda f: P(f)[j], lo, a1, nd=nd)
        return ks_
    mess.append({"id": f"m{i}", "pivot": True, "parent": "world", "position": [px, py], "span": f"{a0}f-{a1}f",
                 "anim": {"position": track(0), "rotate": track(1), "scale": track(2, 4)}})
    sp = f"{a0}f-{a1}f"
    kw = dict(parent=f"m{i}", span=sp, mblur=True, check=OK)
    mess.append(slab(f"m{i}-s", MW, MH, 14, tone, stroke=PAPER, sw=2.5, **kw))
    mess.append(text(f"m{i}-d", o["mdate"], inter(30, 500), "#BDB8AB", -MW / 2 + 26, 12, **kw))
    mess.append(text(f"m{i}-v", o["raw"], inter(35, 600), PAPER, -MW / 2 + 232, 13, style={"tracking": -10}, **kw))
    mess.append(text(f"m{i}-a", o["mamt"], inter(32, 600), PAPER, MW / 2 - 26, 12, "right", **kw))

    # the same slat once the line has crossed it
    x0, y0, r0 = shoved((px, py, pr), tc)
    sx, sy = slot(i)
    b0 = int(math.floor(tc))
    e = lambda f, d=17, b=0.17: spring(f - tc, d, b)
    span = f"{b0}f-{DUR}f"
    T = b0 + 34
    neat.append({"id": f"c{i}", "pivot": True, "parent": "world", "position": [sx, sy], "span": span,
                 "anim": {"position": bake(lambda f: [lerp(x0, sx, e(f)), lerp(y0, sy, e(f, 13, 0.08))], b0, T),
                          "rotate": bake(lambda f: lerp(r0, 0, e(f, 15, 0.2)), b0, T)}})
    kw = dict(parent=f"c{i}", span=span, mblur=True, check=OK)
    q = lambda f: out((f - tc) / 9, 2)
    s = slab(f"c{i}-s", CW, CH, 7, NEAT, **kw)
    s["shapes"][0]["anim"] = {"width": bake(lambda f: lerp(MW, CW, e(f)), b0, T), "height": bake(lambda f: lerp(MH, CH, e(f, 13, 0.05)), b0, T)}
    s["shapes"][-1]["anim"] = {"color": [[b0 + 1, INK, "linear"], [b0 + 8, NEAT]]}
    neat.append(s)
    for key, words, x, xm, al, w in (("d", o["date"], -CW / 2 + 14, -MW / 2 + 26, "left", 500), ("v", o["clean"], -CW / 2 + 142, -MW / 2 + 232, "left", 600),
                                     ("a", o["amt"], CW / 2 - 14, MW / 2 - 26, "right", 600)):
        neat.append(text(f"c{i}-{key}", words, inter(17.5, w), INK, x, 6.3, al, **kw,
                         anim={"x": bake(lambda f: lerp(xm, x, e(f)), b0, T), "scale": bake(lambda f: lerp(2.0, 1, e(f, 13, 0.05)), b0, T, nd=3),
                               "y": bake(lambda f: lerp(12.5, 6.3, e(f, 13, 0.05)), b0, T),
                               "opacity": [[b0 + 2, 0, "linear"], [b0 + 7, 1]]}))
layers += mess

# ---- the light the line leaves behind it, over the mess, under the tidy rows ----
wake = slab("wake", 2400, 4, 0, PAPER, position=[960, 540], span=f"{DROP}f-{DUR}f", check=OK)
wake["shapes"][0]["anim"] = {"height": bake(lambda f: max(4, 2 * reach(f)), DROP, DROP + 74)}
layers.append(wake)
layers += neat
for sg, nm in ((-1, "up"), (1, "dn")):
    ln = slab(f"line-{nm}", 2000, 9, 0, INK, position=[960, 540], span=f"{DROP}f-{DROP+74}f", check=OK, mblur=True)
    ln["anim"] = {"y": bake(lambda f: 540 + sg * reach(f), DROP, DROP + 74)}
    layers.append(ln)

# ---- the message box ----
BW, BH, BR = 1330, 150, 40
def bw(f):
    a = spring(f - SHOVE, 20, 0.12)
    b = inn((f - 460) / 16, 2.6)
    return lerp(lerp(300, BW, a), 2300, b)
def bh(f):
    a = spring(f - SHOVE - 1, 17, 0.16)
    b = out((f - 460) / 14, 3)
    return max(9, lerp(lerp(6, BH, a), 9, b))
box = slab("box", BW, BH, BR, SUNKEN, stroke=INK, sw=9, span=f"{SHOVE}f-{DROP+1}f", position=[960, 540], mblur=True, check=OK)
box["shapes"][0]["anim"] = {"width": bake(bw, SHOVE, DROP + 1), "height": bake(bh, SHOVE, DROP + 1), "round": bake(lambda f: min(BR, bh(f) / 2), SHOVE, DROP + 1)}
box["shapes"][-1]["anim"] = {"color": [[466, SUNKEN, "linear"], [474, INK]]}
layers.append(box)
words = [("Clean", 384), ("up", 392), ("our", 399), ("Q3", 414), ("bank", 421), ("export.", 429)]
xs, x = [], 960 - BW / 2 + 54
WID = {"Clean": 171, "up": 80, "our": 98, "Q3": 88, "bank": 146, "export.": 199}
for w, t in words:
    layers.append(text(f"w-{w.strip('.').lower()}", w, inter(66, 600), INK, x, 563, span=f"{t}f-466f", style={"tracking": -20},
                       anim={"opacity": [[t, 0, "linear"], [t + 5, 1, "hold"], [460, 1, "linear"], [464, 0]],
                             "y": bake(lambda f: 563 + 26 * (1 - spring(f - t, 12, 0.1)), t, t + 16)}))
    x += WID[w] + 18
SX = 960 + BW / 2 - 78
def press(f):
    return 1 - 0.16 * (out((f - 449) / 5, 2) - spring(f - 455, 12, 0.25)) if f < 470 else 1
layers.append({"id": "send", "shapes": [{"ellipse": [98, 98]}, {"fill": STRONG, "anim": {"color": [[429, STRONG, "linear"], [434, INK]]}}], "position": [SX, 540], "span": f"{SHOVE+8}f-466f",
               "anim": {"scale": bake(lambda f: spring(f - SHOVE - 8, 14, 0.15) * press(f) * (1 - inn((f - 458) / 7, 2)) + 0.0001, SHOVE + 8, 466, nd=3)}})
layers.append({"id": "arrow", "shapes": [{"path": "M0,20 L0,-20"}, {"path": "M-17,-4 L0,-21 L17,-4"}, {"stroke": SUNKEN, "width": 7, "cap": "round", "join": "round"}], "position": [0, 0], "parent": "send", "span": f"{SHOVE+8}f-466f"})
# the cursor
CUR = "M0,0 L0,92 L21,73 L36,107 L52,100 L37,67 L66,67 Z"
def cur(f):
    a = inout((f - 414) / 34, 3)
    b = inn((f - 462) / 14, 2)
    return [lerp(1560, SX + 2, a) + 340 * b, lerp(1180, 548, a) + 60 * (1 - a) * math.sin(a * 3.1) + 620 * b]
layers.append({"id": "cursor", "shapes": [{"path": CUR}, {"stroke": PAPER, "width": 7, "join": "round"}, {"fill": INK}], "position": cur(414), "span": "414f-478f", "mblur": True, "check": OK,
               "anim": {"position": bake(cur, 414, 478), "scale": bake(lambda f: lerp(1, press(f), 0.8), 440, 470, nd=3)}})

cues("pile", {"land": [[land[i] + 5, pose[i][0], i in slam_ids] for i in land],
              "line": [[next(f for f in range(DROP, DROP + 80) if reach(f) >= 35 * k), k] for k in range(15)],
              "words": [t for _, t in words]})

if __name__ == "__main__":
    cli("pile", scene(DUR, layers))
