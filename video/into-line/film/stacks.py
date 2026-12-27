"""Bars 8-9. The tidy sheet tips over and its 86 rows pile up by category, each as thick as its amount."""
from kit import *
from data import rows, CATS

DUR = 240
NEAT = "#E3E0D5"
WALL = "#565146"
OK = {"offscreen": "intended", "unsafe": "intended"}
SHEET = [o for o in rows() if not o.get("dup")]
FOOT, GAP, TALL = 132, 176, 640
PX = TALL / CATS[0][1]                          # px of height per cent, the same for every stack
FULL = ["Advertising", "Contractors & Freelance", "Office & Workspace", "Travel & Transport", "Office Supplies", "Software", "Cloud", "Utilities", "Payroll & HR", "Meals"]
sx = lambda c: (c - 4.5) * GAP
SY = -40

def slot(i):                                    # from the middle of the frame
    c, r = divmod(i, 29)
    return (c - 1) * 632, (r - 14) * 35

PLUNGE = 196
def tilt(f):
    return -61 * inout((f - 2) / 62, 2.6) * (1 - inout((f - PLUNGE) / 40, 2.4))
def spin(f):
    a = 34 * inout((f - 2) / 74, 2.4) + 7 * clamp((f - 40) / 152)
    return lerp(a, 90, inout((f - PLUNGE + 4) / 46, 2.4))
Z0 = -1920 * 50 / 36
def dive(f):
    return clamp((f - PLUNGE) / 43)
def cam(f):
    """x, y, z of the camera. It eases back and down for the piles, then falls into the top of the tallest."""
    a = inout((f - 6) / 90, 2.2)
    x, y, z = lerp(960, 985, a), lerp(540, 356, a), lerp(Z0, Z0 * 1.24, a)
    d = dive(f)
    e = inout(d, 2.2)
    top = -TALL
    dist0, dist1 = top - z, 118
    dist = math.exp(lerp(math.log(dist0), math.log(dist1), inout(d, 1.9)))
    # where the tallest pile ends up once the table is flat again and turned a quarter
    tx, ty = 960 - SY, 540 + sx(0)
    return [lerp(x, tx, e), lerp(y, ty, e)], top - dist if f > PLUNGE else z

layers = [ground(PAPER)]
L = layers.append
D3 = {"3d": True}
L({"id": "cam", "camera": True, "position": [960, 540], "z": Z0, "anim": {"position": bake(lambda f: cam(f)[0], 0, DUR), "z": bake(lambda f: cam(f)[1], 0, DUR)}})
L({"id": "tilt", "pivot": True, **D3, "position": [960, 540], "anim": {"rotate-x": bake(tilt, 0, DUR, nd=3)}})
L({"id": "rig", "pivot": True, **D3, "position": [0, 0], "parent": "tilt", "anim": {"rotate": bake(spin, 0, DUR, nd=3)}})
L({"id": "fill", "light": "ambient", "intensity": 0.42, "parent": "rig", "position": [0, 0]})
RX, RY = 24, 40
face = math.cos(math.radians(RX)) * math.cos(math.radians(RY))
L({"id": "sun", "light": "directional", "intensity": round(0.58 / face, 4), "parent": "rig", "position": [0, 0], "z": -900, "rotate-x": RX, "rotate-y": RY})

# ---- who goes where, and when ----
piles = [[] for _ in CATS]
for i, o in enumerate(SHEET):
    piles[o["cat"]].append(i)
fly = {}
for c, ids in enumerate(piles):
    t0 = 16 + c * 7.5
    ids.sort(key=lambda i: -SHEET[i]["cents"])
    h = 0
    for k, i in enumerate(ids):
        th = SHEET[i]["cents"] * PX
        fly[i] = dict(c=c, t=t0 + 44 * (k / max(17, len(ids))) ** 0.9, base=h, th=th)
        h += th
LAND = 24
done = [max(fly[i]["t"] for i in ids) + LAND for ids in piles]

