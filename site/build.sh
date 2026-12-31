#!/usr/bin/env bash
# Builds Lointain's website into a static, deployable folder, in under a second:
#   index.html + horizon/ + fonts/   the scroll tour, in the theme's colours
#   robots.txt, sitemap.xml
# Env: SITE_URL (canonical, default https://lointain.app/), OUT (default target/site).
set -euo pipefail
cd "$(dirname "$0")/.."
out=${OUT:-target/site}
url=${SITE_URL:-https://lointain.app/}
case "$url" in
    http://*|https://*) ;;
    *) echo "SITE_URL must be an http(s) URL: $url" >&2; exit 2 ;;
esac
[[ $url == *[\?\#\&\<\>\"\']* ]] && { echo "SITE_URL must be a plain origin or path, with no query, fragment or markup: $url" >&2; exit 2; }
[[ $url == */ ]] || url="$url/"
[[ $# == 0 ]] || { echo "usage: site/build.sh" >&2; exit 2; }

# A <meta> needs its colour written out: the theme's, as the light look has it.
theme=defaults/themes/theme.css
horizon=$(sed -n 's/^  --horizon: \(#[0-9a-f]*\);/\1/p' "$theme" | head -1)
[[ -n $horizon ]] || { echo "site/build.sh: missing colour 'horizon' in $theme" >&2; exit 1; }

# Only what this build makes, so nothing of an older one is published with it.
rm -rf "$out/horizon" "$out/fonts" "$out/snippets"
rm -f "$out"/{demo.html,app.js,app_bg.wasm} "$out"/Inter-*.ttf
mkdir -p "$out/horizon"
cp site/horizon/* "$out/horizon/"
cp -R site/fonts "$out/fonts"
cat "$theme" site/horizon/style.css > "$out/horizon/style.css"
sed -e "s|__URL__|$url|g" -e "s|__HORIZON__|$horizon|g" site/index.html > "$out/index.html"

cat > "$out/robots.txt" <<TXT
User-agent: *
Allow: /

Sitemap: ${url}sitemap.xml
TXT
cat > "$out/sitemap.xml" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>$url</loc><lastmod>$(date -u +%F)</lastmod></url>
</urlset>
XML
echo "Static folder: $out ($(du -sh "$out" | cut -f1)). Serve it: python3 -m http.server -d $out 8000"
