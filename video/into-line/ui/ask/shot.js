// Every style on screen is worked out from the time alone, so any frame can be drawn on its own.
const $ = (id) => document.getElementById(id);
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const lerp = (a, b, p) => a + (b - a) * p;
const seg = (t, a, d) => clamp((t - a) / d);
const out = (p, n = 3) => 1 - Math.pow(1 - p, n);
const inn = (p, n = 3) => Math.pow(p, n);
const inout = (p, n = 3) => (p < 0.5 ? Math.pow(2 * p, n) / 2 : 1 - Math.pow(2 - 2 * p, n) / 2);
const spring = (t, dur, bounce = 0.1) => {
  if (t <= 0) return 0;
  const z = 1 - bounce * 2, w = 5.2 / (dur * Math.max(z, 0.35)), wd = w * Math.sqrt(1 - z * z || 1e-9);
  return 1 - Math.exp(-z * w * t) * (Math.cos(wd * t) + ((z * w) / wd) * Math.sin(wd * t));
};
const set = (el, s) => { for (const k in s) el.style[k] = s[k]; };

document.querySelectorAll("[data-i]").forEach((e) => { e.innerHTML = `<svg class="i" viewBox="0 0 24 24">${ICONS[e.dataset.i]}</svg>` + e.innerHTML; });
$("mark").setAttribute("d", window.MARK);

const CATS = [["Advertising", "15,320.32", "35.1%", 17], ["Contractors & Freelance", "12,816.35", "29.3%", 10], ["Office & Workspace", "6,450.00", "14.8%", 3],
  ["Travel & Transport", "5,146.40", "11.8%", 14], ["Office Supplies & Equipment", "1,078.74", "2.5%", 11], ["Software & Subscriptions", "752.22", "1.7%", 12],
  ["Cloud Infrastructure", "744.93", "1.7%", 5], ["Utilities", "630.34", "1.4%", 3], ["Payroll & HR", "447.00", "1.0%", 3], ["Meals & Entertainment", "301.48", "0.7%", 8]];
$("rows").innerHTML = `<div class="row" style="top:386px;border-color:var(--strong)"><b class="c1">Category</b><b class="c2">Total</b><b class="c3">% of spend</b><b class="c4">Txns</b></div>` +
  CATS.map((c, i) => `<div class="row" style="top:${427 + i * 41}px"><span class="c1">${c[0]}</span><span class="c2">$${c[1]}</span><span class="c3">${c[2]}</span><span class="c4">${c[3]}</span></div>`).join("");
const rows = [...$("rows").children];

// the total: ten characters, the digits on rollers
const TOTAL = "$43,687.78", H = 20;
$("sum").innerHTML = [...TOTAL].map((ch) => {
  if (!/\d/.test(ch)) return `<span class="d"><u>${ch}</u><i>${ch}</i></span>`;
  const n = +ch + 10;
  return `<span class="d"><u>${ch}</u><i data-n="${n}">${Array.from({ length: n + 1 }, (_, k) => `<div style="height:${H}px">${k % 10}</div>`).join("")}</i></span>`;
}).join("");
const slots = [...$("sum").querySelectorAll("i")];

const SAY = "Email it to Priya.";
const SUM = { x: 1243, y: 263 };                     // middle of the total, in points
const REPORT = { x: 874, y: 350, k: 1.6 };          // report view
const REPLY = { x: 556, y: 646, k: 2.04 };            // reply box view
const T = { zoom: 0.84, pan: 2.0, type: 2.42, send: 3.1, lift: 3.38, go: 3.6 };
const ART = { x: 317 + 216, y: 569 + 33 };

