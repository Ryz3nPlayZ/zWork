// The image card's reveal (img-fx) must not stall the window. It used to copy
// its shader from the GPU into memory every other frame with a blocking read,
// which froze zWork on Windows (WebView2, ANGLE over Direct3D). Our patch
// (patches/img-fx+0.5.1.patch) reads it with an async GPU copy instead. These
// tests check that no blocking read is left, that the new read gives the same
// pixels as the old one, and log how both behave on this machine. Windows
// gets no reveal at all (it still froze there), so the reveal tests run on
// Linux and the Windows job checks the still card (playwright.reveal.config.ts).
import type { Page, TestInfo } from "@playwright/test";
import { test, expect } from "./test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { shot } from "./helpers";

// "Desktop Chrome" sends a Windows user agent on every OS, and Windows gets no
// reveal, so these pages say Mac (the Windows tests below set their own).
test.use({ reducedMotion: "no-preference", userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36" });
// Machines without a GPU (CI) draw WebGL on the CPU and get a frame every few seconds.
test.setTimeout(180_000);

const TEAL = [31, 138, 112];
const SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512"><rect width="512" height="512" fill="rgb(${TEAL})"/></svg>`;

// WebGL drawn on the CPU: SwiftShader (Linux CI), WARP / Basic Render Driver (Windows CI), llvmpipe.
const SOFTWARE = /swiftshader|warp|basic render|llvmpipe|software/i;

/** True once a visible canvas on the card shows the teal image in its middle. */
function imageShowing(teal: number[]) {
  const gid = (window as unknown as { __gid: CanvasRenderingContext2D["getImageData"] }).__gid;
  for (const cv of Array.from(document.querySelectorAll("figure canvas")) as HTMLCanvasElement[]) {
    if (getComputedStyle(cv).opacity === "0" || !cv.width) continue;
    const probe = document.createElement("canvas");
    probe.width = probe.height = 1;
    const p = probe.getContext("2d")!;
    p.drawImage(cv, cv.width / 2, cv.height / 2, 1, 1, 0, 0, 1, 1);
    const px = gid.call(p, 0, 0, 1, 1).data;
    if (teal.every((v, i) => Math.abs(px[i] - v) < 16) && px[3] > 240) return true;
  }
  return false;
}

/** The patched library's shrink function, so the pixel test runs the shipped code. */
function patchShrink(): string {
  const lib = readFileSync(resolve("node_modules/img-fx/dist/index.es.js"), "utf8");
  return lib.slice(lib.indexOf("function Rs("), lib.indexOf("function Rr("));
}

type Reads = { getImageData: number; syncReadPixels: number; asyncReadPixels: number; bufferReads: number; maxFrameGap: number; frames: number };

/** Counts GPU reads and the longest gap between frames. `oldPath` hides
 *  WebGL2RenderingContext so the patch falls back to img-fx's old blocking read. */
async function instrument(page: Page, oldPath: boolean) {
  await page.addInitScript(({ old, show, teal }) => {
    const c = { getImageData: 0, syncReadPixels: 0, asyncReadPixels: 0, bufferReads: 0, maxFrameGap: 0, frames: 0 };
    (window as unknown as { __reads: typeof c }).__reads = c;
    const gid = CanvasRenderingContext2D.prototype.getImageData;
    (window as unknown as { __gid: typeof gid }).__gid = gid; // uncounted, for the test's own probe
    CanvasRenderingContext2D.prototype.getImageData = function (...a: Parameters<typeof gid>) {
      c.getImageData++;
      return gid.apply(this, a);
    };
    const proto = WebGL2RenderingContext.prototype as unknown as Record<string, (...a: unknown[]) => unknown>;
    const rp = proto.readPixels, gbs = proto.getBufferSubData;
    proto.readPixels = function (this: unknown, ...a: unknown[]) {
      if (typeof a[6] === "number") c.asyncReadPixels++;
      else c.syncReadPixels++;
      return rp.apply(this, a);
    };
    proto.getBufferSubData = function (this: unknown, ...a: unknown[]) {
      c.bufferReads++;
      return gbs.apply(this, a);
    };
    if (old) delete (window as unknown as { WebGL2RenderingContext?: unknown }).WebGL2RenderingContext;
    (window as unknown as { __shown: () => boolean }).__shown = () => (new Function(`return (${show})`)() as (t: number[]) => boolean)(teal);
    let last = 0;
    const tick = (t: number) => {
      if (last) c.maxFrameGap = Math.max(c.maxFrameGap, t - last);
      last = t;
      c.frames++;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }, { old: oldPath, show: imageShowing.toString(), teal: TEAL });
}

/** page.evaluate that reports a frozen page instead of hanging the test. */
async function within<T>(page: Page, ms: number, fn: () => T): Promise<T | "frozen"> {
  return Promise.race([page.evaluate(fn), new Promise<"frozen">((r) => setTimeout(() => r("frozen"), ms))]);
}

const resetReads = () => {
  const c = (window as unknown as { __reads: Reads }).__reads;
  Object.assign(c, { getImageData: 0, syncReadPixels: 0, asyncReadPixels: 0, bufferReads: 0, maxFrameGap: 0, frames: 0 });
};
const takeReads = () => ({ ...(window as unknown as { __reads: Reads }).__reads });

/** Lets `ms` of page time pass: real time on a GPU machine; on a CPU-drawn
 *  one the page clock is held and stepped 0.1 s (one library frame) at a time,
 *  so the 3 s reveal gets all its frames however slowly each one draws.
 *  Stops early when `until` returns true in the page. */
async function pass(page: Page, stepped: boolean, ms: number, until?: () => boolean) {
  const end = Date.now() + ms;
  for (let t = 0; stepped ? t < ms : Date.now() < end; t += 100) {
    if (stepped) await page.clock.runFor(100);
    else await page.waitForTimeout(100);
    if (until && (await page.evaluate(until).catch(() => false))) return true;
  }
  return until ? page.evaluate(until).catch(() => false) : true;
}

async function runReveal(page: Page, testInfo: TestInfo, label: string) {
  await page.route("**/api/files/output-image", (r) => r.fulfill({ contentType: "image/svg+xml", body: SVG }));
  await page.goto("/e2e/fixtures/image-reveal.html?empty");
  const renderer = await page.evaluate(() => {
    const gl = document.createElement("canvas").getContext("webgl2");
    const d = gl?.getExtension("WEBGL_debug_renderer_info");
    return gl ? (d ? String(gl.getParameter(d.UNMASKED_RENDERER_WEBGL)) : "webgl2") : "no webgl2";
  });
  const software = SOFTWARE.test(renderer);
  const T0 = new Date("2026-01-01T09:00:00Z").getTime();
  if (software) await page.clock.install({ time: T0 });
  await page.goto(`/e2e/fixtures/image-reveal.html${software ? "?small" : ""}`);
  // Without a GPU the effect's first frame alone can hold the page for 20 s.
  await expect(page.locator("figure canvas").first()).toBeVisible({ timeout: 60_000 });
  if (software) await page.clock.pauseAt(T0 + 120_000);
  await page.evaluate(resetReads);
  await pass(page, software, 1500); // the card churns, as while an image is being made
  const churn = await within(page, 15_000, takeReads);
  await page.evaluate(() => {
    const c = (window as unknown as { __reads: Reads }).__reads;
    Object.assign(c, { getImageData: 0, syncReadPixels: 0, asyncReadPixels: 0, bufferReads: 0, maxFrameGap: 0, frames: 0 });
    (window as unknown as { finishImage: () => void }).finishImage();
  });
  // The pixels-organic reveal runs for 3 s (a library constant).
  const t0 = Date.now();
  const shown = () => (window as unknown as { __shown: () => boolean }).__shown();
  // On a GPU machine, measure the whole reveal before checking the result.
  if (!software) await page.waitForTimeout(3600);
  const done = await pass(page, software, software ? 8000 : 4000, shown);
  const reveal = await within(page, 15_000, takeReads);
  const result = { label, renderer, software, done, revealMs: Date.now() - t0, churn, reveal };
  testInfo.annotations.push({ type: label, description: JSON.stringify(result) });
  console.log(`[image-reveal] ${JSON.stringify(result)}`);
  return result;
}

test("a generated image dissolves in without any blocking GPU read", async ({ page }, testInfo) => {
  test.skip(process.platform === "win32", "Windows gets the still card, no reveal");
  await instrument(page, false);
  const { reveal, done, software } = await runReveal(page, testInfo, "new async read");
  expect(reveal, "the page should still answer after the reveal").not.toBe("frozen");
  if (reveal === "frozen") return;
  expect(done, "the generated image should be showing after the reveal").toBe(true);
  expect(reveal.syncReadPixels, "blocking readPixels calls").toBe(0);
  expect(reveal.getImageData, "blocking canvas reads").toBe(0);
  expect(reveal.asyncReadPixels, "the reveal should sample its shader through the async copy").toBeGreaterThan(0);
  // Smoothness only means something with a real GPU; CI machines draw WebGL on the CPU.
  if (software) return;
  expect(reveal.maxFrameGap, "longest gap between frames, ms").toBeLessThan(250);
  await shot(page, testInfo, "image revealed");
});

test("a picture that is ready before its effect has loaded still shows", async ({ page }) => {
  test.skip(process.platform === "win32", "Windows gets the still card, no reveal");
  let release = () => {};
  const held = new Promise<void>((done) => (release = done));
  await page.route(/img-fx/, async (route) => {
    await held;
    await route.continue();
  });
  await instrument(page, false);
  await page.route("**/api/files/output-image", (r) => r.fulfill({ contentType: "image/svg+xml", body: SVG }));
  await page.goto("/e2e/fixtures/image-reveal.html?small");
  await expect(page.getByText("Making the image…")).toBeVisible();
  const fetched = page.waitForResponse("**/api/files/output-image");
  await page.evaluate(() => (window as unknown as { finishImage: () => void }).finishImage());
  await fetched;
  await expect(page.getByRole("button", { name: "Copy" })).toBeEnabled();
  release();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __shown: () => boolean }).__shown()), { timeout: 45_000 }).toBe(true);
});

