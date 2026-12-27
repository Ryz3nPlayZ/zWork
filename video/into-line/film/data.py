"""The bank export. Category totals and counts are from a real zWork run; the single rows are invented
to add up to them exactly, except Blue Bottle $51.38, which really was charged twice."""
import random

CATS = [  # name, total in cents, rows, vendors as a bank writes them -> clean name
    ("Advertising", 1532032, 17, [("GOOGLE *ADS4418", "Google Ads"), ("FACEBK *9KQ2", "Meta Ads"), ("LINKEDIN ADS IE", "LinkedIn Ads")]),
    ("Contractors & Freelance", 1281635, 10, [("UPWORK -7731REF", "Upwork"), ("FIVERR EUR LIM", "Fiverr")]),
    ("Office & Workspace", 645000, 3, [("WEWORK 0117 NYC", "WeWork")]),
    ("Travel & Transport", 514640, 14, [("UBER   *TRIP", "Uber"), ("DELTA AIR 0062", "Delta"), ("LYFT *RIDE SUN", "Lyft"), ("AMTRAK TEL 24X", "Amtrak")]),
    ("Office Supplies", 107874, 11, [("STAPLES 00114", "Staples"), ("AMZN MKTP US*2K", "Amazon")]),
    ("Software", 75222, 12, [("ADOBE *CREATIVE", "Adobe"), ("NOTION LABS INC", "Notion"), ("ZOOM.US 888-79", "Zoom"), ("SLACK T03AB1", "Slack")]),
    ("Cloud", 74493, 5, [("AWS EMEA *8821", "AWS"), ("DIGITALOCEAN.C", "DigitalOcean")]),
    ("Utilities", 63034, 3, [("CON ED OF NY WB", "Con Edison"), ("VERIZON*BILL", "Verizon")]),
    ("Payroll & HR", 44700, 3, [("GUSTO FEE 3310", "Gusto")]),
    ("Meals", 30148, 8, [("SQ *SWEETGREEN", "Sweetgreen"), ("BLUE BOTTLE COF", "Blue Bottle Coffee"), ("TST* JOES PIZZA", "Joe's Pizza")]),
]
TOTAL = 4368778
assert sum(c[1] for c in CATS) == TOTAL and sum(c[2] for c in CATS) == 86
MON = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split()


def messy_date(m, d, k):
    return (f"{m:02d}/{d:02d}/26", f"{d} {MON[m-1]} 2026", f"2026.{m}.{d}")[k % 3]


def rows():
    r = random.Random(31)
    out = []
    for ci, (cat, total, n, vendors) in enumerate(CATS):
        fixed = 1 if cat == "Meals" else 0
        left, k = total - 5138 * fixed, n - fixed
        w = [0.55 + r.random() for _ in range(k)]
        amts = [int(left * x / sum(w)) for x in w]
        amts[-1] += left - sum(amts)
        for i, a in enumerate(amts):
            raw, clean = vendors[i % len(vendors)] if cat != "Meals" else vendors[(i % 2) * 2]
            m, d = r.choice([7, 8, 9]), r.randint(1, 30)
            out.append(dict(m=m, d=d, raw=raw, clean=clean, cents=a, cat=ci))
        if fixed:
            out.append(dict(m=8, d=14, raw="BLUE BOTTLE COF", clean="Blue Bottle Coffee", cents=5138, cat=ci, hero=True))
    assert len(out) == 86 and sum(o["cents"] for o in out) == TOTAL
    dup = dict(out[-1], dup=True)
    out.append(dup)
    order = sorted(out, key=lambda o: (o["m"], o["d"], o.get("dup", False)))
    for i, o in enumerate(order):
        o["i"] = i
        o["date"] = f"{MON[o['m']-1]} {o['d']}, 2026"
        o["mdate"] = messy_date(o["m"], o["d"], r.randrange(3))
        o["amt"] = f"{o['cents']/100:,.2f}"
        o["mamt"] = r.choice([f"-{o['cents']/100:.2f}", f"{o['cents']/100:.2f} DR", f"({o['cents']/100:.2f})", f"USD {o['cents']/100:.2f}"])
        if o.get("hero"):
            o["mdate"], o["mamt"] = "08/14/26", "-51.38"
    return order


if __name__ == "__main__":
    for o in rows()[:5]:
        print(o)
