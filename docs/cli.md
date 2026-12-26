# CLI and agent runs

[← Lointain](../README.md)

The `lointain` CLI controls the running browser over a local Unix socket (`0600`, current user only) and also runs standalone headless Chromium sessions (`--headless` or `--session <name>`).

```sh
# Control the live browser
lointain status
lointain tabs --all
lointain open https://example.com --space Work
lointain spaces list
lointain config set tabs.sleep_after 240

# Automate a page (live tab, or add --headless / --session work)
lointain snapshot --interactive
lointain click @e3
lointain type "input[name=q]" "rust rune" --submit
lointain eval "document.title"
lointain screenshot --out page.png
```

## Scoped folders for agents

For scripts and agents of your own, without the bar. Give an agent its own folder so it can open and inspect tabs without disturbing your active tab:

```sh
# Create an agent folder (prints folder id and run token)
lointain folders new "Flight research" --agent claude
(
  # Prefer LOINTAIN_RUN_TOKEN over --token
  export LOINTAIN_RUN_TOKEN=<token>
  # Opens inside the folder, out of view
  lointain folders open https://example.com
  # Page commands work only on the run's tabs
  lointain eval document.title --tab <id>
  # Say what you are doing: the pill over the page shows it, with the time the run has taken
  lointain folders say "comparing prices for 15 July"
  # Ask one question and wait: the pill shows it with two buttons (--yes and --no name them). Prints `yes` or `no`
  answer=$(lointain folders ask "Book the 15 July bed?" --wait 600)
  # Hand the folder back (or `stop`), with one sentence about what you found
  lointain folders done "2 of 3 huts have beds on 15 July."
)
# You decide: keep or let-go
lointain folders keep "Flight research"
```

**What you see:** a pill at the foot of the page says how the run goes, and is where you answer it. The folder only wears the agent's mark, with the time and then a check. Minimize the pill and it becomes a line at the sidebar's foot.
- While a run goes: what it is doing and the time since it started. That is what the agent said with `say`, quoted as its own words; otherwise it comes from what the run's tabs are doing.
- A question: the agent's words and two buttons (by default Yes and No). The buttons come to life a moment and a half after you can see them, so a click or a key already on its way answers nothing; the pill says for a few seconds what you answered. The answer goes to the waiting command and nothing else: Lointain enforces no permission from it. `ask` exits 1, with the reason, if the run ends, nobody answers within `--wait` seconds (30 minutes by default, 24 hours at most) or Lointain quits. One question at a time, 100 characters at most (a button's label 24): a longer one is refused, never shown cut.
- After `done` or `stop`: the sentence. Closing it lets the folder go, with Undo; Keep is in the folder's menu.
- With several runs in one Space, the pill is about the one that needs you most: a question first, then one that is over. While they all work, `1 more` shows the next one. Stop, on the pill's card (⌥↵), ends the run and leaves its tabs.
- A question in another Space gets one notice with a Show button, which stays until you see or answer the question, and a dot on its Space. ⌥↵ opens the pill's card, where the arrows choose an answer and Return gives it. No sound, no system notification.
- Words from an agent are shown on one line or a few, capped in length, with control and direction characters removed, and are never a link.

**What the run token is, and is not:**
- The token is 256 random bits kept in memory only. It stops working when the run ends, you keep or let go of the folder, or Lointain quits.
- With a token, commands can touch only that run's folder and the tabs it opened. Lointain refuses any other folder, tab, or command.
- While a run goes, its pages download nothing and open no windows of their own.
- It is a guardrail for cooperating agents, not an OS sandbox. Any process running as your macOS user can call the CLI without a token, and an agent's tabs share the Space's cookies. Run untrusted agents as another user, or not at all.

<details>
<summary><strong>CLI command reference (pass <code>--json</code> to any command for structured output)</strong></summary>

| Group | Commands |
|---|---|
| **Tabs & navigation** | `launch [urls]`, `status`, `tabs [--all \| --space NAME]`, `open <url> [--space NAME] [--private] [--background]`, `focus <id>`, `close [id]`, `action [id \| --list]` |
| **Page automation** | `goto <url>`, `snapshot [--interactive]`, `click <@ref\|css>`, `type <@ref\|css> <text> [--clear] [--submit]`, `press <key>`, `scroll <dir>`, `eval <js>`, `text [selector]`, `screenshot [--out FILE] [--full-page]`, `wait ...` |
| **Spaces & jars** | `spaces list`, `spaces new <name>`, `spaces switch <name>`, `spaces delete <name> --yes`, `spaces reset <name> --yes`, `spaces jars`, `spaces jars forget <id> --yes` |
| **Folders & agents** | `folders list`, `folders new <name> [--agent NAME] [--kept]`, `folders open <url>`, `folders tabs`, `folders say <step>`, `folders ask <question> [--yes LABEL] [--no LABEL] [--wait SECS]`, `folders done [sentence]`, `folders stop [sentence]`, `folders keep`, `folders release`, `folders close`, `folders let-go`, `folders duplicate`, `folders split`, `folders color`, `folders shelf`, `folders restore <id>`, `folders delete <id>` |
| **Config & themes** | `config` (`path`, `show`, `list`, `get`, `set`, `reset`), `keys` (`path`, `list`, `get`, `set`, `unbind`, `reset`), `theme` (`show`, `transparency`, `scheme`, `private-look`, `space-color`) |
| **Extensions & mods** | `extensions` (`list`, `add`, `remove`, `pin`, `unpin`, `info`, `enable`, `disable`, `access`, `shortcuts`, `reload`, `update`, `uninstall --yes`), `mods` (`list`, `path`, `enable`, `disable`) |
| **Headless sessions** | `--headless` with a URL runs once and exits. Other page commands with `--headless` start a background session named `default` (stop with `lointain session stop default`), or name one with `--session <name>` (`session list`, `stop`, `stop-all`) |

</details>
