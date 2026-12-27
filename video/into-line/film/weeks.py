"""Bars 14-19. Sent. Then every week, all year, and the year folds into the mark. One shot, no cuts."""
import re
from kit import *

DUR = 720
OK = {"offscreen": "intended", "unsafe": "intended"}
CX, CY = 960, 540
N, DEG = 52, 360 / 52
R0, R1, TH = 300, 460, 26             # a week is a slat, 160 x 26, set round a wheel
CLOSE = 3.0
LIGHT, DARK = "#DDD9CD", "#06281D"
BAR = 120
SHRINK, TICK, PULL, GATHER, LAND = 74, 120, 240, 318, 360
JOBS = ["Expenses", "Invoices", "Receipts", "Weekly report", "Reminders", "Timesheets", "Client updates", "Meeting notes"]

layers = [ground(PAPER)]
L = layers.append

# ---- the wheel ----
def zoom(f):
    p = inout((f - PULL) / 48, 3.2)
    return math.exp(lerp(math.log(CLOSE), 0, p))
def centre(f):
    return CX + 1160 * (zoom(f) - 1) / (CLOSE - 1)
def steps(f):                          # one ratchet per beat, then a long easy turn
    s = sum(spring(f - (TICK + 30 * k), 13, 0.13) for k in range(1, 4))
    g = clamp((f - PULL) / (LAND - PULL))
    return s + 13 * (g * g * (3 - 2 * g) if f >= PULL else 0)
def passed(i):                         # when week i is done
    if i < 4:
        return TICK + 30 * i if i else 0
    return PULL + 6 + 66 * inout((i - 4) / (N - 5), 1.35)

L({"id": "wheel", "pivot": True, "position": [centre(0), CY], "span": f"0f-{GATHER}f",
   "anim": {"x": bake(centre, PULL - 1, GATHER), "scale": bake(zoom, PULL - 1, GATHER, nd=4), "rotate": bake(lambda f: steps(f) * DEG, TICK, GATHER, nd=3)}})

def polar(r, a):
    return [r * math.cos(math.radians(a)), r * math.sin(math.radians(a))]

RM = (R0 + R1) / 2
for i in range(N):
    a, near = 180 - i * DEG, min(i, N - i)
    t, first = passed(i), i == 0
    fill = {"fill": GREEN if first else LIGHT}
    keys = ([[TICK + 30, GREEN], [TICK + 40, INK]] if first else
            [[round(t, 1) - 1.5, LIGHT, "linear"], [round(t, 1) + 1.5, GREEN], [t + (30 if i < 4 else 5), GREEN, "linear"], [t + (40 if i < 4 else 13), INK]])
    fill["anim"] = {"color": [[f"{k[0]:g}f"] + k[1:] for k in keys]}
    d = {"id": f"w{i}", "shapes": [{"rect": [R1 - R0, TH], "round": 7}, fill], "parent": "wheel", "position": polar(RM, a), "rotate": -i * DEG, "mblur": True, "check": OK,
         "span": f"{SHRINK + 30 if first else SHRINK + 10}f-{GATHER}f"}
    if not first:
        turn = -i * DEG if i <= N // 2 else (N - i) * DEG
        fan = lambda f, turn=turn: turn * spring(f - SHRINK - 13, 21, 0.1)
        d["anim"] = {"position": bake(lambda f: polar(RM, 180 + fan(f)), SHRINK + 10, SHRINK + 52), "rotate": bake(fan, SHRINK + 10, SHRINK + 52, nd=3)}
        d.pop("position"), d.pop("rotate")
    L(d)
    if i <= 9 or i >= N - 4:
        psi = -i * DEG
        c, s = math.cos(math.radians(psi)), math.sin(math.radians(psi))
        def at(u, v):
            return [u * c - v * s, u * s + v * c]
        base = dict(parent="wheel", rotate=psi, check=OK, span=f"{SHRINK + 30}f-{PULL + 30}f", mblur=True, style={"tracking": -8})
        job = JOBS[i % len(JOBS)]
        done = TICK + 30 * (i + 1) if i < 4 else t + 5
        show = SHRINK + 36 + 1.6 * near
        L(text(f"j{i}", job, inter(15, 600), DARK if i < 4 else INK, *at(-R1 + 11, 5.3), **base,
               anim={"opacity": [[show, 0, "linear"], [show + 6, 1, "hold"], [min(done, PULL + 8), 1, "linear"], [min(done, PULL + 8) + 8, 0]]}))
        if i < 4:
            L(text(f"k{i}", job, inter(15, 600), PAPER, *at(-R1 + 11, 5.3), **base,
                   anim={"opacity": [[done, 0, "linear"], [done + 8, 1, "hold"], [max(done + 9, PULL + 8), 1, "linear"], [max(done + 9, PULL + 8) + 8, 0]]}))

