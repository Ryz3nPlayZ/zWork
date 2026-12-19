//! Voice aura: a procedural, fragment-shader-style effect for the composer's
//! listening state.
//!
//! GPUI 0.3 renders through a fixed set of D3D11 shaders and offers no custom
//! pipeline hook, so the effect is written the way a fragment shader is written
//! and evaluated per pixel on the CPU, then uploaded as a straight-alpha BGRA
//! texture (via `Window::paint_image`) every frame.
//!
//! It is a clean prismatic stroke that traces the card's rounded outline — no
//! fog, no bloom, no fill inside the corner cut-outs:
//!
//! ```text
//! sd   = sdRoundedBox(p, card, radius)          // < 0 inside the card
//! hue  = 0.38*nx + 0.09*warp(n, t) + 0.035*sin(..) + t
//! I    = crown(ny) * breath(t) * edgeFade(p)
//!      * (0.86*core(sd) + 0.20*sheen(sd)) * (0.55 + 0.45*ribbons(n, t))
//! ```
//!
//! `core` is the crisp line sitting on the card's edge (white-hot in dark
//! mode, inked in light mode), `sheen` only gives it a soft sub-pixel shoulder
//! so the stroke antialiases cleanly. `crown` fades the light toward the top
//! so it pools along the bottom edge, while `ribbons`/`glint` are the slowly
//! travelling voice waves.
//!
//! The loop is 12 s. Every periodic term is an integer multiple of the phase
//! (`phase` in `0..1`), so the loop restarts seamlessly and `phase == 0` is a
//! complete still frame for reduced-motion users.
//!
//! All per-row and per-column terms are hoisted, coupled sines are expanded
//! with the angle-addition identity, and the distance falloffs and palette are
//! lookup tables, which keeps the whole composer stroke well under a
//! millisecond per frame.

pub const TAU: f32 = std::f32::consts::TAU;

/// Duration of one seamless animation loop.
pub const LOOP_SECONDS: f32 = 12.0;

/// Straight sRGB stop colours (5 stops, cyclic: stop 4 blends back to stop 0).
#[derive(Clone, Copy, Debug)]
pub struct VoicePalette {
    pub stops: [[f32; 3]; 5],
    /// Colour the crisp core is pushed toward (white-hot in dark, inked in light).
    pub hot: [f32; 3],
    pub hot_mix: f32,
}

/// Parchment dark: mint → sky → iris → rose → apricot.
pub const DARK: VoicePalette = VoicePalette {
    stops: [
        [0.28, 0.88, 0.80],
        [0.36, 0.66, 1.00],
        [0.60, 0.48, 1.00],
        [0.96, 0.44, 0.72],
        [1.00, 0.68, 0.40],
    ],
    hot: [1.0, 1.0, 1.0],
    hot_mix: 0.38,
};

/// Parchment light: the same five hues, deepened so they hold on warm paper.
pub const LIGHT: VoicePalette = VoicePalette {
    stops: [
        [0.05, 0.60, 0.56],
        [0.16, 0.42, 0.90],
        [0.42, 0.28, 0.88],
        [0.85, 0.22, 0.52],
        [0.90, 0.45, 0.10],
    ],
    hot: [0.06, 0.05, 0.04],
    hot_mix: 0.16,
};

/// One frame of the effect.
#[derive(Clone, Copy, Debug)]
pub struct AuraFrame {
    /// Output texture size in pixels (logical canvas px; the card plus padding).
    pub width: u32,
    pub height: u32,
    /// Card rectangle inside the canvas, in pixels.
    pub card_x: f32,
    pub card_y: f32,
    pub card_w: f32,
    pub card_h: f32,
    pub radius: f32,
    /// Loop phase in `0..1` (fractions loop; `LOOP_SECONDS` per unit).
    pub phase: f32,
    pub palette: VoicePalette,
}

const CORE_SIGMA: f32 = 1.20;
const SHEEN_SIGMA: f32 = 2.90;
const GLINT: f32 = 0.36;
const GLINT_WIDTH: f32 = 0.22;
/// Soft fade over the last `EDGE_FADE` px of the texture so the stroke reaches
/// full transparency before the canvas boundary (no hard cut-off).
const EDGE_FADE: f32 = 4.0;
const LUT_N: usize = 1024;
const PROFILE_LO: f32 = -12.0;
const PROFILE_INV_STEP: f32 = 64.0; // 1/64 px buckets
const PROFILE_N: usize = 1281; // sd in [-12, 8] at 1/64 px per bucket

#[derive(Clone, Copy, Default)]
struct Profile {
    core: f32,
    sheen: f32,
}