test("for comparison: the old blocking read on this machine", async ({ page }, testInfo) => {
  // Only logs: shows what the patch removed (blocking reads, longest frame gap).
  // Without a GPU both paths crawl, so there is nothing to compare.
  test.skip(!!process.env.CI, "needs a real GPU to say anything");
  test.skip(process.platform === "win32", "Windows gets the still card, no reveal");
  await instrument(page, true);
  const r = await runReveal(page, testInfo, "old blocking read");
  // Sanity check that this run really took the old path.
  if (r.reveal !== "frozen" && r.done) expect(r.reveal.getImageData + r.reveal.syncReadPixels).toBeGreaterThan(0);
});

test("the async read gives the same pixels as the old blocking one", async ({ page }, testInfo) => {
  page.on("console", (m) => m.text().startsWith("[image-reveal]") && console.log(m.text()));
  await page.goto("/e2e/fixtures/image-reveal.html?empty");
  // Same steps as img-fx's old ftSync and our new ft, on a busy shader with
  // sharp edges and uneven alpha (the hard case for the filter and rounding).
  const r = await page.evaluate(async (shrinkSrc) => {
    const log = (s: string) => console.log(`[image-reveal] ${s}`);
    const W = 600, H = 600, s = 550, h = 520, o = 96;
    const cv = document.createElement("canvas");
    cv.width = W;
    cv.height = H;
    const gl = cv.getContext("webgl2", { alpha: true, premultipliedAlpha: false, preserveDrawingBuffer: false, antialias: false })!;
    const sh = (type: number, src: string) => {
      const x = gl.createShader(type)!;
      gl.shaderSource(x, src);
      gl.compileShader(x);
      return x;
    };
    const prog = gl.createProgram()!;
    gl.attachShader(prog, sh(gl.VERTEX_SHADER, "#version 300 es\nvoid main(){vec2 p=vec2(gl_VertexID==1?3.:-1.,gl_VertexID==2?3.:-1.);gl_Position=vec4(p,0,1);}"));
    gl.attachShader(
      prog,
      sh(
        gl.FRAGMENT_SHADER,
        "#version 300 es\nprecision highp float;out vec4 c;void main(){vec2 p=gl_FragCoord.xy;" +
          "vec3 col=.5+.5*sin(vec3(p.x*.11,p.y*.07,(p.x+p.y)*.05));" +
          "float cell=step(.25,fract(p.x/9.))*step(.25,fract(p.y/9.));" +
          "float a=cell*(.05+.95*fract(sin(dot(floor(p/9.),vec2(12.9898,78.233)))*43758.5453));c=vec4(col,a);}",
      ),
    );
    gl.linkProgram(prog);
    const draw = () => {
      gl.viewport(0, 0, W, H);
      gl.useProgram(prog);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    };
    const frame = () => new Promise((res) => requestAnimationFrame(res));
    const dbg = gl.getExtension("WEBGL_debug_renderer_info");
    log(`renderer ${dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : "unknown"}`);

    // Old: drawImage into a canvas, then into a read-often canvas, then getImageData.
    const g = document.createElement("canvas");
    g.width = g.height = o;
    const m = g.getContext("2d")!;
    const nc = document.createElement("canvas");
    nc.width = nc.height = o;
    const n = nc.getContext("2d", { willReadFrequently: true })!;
    const oldMs: number[] = [];
    let a: Uint8ClampedArray = new Uint8ClampedArray();
    for (let i = 0; i < 5; i++) {
      await frame();
      draw();
      const t = performance.now();
      m.clearRect(0, 0, o, o);
      m.drawImage(cv, 0, H - h, s, h, 0, 0, o, o);
      n.clearRect(0, 0, o, o);
      n.drawImage(g, 0, 0);
      a = n.getImageData(0, 0, o, o).data;
      oldMs.push(performance.now() - t);
    }
    log(`old read ms ${oldMs.map((x) => x.toFixed(1)).join(", ")}`);

    // New: the patch's steps. Copy the region into a buffer, fence, pick it
    // up on a later frame, then shrink it with the patch's own function.
    const shrink = new Function(`${shrinkSrc}; return Rs;`)() as (c: Uint8Array, s: number, h: number, o: number, d: Uint8ClampedArray) => Uint8ClampedArray;
    const pbo = gl.createBuffer();
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, s * h * 4, gl.STREAM_READ);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    const raw = new Uint8Array(s * h * 4), b = new Uint8ClampedArray(o * o * 4);
    const newMs: number[] = [], waits: number[] = [];
    for (let i = 0; i < 5; i++) {
      await frame();
      draw();
      let t = performance.now();
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo);
      gl.readPixels(0, 0, s, h, gl.RGBA, gl.UNSIGNED_BYTE, 0);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      const sync = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0)!;
      gl.flush();
      const ms = performance.now() - t;
      let waited = 0;
      while (gl.getSyncParameter(sync, gl.SYNC_STATUS) !== gl.SIGNALED && waited < 30) {
        await frame();
        waited++;
      }
      waits.push(waited);
      t = performance.now();
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo);
      gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, raw);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      gl.deleteSync(sync);
      shrink(raw, s, h, o, b);
      newMs.push(ms + performance.now() - t);
    }
    log(`new read ms (main thread) ${newMs.map((x) => x.toFixed(1)).join(", ")}; frames until ready ${waits.join(", ")}`);

    // Compare as getImageData gives it, and in premultiplied values (what the
    // canvas stores; dividing by a tiny alpha turns a 1-step difference into 255).
    const P = (d: ArrayLike<number>, j: number) => [0, 1, 2].map((k) => Math.round((d[j + k] * d[j + 3]) / 255)).concat(d[j + 3]);
    let maxDiff = 0, sum = 0, over2 = 0, premulMaxDiff = 0, premulOff = 0;
    for (let j = 0; j < a.length; j += 4) {
      const qa = P(a, j), qb = P(b, j);
      for (let k = 0; k < 4; k++) {
        const d = Math.abs(a[j + k] - b[j + k]), dp = Math.abs(qa[k] - qb[k]);
        maxDiff = Math.max(maxDiff, d);
        sum += d;
        if (d > 2) over2++;
        premulMaxDiff = Math.max(premulMaxDiff, dp);
        if (dp > 0) premulOff++;
      }
    }
    return { premulMaxDiff, premulOff, maxDiff, meanDiff: sum / a.length, valuesOff: over2, values: a.length, framesToReady: Math.max(...waits) };
  }, patchShrink());
  testInfo.annotations.push({ type: "old vs new read", description: JSON.stringify(r) });
  console.log(`[image-reveal] old vs new pixels: ${JSON.stringify(r)}`);

  // Each of the 36,864 values (96 x 96 RGBA) may be off by one rounding step;
  // anything more would show as a different dissolve pattern.
  expect(r.premulMaxDiff, "largest difference in one stored value, out of 255").toBeLessThanOrEqual(1);
  expect(r.framesToReady, "frames until the async copy is ready").toBeLessThan(30);
});

