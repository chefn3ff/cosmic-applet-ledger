<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="resources/ledger-icon/svg/ledger-lockup-mark-dark.svg">
  <img src="resources/ledger-icon/svg/ledger-lockup-mark-dark.svg" alt="Ledger" width="320">
</picture>

<br>
<br>

**Your AI usage limits, credits and tokens for fourteen providers, one click away in the COSMIC panel.**

[![CI](https://github.com/chefn3ff/cosmic-applet-ledger/actions/workflows/ci.yml/badge.svg)](https://github.com/chefn3ff/cosmic-applet-ledger/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/chefn3ff/cosmic-applet-ledger)](https://github.com/chefn3ff/cosmic-applet-ledger/releases/latest)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue)](LICENSE)

<img src="resources/screenshots/hero.png" alt="Ledger pages for Claude (limits and token charts), ElevenLabs (credits by key) and Codex with the Fish Audio credits ring" width="820">

<sub>Screenshots use Ledger's built-in demo data.</sub>

</div>

---

Ledger sits in the COSMIC panel and shows how close you are to every AI limit you pay for: session and weekly windows, spend, credits and token use. It talks to each provider's own API with accounts you add in Ledger. No telemetry, no cloud sync, no third-party servers.

Ledger is built on [YapCap](https://github.com/TopiCsarno/yapcap) by Topi Csarno, whose provider engine, multi-account support and sign-in flows it keeps.

## What Ledger adds to YapCap

| Area | What changed |
| --- | --- |
| <img src="resources/readme/redesign.svg" alt="" width="16" height="16"> **Redesign** | A flat, minimalist popup, settings and account screens, inspired by Omarchy |
| <img src="resources/readme/providers.svg" alt="" width="16" height="16"> **New providers** | OpenRouter, ElevenLabs and Fish Audio, on top of YapCap's eleven |
| <img src="resources/readme/charts.svg" alt="" width="16" height="16"> **Token charts** | **TOKENS BY DAY** (last seven days) and **TOKENS BY MODEL** for Claude, OpenRouter and Gemini API keys |
| <img src="resources/readme/key.svg" alt="" width="16" height="16"> **Credits by key** | ElevenLabs credits split by API key for the current billing period |
| <img src="resources/readme/ring.svg" alt="" width="16" height="16"> **Credit rings** | An ElevenLabs or Fish Audio credit gauge in every other provider's header; click it to swap between the two |
| <img src="resources/readme/shield.svg" alt="" width="16" height="16"> **Hardening** | Credential files written atomically in owner-only folders, sign-in secrets only from OS randomness, sign-in callbacks held on both loopback addresses, deleted accounts that stay deleted, current TLS libraries, and clearer API-key errors |
| <img src="resources/readme/sync.svg" alt="" width="16" height="16"> **Sync** | Every setting change reaches every running Ledger process |

Full history: [CHANGELOG.md](CHANGELOG.md).

## Providers

| Provider | Sign in with | Shows |
| --- | --- | --- |
| <img src="resources/readme/providers/antigravity.png" alt="" width="16" height="16"> Antigravity | Google (browser) | 5-hour and weekly model-group quota |
| <img src="resources/readme/providers/claude.png" alt="" width="16" height="16"> Claude | Claude (browser) | Session and weekly limits, tokens by day and model |
| <img src="resources/readme/providers/codex.svg" alt="" width="16" height="16"> Codex | OpenAI (browser) or OpenCode import | 5-hour and weekly limits |
| <img src="resources/readme/providers/copilot.svg" alt="" width="16" height="16"> Copilot | GitHub device login or OpenCode import | Chat and completions, or premium requests |
| <img src="resources/readme/providers/cursor.svg" alt="" width="16" height="16"> Cursor | The Cursor IDE's local sign-in | Total and API usage |
| <img src="resources/readme/providers/elevenlabs.svg" alt="" width="16" height="16"> ElevenLabs | API key | Monthly credits, reset time, credits by key |
| <img src="resources/readme/providers/fish.svg" alt="" width="16" height="16"> Fish Audio | API key | API credit left of what you have topped up |
| <img src="resources/readme/providers/gemini.png" alt="" width="16" height="16"> Gemini | Google (browser), enable manually | Pro, Flash and Lite quota; API-key tokens by day and model from a local log |
| <img src="resources/readme/providers/grok.svg" alt="" width="16" height="16"> Grok | xAI (browser) or Grok CLI import | Weekly credit usage |
| <img src="resources/readme/providers/kimi.svg" alt="" width="16" height="16"> Kimi | API key | Weekly and rate-limit windows |
| <img src="resources/readme/providers/minimax.png" alt="" width="16" height="16"> Minimax | API key | 5-hour and weekly windows |
| <img src="resources/readme/providers/opencode-go.svg" alt="" width="16" height="16"> OpenCode Go | API key | 5-hour and weekly windows |
| <img src="resources/readme/providers/openrouter.svg" alt="" width="16" height="16"> OpenRouter | API key | Daily and weekly spend, balance, tokens by day and model |
| <img src="resources/readme/providers/zai.svg" alt="" width="16" height="16"> Z.AI Coding Plan | API key | 5-hour and weekly windows |

<details>
<summary><b>See every provider page</b></summary>
<br>
<p align="center">
<img src="resources/screenshots/provider-antigravity.png" alt="Antigravity" width="260" align="top">
<img src="resources/screenshots/provider-claude.png" alt="Claude" width="260" align="top">
<img src="resources/screenshots/provider-codex.png" alt="Codex" width="260" align="top">
<img src="resources/screenshots/provider-copilot.png" alt="Copilot" width="260" align="top">
<img src="resources/screenshots/provider-cursor.png" alt="Cursor" width="260" align="top">
<img src="resources/screenshots/provider-elevenlabs.png" alt="ElevenLabs" width="260" align="top">
<img src="resources/screenshots/provider-fish.png" alt="Fish Audio" width="260" align="top">
<img src="resources/screenshots/provider-gemini.png" alt="Gemini" width="260" align="top">
<img src="resources/screenshots/provider-grok.png" alt="Grok" width="260" align="top">
<img src="resources/screenshots/provider-kimi.png" alt="Kimi" width="260" align="top">
<img src="resources/screenshots/provider-minimax.png" alt="Minimax" width="260" align="top">
<img src="resources/screenshots/provider-open-code-go.png" alt="OpenCode Go" width="260" align="top">
<img src="resources/screenshots/provider-open-router.png" alt="OpenRouter" width="260" align="top">
<img src="resources/screenshots/provider-zai.png" alt="Z.AI Coding Plan" width="260" align="top">
</p>
</details>

**Provider notes**

- **Fish Audio** reads your pay-as-you-go **API credit**, the balance that audio API calls spend. Plus-plan credits only work on the Fish Audio website, so Ledger doesn't show them.

- **OpenRouter** shows spend across all your keys and today's tokens with a management key. A regular key only reports its own spend, and its token history stops at yesterday.

- **Kimi, Minimax, OpenCode Go and Z.AI** forms can be prefilled from OpenCode's `~/.local/share/opencode/auth.json`. Ledger reads that file only when you add an account and never writes to it.

## Credit rings

Turn on **ElevenLabs Credits Ring** or **Fish Credits Ring** under **Settings → PREFERENCES → OPTIONAL**, and that service's credit gauge appears in the header of every other provider. Hover it for the exact balance. With both rings on, the header shows one at a time: click the ring to switch services, and Ledger remembers your choice.

<p align="center">
<img src="resources/screenshots/ring-elevenlabs.png" alt="Header with the ElevenLabs credits ring" width="300" align="top">
<img src="resources/screenshots/ring-fish.png" alt="Header with the Fish Audio credits ring" width="300" align="top">
</p>

## Install

### From a release

Download a package from the [latest release](https://github.com/chefn3ff/cosmic-applet-ledger/releases/latest):

```bash
# Debian, Ubuntu, Pop!_OS
sudo apt install ./cosmic-applet-ledger_*_amd64.deb

# Fedora, openSUSE
sudo rpm -i ./cosmic-applet-ledger-*.x86_64.rpm
```

Each release also has a `.tar.gz` with the prebuilt binary, and a `checksums.txt`.

### From source

You need Rust 1.88 or newer, `just`, and the COSMIC build dependencies:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh

sudo apt install -y build-essential pkg-config just libssl-dev \
  libxkbcommon-dev libwayland-dev libfontconfig1-dev libfreetype6-dev libexpat1-dev
```

Then build and install. `just install` installs under `~/.local` and adds Ledger to your panel:

```bash
git clone https://github.com/chefn3ff/cosmic-applet-ledger
cd cosmic-applet-ledger
just install
```

To update, pull and run `just install` again, then `pkill -x cosmic-applet-ledger` so the panel restarts it. Remove Ledger with `just uninstall`.

## Getting started

1. If you installed a package, add Ledger to the panel: **COSMIC Settings → Desktop → Panel → Configure panel applets → Ledger**.

2. Click the panel icon. Providers Ledger detected on your machine already have a page.

   <img src="resources/screenshots/screenshot-panel.png" alt="Ledger's icon in the COSMIC panel" width="420">

3. Open **Settings** (the gear). Under **PROVIDERS**, switch on anything that wasn't detected, and click a provider's name to add an account.

   <img src="resources/screenshots/settings.png" alt="Settings: providers, preferences and about" width="240" align="top">
   <img src="resources/screenshots/accounts.png" alt="Claude account settings" width="240" align="top">

   Signing in to Grok: xAI's page may also show a code to enter in a terminal. Ledger receives the sign-in from the browser, so you can ignore the code.

4. Use **⇄** to jump to another provider, and the refresh button to update right away.

   <img src="resources/screenshots/switch-provider.png" alt="Switch Provider list" width="240">

### Settings

- **Refresh Interval**: how often Ledger checks provider APIs, every 1, 5 (default), 15 or 30 minutes.

- **Panel Status Bars**: usage bars in the panel, or just the Ledger icon.

- **OPTIONAL**: **Color Provider Icons** shows logos in their brand colors instead of the default black and white. The ElevenLabs and Fish credit rings follow; each appears once its provider is on. **Usage Export** writes an hourly usage log for charts in other apps; see [Usage history and Obsidian](#usage-history-and-obsidian).

## Where your data lives

- **Settings, enabled providers and the account list:**
  `~/.config/cosmic/io.github.chefn3ff.cosmic-applet-ledger/`

- **Ledger's copy of each account's credentials:**
  `~/.local/state/cosmic-applet-ledger/<provider>-accounts/`

- **Daily logs:**
  `~/.local/state/cosmic-applet-ledger/logs/`

Credentials are files only you can read (`0600`, in `0700` folders), written atomically so a crash can't leave a half-written token. Ledger doesn't use a system keyring. Removing an account deletes only Ledger's copy; the provider account and other tools' sign-ins are untouched.

Ledger also reads, and never changes:

- `~/.claude/projects/`: Claude Code session logs, for Claude's token charts.

- `~/.grok/auth.json`: when you import from the Grok CLI, and again when that account needs a fresh token.

- `~/.local/share/opencode/auth.json`: to prefill account forms, for OpenCode imports, and when an imported Codex account needs a fresh token.

- The Cursor IDE's local sign-in, when you scan for Cursor accounts.

- `~/.local/state/cosmic-applet-ledger/gemini-api-usage.jsonl`: Gemini API-key usage. Google has no usage endpoint for an AI Studio API key, so a tool that calls the Gemini API can append one line per call, and the Gemini card shows the last seven days as tokens by day and model. Each line is `{"ts":"2026-12-05T14:02:11Z","model":"gemini-2.5-flash","total":1234}`: an RFC 3339 time, the model id, and the response's `usageMetadata.totalTokenCount`. The log counts every call made on this machine, whichever key made it, so the same charts appear on every Gemini account. When an account has no Code Assist quota (a 403 or 404, or no Code Assist project, as on an account that never used the Gemini CLI), its card shows these charts alone; other errors still show as errors. Ledger reads the last 256 MiB and marks the charts partial beyond that, so rotate the log if it grows past it. Ledger doesn't follow a symlink at this path. In a Flatpak build the file lives at `~/.var/app/io.github.chefn3ff.cosmic-applet-ledger/data/cosmic-applet-ledger/gemini-api-usage.jsonl`.

Accounts imported from the Grok CLI or OpenCode are never refreshed by Ledger. Refreshing a copied sign-in would rotate it and sign the original tool out, so Ledger keeps no refresh token for them and uses the tool's current token instead. If that token has expired too, the card asks you to open the tool once (or sign in to that provider in Ledger).

Logs never contain credentials or tokens. If you find one that does, please [open an issue](https://github.com/chefn3ff/cosmic-applet-ledger/issues).

## Usage history and Obsidian

Ledger keeps only each account's latest reading. To chart usage over time, turn on **Usage Export** under OPTIONAL and tell Ledger where to write. The path is set in the config folder rather than the popup:

```sh
echo '"~/Obsidian/MyVault/_data/ai-usage.jsonl"' > \
  ~/.config/cosmic/io.github.chefn3ff.cosmic-applet-ledger/v600/usage_export_path
```

The value keeps its double quotes. Use the full path to a file, not a folder, starting with `/` or `~/`; the folder must already exist. Every running Ledger picks up the change. Turning Usage Export on with no path set writes a short commented template into that file saying what goes there; Ledger never rewrites it once it holds a path or your own text. The setting's row shows the file name while the export works, and `Not writing: check usage_export_path` when it doesn't.

While it is on, the panel that refreshes appends at most one line per account per clock hour, after a successful refresh:

```json
{"ts":"2026-12-24T14:05:12Z","provider":"claude","account":"3f9a1c0b2d4e","windows":[{"label":"Session","used_percent":42.0,"reset_at":"2026-12-24T17:00:00Z"}],"cost":null,"tokens_today":183402,"credits":null}
```

- `account` is an opaque id (a hash), so two accounts on one provider stay apart. A line never holds an email, a name, a token, an API key or an API key's name.

- `windows` are the limit windows the card shows, `cost` is spend with its limit and units, `tokens_today` is today's token count, and `credits` is the period's credits summed across keys. Each is `null` or empty when the provider doesn't report it.

- Ledger creates the file if it is missing, never follows a symlink and never rewrites a line. A failed write shows on the settings row and never holds up a refresh.

- Use one file per computer. Two machines appending to one synced file cause sync conflicts and lost lines.

[docs/obsidian.md](docs/obsidian.md) has a Dataview block that charts the log on an Obsidian dashboard:

<img src="docs/obsidian-usage.png" alt="An Obsidian note charting a week of demo usage: limit used per hour and tokens per day" width="640">

## How it works

Each COSMIC panel runs its own Ledger process. One of them holds a lock and is the only one that calls provider APIs and refreshes tokens; the others show the shared state. A sign-in from any panel reaches the refreshing one through the config.

<img src="docs/diagrams/architecture.png" alt="Architecture: one Ledger process per panel, one refresh owner" width="760">

Browser sign-ins use PKCE with a one-time `state`, both taken from OS randomness. Codex, Gemini and Antigravity redirect to `localhost`, so Ledger holds the callback port on both `127.0.0.1` and `::1` and no other program can answer in its place; Grok redirects to `127.0.0.1` directly.

<img src="docs/diagrams/signin.png" alt="Sign-in sequence over a loopback callback" width="760">

The Gemini card falls back to the API-key log only when the account has no Code Assist quota; every other error still shows.

<img src="docs/diagrams/gemini-usage.png" alt="What the Gemini card shows" width="760">

## Development

```bash
just run-demo      # standalone window with demo accounts for every provider
just screenshots   # regenerate the README screenshots from demo data
cargo test         # unit tests
```

Demo mode (`LEDGER_DEMO=1`) uses made-up accounts and numbers, and never calls a provider API or checks for updates. CI runs `cargo fmt --check`, `cargo clippy -- -D warnings` and `cargo test` on every push; please run them before opening a pull request. Pushing a `v*` tag builds the `.deb`, `.rpm` and tarball and publishes a GitHub release.

## License

Mozilla Public License 2.0, see [LICENSE](LICENSE).

*Original codebase and provider engine: [YapCap](https://github.com/TopiCsarno/yapcap) © Topi Csarno.*
