"""Bars 6-7. Same date. Same shop. Same charge, twice. Three hard cuts on one stack of slats."""
from kit import *
from data import rows

DUR = 240
NEAT = "#E3E0D5"
OK = {"offscreen": "intended", "unsafe": "intended"}
X0, W, H = 120, 2500, 232           # the big slats run off the right edge
YS = [158, 406, 654]
BASE = 968
A, B, C = 0, 75, 150
ROWS = rows()
hero = next(i for i, o in enumerate(ROWS) if o.get("hero") and not o.get("dup"))
SHEET = [o for o in ROWS if not o.get("dup")]          # 86 rows from here on
HI = next(i for i, o in enumerate(SHEET) if o.get("hero"))

def slot(i):
    c, r = divmod(i, 29)
    return 960 + (c - 1) * 632, 540 + (r - 14) * 35

layers = [ground(PAPER)]
L = layers.append

# ---- words at the bottom: "Same" never moves, only what follows does ----
def cap(f):     # leaves downwards when the camera pulls out
    return 960 + 0, 0
L({"id": "cap", "pivot": True, "position": [0, 0], "anim": {"y": bake(lambda f: 330 * inn((f - 208) / 12, 3), 206, 222)}})
def word(id, s, x, t, end, first=False):
    L(text(id, s, f"{SERIF} 236", INK, x, BASE, parent="cap", span=f"{t}f-{end}f", check=OK, mblur=True, style={"tracking": -20},
           anim={"y": bake(lambda f: BASE + 120 * (1 - spring(f - t, 13, 0.08)), t, t + 18), "opacity": [[t, 0, "linear"], [t + 4, 1]]}))
SAME = 484
word("same", "Same", X0 - 6, 3, 222)
word("n-date", "date.", X0 + SAME, 40, B)
word("n-shop", "shop.", X0 + SAME, B + 36, C)
word("n-charge", "charge.", X0 + SAME, C + 8, 222)
word("n-twice", "Twice.", X0 + SAME + 654, C + 26, 222)

# ---- the big stack ----
def big(id, y, words, size, fill, ink, span, tilt=None, t0=0, **kw):
    p = {"id": id, "pivot": True, "position": [X0, y], "span": span, **kw}
    if tilt:
        r, dx, dy = tilt
        p["anim"] = {"rotate": bake(lambda f: r * spring(f - t0, 12, 0.2), t0, t0 + 20), "position": bake(lambda f: [X0 + dx * spring(f - t0, 12, 0.15), y + dy * spring(f - t0, 12, 0.15)], t0, t0 + 20)}
    k = dict(parent=id, span=span, check=OK, mblur=True)
    return [p, slab(id + "-s", W, H, 34, fill, position=[W / 2, 0], stroke=PAPER, sw=4, **k),
            text(id + "-t", words, inter(size, 600), ink, 54, size * 0.36, style={"tracking": -28}, **k)]

# 1. dates. The line crosses and what it leaves behind matches.
zoom = lambda f: lerp(0.80, 1, out(f / 16, 4))
L({"id": "z1", "pivot": True, "position": [960, 406], "anim": {"scale": bake(zoom, 0, 18, nd=4)}})
def comp_shot(name, group):
    return {"size": "2700x1080", "dur": f"{DUR}f", "layers": group}
comps = {}
raw1, new1 = [], []
for k, (s, tl) in enumerate(zip(["08/14/26", "14 Aug 2026", "2026.8.14"], [(-1.7, 26, -4), (1.3, -34, 3), (-1.0, 64, 4)])):
    raw1 += big(f"r{k}", YS[k], s, 196, INKS[k], PAPER, "0f-75f", tl, -30)
    new1 += big(f"k{k}", YS[k], "Aug 14, 2026", 196, NEAT, INK, "0f-75f")
comps["raw1"], comps["new1"] = comp_shot("raw1", raw1), comp_shot("new1", new1)
sweep = lambda f: lerp(-60, 2080, inout((f - 18) / 26, 3))
for nm, mode in (("raw1", "alpha-inverted"), ("new1", "alpha")):
    L({"id": f"c-{nm}", "comp": nm, "anchor": [0, 0], "position": [-960, -406], "parent": "z1", "span": "0f-75f", "matte": f"wipe {mode}", "check": OK})
