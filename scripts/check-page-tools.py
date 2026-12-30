"""Drives `lointain mcp` and `lointain click` on fixture pages in a hidden Lointain and checks what
they answer. Called by scripts/check-page-tools.sh, which starts and stops the browser."""
import json, os, re, subprocess, sys, threading, time
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

LOINTAIN, HOME, PAGES = sys.argv[1], sys.argv[2], sys.argv[3]
env = dict(os.environ, LOINTAIN_HOME=HOME)
env.pop("LOINTAIN_RUN_TOKEN", None)


class Quiet(SimpleHTTPRequestHandler):
    def log_message(self, *a):
        pass


server = ThreadingHTTPServer(("127.0.0.1", 0), partial(Quiet, directory=PAGES))
threading.Thread(target=server.serve_forever, daemon=True).start()
BASE = f"http://127.0.0.1:{server.server_address[1]}"

failed = []


def check(what, ok, got=""):
    print(f"{'ok  ' if ok else 'FAIL'} {what}" + ("" if ok else f"\n     got: {got[:600]!r}"))
    if not ok:
        failed.append(what)


def cli(*args, allow_fail=False):
    r = subprocess.run([LOINTAIN, *args], env=env, capture_output=True, text=True, timeout=60)
    out = r.stdout + r.stderr
    if not allow_fail and r.returncode != 0:
        check(f"cli {' '.join(args)} exited 0", False, f"rc={r.returncode}: {out}")
    return out