# ---- "Every week." ----
def rise(id, s, size, x, y, t, end=None, font=SERIF, fill=INK, dy=None, gone=None, **kw):
    dy = dy or size * 0.62
    keys = bake(lambda f: y + dy * (1 - spring(f - t, 17, 0.05)), t, t + 24)
    op = [[t, 0, "linear"], [t + 5, 1, "hold"]]
    if end:
        op += [[end - 5, 1, "linear"], [end, 0]]
    d = text(id, s, f"{font} {size}", fill, x, y, span=f"{t}f-{end or DUR}f", mblur=True, check=OK, style={"tracking": -18, **kw.pop("style", {})}, anim={"y": keys, "opacity": op}, **kw)
    L(d)
L({"id": "ev", "pivot": True, "position": [0, 0], "anim": {"x": bake(lambda f: -900 * inn((f - PULL - 2) / 20, 2.6), PULL, PULL + 24)}})
rise("ev1", "Every", 250, 108, 520, 108, PULL + 24, parent="ev")
rise("ev2", "week.", 250, 108, 730, 116, PULL + 24, parent="ev")
rise("yr", "All year.", 168, CX, CY + 50, PULL + 36, GATHER + 6, align="center")

# ---- the year folds up: 52 slats, six blades ----
SVG = open(os.path.join(HERE, "..", "..", "..", "app", "public", "zwork.svg")).read()
MARK = re.search(r'\bd="([^"]+)"', SVG).group(1)
def blade(sub):
    n = [float(x) for x in re.findall(r"-?\d+\.?\d*", sub)]
    p = [(n[k] - 20, n[k + 1] - 20) for k in range(0, len(n), 2)]
    return p                            # M, then L C C C four times
BLADES = [blade(s) for s in MARK.split("Z") if s.strip()]
SC = 15.0
def frame_of(p):
    """centre, and the direction the long side runs"""
    ends = [p[0], p[1], p[4], p[5], p[8], p[9], p[12], p[13]]
    cx, cy = sum(q[0] for q in ends) / 8, sum(q[1] for q in ends) / 8
    return cx, cy
INFO = []
for p in BLADES:
    cx, cy = frame_of(p)
    INFO.append((math.hypot(cx, cy) * SC, math.degrees(math.atan2(cy, cx)), p, cx, cy))
def rect_like(p, a):
    """a slat with the same points, in the same order, as blade p when it lies along angle a"""
    ca, sa = math.cos(math.radians(a)), math.sin(math.radians(a))
    cx, cy = frame_of(p)
    loc = [((x - cx) * ca + (y - cy) * sa, -(x - cx) * sa + (y - cy) * ca) for x, y in p]
    hl, hw, r = (R1 - R0) / 2, TH / 2, 7
    res = [None] * len(loc)
    # corners are the four cubic runs: points 1..4, 5..8, 9..12, 13..16 (end of L, two handles, end of C)
    idx = [(1, 2, 3, 4), (5, 6, 7, 8), (9, 10, 11, 12), (13, 14, 15, 16)]
    mid = [(sum(loc[k][0] for k in run) / 4, sum(loc[k][1] for k in run) / 4) for run in idx]
    for run, (mx, my) in zip(idx, mid):
        sx = 1 if mx > 0 else -1
        twin = next(o for o in mid if o != (mx, my) and (o[0] > 0) == (mx > 0))      # the blades lean, so the sides are told apart in pairs
        sy = 1 if my > twin[1] else -1
        A, B = (sx * (hl - r), sy * hw), (sx * hl, sy * (hw - r))
        if abs(loc[run[0]][0]) > abs(loc[run[3]][0]):
            A, B = B, A
        K = (sx * hl, sy * hw)
        h = 0.5523
        res[run[0]], res[run[3]] = A, B
        res[run[1]] = (lerp(A[0], K[0], h), lerp(A[1], K[1], h))
        res[run[2]] = (lerp(B[0], K[0], h), lerp(B[1], K[1], h))
    res[0] = res[16]
    return res, [(x * SC, y * SC) for x, y in loc]