w = {"id": "wipe", "shapes": [{"rect": [3000, 1400], "round": 0}, {"fill": "#FFFFFF"}], "hidden": True, "position": [0, 406], "span": "0f-75f", "check": OK,
     "anim": {"x": bake(lambda f: sweep(f) - 1500, 14, 48)}}
L(w)
L(slab("bar1", 12, 800, 0, INK, position=[0, 406], span="14f-46f", mblur=True, check=OK, anim={"x": bake(sweep, 14, 46)}))

# 2. names. Same place, new mess; two lines close on the middle and three become one.
Q0, Q1 = B + 22, B + 38
gap = lambda f: lerp(1, 0, inout((f - Q0) / (Q1 - Q0), 3))
for k, (s, tl) in enumerate(zip(["BLUE BOTTLE COF", "SQ *BLUE BOTTLE", "Bluebottle #0142"], [(1.5, -20, 2), (-1.2, 40, -3), (1.8, 10, 4)])):
    end = Q1 - 4
    g = big(f"s{k}", YS[k], s, 168, INKS[k], PAPER, f"{B}f-{end}f", tl, B)
    r, dx, dy = tl
    j = lambda f: spring(f - B, 12, 0.2)
    g[0]["anim"] = {"rotate": bake(lambda f: r * j(f) * gap(f), B, end), "position": bake(lambda f: [X0 + dx * j(f) * gap(f), YS[1] + (YS[k] - YS[1]) * gap(f) + dy * j(f) * gap(f)], B, end)}
    layers += g
for sg, nm in ((-1, "u"), (1, "d")):
    L(slab(f"bar2{nm}", 2200, 12, 0, INK, position=[960, 406], span=f"{B+12}f-{Q1-2}f", mblur=True, check=OK,
           anim={"y": bake(lambda f: 406 + sg * (lerp(700, 372 * gap(f) + 8, out((f - B - 12) / 10, 3))), B + 12, Q1 - 2)}))

# 3. one clean slat. It opens out into its whole row, drops a twin, loses it, and shrinks back to its place in the sheet.
M0, POP, OUT, PULL = Q1 - 4, C + 6, C + 48, C + 58
RW, RH = 1680, 186
sx, sy = slot(HI)
def pull(f):
    return inout((f - PULL) / 30, 4)
def twin(f):
    return spring(f - POP, 15, 0.14)
def closing(f):
    return spring(f - OUT - 6, 16, 0.1)
def rect(f):
    a = spring(f - C, 16, 0.08)
    e = spring(f - M0, 14, 0.18)
    w, h = lerp(W, RW, a), lerp(lerp(70, H, e), RH, a)
    x = lerp(X0 + W / 2, 960, a)
    y = 406 - 112 * twin(f) + 112 * closing(f)
    p = pull(f)
    return lerp(x, sx, p), lerp(y, sy, p), lerp(w, 604, p), lerp(h, 30, p)
span = f"{M0}f-{DUR}f"
def row(id, rc, a, b, fill0, sp, dup=False):
    """A full row as one slab and three texts, all driven by rc(f) -> x, y, w, h."""
    k = dict(span=sp, check=OK, mblur=True)
    s = slab(f"{id}-s", RW, RH, 34, fill0, position=rc(a)[:2], **k)
    s["anim"] = {"position": bake(lambda f: rc(f)[:2], a, b)}
    s["shapes"][0]["anim"] = {"width": bake(lambda f: rc(f)[2], a, b), "height": bake(lambda f: rc(f)[3], a, b), "round": bake(lambda f: lerp(7, 34, clamp((rc(f)[3] - 30) / 156)), a, b)}
    return s

big_name = 168
L(row("hero", rect, M0, DUR, NEAT, span))
z = lambda f: rect(f)[2] / 604                          # the row's text scales with its width
def left(f):
    x, y, w, h = rect(f)
    return x - w / 2
shrink = lambda f: spring(f - C, 16, 0.05)
nm = text("hero-v", "Blue Bottle Coffee", inter(168, 600), INK, 0, 0, span=span, check=OK, mblur=True, style={"tracking": -28})
def nm_size(f):
    return lerp(168, 17.5 * z(f), shrink(f)) / 168
