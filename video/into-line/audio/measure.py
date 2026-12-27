"""python measure.py -> loudness, level per half second, and how far each hit sits from its picture cue."""
import os, subprocess, re, numpy as np
from scipy.io import wavfile
H = os.path.dirname(os.path.abspath(__file__)); W = os.path.join(H, "mix.wav")
e = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-i", W, "-af", "ebur128=peak=true", "-f", "null", "-"], capture_output=True, text=True).stderr[-700:]
print(" ".join(re.findall(r"(?:I|LRA|Peak):\s+-?[\d.]+ \w+", e)))
sr, x = wavfile.read(W); x = x.astype(float) / 32768; m = x.mean(1)
db = lambda y: 20 * np.log10(np.sqrt((y ** 2).mean()) + 1e-9)
for r in range(0, 38, 4): print(f"{r:4d}s ", " ".join(f"{db(m[int(k*sr/2):int((k+1)*sr/2)]):6.1f}" for k in range(r * 2, min(76, r * 2 + 8))))
def onset(c, w=0.09):
    """When the sound first reaches half its local peak, against the cue."""
    a = np.abs(m[int((c - w) * sr):int((c + w) * sr)]); return (np.argmax(a > a.max() * 0.5) / sr - w) * 1000
for n, c in dict(drop1=8, same=10, shop=11.25, charge=12.5, gate=22.1, allow=25.56, sent=26, tick1=28.5, tick2=29, tick3=29.5, mark=32, done=34.63).items(): print(f"{n}:{onset(c):+.0f}ms", end="  ")
print()
F = np.abs(np.fft.rfft(m[int(8 * sr):int(34 * sr)])) ** 2; fr = np.fft.rfftfreq(int(26 * sr), 1 / sr); tot = F.sum()
print("bands dB:", " ".join(f"{int(a)}:{10*np.log10(F[(fr>=a)&(fr<2*a)].sum()/tot):.0f}" for a in (31.5, 63, 125, 250, 500, 1000, 2000, 4000, 8000)))
