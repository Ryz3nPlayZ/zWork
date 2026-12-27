# Into Line

zWork launch film. 38 seconds, 1920x1080, 60 fps, 120 BPM (a beat is 30 frames, a bar is 2 seconds).

**The idea in one line:** a messy pile falls into line, and nothing is sent until you say so.

**One shape.** Everything on screen is the same slat: a bank row, the box you type in, a chart block, a
button, a week of the year, one of the six bars in the zWork mark.

**One rule.** A straight line passes through, and whatever it crosses lines up. We show it on one pile,
then on dates and names, then on a whole year.

**One question, answered.** The film opens on "Someone has to sort this out." and closes on
"Your weekly paperwork, done."

**Colour is held back.** Ink and parchment only, until the viewer sees Allow. Green arrives with
permission and fills the frame.

**The music has the same story.** While the pile falls, the notes land off the grid. At the drop the same
notes line up on the beat. The chords stay unresolved until the word "done."

## Beats

| Time | Shot | Picture | Words on screen | How it hands over |
|---|---|---|---|---|
| 0-6 | pile | Bank rows slam down, crooked, faster each time, and bury the headline | Someone has to sort this out. | the pile splits open |
| 6-8 | pile | The message box shoves the pile apart. Send is pressed | Clean up our Q3 bank export. | the box thins to a line |
| 8-10 | pile | DROP. The line opens outward. Every row it crosses snaps straight | (rows) | hard cut on the beat |
| 10-14 | same | Three close-ups: three date styles, three spellings, one charge billed twice | Same date. Same shop. Same charge. Twice. | match cuts, then the camera pulls out |
| 14-18 | stacks | The sheet lies down as a floor. Ten categories rise in true proportion | Every dollar in its place. | plunge into one block top |
| 18-22 | ask | The total rolls up and turns out to be a line in the real report | (the report) | the file rushes off |
| 22-26 | ask | Dead stop. Music out. Lights out. The real ask card | It asks before it sends. | smash into green on Allow |
| 26-28 | weeks | Green floods the frame, then shrinks to a single slat | Sent. | the slat is week one |
| 28-32 | weeks | Weeks tick past on the beat, the camera pulls back to a ring of 52 | Every week. All year. | the ring gathers into the mark |
| 32-38 | weeks | The mark settles, the name slides out, the line lands. Two second hold | zWork. Your weekly paperwork, done. $12 a month | end |

## Who does what

- **cinetic**: the method. One idea, words that do a job, a hand-over at every cut, a still ending, and
  the pace and sound checks.
- **nakkash**: every graphic shot (`pile`, `same`, `stacks`, `weeks`). Python works out the motion and
  writes the scene files, nakkash draws them with true motion blur.
- **hyperframes**: the shot with real product screens (`ui/ask`), built from the app's own colours and type.

## True and invented

- True, from a real zWork run on a Q3 bank export: 87 rows to 86, the $51.38 Blue Bottle charge billed
  twice, ten category totals and counts, $43,687.78.
- Invented to fill the picture: the other individual rows (they add up to the real category totals),
  Priya, and the year of weeks.

## Calls made (change any of them)

1. No web address on the end card, because the public one is not confirmed.
2. No comparison with other products, and no "nothing leaves your computer".
3. Green is saved for Allow and the weeks after it. The mark stays ink.
4. Original music and effects, made in code, so there is nothing to license.

## Build it again

Needs `nakkash`, `ffmpeg`, Python with numpy and scipy, and Node for hyperframes. From `film/`:

1. `python pile.py film`, then `same.py`, `stacks.py`, `weeks.py`. One at a time, each uses every fast core.
2. Render `ui/ask` with hyperframes to `renders/ask.mp4`.
3. `python ../audio/score.py` writes the mix. `python ../audio/measure.py` checks loudness and timing.
4. `sh ../assemble.sh draft` for a small copy. `sh ../assemble.sh` for `renders/master.mp4` (68 MB, not in git)
   and `deliver/zwork-into-line.mp4` (24 MB, the one to share).
5. `python ../verify.py <film> <storyboard.png>` counts frames and looks for glitches and dead time.