end_turn = steps(LAND) * DEG
order = sorted(range(N), key=lambda i: (180 - i * DEG + end_turn) % 360)
def near_deg(a, b):
    return (a - b + 180) % 360 - 180
for i in range(N):
    a_end = 180 - i * DEG + end_turn
    g = min(range(6), key=lambda k: abs(near_deg(INFO[k][1], a_end)))
    rr, ang, p, cx, cy = INFO[g]
    off = near_deg(ang, a_end)
    R, B = rect_like(p, ang)
    late = 7 * (1 - abs(off) / 31)
    def shape(f, i=i, rr=rr, off=off, R=R, B=B, late=late):
        q = inout((f - GATHER - late) / (LAND - GATHER - late), 2.8)
        th = 180 - i * DEG + steps(f) * DEG + off * q
        rad = lerp(RM, rr, q) + 46 * math.sin(math.pi * clamp((f - GATHER) / 22)) * (1 - q)
        c, s = math.cos(math.radians(th)), math.sin(math.radians(th))
        ox, oy = CX + rad * c, CY + rad * s
        pts = [(ox + x * c - y * s, oy + x * s + y * c) for x, y in ((lerp(u[0], v[0], q), lerp(u[1], v[1], q)) for u, v in zip(R, B))]
        o = "M{:.1f},{:.1f}".format(*pts[0])
        for k in range(1, 17, 4):
            o += " L{:.1f},{:.1f} C{:.1f},{:.1f} {:.1f},{:.1f} {:.1f},{:.1f}".format(*pts[k], *pts[k + 1], *pts[k + 2], *pts[k + 3])
        return o + " Z"
    keys = [[f"{f}f", shape(f), "linear"] for f in range(GATHER, LAND + 1)]
    L({"id": f"g{i}", "shapes": [{"path": keys[0][1], "anim": {"path": keys}}, {"fill": INK}], "position": [0, 0], "anchor": [0, 0], "span": f"{GATHER}f-{LAND}f", "mblur": True, "check": OK})

# ---- the mark, the name, the promise ----
NAME, DOCK = 396, 456
def mark_scale(f):
    s = SC * (1 + 0.075 * math.exp(-(f - LAND) / 5.5) * math.cos((f - LAND) / 4.2)) if f >= LAND else SC
    s = lerp(s, 9.2, inout((f - NAME + 6) / 26, 3))
    return lerp(s, 3.0, inout((f - DOCK) / 30, 3.2))
def mark_at(f):
    x = lerp(CX, 620, inout((f - NAME + 6) / 26, 3))
    k = inout((f - DOCK) / 30, 3.2)
    return [lerp(x, 120 + 57, k), lerp(CY, 168, k)]
blades = [{"group": [{"path": s.strip() + " Z"}, {"fill": INK}]} for s in MARK.split("Z") if s.strip()]
L({"id": "mark", "shapes": blades, "anchor": [20, 20], "position": [CX, CY], "span": f"{LAND}f-{DUR}f", "mblur": True, "check": OK,
   "anim": {"position": bake(mark_at, LAND, DOCK + 32), "scale": bake(mark_scale, LAND, DOCK + 32, nd=4)}})
# the name slides out from behind the mark; the box that hides it moves with the mark
def name_k(f):
    return lerp(1.0, 3.0 / 9.2, inout((f - DOCK) / 30, 3.2))