function camera(t) {
  const k0 = 22.4 * Math.pow(0.95, clamp(t / T.zoom));
  const a = inout(seg(t, T.zoom, 0.74), 3.4), b = inout(seg(t, T.pan, 0.62), 3);
  let k = Math.exp(lerp(Math.log(k0), Math.log(REPORT.k), a));
  // hold the total still on screen while zooming, then hand over to the framing
  const f = (1 / k - 1 / k0) / (1 / REPORT.k - 1 / k0 || 1);
  let x = lerp(SUM.x, REPORT.x, f), y = lerp(SUM.y, REPORT.y, f);
  k *= 1 + 0.018 * seg(t, T.zoom + 0.6, 1.0);
  k = lerp(k, REPLY.k, b); x = lerp(x, REPLY.x, b); y = lerp(y, REPLY.y, b);
  k *= 1 + 0.03 * seg(t, T.pan + 0.5, 1.2);
  const g = inn(seg(t, T.go - 0.02, 0.42), 2.6);     // whip after the file
  x += 1500 * g; y -= 84 * g;
  return { x, y, k };
}

function day(t) {
  const c = camera(t);
  $("world").style.transform = `translate(${960 - c.x * c.k}px, ${540 - c.y * c.k}px) scale(${c.k})`;
  slots.forEach((e, i) => {
    if (e.dataset.n) { const p = out(seg(t, 0.0 + i * 0.028, 0.56), 4); e.style.transform = `translateY(${-H * e.dataset.n * p}px)`; }
    else e.style.transform = `translateY(${H * (1 - out(seg(t, 0.0 + i * 0.028, 0.3), 4))}px)`;
  });
  // once landed, drop the roller clips so the pull-back smears digits and not boxes
  const landed = t > T.zoom - 0.02;
  slots.forEach((e) => {
    e.parentNode.style.overflow = landed ? "visible" : "hidden";
    if (e.dataset.n) [...e.children].forEach((d, k) => (d.style.opacity = landed && k !== +e.dataset.n ? 0 : 1));
  });
  // the flat colour the last shot fell into becomes the highlight on the total
  const p = inout(seg(t, T.zoom + 0.04, 0.62), 3), w = lerp(2100 / c.k, 88, p), h = lerp(1240 / c.k, 25, p);
  const cx = lerp(c.x, SUM.x, p), cy = lerp(c.y, SUM.y, p);
  set($("slab"), { left: cx - w / 2 + "px", top: cy - h / 2 + "px", width: w + "px", height: h + "px", borderRadius: 6 * p + "px", zIndex: p < 1 ? 5 : 0 });
  $("sum").style.zIndex = 6;
  rows.forEach((r, i) => {
    const q = out(seg(t, T.zoom + 0.34 + i * 0.045, 0.42), 4);
    set(r, { opacity: q, transform: `translateY(${(1 - q) * 26}px)` });
  });
  const n = Math.floor(seg(t, T.type, 0.52) * SAY.length + 0.001), sent = t >= T.send;
  $("typed").textContent = sent ? "" : SAY.slice(0, n);
  $("ph").style.opacity = n && !sent ? 0 : 1;
  $("caret").style.left = 20.5 + (sent ? 0 : $("typed").offsetWidth) + "px";
  $("caret").style.opacity = t > T.type - 0.3 ? 1 : 0;
  const on = n >= SAY.length && !sent, dip = Math.sin(Math.PI * seg(t, T.send - 0.07, 0.2));
  set($("send"), { background: on ? "#302E28" : "transparent", color: on ? "#F2F0E8" : "#9B968A", transform: `scale(${1 - 0.14 * dip})` });
  const b = spring(t - T.send, 0.42, 0.08);
  set($("bubble"), { opacity: seg(t, T.send, 0.05), transform: `translateY(${(1 - b) * 74}px) scale(${lerp(0.9, 1, b)})` });
  // the report card lifts out of the chat, leans back, and goes
  const lift = spring(t - T.lift, 0.24, 0.06), back = Math.sin(Math.PI * 0.5 * seg(t, T.lift + 0.04, 0.2)), go = inn(seg(t, T.go, 0.4), 2.7);
  set($("art"), {
    transform: `translate(${-20 * back * (1 - seg(t, T.go, 0.1)) + 1640 * go}px, ${-9 * lift - 82 * go}px) scale(${1 + 0.05 * lift}) skewX(${-7 * Math.sin(Math.PI * seg(t, T.go, 0.5))}deg)`,
    boxShadow: `0 ${10 * lift}px ${26 * lift}px rgba(48,46,40,${0.2 * lift})`,
  });
  $("hole").style.opacity = seg(t, T.lift, 0.08);
}

