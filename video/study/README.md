# Studying other launch videos (for agents)

How to take a launch video we admire, rebuild its best moments closely enough to understand exactly how they
work, and use what we learned in a zWork film. Read [../README.md](../README.md) for making the film itself.

There are two outputs, and they never mix:

- **The study copy** is a private exercise. It can match the original as closely as we can manage. It stays in
  `refs/`, which git ignores, and is never posted or sent out as ours.
- **The zWork film** reuses the ideas: a kind of transition, a rhythm, how a click feels, how the story is
  ordered. Its words, product, pictures, logo and music are our own.

## The steps

| # | Step | Tool | You end up with |
|---|---|---|---|
| 1 | Get the file | the user | `refs/<name>/ref.mp4` |
| 2 | First look | `verify.py`, REA Video | cuts, tempo, on-screen text, a storyboard |
| 3 | Shot list | your eyes, `measure.py sheet` | one row per shot, best moments marked |
| 4 | Measure the best moments | `measure.py` | positions, sizes, colours, motion curves |
| 5 | Rebuild them | HTML or nakkash | a short clip per moment |
| 6 | Score the rebuild | `measure.py compare` | a difference score, and what to fix next |
| 7 | Name the idea | writing | one line per moment: what it does for the viewer |
| 8 | Restage it for zWork | [../README.md](../README.md) | a brief, then a film |

### 1. Get the file

Ask the user for the original or the best download they have, and put it in `refs/<name>/ref.mp4`. If you have to
download it, tell them the file, where it's from and its size, and wait for a yes.

- A compressed download is fine. A screen recording is not: it drops frames, and fast moves measure wrong.
- **Measure the whole file. Don't trim it first.** Cutting with `ffmpeg -ss` moved every time by 0.05 s in our test.
- If `measure.py` warns about an uneven frame rate, ask for a better file. If there isn't one, make an even copy
  (`ffmpeg -i in.mp4 -vf fps=60 -crf 8 ref.mp4`) and treat start times as good to about 0.02 s. Speeds of fast
  moves can be far off.

### 2. First look

```bash
.venv/bin/python ../into-line/verify.py refs/<name>/ref.mp4 refs/<name>/storyboard.png
```
```bash
refs/rea-venv/bin/rea-video decompose refs/<name>/ref.mp4 -o refs/<name>/rea --lang en --no-stems --no-asr --no-vlm
```

`verify.py` gives one picture per second, the biggest jumps (usually cuts) and any still stretches. REA Video gives
a written breakdown; read `VIDEO.md`, then `video/timeline.md`, then the shot files it points to.

**What to trust from REA Video.** We ran it on our own intro film, where we know the answers. It got the tempo right
(120.2 against 120), as well as the frame rate, the hard cut and some of the text. It was poor on detail: it saw 3
shots in a film with about 10 scenes, and no movement at all in one 18-second stretch. It names easing with a label
and gives no curves. Use it for the outline, never for measurements. It also doesn't rebuild anything.

### 3. Shot list

Write `refs/<name>/shots.md`, one row per shot, covering the whole film:

| Time | On screen | How it gets to the next shot | Sound | Worth rebuilding? |
|---|---|---|---|---|

Look at every transition frame by frame before you describe it:

```bash
.venv/bin/python measure.py sheet refs/<name>/ref.mp4 3.60 4.40 -o refs/<name>/sheet.png
```

Then pick the **3 to 5 moments** that make the film good. Rebuilding every second takes far longer and teaches
little more. Do a whole film only if the user asks for it.

### 4. Measure

Times are in seconds and positions are in the video's own pixels. Zoom in with `sheet --crop` first, so you know
which edge you're following.

| To find | Command |
|---|---|
| How something moves or grows | `measure.py edge ref.mp4 28.6 29.5 --line x0,y0,x1,y1 --band 3` across one edge |
| Where a cursor or label goes | `measure.py path ref.mp4 28.6 29.3 --box x,y,w,h --colour r,g,b` |
| How a colour changes | `measure.py level ref.mp4 28.6 29.5 --box x,y,w,h` |
| Exact size, place and colour at rest | `measure.py size ref.mp4 29.25 --box x,y,w,h` |

`edge`, `path` and `level` fit both a spring (`w`, `z`) and a CSS `cubic-bezier`. Use whichever is off by less.

- **"DO NOT TRUST"** means the curve doesn't fit. Usually something else crossed the line, or two moves overlap.
  Shorten the time range or move the line.
- **"Already moving at the start"** means the start time is a guess. Begin earlier.
- Follow the left and right edges separately. In good UI motion they often have different speeds, and that's
  where the stretch comes from.
- Zoom in on clicks. Small squeezes of 5 to 10% are easy to miss at full size.

**How accurate it is.** This is the switch in our intro film, where the true values are in `../launch/film.html`:

