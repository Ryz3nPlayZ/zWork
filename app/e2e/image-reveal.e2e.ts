// The image card's reveal (img-fx) must not stall the window. It used to copy
// its shader from the GPU into memory every other frame with a blocking read,
// which froze zWork on Windows (WebView2, ANGLE over Direct3D). Our patch
// (patches/img-fx+0.5.1.patch) reads it with an async GPU copy instead. These
// tests check that no blocking read is left, that the new read gives the same
// pixels as the old one, and what each costs on this machine. CI runs this
// file on Linux and Windows (playwright.reveal.config.ts).
import { test, expect } from "./test";
import { shot } from "./helpers";

test.use({ reducedMotion: "no-preference" });

const TEAL = [31, 138, 112];
const SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512"><rect width="512" height="512" fill="rgb(${TEAL})"/></svg>`;

type Counts = { getImageData: number; syncReadPixels: number; asyncReadPixels: number; bufferReads: number; maxFrameGap: number };

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const c = { getImageData: 0, syncReadPixels: 0, asyncReadPixels: 0, bufferReads: 0, maxFrameGap: 0 };
    (window as unknown as { __reads: typeof c }).__reads = c;
    const gid = CanvasRenderingContext2D.prototype.getImageData;
    CanvasRenderingContext2D.prototype.getImageData = function (...a: Parameters<typeof gid>) {
      c.getImageData++;
      return gid.apply(this, a);
    };
    const rp = WebGL2RenderingContext.prototype.readPixels as (...a: unknown[]) => void;
    (WebGL2RenderingContext.prototype as unknown as { readPixels: typeof rp }).readPixels = function (this: WebGL2RenderingContext, ...a: unknown[]) {
      if (typeof a[6] === "number") c.asyncReadPixels++;
      else c.syncReadPixels++;
      return rp.apply(this, a);
    };
    const gbs = WebGL2RenderingContext.prototype.getBufferSubData as (...a: unknown[]) => void;
    (WebGL2RenderingContext.prototype as unknown as { getBufferSubData: typeof gbs }).getBufferSubData = function (this: WebGL2RenderingContext, ...a: unknown[]) {
      c.bufferReads++;
      return gbs.apply(this, a);
    };
    // The longest gap between two frames: a blocking read shows up here.
    let last = 0;
    const tick = (t: number) => {
      if (last) c.maxFrameGap = Math.max(c.maxFrameGap, t - last);
      last = t;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
});

test("a generated image dissolves in without any blocking GPU read", async ({ page }, testInfo) => {
  await page.route("**/api/files/output-image", (r) => r.fulfill({ contentType: "image/svg+xml", body: SVG }));
  await page.goto("/e2e/fixtures/image-reveal.html");
  const card = page.locator("figure");
  await expect(card.locator("canvas").first()).toBeVisible();
  await page.waitForTimeout(1000); // let it churn, as while an image is being made

  await page.evaluate(() => {
    const c = (window as unknown as { __reads: Counts }).__reads;
    Object.assign(c, { getImageData: 0, syncReadPixels: 0, asyncReadPixels: 0, bufferReads: 0, maxFrameGap: 0 });
    (window as unknown as { finishImage: () => void }).finishImage();
  });
  // The pixels-organic reveal runs for 3 s (a library constant); measure all of it.
  await page.waitForTimeout(3600);
  const reads = await page.evaluate(() => ({ ...(window as unknown as { __reads: Counts }).__reads }));
  testInfo.annotations.push({ type: "reads during the reveal", description: JSON.stringify(reads) });
  console.log(`[image-reveal] ${testInfo.project.name} reads during the reveal: ${JSON.stringify(reads)}`);

  expect(reads.syncReadPixels, "blocking readPixels calls").toBe(0);
  expect(reads.getImageData, "blocking canvas reads").toBe(0);
  expect(reads.asyncReadPixels, "the reveal should sample its shader through the async copy").toBeGreaterThan(5);

  // The image ended up on the card.
  const shown = await card.evaluate((fig, teal) => {
    for (const cv of Array.from(fig.querySelectorAll("canvas"))) {
      if (getComputedStyle(cv).opacity === "0" || !cv.width) continue;
      const probe = document.createElement("canvas");
      probe.width = probe.height = 1;
      probe.getContext("2d")!.drawImage(cv, cv.width / 2, cv.height / 2, 1, 1, 0, 0, 1, 1);
      const px = probe.getContext("2d")!.getImageData(0, 0, 1, 1).data;
      if (teal.every((v, i) => Math.abs(px[i] - v) < 16) && px[3] > 240) return true;
    }
    return false;
  }, TEAL);
  expect(shown, "the generated image should be showing after the reveal").toBe(true);
  await shot(page, testInfo, "image revealed");
});