nm["anim"] = {"position": bake(lambda f: [left(f) + lerp(54, 142 * z(f), shrink(f)), rect(f)[1] + 0.36 * 168 * nm_size(f)], M0, DUR),
              "scale": bake(nm_size, M0, DUR, nd=4), "opacity": [[M0, 0, "linear"], [M0 + 3, 1]]}
L(nm)
for key, s, al, wt, off in (("d", "Aug 14, 2026", "left", 500, 14), ("a", "51.38", "right", 600, 590)):
    t = text(f"hero-{key}", s, inter(48.7, wt), INK, 0, 0, al, span=f"{C}f-{DUR}f", check=OK, mblur=True)
    slide = lambda f, sg=(-1 if al == "left" else 1): sg * 150 * (1 - spring(f - C, 15, 0.08))
    t["anim"] = {"position": bake(lambda f: [left(f) + off * z(f) + slide(f), rect(f)[1] + 0.36 * 17.5 * z(f)], C, DUR), "scale": bake(lambda f: z(f) * 17.5 / 48.7, C, DUR, nd=4),
                 "opacity": [[C + 3, 0, "linear"], [C + 9, 1]]}
    L(t)

# the twin
def tw(f):
    x = 960 + 34 * spring(f - C - 26, 9, 0.3) - 60 * out((f - OUT + 6) / 6, 2) * (f > OUT - 6) + 2600 * inn((f - OUT) / 9, 2)
    return x, 406 + 100 * twin(f), RW, RH
E0, E1 = POP, OUT + 10
L({"id": "twin", "pivot": True, "position": [960, 406], "span": f"{E0}f-{E1}f", "anim": {"position": bake(lambda f: tw(f)[:2], E0, E1)}})
k = dict(parent="twin", span=f"{E0}f-{E1}f", check=OK, mblur=True)
flag = lambda a, b: [[C + 25, a, "linear"], [C + 29, b]]
t = slab("twin-s", RW, RH, 34, NEAT, **k)
t["shapes"][-1]["anim"] = {"color": flag(NEAT, INK)}
L(t)
Z = RW / 604
for key, s, al, wt, off in (("d", "Aug 14, 2026", "left", 500, 14), ("v", "Blue Bottle Coffee", "left", 600, 142), ("a", "51.38", "right", 600, 590)):
    L(text(f"twin-{key}", s, inter(48.7, wt), INK, -RW / 2 + off * Z, 0.36 * 48.7, al, anim={"fill": flag(INK, PAPER)} if False else {}, **k))
    layers[-1].pop("anim")
    layers.append(dict(layers[-1], id=f"twin-{key}2", fill=PAPER, anim={"opacity": [[C + 25, 0, "linear"], [C + 29, 1]]}))

# the other 85 rows come in as the camera pulls out
for i, o in enumerate(SHEET):
    if i == HI:
        continue
    x, y = slot(i)
    dx, dy = x - sx, y - sy
    a, b = PULL + 4, DUR
    def at(f):
        p = pull(f)
        k_ = rect(f)[2] / 604
        far = (1 - p) * 1150
        return [rect(f)[0] + dx * k_, rect(f)[1] + dy * k_ + (far if dy > 0 else -far if dy < 0 else 0)], k_
    L({"id": f"o{i}", "pivot": True, "position": [x, y], "span": f"{a}f-{b}f", "anim": {"position": bake(lambda f: at(f)[0], a, b), "scale": bake(lambda f: at(f)[1], a, b, nd=4)}})
    k = dict(parent=f"o{i}", span=f"{a}f-{b}f", check=OK, mblur=True)
    L(slab(f"o{i}-s", 604, 30, 7, NEAT, **k))
    L(text(f"o{i}-d", o["date"], inter(17.5, 500), INK, -288, 6.3, **k))
    L(text(f"o{i}-v", o["clean"], inter(17.5, 600), INK, -160, 6.3, **k))
    L(text(f"o{i}-a", o["amt"], inter(17.5, 600), INK, 288, 6.3, "right", **k))

if __name__ == "__main__":
    cli("same", scene(DUR, layers, comps=comps))
