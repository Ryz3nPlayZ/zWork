"""Small helpers that write nakkash scene files."""
import json, math, os, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "renders")
NAK = os.environ.get("NAKKASH", "nakkash")

PAPER, RAISED, SUNKEN, LINE, STRONG = "#F2F0E8", "#EAE8E0", "#F6F4EC", "#DAD6CA", "#C8C4B8"
INK, SOFT, MUTED, FAINT = "#302E28", "#504C44", "#6E6A60", "#9B968A"
NIGHT, CREAM, GREEN = "#161618", "#ECECEA", "#10B981"
SERIF, SERIF_I = "InstrumentSerif-Regular", "InstrumentSerif-Italic"
INKS = ["#302E28", "#3A3831", "#27251F", "#34322B"]


def inter(size, wght=500):
    return f"Inter Variable {size:g} {wght}"


def clamp(x, a=0.0, b=1.0):
    return a if x < a else b if x > b else x


def lerp(a, b, t):
    return a + (b - a) * t


def spring(t, dur, bounce=0.12):
    """Step response, 0 to 1, that has settled by about dur frames."""
    if t <= 0:
        return 0.0
    z = 1 - bounce * 2 if bounce < 0.5 else 0.05
    w = 5.2 / (dur * max(z, 0.35))
    if z >= 1:
        return 1 - math.exp(-w * t) * (1 + w * t)
    wd = w * math.sqrt(1 - z * z)
    return 1 - math.exp(-z * w * t) * (math.cos(wd * t) + z * w / wd * math.sin(wd * t))


def out(p, n=3):
    return 1 - (1 - clamp(p)) ** n


def inn(p, n=3):
    return clamp(p) ** n


def inout(p, n=3):
    p = clamp(p)
    return 0.5 * (2 * p) ** n if p < 0.5 else 1 - 0.5 * (2 - 2 * p) ** n


def bake(fn, a, b, step=1, nd=2):
    """Per-frame keys of fn(frame) from a to b."""
    keys, fs = [], list(range(int(a), int(b) + 1, step))
    if fs[-1] != int(b):
        fs.append(int(b))
    for f in fs:
        v = fn(f)
        v = [round(x, nd) for x in v] if isinstance(v, (list, tuple)) else round(v, nd) if not isinstance(v, str) else v
        keys.append([f, v, "linear"])
    # drop the middle of flat runs
    slim = [k for i, k in enumerate(keys) if i in (0, len(keys) - 1) or not (keys[i - 1][1] == k[1] == keys[i + 1][1])]
    return slim


def scene(dur, layers, bg=PAPER, comps=None, shutter="180 -90 12", **kw):
    d = {"nakkash": 1, "size": "1080p", "fps": 60, "dur": f"{int(dur)}f", "bg": bg, "shutter": shutter,
         "fonts": ["../fonts/instrument-serif-regular.ttf", "../fonts/instrument-serif-italic.ttf"], "layers": layers}
    if comps:
        d["comps"] = comps
    d.update(kw)
    return d


def ground(color, id="ground"):
    return {"id": id, "rect": "1920x1080", "at": "960 540", "fill": color}


def slab(id, w, h, r, fill, stroke=None, sw=2, **kw):
    items = [{"rect": [w, h], "round": r}]
    if stroke:
        items.append({"stroke": stroke, "width": sw})
    items.append({"fill": fill})
    return {"id": id, "shapes": items, **kw}


def text(id, s, font, fill, x, y, align="left", **kw):
    st = {"align": align, **kw.pop("style", {})}
    return {"id": id, "text": s, "font": font, "fill": fill, "position": [x, y], "anchor": [0, 0], "style": st, **kw}


def write(name, d):
    os.makedirs(OUT, exist_ok=True)
    p = os.path.join(HERE, name + ".json")
    with open(p, "w") as f:
        json.dump(d, f, separators=(",", ":"))
    return p


def cues(name, d):
    """Picture times, in this shot's own frames, for the sound to follow."""
    with open(os.path.join(HERE, "..", "audio", f"cues_{name}.json"), "w") as f:
        json.dump(d, f)


def run(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode:
        errs = [l[:260] for l in (r.stderr + r.stdout).splitlines() if "error" in l.lower()]
        sys.exit("\n".join(errs[:5]) or r.stderr[-600:])


def cli(name, d):
    """python shot.py                      write the scene
    python shot.py sheet 0,30,60 [cols] [width]   contact sheet
    python shot.py film                   full render"""
    p = write(name, d)
    a = sys.argv[1:]
    if not a:
        print(p, os.path.getsize(p) // 1024, "KB")
        return
    if a[0] == "sheet":
        cols, w = (a[2] if len(a) > 2 else "4"), (a[3] if len(a) > 3 else "480")
        run([NAK, "render", p, "--frames", a[1], "--sheet", os.path.join(OUT, name + "_sheet.png"), "--columns", cols, "--tile-width", w])
    elif a[0] == "film":
        run([NAK, "render", p, "--quality", "precise", "--dither", "--out", os.path.join(OUT, name + ".mp4")])