const N = { hit: 4.1, open: 4.5, say: 5.2, cur: 6.55, press: 7.56, zoom: 7.64, full: 8.0 };
const BTN = { x: 1012 + 2 + 38, y: 288 + 2 + 170, w: 780 - 4 - 76, h: 88 };
function night(t) {
  // the file runs into the gate and stops dead
  const x = t < N.hit ? -(N.hit - t) * 9000 : 0, u = t - N.hit;
  const squash = u > 0 ? Math.exp(-u * 17) * Math.sin(u * 30) : 0;
  $("chip").style.transform = `translateX(${x + 20 * Math.max(0, squash)}px) scaleX(${1 - 0.05 * Math.max(0, squash)})`;
  const kick = u > 0 ? Math.exp(-u * 13) * Math.sin(u * 24) * 34 : 0;
  $("gate").style.transform = `translateX(${kick}px)`;
  [["ttl", 0], ["why", 0.07], ["allow", 0.16], ["deny", 0.23], ["free", 0.3]].forEach(([id, d]) => {
    const p = out(seg(t, N.open + d, 0.44), 4);
    set($(id), { opacity: seg(t, N.open + d, 0.16), transform: `translateY(${(1 - p) * 46}px)` });
  });
  ["l1", "l2"].forEach((id, i) => ($(id).style.transform = `translateY(${(1 - out(seg(t, N.say + i * 0.16, 0.62), 4)) * 205}px)`));
  // the hand
  const p = inout(seg(t, N.cur, 0.72), 3), px = lerp(1700, BTN.x + 420, p), py = lerp(1190, BTN.y + 40, p) + 60 * Math.sin(Math.PI * p);
  const down = seg(t, N.press - 0.09, 0.09) - out(seg(t, N.press + 0.02, 0.2), 2), over = seg(t, N.cur + 0.56, 0.12);
  set($("cur"), { transform: `translate(${px}px, ${py}px) scale(${1 - 0.14 * down})`, opacity: t < N.cur ? 0 : 1 - seg(t, N.zoom + 0.08, 0.1) });
  const lit = seg(t, N.press - 0.02, 0.08);
  $("allow").style.background = `rgba(16,185,129,${lerp(0.11 + 0.1 * over, 0.21, 0)})`;
  $("allow").style.scale = String(1 - 0.022 * down);
  // through the button
  const push = 1 + 0.022 * seg(t, 4.4, 3.1), z = push * Math.exp(inn(seg(t, N.zoom, N.full - N.zoom - 0.03), 2.2) * Math.log(15));
  const bx = BTN.x + BTN.w / 2, by = BTN.y + BTN.h / 2, m = inn(seg(t, N.zoom, 0.3), 2);
  const fx = lerp(960, bx, seg(t, N.zoom, 0.1)), fy = lerp(540, by, seg(t, N.zoom, 0.1));
  const ox = lerp(lerp(960, fx, 1), 960, m), oy = lerp(fy, 540, m);
  $("stage").style.transform = `translate(${ox - fx * z}px, ${oy - fy * z}px) scale(${z})`;
  set($("flood"), { left: BTN.x + "px", top: BTN.y + "px", width: BTN.w + "px", height: BTN.h + "px", borderRadius: "26px", opacity: lit,
    transform: `scale(${1 - 0.022 * down})` });
  $("said").style.opacity = 1 - seg(t, N.zoom + 0.06, 0.12);
}
function draw(t) { if (t < 4) day(t); else night(t); }

const tl = gsap.timeline({ paused: true });
const clock = { t: 0 };
tl.to(clock, { t: 8, duration: 8, ease: "none", onUpdate: () => draw(clock.t) }, 0);
window.__timelines = window.__timelines || {};
window.__timelines["ask"] = tl;
document.fonts.ready.then(() => draw(clock.t));
draw(0);
