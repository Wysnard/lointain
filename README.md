<div align="center">

<img src="docs/images/icon.png" width="128" height="128" alt="Lointain's icon: a ring filled up to the horizon">

# Lointain

**A browser for macOS that you run from one bar.**

Press **⌘T** and type: a tab, a page, a search, a setting or a command.<br>Real Chromium draws the web underneath.

[Install](#install) · [Everything it does](docs/guide.md) · [Shortcuts](docs/shortcuts.md) · [Website](https://lointain.pages.dev/)

![Pressing ⌘T in Lointain: finding a page, previewing Space colours live, then opening Settings](docs/images/command-bar.webp)

</div>

**Before you install:** it's early, and it runs only on Apple Silicon Macs. Netflix and other DRM video won't play, and neither will H.264 video, which some sites depend on. [All the limits](docs/limits.md)

## Install

With Homebrew, on macOS 14 or later:

```sh
brew tap Wysnard/lointain https://github.com/Wysnard/lointain
brew install --cask lointain
```

Or build the newest version from source. You need [rustup](https://rustup.rs), then:

```sh
brew install cmake ninja
git clone https://github.com/Wysnard/lointain.git
cd lointain && scripts/install.sh
```

On first launch, or later in Settings → General, Lointain can move you in from Chrome, Arc, Brave, Safari, Firefox or Search Browser: Spaces and profiles become Spaces, favorites become pins, and folders, tab groups, open tabs, splits and history come along where the browser has them ([what goes where](docs/guide.md#move-in-from-another-browser)).

## One bar for everything

⌘T ranks your open tabs, kept links, history, web search and 62 commands as you type. Press **→** on a result for more: pick a search engine, move a tab, or preview a colour before you apply it.

You can still use the mouse. There's a sidebar with your tabs, folders and pins, and you can change the shortcuts.

## Every Space has its own logins

Stay signed in to your work GitHub in one Space and your personal one in another. Each Space keeps its own cookies, passwords and permissions. Swipe the sidebar with two fingers to move between them.

![Settings listing the logins of the Personal, Work and Reading Spaces, each with its own Reset button](docs/images/space-logins.png)

## Ask your agent

> Not in v0.2.2, the version Homebrew installs. Build from source to try it now.

Type a task in ⌘T and press **⌥↵**. Lointain hands it to the [Claude Code](https://code.claude.com/docs/en/setup) or [Codex](https://github.com/openai/codex#quickstart) already on your Mac, which works in the current Space, signed in where you are. It shows as a small pill over the page that you can drag anywhere, and opens with a question or the answer, which stays beside you while you browse. You can stop it, add to the task while it works, or ask a follow-up.

It gets Lointain's browser tools only: no shell and no files. It can act on your pages and send what it reads to other sites. It's told to ask before it buys, sends, posts or deletes anything, and Lointain holds a click on a button that says so until you say yes. That is a safety net, not a guarantee. [How it works](docs/guide.md#ask-your-agent)

![The agent's answer about a hall to rent in a card over the page, with the tabs it read and a field for a follow-up](docs/images/ask-your-agent.png)

Lointain is not made or endorsed by Anthropic or OpenAI.

## Read more

- [Everything it does](docs/guide.md): folders, split view, Link Preview, sleeping tabs, private browsing, extensions
- [Keyboard shortcuts](docs/shortcuts.md)
- [Settings and themes](docs/configuration.md)
- [Limits and roadmap](docs/limits.md)
- [Development](docs/development.md): build, test, and the checks that keep the interface idle while you read
- [Website](https://lointain.pages.dev/)

The interface is written in Rust with [Rune](https://github.com/anomalyco/rune). MIT licensed, see [LICENSE](LICENSE).