test("on Windows' CPU fallback renderer the card stays still, then shows the image", async ({ page }, testInfo) => {
  // Remote Desktop and VMs draw WebGL on the CPU (WARP); the shader would crawl there.
  await page.route("**/api/files/output-image", (r) => r.fulfill({ contentType: "image/svg+xml", body: SVG }));
  await page.goto("/e2e/fixtures/image-reveal.html?cpu");
  await expect(page.getByText("Making the image…")).toBeVisible();
  await expect(page.locator("figure canvas")).toHaveCount(0);
  await page.evaluate(() => (window as unknown as { finishImage: () => void }).finishImage());
  await expect(page.locator("figure img")).toBeVisible();
  await expect(page.locator("figure canvas")).toHaveCount(0);
  await shot(page, testInfo, "still card, image shown");
});

test.describe("on Windows", () => {
  // A Windows user agent, so this also runs on Mac and Linux.
  test.use({ userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0" });

  test("the card stays still even with a GPU, then shows the image", async ({ page }, testInfo) => {
    await page.route("**/api/files/output-image", (r) => r.fulfill({ contentType: "image/svg+xml", body: SVG }));
    await page.goto("/e2e/fixtures/image-reveal.html");
    await expect(page.getByText("Making the image…")).toBeVisible();
    await expect(page.locator("figure canvas")).toHaveCount(0);
    await page.evaluate(() => (window as unknown as { finishImage: () => void }).finishImage());
    await expect(page.locator("figure img")).toBeVisible();
    await expect(page.locator("figure canvas")).toHaveCount(0);
    await shot(page, testInfo, "windows still card, image shown");
  });
});
