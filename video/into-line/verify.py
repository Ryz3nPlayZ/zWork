"""python verify.py film.mp4 storyboard.png   one-per-second storyboard, plus a scan for seams, freezes and flashes"""
import subprocess, sys, numpy as np
f, out = sys.argv[1], sys.argv[2]
W, H = 192, 108
num, den = map(int, subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=avg_frame_rate", "-of", "csv=p=0", f], capture_output=True, text=True).stdout.strip().strip(",").split("/")); fps = num / den
def raw(vf, w, h, pix="gray"):
    p = subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-vf", vf, "-pix_fmt", pix, "-f", "rawvideo", "-"], capture_output=True).stdout
    return np.frombuffer(p, np.uint8).reshape(-1, h, w).astype(np.float32)
v = raw(f"scale={W}:{H}:flags=area", W, H); n = len(v); d = np.abs(np.diff(v, axis=0)).mean((1, 2)); lum = v.mean((1, 2))
print(n, "frames,", round(n / fps, 2), "s at", round(fps, 2), "fps")
print("biggest jumps (frame:change):", " ".join(f"{i+1}:{d[i]:.0f}" for i in sorted(np.argsort(d)[-14:])))
# a one-frame glitch: far from both neighbours while the neighbours agree
g = [i for i in range(1, n - 1) if min(d[i - 1], d[i]) > 4 and np.abs(v[i + 1] - v[i - 1]).mean() < 0.35 * min(d[i - 1], d[i])]
print("one-frame glitches:", g or "none")
run, stills = 0, []
for i, x in enumerate(d):
    if x < 0.06: run += 1
    else:
        if run >= .75 * fps: stills.append((i - run, i))
        run = 0
if run >= .75 * fps: stills.append((n - 1 - run, n - 1))
print("still for over 0.75 s:", [f"{a/fps:.2f}-{b/fps:.2f}s" for a, b in stills] or "none")
s = np.sign(np.diff(lum)) * (np.abs(np.diff(lum)) > 25); k = np.flatnonzero(s); print("brightness flips over 10%:", [f"{(i+1)/fps:.2f}s" for i in k])
subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", f, "-vf", f"fps=1:start_time=0.5,scale=480:-1,tile=6x{-(-n // round(6 * fps))}:padding=6:margin=6:color=0x222222", "-frames:v", "1", out])