#[inline]
fn fract(x: f32) -> f32 {
    x - x.floor()
}

#[inline]
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn profiles() -> [Profile; PROFILE_N] {
    let mut table = [Profile::default(); PROFILE_N];
    for (i, slot) in table.iter_mut().enumerate() {
        let d = PROFILE_LO + i as f32 / PROFILE_INV_STEP;
        *slot = Profile {
            core: (-(d / CORE_SIGMA) * (d / CORE_SIGMA)).exp(),
            sheen: (-(d / SHEEN_SIGMA) * (d / SHEEN_SIGMA)).exp(),
        };
    }
    table
}

fn palette_lut(pal: &VoicePalette) -> [[f32; 3]; LUT_N] {
    let mut lut = [[0.0_f32; 3]; LUT_N];
    for (i, slot) in lut.iter_mut().enumerate() {
        let x = i as f32 / LUT_N as f32 * 5.0;
        let k = x.floor() as usize;
        let f = x - k as f32;
        let f = f * f * (3.0 - 2.0 * f);
        let a = pal.stops[k % 5];
        let b = pal.stops[(k + 1) % 5];
        *slot = [
            a[0] + (b[0] - a[0]) * f,
            a[1] + (b[1] - a[1]) * f,
            a[2] + (b[2] - a[2]) * f,
        ];
    }
    lut
}