# ---- on the table: shadows and names ----
for c, ids in enumerate(piles):
    h = sum(fly[i]["th"] for i in ids)
    a = FOOT / 2
    def hull(f):
        g = clamp((f - fly[ids[0]]["t"] - LAND * 0.55) / (done[c] - fly[ids[0]]["t"] - LAND * 0.55 + 1))
        s, q = h * 0.62 * out(g, 1.4), 0.50
        u, v = round(s, 1), round(s * q, 1)
        k = a * out(clamp((f - fly[ids[0]]["t"] - LAND * 0.5) / 10), 2)
        k = round(max(k, 0.1), 1)
        return f"M{-k},{-k} L{k},{-k} L{k+u},{-k+v} L{k+u},{k+v} L{-k+u},{k+v} L{-k},{k} Z"
    f0 = int(fly[ids[0]]["t"] + LAND * 0.5)
    L({"id": f"sh{c}", "shapes": [{"path": hull(f0), "anim": {"path": [[f, hull(f), "linear"] for f in range(f0, int(done[c]) + 3)]}}, {"fill": "#DDD9CC"}],
       **D3, "parent": "rig", "position": [sx(c), SY], "z": 0, "span": f"{f0}f-{DUR}f", "check": OK})
    t = 96 + 4 * c
    amt = f"{CATS[c][1]/100:,.2f}"
    for key, s, w, col, dx in (("n", FULL[c], 600, INK, -8), ("a", amt, 500, MUTED, 40)):
        L(text(f"{key}{c}", s, inter(41, w), col, sx(c) + dx, SY + a + 34, "right", parent="rig", **D3, z=-0.4, rotate=-90, span=f"{t}f-{DUR}f", check=OK,
               anim={"y": bake(lambda f: SY + a + 34 + 60 * (1 - spring(f - t - (4 if key == "a" else 0), 18, 0.05)), t, t + 30), "opacity": [[t, 0, "linear"], [t + 8, 1]]}))

# ---- the rows ----
order = sorted(range(86), key=lambda i: (fly[i]["c"], fly[i]["base"]))
for i in order:
    o, w = SHEET[i], fly[i]
    x0, y0 = slot(i)
    x1, y1 = sx(w["c"]), SY
    t = w["t"]
    e = lambda f: inout((f - t) / LAND, 2.3)
    def P(f):
        p = e(f)
        lift = math.sin(math.pi * clamp((f - t) / LAND) ** 0.8) * (150 + w["base"] * 0.25)
        return [lerp(x0, x1, p), lerp(y0, y1, p)], -(w["base"] * out(clamp((f - t) / LAND), 2) + lift)
    a, b = int(t), int(t + LAND) + 2
    pid = f"r{i}"
    L({"id": pid, "pivot": True, **D3, "parent": "rig", "position": [x0, y0], "anim": {"position": bake(lambda f: P(f)[0], a, b), "z": bake(lambda f: P(f)[1], a, b)}})
    ex = lambda f: max(0, w["th"] - 0.7) * out(clamp((f - t - 2) / (LAND - 4)), 2)
    s = {"id": pid + "-s", "shapes": [{"rect": [604, 30], "round": 7, "anim": {"width": bake(lambda f: lerp(604, FOOT, e(f)), a, b), "height": bake(lambda f: lerp(30, FOOT, e(f)), a, b), "round": bake(lambda f: lerp(7, 10, e(f)), a, b)}},
                                      {"fill": NEAT}], **D3, "parent": pid, "position": [0, 0], "extrude": 0, "side": WALL, "check": OK,
         "anim": {"extrude": bake(ex, a, b), "z": bake(lambda f: -ex(f), a, b)}}
    L(s)
    for key, words, x, al, wt in (("d", o["date"], -288, "left", 500), ("v", o["clean"], -160, "left", 600), ("m", o["amt"], 288, "right", 600)):
        L(text(f"{pid}-{key}", words, inter(17.5, wt), INK, x, 6.3, al, parent=pid, **D3, z=-0.3, span=f"0f-{a+9}f", check=OK,
               anim={"opacity": [[a, 1, "linear"], [a + 8, 0]], "z": [[a, -0.3, "linear"], [a + 9, -w["th"] * 0.5 - 1]]}))

# ---- the human voice, in the room the piles leave ----
for k, (words, t, y) in enumerate((("Every dollar", 102, 268), ("in its place.", 114, 444))):
    L(text(f"cap{k}", words, f"{SERIF} 190", INK, 940, y, span=f"{t}f-{PLUNGE+13}f", check=OK, mblur=True, style={"tracking": -18},
           anim={"y": bake(lambda f: y + 90 * (1 - spring(f - t, 16, 0.08)) - 900 * inn((f - PLUNGE - 1) / 12, 2.4), t, PLUNGE + 13), "opacity": [[t, 0, "linear"], [t + 6, 1]]}))

cues("stacks", {"land": [[round(fly[i]["t"] + LAND, 2), fly[i]["c"], SHEET[i]["cents"]] for i in fly], "done": done})

if __name__ == "__main__":
    cli("stacks", scene(DUR, layers))