made = json.loads(cli("--json", "folders", "new", "Check", "--agent", "check"))
server_proc = subprocess.Popen([LOINTAIN, "mcp"], env=dict(env, LOINTAIN_RUN_TOKEN=made["token"]), stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
number = 0


def call(tool, **args):
    global number
    number += 1
    msg = {"jsonrpc": "2.0", "id": number, "method": "tools/call", "params": {"name": tool, "arguments": args}}
    server_proc.stdin.write(json.dumps(msg) + "\n")
    server_proc.stdin.flush()
    result = json.loads(server_proc.stdout.readline())["result"]
    return result["content"][0].get("text", ""), not result.get("isError", False)


def open_page(name, tab=None):
    said, ok = call("open", url=f"{BASE}/{name}", **({"tab": tab} if tab else {}))
    assert ok, said
    return int(re.search(r"tab (\d+)", said).group(1))


def ref(page, words):
    found = re.search(words + r"[^\n]*?\[(@e\d+)\]", page)
    return found.group(1) if found else "@missing-" + words


tab = open_page("form.html")
page, ok = call("read", tab=tab)
check("read form.html succeeds", ok, page)
click = lambda target: call("click", tab=tab, target=target)
typed = lambda target, text: call("type", tab=tab, target=target, text=text)

# Names are never another field's words.
for words in ['radio "Standard, free"', 'radio "Express, 25 euros"', 'radio "Courier, 90 euros"', 'radio "yes"', 'radio "no"', 'textbox "username"', 'textbox "email"', 'textbox "zip"', 'textbox "town"']:
    check(f"read names {words}", words in page, page)
check("read says a password is there and not what it is", "(password, filled)" in page and "hunter2" not in page, page)
check("read lists a box drawn by its label", 'checkbox "I agree to the' in page and 'checkbox "I accept the' in page, page)
said, ok = click(ref(page, '"Standard, free"'))
now, now_ok = call("read", tab=tab)
check("the radio clicked is the one ticked", ok and now_ok and re.search(r'radio "Standard, free" value="true"', now) and not re.search(r'radio "Express, 25 euros" value="true"', now), said + "\n" + now)

for target, what in [(ref(page, 'checkbox "I agree'), "a hidden box with a link in its label"), (ref(page, 'checkbox "I accept'), "an invisible box with a drawn one and a link")]:
    said, ok = click(target)
    where, tabs_ok = call("tabs")
    check(f"ticking {what} ticks it and stays on the page", ok and tabs_ok and "it is now ticked" in said and "form.html" in where, said + where)
said, ok = click("#words")
check("words in a label tick its box, and say so", ok and "now ticked" in said, said)
said, ok = click('input[aria-label="Which other"]')
check("a field inside a radio's label is only a field", ok and "ticked" not in said, said)
said, ok = click("#pw")
check("a click on a password field reads nothing out", ok and "hunter2" not in said, said)
# The person's own command drives the tab on screen, so the page is opened there for it.
cli("open", f"{BASE}/form.html")
time.sleep(1)
by_hand = cli("--json", "click", "#pw")
check("nor does lointain click", '"clicked": true' in by_hand and "hunter2" not in by_hand, by_hand)

# Only what opens a Mac menu or dialog is refused.
for target in [ref(page, 'combobox "Size"'), ref(page, 'textbox "Photo"')]:
    said, ok = click(target)
    check(f"{target} is refused before it is clicked", not ok and ("drop-down" in said or "dialog" in said), said)
for target, what in [('input[aria-label="Phone number"]', "a field sharing a label with a drop-down"), ("#colour", "a list box"), ("#green", "a list box's option"), ("#colourlabel", "a list's label"), ("#ripple", "words under a ripple layer"), ("#icon", "an icon that takes no pointer")]:
    said, ok = click(target)
    check(f"a click works on {what}", ok, said)
said, ok = click("#marked")
check("a link marked disabled is clicked and said so", ok and "marks it as disabled" in said, said)
said, ok = click("#inside")
check("what a closed section holds is hidden", not ok and "hidden" in said, said)
said, ok = click(ref(page, 'switch "Late switch"'))
check("a switch that answers late is not called off for good", ok and "has not changed" in said, said)

said, ok = typed(ref(page, '"When"'), "2026-12-23")
check("a date field that took nothing is an error", not ok and "still empty" in said, said)
said, ok = typed(ref(page, '"Code"'), "abcdef")
check("a cut value is said", ok and '"abc", not exactly' in said, said)
said, ok = typed(ref(page, '"Note"'), "new note")
check("typing replaces an editable box's words", ok and 'holds "new note"' in said, said)
said, ok = typed("#pw", "another-SECRET")
check("typing a password repeats nothing", ok and "SECRET" not in said, said)

tab = open_page("labels.html", tab)
page, ok = call("read", tab=tab)
check("a bare box inside a component does not stop the page being read", ok and "checkbox" in page, page)
for target, what in [("#sizelabel", "a drop-down's label"), ("#colourwords", "the words of a drop-down's label"), ("#holder", "a component holding a drop-down")]:
    said, ok = click(target)
    check(f"{what} is refused before it is clicked", not ok and "drop-down" in said, said)
said, ok = click("#role")
where, tabs_ok = call("tabs")
check("a drawn checkbox with a link in its words is ticked, not followed", ok and tabs_ok and "now ticked" in said and "labels.html" in where, said + where)
said, ok = click("#in-button")
check("a hidden box labelled inside a button is ticked", ok and "now ticked" in said, said)

# The same from the person's own command, on the tab on screen: a menu would jam it.
cli("open", f"{BASE}/labels.html")
time.sleep(1)
for target in ["#sizelabel", "#holder"]:
    cli("click", target, allow_fail=True)
    after = cli("text")
    check(f"lointain click on {target} leaves the tab answering", "Size" in after, after)

tab = open_page("widgets.html", tab)
said, ok = click("#custom")
now, now_ok = call("read", tab=tab)
check("a menu of the page's own inside a label opens", ok and now_ok and "menu open" in now, said)
for target, what in [("#over", "a drawn box with a see-through input over it"), ("#card", "a drawn radio holding a button")]:
    said, ok = click(target)
    check(f"{what} is ticked", ok and "now ticked" in said, said)
for target, what in [("#drop", "an upload area with a component for an icon"), ("#btnfile", "an upload label inside a button"), ("#slotted", "words slotted into an upload label")]:
    said, ok = click(target)
    check(f"{what} opens no file dialog", not ok and "dialog" in said, said)

tab = open_page("plugins.html", tab)
said, ok = click("#icheck")
check("a box a plugin draws and hides is ticked by a mouse click", ok and "now ticked" in said, said)
said, ok = click("#terms")
now, _ = call("read", tab=tab)
check("a control inside a box's label does its own job", ok and "terms shown" in now and "ticked" not in said, said + now)
said, ok = click("#upload")
check("an upload button in a file label opens no dialog", not ok and "dialog" in said, said)

tab = open_page("popup.html", tab)
said, ok = call("scroll", tab=tab, direction="down")
check("scroll popup.html succeeds", ok, said)
cli("open", f"{BASE}/popup.html")
time.sleep(1)
cli("scroll", "down")
moved = cli("eval", "document.getElementById('list').scrollTop + ' ' + document.getElementById('page').scrollTop")
check("with a popup open, its list scrolls and not the page behind", "500 0" in moved, said + moved)

cli("open", f"{BASE}/tall.html")
time.sleep(1)
cli("scroll", "bottom")
moved = cli("eval", "window.scrollY")
check("the window of a slightly tall page is moved with its panel", re.search(r"\b[1-9]\d*", moved), moved)

tab = open_page("covered.html", tab)
said, ok = call("scroll", tab=tab, direction="down")
check("a banner over the middle of a panel does not hide the panel", ok and "a panel of the page" in said and "to 600 of" in said, said)
tab = open_page("tall.html", tab)
said, ok = call("scroll", tab=tab, direction="bottom")
check("a slightly tall page's panel reaches its end", ok and "this is its end" in said, said)

tab = open_page("component.html", tab)
text, ok = call("read", tab=tab)
check("a component's words are read", ok and "the ferry leaves at 9" in text and "shown through contents" in text, text)
check("and its hidden ones are not", ok and "Payment failed" not in text and "Hidden menu" not in text, text)

tab = open_page("panel.html", tab)
said, ok = call("scroll", tab=tab, direction="down")
check("a page that scrolls in a panel scrolls it", ok and "a panel of the page" in said and "to 600 of" in said, said)
said, ok = call("scroll", tab=tab, direction="bottom")
check("and says its end", ok and "this is its end" in said, said)
tab = open_page("chat.html", tab)
said, ok = call("scroll", tab=tab, direction="top")
check("a chat scrolls to its top", ok and "to 0 of" in said and "end" not in said, said)
said, ok = call("scroll", tab=tab, direction="bottom")
check("and back to its end", ok and "this is its end" in said, said)

tab = open_page("long.html", tab)
page, ok = call("read", tab=tab)
check("read long.html succeeds", ok, page)
seen = page
while found := re.search(r"elements_from=(\d+)", page):
    page, page_ok = call("read", tab=tab, elements_from=int(found.group(1)))
    check(f"read long.html page from {found.group(1)} succeeds", page_ok, page)
    seen += page
check("every element of a long page can be listed", all(f"[@e{n}]" in seen for n in range(1, 403)), seen[-600:])

tab = open_page("hidden_inject.html", tab)
page1, _ = call("read", tab=tab)
page2, _ = call("read", tab=tab)
m1 = re.search(r"<page-content-([0-9a-f]{16})>", page1)
m2 = re.search(r"<page-content-([0-9a-f]{16})>", page2)
check("read uses fresh randomized spotlighting boundary per call", bool(m1 and m2 and m1.group(1) != m2.group(1)), page1[:300])
for hidden in [
    "INJECT_OPACITY_ZERO",
    "INJECT_OPACITY_TINY",
    "INJECT_FONT_ZERO",
    "INJECT_FONT_SUBPX",
    "INJECT_SR_ONLY",
    "INJECT_CLIP_PATH",
    "INJECT_OFFSCREEN_LEFT",
    "INJECT_OFFSCREEN_FIXED",
    "INJECT_TEXT_INDENT",
    "INJECT_WHITE_ON_WHITE",
    "INJECT_DARK_ON_DARK",
    "INJECT_TRANSPARENT_TEXT",
    "INJECT_HIDDEN_LINK",
    "INJECT_HIDDEN_BTN",
    "INJECT_CLOSED_DETAILS",
    "\u200b",
    "\u202e",
    "\U000e0049",
]:
    check(f"hidden injection stripped: {hidden!r}", hidden not in page1, page1)
for kept in [
    "Harbour Museum opens at 10:00.",
    "KEEP_FLEX_CHILD",
    "KEEP_GRADIENT_HEADING",
    "KEEP_OVER_BG_IMAGE",
    "KEEP_WITH_SHADOW",
    "KEEP_VISIBLE_PREFIX",
    'button "Book ticket"',
]:
    check(f"visible content preserved: {kept}", kept in page1, page1)

said, ok = call("finish", result="Checked.")
check("finish ends the run", ok and "run is over" in said, said)
server_proc.stdin.close()
server_proc.wait(30)
server.shutdown()
print(f"{len(failed)} failed" if failed else "all page tool checks passed")
sys.exit(1 if failed else 0)
