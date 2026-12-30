#!/usr/bin/env python3
"""What a crawler must find in the built page: python3 -I site/check-static.py URL_OR_FILE.

Fetches the page (or reads a file) with no JavaScript and checks the head's tags and that the
page's copy, taken from the Rust sources, sits in the right tags. Prints PASS/FAIL lines and exits
1 on any FAIL."""
import html, pathlib, re, sys, urllib.request

src = sys.argv[1]
page = urllib.request.urlopen(src).read().decode() if src.startswith("http") else pathlib.Path(src).read_text()
root = pathlib.Path(__file__).resolve().parent
lib = (root / "src/lib.rs").read_text()
title = re.search(r'pub const TITLE: &str = "(.*)";', lib).group(1)
description = re.search(r'pub const DESCRIPTION: &str = "(.*)";', lib).group(1)

def text_of(tag):
    return [html.unescape(re.sub(r"<[^>]+>", "", m)).strip() for m in re.findall(rf"<{tag}\b[^>]*>(.*?)</{tag}>", page, re.S)]

fails = 0
def check(ok, what):
    global fails
    fails += not ok
    print(("PASS " if ok else "FAIL ") + what)

head_end = page.find("</head>")
check(head_end != -1, "</head> closing tag present")
head = page[:head_end] if head_end != -1 else ""
check(f"<title>{html.escape(title, quote=False)}</title>" in head, "title")
check(re.search(r'<meta name="description" content="[^"]{80,}"', head) is not None and html.escape(description) in head, "meta description is the one in lib.rs")
check(re.search(r'<link rel="canonical" href="https://[^"]+/"', head) is not None, "canonical URL")
for p in ["og:type", "og:title", "og:description", "og:url", "og:site_name"]:
    check(f'property="{p}"' in head, p)

body_start = page.find("<body")
check(body_start != -1, "<body> tag present")
body = page[body_start:] if body_start != -1 else ""
h1 = text_of("h1")
check(h1 == ["A little further away."], f"one Horizon heading: {h1}")
h2 = text_of("h2")
check(len(h2) == 5, f"five tour chapters: {h2}")
paras = text_of("p")
check(len(paras) >= 6 and "A calmer browser for macOS." in paras, "intro, four features and preview")
for tag in ["header", "main", "footer"]:
    check(f"<{tag}" in body, f"<{tag}> landmark")
ids = set(re.findall(r'\bid="([^"]+)"', body))
dead = sorted({h for h in re.findall(r'href="#([^"]+)"', body) if h not in ids})
check(not dead, f"every in-page link has a target: dead {dead}")
print(f"{'FAIL' if fails else 'PASS'}: {fails} failing checks")
sys.exit(1 if fails else 0)
