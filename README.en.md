<h1 align="center">
  <img src="https://raw.githubusercontent.com/Belvist/earcode/v0.3.3/ui/icon-192.png" width="52" height="52" align="center" alt=""> EarCode
</h1>

<p align="center">
  <strong>A local-first coding agent for macOS and Linux.</strong><br>
  Pick a local or cloud model. Compare test results before and after the patch.
</p>

<p align="center">
  <a href="https://github.com/Belvist/earcode/releases/latest"><img alt="Latest stable release" src="https://img.shields.io/github/v/release/Belvist/earcode?label=stable&amp;color=11775a"></a>
  <a href="https://github.com/Belvist/earcode/actions/workflows/verify.yml"><img alt="Checks on main" src="https://github.com/Belvist/earcode/actions/workflows/verify.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/Belvist/earcode/releases" title="File downloads across all releases, including checksums and pre-releases. Not a count of installations."><img alt="File downloads across all releases, including checksums and pre-releases. Not a count of installations." src="https://img.shields.io/github/downloads/Belvist/earcode/total?label=release%20file%20downloads&amp;color=2369b3"></a>
</p>

[Русский](README.md) · [First task](#first-task) · [Lab](#earcode-lab) · [All releases](https://github.com/Belvist/earcode/releases)

## Download

[Editor layout, agent coordination and app controls](docs/WORKSPACE.md)

**[EarCode 0.3.3](https://github.com/Belvist/earcode/releases/tag/v0.3.3)**

| System | Download | Start here |
|---|---|---|
| macOS 13.5+ · Apple Silicon | **[DMG](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-macOS-arm64-local.dmg)** | [Install on Mac](#installation-on-apple-silicon) |
| Linux · x86-64 | **[tar.gz · x86-64](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-linux-x86_64.tar.gz)** | [Web server](#linux-arm64-and-x86-64) |
| Linux · ARM64 | **[tar.gz · ARM64](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-linux-arm64.tar.gz)** | [Web server](#linux-arm64-and-x86-64) |

[SHA256SUMS](https://github.com/Belvist/earcode/releases/download/v0.3.3/SHA256SUMS) · [Source ZIP](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-source.zip) · [macOS updater ZIP](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-macOS-arm64-local.zip)

**Already installed?** Open **Settings → Updates**. Version 0.3.3 keeps the old EARAI filenames, `earai` command and profile directory for compatibility.

**On Mac**, the app is ad hoc signed and not notarized by Apple. Gatekeeper may block it. If so, [build from source](#build-and-verify).

<details>
<summary>How to verify your download</summary>

Download `SHA256SUMS` for the same release. In your download folder, run the command for your file:

```sh
# macOS
shasum -a 256 EARAI-0.3.3-macOS-arm64-local.dmg
# Linux x86-64
sha256sum EARAI-0.3.3-linux-x86_64.tar.gz
# Linux ARM64
sha256sum EARAI-0.3.3-linux-arm64.tar.gz
```

Compare the output with the line for that filename in `SHA256SUMS`. If the hashes differ, do not open the file. A checksum from the same release detects corruption but does not authenticate the publisher.

</details>

## Example: fixing a seat assignment bug

In this earlier 12A demo, the agent edits `seats.py` to return `None` when a flight is full. [Watch MP4](https://github.com/Belvist/earcode/releases/download/v0.3.0-rc.12/EARAI-12A.mp4) · [How we recorded it](https://github.com/Belvist/earcode/blob/v0.3.3/promo/flight/README.md)

![Seat selection code and five passing tests in an earlier EarCode build named EARAI](https://raw.githubusercontent.com/Belvist/earcode/v0.3.3/promo/flight/assets/fixed.png)

EarCode runs a Rust engine with a native macOS window and an embedded Chromium view. Phones, tablets and other computers connect to a running host through a paired browser over HTTPS. Model weights are installed separately.

[Context and long conversations](docs/CONTEXT.md) · ## [Agent controls in the desktop app](docs/RC19.md)

Choose **Agent** for short or long tasks. Type an update while it works and press **Enter** to change the current task. The square button stops work. **Continue** prepares an editable draft after an interruption. The agent can ask up to three helpers to work in parallel. Each proposed edit goes through the main agent.

Switch between up to three active chats above the conversation. Run tasks in parallel or [queue one after another](https://github.com/Belvist/earcode/blob/v0.3.3/docs/RC23.md). **Settings → Updates** lets you include beta releases or use stable releases only.

## Installation on Apple Silicon

Use macOS 13.5 or later. Close older versions before sharing the same profile. The DMG contains a locally signed app for evaluation. Copy `EarCode.app` to Applications. This build bundles Node.js, Chromium Headless Shell and Playwright. On macOS, Lab uses a local offline sandbox. Press **⌘4** to see available runtimes.

## First task

1. Launch EarCode. Click **English** in the welcome screen, or use **⌘, → Интерфейс → Язык · Language → English → Сохранить**. A new profile opens Playground with a discount bug and two tests. Save any open drafts before switching languages. Use **⌘O** to select a small project you trust.
2. Open **Settings → Models**. Pick a running local service, click **Check**, select a model ID and save. The Qwen4 shortcut requires a separate local driver. LM Studio and Ollama must already be serving their OpenAI-compatible endpoints.
3. Open a file. Select the relevant code and add it to a new chat. Start with **Plan** and ask “Where does this value come from? Propose a regression test before changing it.” Switch to **Agent** to approve a specific patch. Use **Chat** for questions with only your supplied context.
4. Inspect the diff, current file and full command before approving. Use a disposable checkout. Approved agent commands run on a disposable offline snapshot. The manual terminal still runs as your account. For untrusted projects disable agent commands in **Security**. Automatic undo only covers file-tool edits whose contents still match.
5. To test a site, press **⌘3**, enter a URL, then enable agent access in the browser toolbar for one request. In manual mode, each action needs approval. Avoid entering secrets.

## Updates and recovery

The built-in updater keeps the existing application path, including the old filename `EARAI.app`. To install under the new name, quit the old copy and install `EarCode.app` from the DMG. Do not run both copies with the same profile. Select a loopback model and **Agent → Computer** on macOS to pick a single Calculator, TextEdit or Preview window. Accessibility permission and explicit approval of each inspection and action are required. [Scope and limitations](docs/WORKSPACE.md).

- **Settings → Updates** checks GitHub for newer packages for this platform with a SHA256SUMS file. Save drafts first. An update preserves the profile. macOS keeps an adjacent `.old-….app` copy. Linux keeps an `earai.previous-…` executable and requires manual restart. Quit EarCode before switching back. A checksum from the same release does not authenticate the publisher.
- **Restore settings** swaps the last two saved engine configurations. This excludes keys, project permissions and browser-local font size. The editor can undo one manual save per file for up to 12 files in the current project session. The Changes panel handles agent edits separately. Both require matching file contents.
- **Memory** shortens older history, large attachments and tool observations. Large excerpts show their beginning and end, so check omitted lines before applying edits. Context savings are estimates. A provider may count tokens differently.
- If recovery blocks writes, preserve the profile and project together. Resolve external edits, then reopen the project. Avoid deleting the transaction journal.

## Autonomous mode

On the host, select a trusted project. An explicitly confirmed cloud provider also supports autonomy. Cloud turns can make multiple paid requests and do not run the local independent verifier. Use **Agent → Autonomous mode** below the prompt or the lightning icon in the chat header. Confirm the folder once. The agent can now write files without further approval. Use a disposable checkout. If you need tests before every write, enable the passing-test requirement in Lab first. Autonomous changes require fresh test results by default. **Allow untested edits for this task only** cannot override a failed test or mandatory Lab checks. With mandatory Lab checks enabled, the engine sends failed comparisons back for revision and checks the snapshot before applying a passing patch. Recognized existing test paths and hidden files stay protected. Commands, if enabled, only run in offline copies.

Browser access remains opt-in per request. Opening a local site yourself and granting browser access auto-approves only reads, scrolling, find and hover on the original tab and local origin; clicks, fills and selections always require approval. These can have real side effects. Other sites and actions still require review. Escape stops the task. Click the lightning icon again to end the grant. Changing the project, model or mode, or reloading the app clears the grant. Undo only restores eligible file changes.

## EarCode Lab

With protected writes enabled, only `Verified` authorizes a patch. Independent checking currently supports simple Python unittest examples with integer inputs and expected integer results. Node, Rust and other Python reports can still be inspected, but a passing project log alone cannot authorize protected writes. [Coverage and limitations](https://github.com/Belvist/earcode/blob/v0.3.3/docs/SECURITY_MATRIX.md).

Press **⌘4 → Try the discount example** for two real Python test runs on temporary code. This works without a model. In a patch card, use **Test before applying → Compare**. The same test runs in separate temporary copies on the original and proposed contents. Reject a failed patch or send its report back for revision. Inspect the output first, especially with cloud providers.

You can require a passing test report for agent writes in the current project. This is opt-in, persists immediately and uses the selected runtime’s standard command. A clean exit with zero reported tests does not satisfy this rule. Tests are still project-controlled and need review. On macOS the built-in Node runtime, a local Python 3 or a stable rustup toolchain with Command Line Tools run offline. External package installation is unavailable. Use only trusted projects. On Linux, start Docker and use the image download button in Lab when an image is missing. Choose **Prepare dependencies** for projects with Cargo.lock and Cargo.toml, npm lockfile v3 and package.json, or fully pinned requirements.txt with all transitive wheels. Check the manifests before confirming. A separate networked container receives only those files and contacts public package registries. The cache remains in local Docker images. Test containers have no external network or host mounts. See [LAB.md](LAB.md).

Choose **Agents** or **Memory** above the file tree. The version number in the footer opens a feature guide.

Select the version number at the bottom and open **Diagnostics** to check the embedded browser and local images. Protected comparisons require a recognized standard suite with at least one test. Skipped tests or fewer tests than a recognized baseline prevent approval. Review the tests themselves and run independent CI.

## Control the context

- Use the lock in chat to start a temporary session. The engine keeps temporary chat and undo history in memory, excludes prior conversations and discards the session on explicit exit or engine shutdown. Reloading a web tab does not end it. Edits and data sent to third parties remain subject to normal behavior.
- Click the context meter for the last request and the total across successful calls for the current turn, including reviewers. Estimated counts are marked with ≈.

- **Memory** lets you search past tasks and control compression and cross-chat retrieval. Local Plan and Agent can recall up to three short notes by keyword from other chats in the same project. Deleting a chat removes it from this search. Old messages and tool output can be shortened before inference. Usage in the footer is for the latest model call.
- **Generation** lets you add up to three read-only reviewers for design, security and testing. Each calls the same local model with limited context. Only the lead proposes writes. Leave reviewers off for the cheapest run.
- Plans are model-reported progress. A command receipt reflects the observed exit code. Test counts are parsed from recognizable reports and may be absent or misleading. Existing test files recognized by path are protected against agent file writes by default. Inline tests and arbitrary shell commands need independent review.

## Other clients and providers

In **Integrations**, enable the local service, then copy its Base URL, Model ID and dedicated bearer key into a native client. It supports `GET /v1/models` and text-only `POST /v1/chat/completions` with optional streaming. It does not grant access to files, the browser or shell. The service is loopback-only, rejects browser origins and shares the generation slot. Revoke access when done. Changing the project or model or restarting invalidates the session.

OpenAI, Gemini and OpenRouter profiles use their compatible Chat Completions endpoints. Enter a key only for the selected service. Checking a connection sends the key. By default a key stays in memory for the current session, scoped to the exact endpoint. Enable **Remember key on this device** to use macOS Keychain or Linux Secret Service (requires `/usr/bin/secret-tool`). Choose **Unlock key** once per session or enter a temporary key. **Forget** followed by **Save** removes the stored key. A confirmed cloud turn may send conversation history, attachments, source files and tool results across several billable calls. Use a new chat with a small selection to limit disclosure. Cloud generation is disabled for paired devices. Live provider credentials have not been tested in this build.

Preferences, chats, command outputs and undo data are stored unencrypted under `~/Library/Application Support/EARAI` on macOS and `~/.local/share/earai` on Linux by default. Protect that directory. Paired clients require an active host, a trusted local network and HTTPS. Check the certificate fingerprint, compare both pairing numbers and grant only the access required. Keep access off outside your own network.

## Linux ARM64 and x86-64

Extract the archive on a compatible GNU/Linux system with glibc. Keep `node_modules` next to the binary. Run `./earai --web /path/to/project` and open the private URL locally. For embedded browsing, install Node.js and Chrome or Chromium with sandbox support. Lab requires access to a local Docker engine. The Firefox test covers the web client and the no-Docker error path.

[Earlier release notes and limits (RU)](RELEASE.md)

## Build and verify

Use a current Rust toolchain supporting edition 2024, Node.js and npm. Native packaging needs macOS with Xcode Command Line Tools. For test scripts install Python 3.11+ with Playwright and its WebKit and Chromium engines.

```sh
npm ci
npm run build
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
python3 tests/commits.py
python3 tests/beta.py
python3 tests/lab.py
python3 tests/preview.py
python3 tests/browser.py
./scripts/package.sh
./scripts/verify.sh
./scripts/release.sh
```

For a web session run `target/release/earai --web /path/to/project`. Keep the printed URL private. The locally packaged application uses ad hoc signing. Source is provided for review. No public project license has been selected yet.