def name_at(f):
    m = mark_at(f)
    return [m[0] + 236 * name_k(f), m[1]]
L({"id": "nm", "pivot": True, "mblur": True, "position": name_at(NAME), "span": f"{NAME}f-{DUR}f", "anim": {"position": bake(name_at, NAME, DOCK + 32), "scale": bake(name_k, NAME, DOCK + 32, nd=4)}})
L(slab("nmbox", 1100, 420, 0, "#FFFFFF", parent="nm", position=[550, 0], hidden=True, span=f"{NAME}f-{DUR}f", check=OK))
L(text("nmt", "zWork", inter(290, 600), INK, 0, 104, parent="nm", matte="nmbox alpha", span=f"{NAME}f-{DUR}f", mblur=True, check=OK, style={"tracking": -45},
       anim={"x": bake(lambda f: -880 * (1 - out((f - NAME) / 26, 4)), NAME, NAME + 28)}))

rise("e1", "Your weekly", 262, 108, 520, DOCK + 19)
rise("e2", "paperwork,", 262, 108, 756, DOCK + 26)
rise("e3", "done.", 262, 1150, 756, DOCK + 60, font=SERIF_I)
L(text("price", "$12 a month.  Free with your own key.  Mac, Windows and Linux.", inter(44, 500), SOFT, 116, 940, span=f"{DOCK + 90}f-{DUR}f", style={"tracking": -8},
       anim={"opacity": [[DOCK + 90, 0, "linear"], [DOCK + 102, 1]], "y": bake(lambda f: 940 + 22 * (1 - out((f - DOCK - 84) / 18, 4)), DOCK + 90, DOCK + 110)}))

# ---- on top: the green the last shot flew into. "Sent." and then it closes to one slat ----
def green(f):
    p = inout((f - SHRINK) / 30, 3.4)
    return lerp(2100, 480, p), lerp(1260, 78, p), lerp(0, 21, p), lerp(CX, 740 + 240, p)
g = {"rect": [2100, 1260], "round": 0, "anim": {"width": bake(lambda f: green(f)[0], SHRINK, SHRINK + 30), "height": bake(lambda f: green(f)[1], SHRINK, SHRINK + 30), "round": bake(lambda f: green(f)[2], SHRINK, SHRINK + 30)}}
L({"id": "flood", "shapes": [g, {"fill": GREEN}], "position": [CX, CY], "span": f"0f-{SHRINK + 30}f", "mblur": True, "check": OK, "anim": {"x": bake(lambda f: green(f)[3], SHRINK, SHRINK + 30)}})
fly = lambda f: lerp(-700, 2700, clamp((f - 2) / 15) ** 1.15)
L({"id": "wipe", "rect": "3000x1400", "position": [-1500, 540], "fill": "#FFFFFF", "hidden": True, "span": f"0f-{SHRINK + 40}f", "check": OK, "anim": {"x": bake(lambda f: fly(f) - 1500, 0, 20)}})
L({"id": "ride", "pivot": True, "position": [CX, CY], "span": f"0f-{SHRINK + 40}f",
   "anim": {"x": bake(lambda f: green(f)[3], SHRINK, SHRINK + 30), "scale": bake(lambda f: green(f)[1] / 1260 * lerp(1, 1.05, clamp(f / SHRINK)), 0, SHRINK + 30, nd=4)}})
L(text("sent", "Sent.", f"{SERIF} 640", DARK, 0, 200, parent="ride", span=f"0f-{SHRINK + 36}f", matte="wipe alpha", mblur=True, check=OK, style={"tracking": -26, "align": "center"},
       anim={"opacity": [[SHRINK + 28, 1, "linear"], [SHRINK + 35, 0]]}))
L(slab("file", 620, 110, 30, PAPER, position=[-700, 540], span="0f-20f", mblur=True, check=OK, anim={"x": bake(lambda f: fly(f) + 40, 0, 20)}))

cues("weeks", {"tick": [round(passed(i), 2) for i in range(N)]})

cli("weeks", scene(DUR, layers))