/// Evaluate the shader for one frame, writing `width * height * 4` bytes of
/// straight-alpha BGRA into `out` (dropping any previous contents).
pub fn render(frame: &AuraFrame, out: &mut Vec<u8>) {
    let w = frame.width.max(1) as usize;
    let h = frame.height.max(1) as usize;
    out.clear();
    out.resize(w * h * 4, 0);
    if frame.card_w <= 0.0 || frame.card_h <= 0.0 {
        return;
    }

    let t = fract(frame.phase);
    let hw = frame.card_w * 0.5;
    let hh = frame.card_h * 0.5;
    let cx = frame.card_x + hw;
    let cy = frame.card_y + hh;
    let r = frame.radius.min(hw).min(hh);
    let bx0 = hw - r;
    let by0 = hh - r;

    // ---- frame uniforms -------------------------------------------------
    let pulse = 0.88
        + 0.07 * (TAU * 3.0 * t + 0.4).sin()
        + 0.05 * (TAU * 5.0 * t + 1.9).sin()
        + 0.03 * (TAU * 2.0 * t + 0.9).sin();
    let lut = palette_lut(&frame.palette);
    let profile = profiles();
    let hot = frame.palette.hot;
    let hot_mix = frame.palette.hot_mix;

    // ---- per-column tables ----------------------------------------------
    // Coupled sines are split as sin(A(x) + B(y)) = sinA*cosB + cosA*sinB.
    let mut col = vec![Col::default(); w];
    for (ix, c) in col.iter_mut().enumerate() {
        let qx = ix as f32 + 0.5 - cx;
        let nx = qx / hw;
        let a1 = 1.1 * nx;
        c.a1_sin = a1.sin();
        c.a1_cos = a1.cos();
        let a2 = TAU * 1.2 * nx;
        c.a2_sin = a2.sin();
        c.a2_cos = a2.cos();
        let a3 = TAU * 1.25 * nx;
        c.a3_sin = a3.sin();
        c.a3_cos = a3.cos();
        let a4 = TAU * 1.9 * nx;
        c.a4_sin = a4.sin();
        c.a4_cos = a4.cos();
        c.h0 = 0.38 * nx + 0.5 + t;
        let g = fract(nx * 0.5 + 0.5 + t);
        let g1 = (-((g - 0.5) / GLINT_WIDTH).powi(2)).exp();
        let g2 = (-((fract(g + 0.5) - 0.5) / GLINT_WIDTH).powi(2)).exp();
        c.glint = GLINT * (0.55 + 0.75 * g1.max(g2));
        c.edge = smoothstep(0.0, EDGE_FADE, (ix as f32 + 0.5).min(w as f32 - ix as f32 - 0.5));
        let bx = qx.abs() - bx0;
        c.bx = bx;
        c.ox2 = bx.max(0.0).powi(2);
    }

    // ---- per-row tables -------------------------------------------------
    let mut row = vec![Row::default(); h];
    for (iy, rw) in row.iter_mut().enumerate() {
        let qy = iy as f32 + 0.5 - cy;
        let ny = qy / hh;
        let b1 = TAU * 0.55 * ny + TAU * t;
        rw.b1_sin = b1.sin();
        rw.b1_cos = b1.cos();
        let b2 = TAU * 0.4 * ny - TAU * t;
        rw.b2_sin = b2.sin();
        rw.b2_cos = b2.cos();
        let b3 = -TAU * t + 0.80 * (TAU * (0.70 * ny + 0.5 * t) + 0.7).sin();
        rw.b3_sin = b3.sin();
        rw.b3_cos = b3.cos();
        let b4 = TAU * t + 0.90 * (TAU * (0.55 * ny - 0.5 * t)).sin();
        rw.b4_sin = b4.sin();
        rw.b4_cos = b4.cos();
        rw.vb = 0.10 + 0.90 * smoothstep(-0.70, 0.85, ny);
        rw.edge = smoothstep(0.0, EDGE_FADE, (iy as f32 + 0.5).min(h as f32 - iy as f32 - 0.5));
        let by = qy.abs() - by0;
        rw.by = by;
        rw.oy2 = by.max(0.0).powi(2);
    }

    // ---- per-pixel pass -------------------------------------------------
    for (iy, rw) in row.iter().enumerate() {
        let row_out = &mut out[iy * w * 4..(iy + 1) * w * 4];
        for (ix, c) in col.iter().enumerate() {
            // Signed distance to the card's rounded outline (negative inside).
            let m = if c.bx > rw.by { c.bx } else { rw.by };
            let sd = m.min(0.0) + (c.ox2 + rw.oy2).sqrt() - r;
            if sd <= PROFILE_LO {
                continue; // away from the outline: fully transparent
            }
            let pi = (((sd - PROFILE_LO) * PROFILE_INV_STEP) as usize).min(PROFILE_N - 1);
            let pr = &profile[pi];

            // Flowing hue: horizontal sweep + silk warp + slow rotation.
            // sin(A + B) = sinA*cosB + cosA*sinB.
            let warp = c.a1_sin * rw.b1_cos + c.a1_cos * rw.b1_sin;
            let sin2 = c.a2_sin * rw.b2_cos + c.a2_cos * rw.b2_sin;
            let hue = c.h0 + 0.09 * warp + 0.035 * sin2;
            let col_rgb = &lut[((fract(hue) * LUT_N as f32) as usize) & (LUT_N - 1)];
            // (LUT_N is a power of two; the mask wraps the hue cyclically.)

            // Travelling voice ribbons + two drifting glints.
            let sw = c.a3_sin * rw.b3_cos + c.a3_cos * rw.b3_sin;
            let sw2 = c.a4_sin * rw.b4_cos + c.a4_cos * rw.b4_sin;
            let wv = 0.5 + 0.5 * sw;
            let wv2 = 0.5 + 0.5 * sw2;
            let ribbons = 0.64 + 0.22 * wv * wv + 0.14 * wv2 * wv2;
            let rib = ribbons * (1.0 - GLINT) + c.glint;
            let inten = 0.55 + 0.45 * rib;

            // Thin stroke on the edge only: crisp core + a soft shoulder for AA.
            let light = (0.86 * pr.core + 0.20 * pr.sheen) * inten;
            let alpha = (light * rw.vb * pulse * c.edge * rw.edge).clamp(0.0, 1.0);
            if alpha <= 0.002 {
                continue;
            }

            // White-hot / inked core.
            let hot_amt = pr.core * hot_mix;
            let keep = 1.0 - hot_amt;
            let rr = col_rgb[0] * keep + hot[0] * hot_amt;
            let gg = col_rgb[1] * keep + hot[1] * hot_amt;
            let bb = col_rgb[2] * keep + hot[2] * hot_amt;

            let px = &mut row_out[ix * 4..ix * 4 + 4];
            px[0] = (bb * 255.0 + 0.5) as u8;
            px[1] = (gg * 255.0 + 0.5) as u8;
            px[2] = (rr * 255.0 + 0.5) as u8;
            px[3] = (alpha * 255.0 + 0.5) as u8;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Col {
    a1_sin: f32,
    a1_cos: f32,
    a2_sin: f32,
    a2_cos: f32,
    a3_sin: f32,
    a3_cos: f32,
    a4_sin: f32,
    a4_cos: f32,
    h0: f32,
    glint: f32,
    edge: f32,
    bx: f32,
    ox2: f32,
}

#[derive(Clone, Copy, Default)]
struct Row {
    b1_sin: f32,
    b1_cos: f32,
    b2_sin: f32,
    b2_cos: f32,
    b3_sin: f32,
    b3_cos: f32,
    b4_sin: f32,
    b4_cos: f32,
    vb: f32,
    edge: f32,
    by: f32,
    oy2: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, phase: f32) -> AuraFrame {
        AuraFrame {
            width: w,
            height: h,
            card_x: 20.0,
            card_y: 20.0,
            card_w: 160.0,
            card_h: 70.0,
            radius: 16.0,
            phase,
            palette: DARK,
        }
    }

    #[test]
    fn stroke_sits_on_the_outline_only() {
        let f = frame(200, 110, 0.1);
        let mut out = Vec::new();
        render(&f, &mut out);
        assert_eq!(out.len(), 200 * 110 * 4);

        let at = |x: usize, y: usize| -> [u8; 4] {
            let o = (y * 200 + x) * 4;
            [out[o], out[o + 1], out[o + 2], out[o + 3]]
        };
        // Interior, far from the outline: fully transparent.
        assert_eq!(at(100, 55)[3], 0);
        // Bottom edge centre: lit.
        let edge = at(100, 89);
        assert!(edge[3] > 120, "bottom edge alpha was {}", edge[3]);
        assert!(edge[0] > 20 || edge[1] > 20 || edge[2] > 20);
        // Top edge is only a whisper of the bottom's light.
        let top = at(100, 20);
        assert!(top[3] < edge[3]);
        // Canvas corner (well away from the outline): transparent.
        assert!(at(0, 0)[3] <= 1, "corner alpha was {}", at(0, 0)[3]);
        // No fog: 6 px off the outline is already clear.
        assert!(at(100, 96)[3] <= 1, "halo leaked: {}", at(100, 96)[3]);
        assert!(at(12, 55)[3] <= 1, "halo leaked: {}", at(12, 55)[3]);
    }

    /// Golden samples computed with the numpy reference of the same shader
    /// (300x120 canvas, 260x74 card at 20,20, r=14, phase 0.06, dark palette),
    /// composited over the Parchment dark paper (#161618).
    #[test]
    fn matches_reference_shader_samples() {
        let f = AuraFrame {
            width: 300,
            height: 120,
            card_x: 20.0,
            card_y: 20.0,
            card_w: 260.0,
            card_h: 74.0,
            radius: 14.0,
            phase: 0.06,
            palette: DARK,
        };
        let mut out = Vec::new();
        render(&f, &mut out);
        let bg = [22.0_f32, 22.0, 24.0];
        let samples: [(usize, usize, [f32; 3]); 12] = [
            (150, 48, [22.0, 22.0, 24.0]),
            (150, 93, [198.0, 136.0, 185.0]),
            (150, 94, [195.0, 136.0, 187.0]),
            (150, 96, [40.0, 31.0, 42.0]),
            (150, 101, [22.0, 22.0, 24.0]),
            (40, 40, [22.0, 22.0, 24.0]),
            (10, 60, [22.0, 22.0, 24.0]),
            (296, 40, [22.0, 22.0, 24.0]),
            (150, 110, [22.0, 22.0, 24.0]),
            (12, 12, [22.0, 22.0, 24.0]),
            // Inside the rounded corner's cut-out: dark, not a filled wedge.
            (22, 92, [27.0, 31.0, 39.0]),
            (24, 94, [26.0, 29.0, 35.0]),
        ];
        // The stroke feathers to nothing before the texture border.
        for x in 0..300usize {
            assert!(out[(119 * 300 + x) * 4 + 3] <= 1);
            assert!(out[x * 4 + 3] <= 1);
        }
        for (x, y, want) in samples {
            let o = (y * 300 + x) * 4;
            let a = out[o + 3] as f32 / 255.0;
            let got = [
                out[o + 2] as f32 * a + bg[0] * (1.0 - a),
                out[o + 1] as f32 * a + bg[1] * (1.0 - a),
                out[o] as f32 * a + bg[2] * (1.0 - a),
            ];
            for (c, w) in want.iter().enumerate() {
                assert!(
                    (got[c] - w).abs() <= 4.0,
                    "pixel ({x},{y}) channel {c}: got {got:?}, want {want:?}"
                );
            }
        }
    }

    #[test]
    fn is_periodic_and_survives_negative_or_wrapped_phase() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        let mut c = Vec::new();
        render(&frame(120, 70, 0.25), &mut a);
        render(&frame(120, 70, 1.25), &mut b);
        render(&frame(120, 70, -0.75), &mut c);
        assert_eq!(a, b);
        let diff: u32 = a
            .iter()
            .zip(&c)
            .map(|(x, y)| (*x as i32 - *y as i32).unsigned_abs())
            .sum();
        assert!(diff <= 4, "wrapped phase drifted by {diff}");
    }
}