| | True | Clean file | 1080p at 30 fps, 2.5 Mbps | 720p at 30 fps, 1.2 Mbps |
|---|---|---|---|---|
| Knob, right edge | w 34, z 0.90 | 34.1, 0.88 | 32.0, 0.86 | 32.3, 0.86 |
| Knob, left edge | w 19, z 0.90 | 18.2, 0.89 | 17.9, 0.87 | 17.8, 0.87 |
| Track colour | w 22, z 1.00 | 20.8, 0.97 | 21.9, 1.00 | 22.3, 1.00 |

Start times were within 0.003 s at 60 fps, and also at 30 fps when the file wasn't trimmed.

### 5. Rebuild

- **UI, text, cursors, anything with a layout:** one HTML page with a pure `seek(t)`, rendered with
  `../launch/render.mjs`. Start from [example/film.html](example/film.html). `setInk()` there puts a line of type
  exactly on its measured box, and `S(t, w, z)` is the same spring `measure.py` fits.
- **Big graphic moves, thousands of pieces, heavy motion blur:** nakkash, as in `../into-line/`.
- **Real footage or 3D:** describe it in the shot list and leave it. None of this rebuilds it.

If the original's font isn't free, use the closest free one and note it. Don't pull fonts, logos, images or music
out of someone else's film.

The example's font path is two folders up from here, so fix it as you copy:

```bash
mkdir -p refs/<name>/copy && sed 's#../../launch/fonts#../../../../launch/fonts#g' example/film.html > refs/<name>/copy/film.html
```
```bash
cd refs/<name>/copy && node ../../../../launch/render.mjs ../copy.mp4 --from 0 --to 0.7 --mute
```

### 6. Score

```bash
.venv/bin/python measure.py compare refs/<name>/ref.mp4 refs/<name>/copy.mp4 --at 28.6 --crop x,y,w,h -o refs/<name>/score.png
```

`--at` is where the copy starts in the original. The picture has three rows: original, ours, and the difference made
4 times brighter. **Always crop to the thing that moves.** Over a whole frame, empty background hides mistakes.

To fix something, run the same `measure.py` command on both videos and subtract. Guessing by eye takes longer.
Stop when the crop is under about 1%, or when only thin outlines are left in the bottom row. Two or three rounds
is normal.

### 7. Name the idea

For each moment, write what it does for the viewer, without mentioning the other company's product. If you can't,
you copied the look and missed the idea.

| Moment | What it does for the viewer | Where zWork could use it |
|---|---|---|
| *Example, from our own film:* the knob's front edge moves almost twice as fast as its back edge, and the whole switch squeezes 7% on the click | You feel the press, so you believe the thing was really turned on | The "Allow" button |

### 8. Restage it for zWork

- Take **ideas from at least two films**, never one film's order from start to finish.
- Story: someone's recurring office paperwork gets done. zWork is for non-technical people.
- Follow the taste notes in section 4 of [../README.md](../README.md), even when the reference doesn't.
- Before rendering, put our storyboard beside the reference's. If a stranger would say "that's the X video", change it.
- Then brief, build, check and deliver as [../README.md](../README.md) describes.

## Worked example

[example/film.html](example/film.html) rebuilds 0.7 s of our own intro film (the switch flip at 28.6 s) from
measurements. [example/score.jpg](example/score.jpg) is its score.

| | First try | After one round of fixes |
|---|---|---|
| Around the switch | 1.71% different | 0.94% |
| Whole frame | 0.44% | 0.34% |

What's left is half-pixel outlines and a click ring that is slightly too big. **It wasn't a blind test:** whoever
rebuilt it had already seen the original's code. The first outside film will be the real test. Sound wasn't part of it.

## Setup

ffmpeg and Node are needed for everything. From this folder:

```bash
python3.12 -m venv .venv && .venv/bin/pip install numpy scipy pillow
```

`render.mjs` needs `npm install` in `../launch`. If Playwright asks for a browser that isn't installed, point it at one
that is: `CHROMIUM=<path to chrome-headless-shell> node render.mjs ...`. Look in `~/Library/Caches/ms-playwright/`.

REA Video ([JuneYaooo/rea-video](https://github.com/JuneYaooo/rea-video), Apache-2.0) goes in its own environment.
A full clone stalled here, so fetch only the code. We tested commit `00bd8862`.

```bash
mkdir -p refs/rea-src && cd refs/rea-src && git init -q && git remote add origin https://github.com/JuneYaooo/rea-video.git && git sparse-checkout set --no-cone /rea_video/ /pyproject.toml /README.md /LICENSE /NOTICE && git fetch -q --depth 1 --filter=blob:none origin 00bd88621d248bbef7660c76bf4b9f902ab3140e && git checkout -q FETCH_HEAD
```
```bash
python3.12 -m venv refs/rea-venv && refs/rea-venv/bin/pip install "./refs/rea-src[ocr]"
```

Don't run its `scripts/install_skill.sh`: it links itself into the user's own skills folder. Leaving out `--no-stems`
or `--no-asr` downloads models of roughly 220 MB and 160 MB. Leaving out `--no-vlm` sends frames to an outside AI service
if a key is set. Even with all three, it may fetch one small face-detection model the first time.
