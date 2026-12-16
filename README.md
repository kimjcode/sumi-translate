# Sumi

English | [繁體中文](README.zh-Hant.md)

> Copy any text → understand it instantly → expand to refine it when you need to.
> A bilingual workbench built for macOS that never breaks your flow.

**Sumi** is a translation tool that lives in your macOS menu bar. Select text in any app and quickly press `⌘C` twice: a translation appears next to your cursor, **without stealing focus or interrupting what you're typing**. When a glance is enough, it fades away on its own. When you need to look up words or edit the source and retranslate, one keystroke expands it into an editable bilingual workbench.

Most of the time it's invisible: no Dock icon, not in `⌘Tab`, just a small ink seal in the menu bar.

> **Language note:** Sumi's interface is currently in **Traditional Chinese** only. Translation works between any languages your translation engine supports, but the built-in offline dictionary is **English → Traditional Chinese**.

![Sumi Glance demo: double-press ⌘C and the translation fades in](docs/images/Sumi_Glance_demo.gif)

---

If you read English or Japanese every day, does this sound familiar?

- You're reading a log, a tech doc or a Jira ticket and hit a word you don't know. ⌘C, switch to the browser, paste into a translator, read, switch back. Dozens of times a day, and your focus is in pieces.
- There are plenty of good translation popups (Easydict, Pot…). But when you need to fix a client's broken English, or turn your own draft into natural English for an email, you want two things at once: a popup that doesn't steal focus while you glance, and a place to edit right there when you need to.

Sumi is built for exactly that: the Glance popup never takes focus, and ⌘↩ expands it, source and translation together, into a bilingual workbench that retranslates as soon as you pause typing.

---

## Features

### 1. Glance: understand at a glance, then it's gone

- **Double-press ⌘C:** the first ⌘C copies as usual; only a second press within 300 ms opens the popup, so it never fights with normal copying.
- **Doesn't interrupt you:** the popup is a macOS non-activating panel. Your cursor stays in your editor, so you can keep typing code or an email while reading the translation.
- **Fades out fast:** press Esc, click outside, or leave it for 6 seconds and it fades away.

### 2. Workbench: a bilingual desk for reading and editing

- In Glance, press ⌘↩ (or click expand) to open a two-column workbench.
  > Sumi only listens and never blocks keys, so the app you're in **also receives that ⌘↩**. If your cursor is in an email or chat box, it may send the message; click expand instead.
- **The source is editable and retranslates itself:** change the source text and Sumi retranslates after a 400 ms pause. Great for polishing an English email or PR description.
- **Click a word for the dictionary:** click any English word in the source to see a local dictionary card.
- **Blank canvas:** double-press ⌘C without copying anything new and you get an empty Workbench to use as a translation sandbox.

### Details for engineers and heavy users

- **Smart language pairing, no manual switching.**
  Set "my language ⇄ other language" (for example Traditional Chinese ⇄ English) and Sumi detects the source and picks the direction. Read English, get Chinese; write Chinese, get English.
- **Fully local, offline English–Chinese dictionary (ECDICT).**
  Word lookups use a SQLite dictionary bundled with the app, with lemmatization (wakes and woke both find wake). Offline, instant, nothing leaves your Mac. Only words the dictionary doesn't have fall back to Gemini, clearly marked as an AI guess.
- **Japanese ink aesthetic.**
  Ink-black text, paper-white background, one vermilion seal. Instead of a blue spinner, loading is a single vermilion brushstroke.

![Sumi Workbench demo: editable source, live retranslation, click-to-look-up dictionary](docs/images/Sumi_Workbench_demo.gif)

---

## Tech stack

