#!/bin/sh
# sh assemble.sh [draft]   joins the five shots, lays a light grain over all of them, adds the sound
# Each shot is decoded on its own (concat filter). The shots come from two encoders, and the
# concat demuxer froze on the ask shot because its stream headers differ from the others.
cd "$(dirname "$0")" || exit 1
R=renders
IN="-i $R/pile.mp4 -i $R/same.mp4 -i $R/stacks.mp4 -i $R/ask.mp4 -i $R/weeks.mp4 -i audio/mix.wav"
J="[0:v]setsar=1[a];[1:v]setsar=1[b];[2:v]setsar=1[c];[3:v]setsar=1[d];[4:v]setsar=1[e];[a][b][c][d][e]concat=n=5:v=1:a=0"
if [ "$1" = draft ]; then
  ffmpeg -v error -y $IN -filter_complex "$J,scale=960:-2,format=yuv420p[v]" -map "[v]" -map 5:a -r 60 -c:v libx264 -preset veryfast -crf 24 -c:a aac -b:a 160k $R/draft.mp4
else
  mkdir -p deliver
  ffmpeg -v error -y $IN -filter_complex "$J,noise=c0s=3:c0f=t,format=yuv420p[v]" -map "[v]" -map 5:a -r 60 -c:v libx264 -preset medium -crf 15 -profile:v high \
    -color_primaries bt709 -color_trc bt709 -colorspace bt709 -c:a aac -b:a 256k -ar 48000 -movflags +faststart $R/master.mp4 &&
  ffmpeg -v error -y -i $R/master.mp4 -map 0:v -map 0:a -c:v libx264 -preset medium -crf 20 -profile:v high \
    -color_primaries bt709 -color_trc bt709 -colorspace bt709 -c:a copy -movflags +faststart deliver/zwork-into-line.mp4
fi