test("the async read gives the same pixels as the old blocking one", async ({ page }, testInfo) => {
  await page.goto("/e2e/fixtures/image-reveal.html");
  // Same steps as img-fx's old ftSync and our new ft, on a busy shader with
  // uneven alpha (the hard case for the premultiply rounding).
  const r = await page.evaluate(async () => {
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

    // Old: drawImage into a canvas, then into a read-often canvas, then getImageData.
    const g = document.createElement("canvas");
    g.width = g.height = o;
    const m = g.getContext("2d")!;
    const nc = document.createElement("canvas");
    nc.width = nc.height = o;
    const n = nc.getContext("2d", { willReadFrequently: true })!;
    const oldMs: number[] = [];
    let a: Uint8ClampedArray = new Uint8ClampedArray();
    for (let i = 0; i < 8; i++) {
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

    // New: blit-shrink into a buffer, fence, pick it up on a later frame.
    const fb = gl.createFramebuffer(), rb = gl.createRenderbuffer(), pbo = gl.createBuffer();
    gl.bindRenderbuffer(gl.RENDERBUFFER, rb);
    gl.renderbufferStorage(gl.RENDERBUFFER, gl.RGBA8, o, o);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, fb);
    gl.framebufferRenderbuffer(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.RENDERBUFFER, rb);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo);
    gl.bufferData(gl.PIXEL_PACK_BUFFER, o * o * 4, gl.STREAM_READ);
    gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
    const raw = new Uint8Array(o * o * 4), b = new Uint8ClampedArray(o * o * 4);
    const newMs: number[] = [];
    let framesToReady = 0;
    for (let i = 0; i < 8; i++) {
      await frame();
      draw();
      let t = performance.now();
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER, null);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, fb);
      gl.blitFramebuffer(0, 0, s, h, 0, o, o, 0, gl.COLOR_BUFFER_BIT, gl.LINEAR);
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER, fb);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo);
      gl.readPixels(0, 0, o, o, gl.RGBA, gl.UNSIGNED_BYTE, 0);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      const sync = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0)!;
      gl.flush();
      let ms = performance.now() - t;
      let waited = 0;
      while (gl.getSyncParameter(sync, gl.SYNC_STATUS) !== gl.SIGNALED && waited < 30) {
        await frame();
        waited++;
      }
      framesToReady = Math.max(framesToReady, waited);
      t = performance.now();
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, pbo);
      gl.getBufferSubData(gl.PIXEL_PACK_BUFFER, 0, raw);
      gl.bindBuffer(gl.PIXEL_PACK_BUFFER, null);
      gl.deleteSync(sync);
      for (let j = 0; j < raw.length; j += 4) {
        const A = raw[j + 3];
        for (let k = 0; k < 3; k++) b[j + k] = A ? Math.round((Math.round((raw[j + k] * A) / 255) * 255) / A) : 0;
        b[j + 3] = A;
      }
      newMs.push(ms + performance.now() - t);
    }

    let maxDiff = 0, sum = 0, over2 = 0;
    for (let j = 0; j < a.length; j++) {
      const d = Math.abs(a[j] - b[j]);
      maxDiff = Math.max(maxDiff, d);
      sum += d;
      if (d > 2) over2++;
    }
    const med = (x: number[]) => x.slice().sort((p, q) => p - q)[x.length >> 1];
    const dbg = gl.getExtension("WEBGL_debug_renderer_info");
    return {
      renderer: dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : "unknown",
      oldMsMedian: med(oldMs),
      oldMsMax: Math.max(...oldMs),
      newMsMedian: med(newMs),
      newMsMax: Math.max(...newMs),
      framesToReady,
      maxDiff,
      meanDiff: sum / a.length,
      valuesOff: over2,
      values: a.length,
    };
  });
  testInfo.annotations.push({ type: "old vs new read", description: JSON.stringify(r) });
  console.log(`[image-reveal] old vs new read: ${JSON.stringify(r)}`);

  // Each of the 36,864 values (96 x 96 RGBA) may be off by a rounding step;
  // anything more would show as a different dissolve pattern.
  expect(r.maxDiff, "largest difference in one colour value, out of 255").toBeLessThanOrEqual(2);
  expect(r.framesToReady, "frames until the async copy is ready").toBeLessThanOrEqual(3);
});