- **Framework:** [Tauri](https://tauri.app/) (Rust backend + React frontend). Much lighter than Electron, which suits an always-running app.
- **Platform:** macOS only, no cross-platform layer.
- **Translation engines:** quick translation via MT (Google Cloud Translation / DeepL); deeper understanding and AI definitions via Gemini.
- **Dictionary:** [ECDICT](https://github.com/skywind3000/ECDICT) English–Chinese data, bundled offline as SQLite.

The full what and why is in [docs/PRD.md](docs/PRD.md) and settled technical decisions are in [docs/decisions.md](docs/decisions.md) (both in Chinese).

---

## Install

> Requires a **Mac with Apple silicon (M series)**. On an Intel Mac, use [Build from source](#build-from-source).

1. Download the latest `Sumi-<version>-arm64.dmg` and the matching `.sha256` file from [Releases](https://github.com/kimjcode/sumi-translate/releases).
2. **Check the download** (in the folder where you saved it):

   ```bash
   shasum -a 256 -c Sumi-*-arm64.dmg.sha256
   gh attestation verify Sumi-*-arm64.dmg --repo kimjcode/sumi-translate
   ```

   The first line should print `OK`: the file arrived intact. The second needs the [GitHub CLI](https://cli.github.com). It proves the file was built by this repository's GitHub Actions from its public source, not uploaded by hand. It should show `✓ Verification succeeded!`. This is the stronger check.
3. Open the dmg and drag `Sumi.app` into the Applications folder.
4. Open Sumi. The first time, macOS says **"Sumi.app" Not Opened**: Apple could not verify it is free of malware, because Sumi **isn't notarized by Apple**. Click **Done**.
5. Open **System Settings → Privacy & Security** (newer macOS versions may name this pane differently), scroll down to **"Sumi.app" was blocked to protect your Mac**, and click **Open Anyway** next to it.
6. A last dialog asks **Open "Sumi.app"?**: click **Open Anyway** again, and enter your password if asked. You only need to do this once.
7. Grant Input Monitoring access as described in [First-time setup](#first-time-setup).

> **Why isn't it notarized?** Notarization needs a paid Apple Developer membership. Instead, every release is built in the open by GitHub Actions, with a checksum and build provenance you can check yourself (step 2). **Please don't turn off Gatekeeper to open Sumi.**

> **After updating to a new version**, the previous Input Monitoring permission may stop working and you need to remove Sumi from the list and grant it again (see [First-time setup](#first-time-setup)). This is a known cost of an un-notarized app and will go away once releases are properly signed.

## Build from source

### Requirements

- **macOS**
- **Rust** (stable): `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh` (see [rustup.rs](https://rustup.rs/))
- **Node.js 18+ and npm**: `brew install node` with [Homebrew](https://brew.sh/), or [nvm](https://github.com/nvm-sh/nvm)
- **Xcode Command Line Tools**: `xcode-select --install`
- **Python 3 + OpenCC** (**only for building the dictionary**, not needed at runtime): the built-in Python 3 or `brew install python`, then `pip3 install opencc`

### Build and run

```bash
git clone https://github.com/kimjcode/sumi-translate.git
cd sumi-translate
npm install
npm run build:dict     # ★ Required the first time: builds the Workbench dictionary
npm run tauri dev      # Run in development mode
```

> **You must run `npm run build:dict` the first time.** It downloads ECDICT, converts it to Traditional Chinese with OpenCC and writes `src-tauri/resources/ecdict.sqlite` (about a minute; the output is not in git). **Without it, dictionary lookups in the Workbench find nothing** (only the Gemini fallback works). To change the ECDICT version, edit the pin at the top of `scripts/build-dict.py`.

Build the `.app`:

```bash
npm run tauri build
```

---

## First-time setup

On first launch a settings window walks you through setup. After that Sumi stays hidden; open it again from the ink seal in the menu bar → 設定… (Settings…).

### 1. Grant Input Monitoring access

Sumi is triggered by double-pressing `⌘C`, which needs macOS **Input Monitoring** permission. It only lets Sumi listen to the keyboard: it can't read your data or control other apps. Sumi does **not** ask for Accessibility (renamed "System & App Protection Override" in macOS 27.3), which is a much broader permission.

Click 啟用權限 (Enable permission) in settings. Sumi opens **System Settings → Privacy & Security → Input Monitoring**; from macOS 27.3 there may be no system dialog, so click **+**, add Sumi and turn it on (your password is required). If the settings page says Sumi hasn't received any keys yet, quit Sumi from the menu bar and open it again.

> Sumi only listens and never blocks or changes your keys. It only detects the trigger key and **never records anything you type**.

> **Permission stopped working?** (a known issue with unsigned builds)
> Releases aren't signed with an Apple Developer ID, so after every update or rebuild the previous permission may stop working (the list shows it on, but it has no effect). Fix: in the Input Monitoring list, **remove Sumi (−) and add it again with +** (just toggling the switch doesn't help). The 重新檢查 (Check again) button in settings helps you confirm.

### 2. Add an API key

In 設定 → 翻譯引擎 (Settings → Translation engine), paste a **Google Cloud Translation** API key (or use DeepL). For AI definitions you can also add a **Gemini** key (used only when the dictionary doesn't have a word; the dictionary itself needs no key and works offline).

> **No key yet?** Steps, pricing and security settings are in [docs/setup-google-api.md](docs/setup-google-api.md) (in Chinese).
> Keys are stored only in the macOS Keychain, never written to any file.

### 3. Choose languages

The default is language pairing Traditional Chinese ⇄ English (direction detected automatically). You can change the other language, or switch to a fixed target language.

---

## For developers: running from source

> This only matters if you **build it yourself or run `npm run tauri dev`**. Skip it if you use the released app.

- **Input Monitoring permission** must go to the app that runs the command. In dev mode that's usually your terminal (Terminal, iTerm, VS Code), not Sumi itself.
- **The first translation after each launch may show a Keychain password prompt once or twice**: the `tauri dev` binary is unsigned and changes on every rebuild, so Keychain doesn't recognize it. The packaged app doesn't do this.

---

## Privacy

Sumi's users often copy logs and internal tickets, and sometimes a password by accident. Sending all of that to a third-party API on every translation is a real risk, so Sumi treats privacy as a hard line in the code. All of this is **implemented in the code today**:

- **API keys live only in the macOS Keychain**: never sent to the frontend, never logged, never written to a file.
- **Where your text goes**: with no Google/DeepL key, translation runs on your Mac (Apple's on-device model and Apple Translation, on recent macOS). **Once you add a key, the default "自動" (Auto) setting sends the clipboard text to that service first**, and falls back to on-device translation when it's offline or fails (the popup says why). To keep text on your Mac, pick 本機優先 (local first) or 僅限本機 (local only) under 設定 → 翻譯順序 (Settings → Translation order).
- **Likely secrets are never sent**: passwords, API keys, tokens, JWTs, PEM/PGP blocks and similar patterns are stopped. The popup shows 已略過可能的機密內容 (possible secret skipped); the text is not sent and not logged.
- **Logs never contain clipboard content**, only character counts and timings. The packaged app logs to `~/Library/Logs/Sumi/sumi.log` (cleared at launch once it passes 1 MB; times in UTC); dev builds log to the terminal.
- **Dictionary lookups are fully local**; only words the dictionary doesn't have go to Gemini (needs network, clearly marked).
- **Clipboard content is never stored permanently** (local history is optional and off by default).

> A transparent trade-off: so that logs and code translate properly, **multi-line text** other than PEM/PGP blocks is let through (a whole multi-line `.env` would be sent to MT, password line included). This is deliberate; the reasoning and how it could be tightened later are in [docs/decisions.md](docs/decisions.md) (D3, D11).

Roadmap: local models (Ollama and others) so sensitive text never leaves your Mac.

See [SECURITY.md](SECURITY.md) for the security model and how to report a vulnerability.

---

## Development and testing

```bash
cd src-tauri && cargo test --lib   # Unit tests for pure logic: filtering rules, double-press detection, provider parsing
```

OS-level monitoring (CGEventTap) and popup behavior are tested by hand, as the project's convention (global keyboard events are hard to unit-test reliably).

Project docs (in Chinese):

- Getting a Google API key: [docs/setup-google-api.md](docs/setup-google-api.md)
- Product requirements [docs/PRD.md](docs/PRD.md) · UI spec [docs/ui-spec.md](docs/ui-spec.md)
- Design decisions [docs/decisions.md](docs/decisions.md) · Known issues [docs/issues.md](docs/issues.md) · Ideas [docs/backlog.md](docs/backlog.md)
- Spike reports: [docs/spike-01.md](docs/spike-01.md) (trigger, permissions, clipboard) · [docs/spike-system-dictionary.md](docs/spike-system-dictionary.md) (why ECDICT instead of the system dictionary)

---

## License

[MIT](LICENSE).

Dictionary data comes from [ECDICT](https://github.com/skywind3000/ECDICT). Sumi downloads ECDICT at build time (`npm run build:dict`) and converts it to a local SQLite file; **the dictionary data is not distributed with the source code** (the output is in `.gitignore`). The app on Releases includes the converted dictionary along with ECDICT's license notice (`Sumi.app/Contents/Resources/resources/ECDICT-LICENSE.txt`). ECDICT is MIT licensed (Copyright 2025 Linwei).
