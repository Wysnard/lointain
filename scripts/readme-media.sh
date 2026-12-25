#!/usr/bin/env bash
# Draws the README's clip and pictures again from the demo scenes (headless, no focus taken).
# Needs ffmpeg and img2webp (brew install ffmpeg webp).
# Usage: scripts/readme-media.sh
set -euo pipefail
cd "$(dirname "$0")/.."
out=docs/images
tmp=target/readme-media
rm -rf "$tmp" && mkdir -p "$tmp/frames"
cargo build -q -p lointain --features tooling
bin=target/debug/lointain

# A white rounded rectangle, W H R: the alpha of a picture with round corners.
mask() {
  ffmpeg -loglevel error -y -f lavfi -i "color=black:s=$1x$2,format=gray" -frames:v 1 \
    -vf "geq=lum='255*clip($3+0.5-hypot(max(max($3-X-0.5\,X+0.5-W+$3)\,0)\,max(max($3-Y-0.5\,Y+0.5-H+$3)\,0))\,0\,1)'" "$tmp/mask-$1x$2.png"
}

# still SCENE SIZE FILE
still() {
  local w=$((${2%x*} * 2)) h=$((${2#*x} * 2))
  "$bin" --scene "$1" --snap "$tmp/$1.png" --settle --size "$2" --scale 2 >/dev/null
  mask "$w" "$h" 40
  ffmpeg -loglevel error -y -i "$tmp/$1.png" -i "$tmp/mask-${w}x$h.png" \
    -filter_complex "[0]format=rgba[a];[1]format=gray[m];[a][m]alphamerge" -frames:v 1 "$out/$3"
}

still settings-logins 1100x640 space-logins.png
still agent-card-answered 1100x640 ask-your-agent.png
still folders-bar-scope 1100x716 folders.png

"$bin" --scene start --script crates/app/tests/steps/readme-bar.json --video "$tmp/bar.mp4" \
  --fps 20 --frames 250 --size 1100x700 --scale 2 >/dev/null
# The accurate flags keep white white: without them it comes out faintly pink.
mask 1540 980 28
ffmpeg -loglevel error -y -i "$tmp/bar.mp4" -loop 1 -i "$tmp/mask-1540x980.png" \
  -filter_complex "[0]scale=1540:980:flags=lanczos+accurate_rnd+full_chroma_int,format=gbrap,format=rgba[a];[1]format=gray[m];[a][m]alphamerge=shortest=1" \
  -frames:v 250 "$tmp/frames/%04d.png"
img2webp -loop 0 -lossy -q 80 -m 4 -d 50 "$tmp"/frames/*.png -o "$out/command-bar.webp" >/dev/null

swift scripts/icon.swift "$tmp/Lointain.iconset"
cp "$tmp/Lointain.iconset/icon_256x256.png" "$out/icon.png"
rm -rf "$tmp"
ls -l "$out"
