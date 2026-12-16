# EarCode

EarCode was previously called EARAI. Existing download filenames, the `EARAI.app` bundle, the `earai` command, and profile settings keep their original names for compatibility.

[Русское руководство](README.md) · [Release notes and limitations (RU)](RELEASE.md)

EarCode is a coding workspace with a Rust engine, a macOS window, an embedded Chromium view, and paired web clients. This build is for local evaluation. It does not include model weights.

## Download

**[Download v0.3.0-rc.23](https://github.com/Belvist/earcode/releases/tag/v0.3.0-rc.23)**
| Platform | Start here |
|---|---|
| macOS 13.5+, Apple Silicon | [DMG](https://github.com/Belvist/earcode/releases/download/v0.3.0-rc.23/EARAI-0.3.0-rc.23-macOS-arm64-local.dmg) · [ZIP](https://github.com/Belvist/earcode/releases/download/v0.3.0-rc.23/EARAI-macOS-arm64-local.zip) |
| GNU/Linux ARM64 | [Server archive](https://github.com/Belvist/earcode/releases/download/v0.3.0-rc.23/EARAI-0.3.0-rc.23-linux-arm64.tar.gz) · Extract and run `./earai --web /path/to/project` |
| GNU/Linux x86-64 | [Server archive](https://github.com/Belvist/earcode/releases/download/v0.3.0-rc.23/EARAI-0.3.0-rc.23-linux-x86_64.tar.gz) · Extract and run `./earai --web /path/to/project` |
| Phones, tablets and other computers | Pair a web browser with a running host over HTTPS on a trusted network. No standalone mobile client. |

**[What changed in RC.23](docs/RC23.md)** · Queue work behind an active chat, inspect three browser sizes and require test evidence before autonomous changes reach your files.

**Which file?** macOS: DMG for a fresh install, ZIP when updating through the in-app updater. Linux: pick your CPU architecture. Every build with SHA-256 checksums: [all releases](https://github.com/Belvist/earcode/releases). The in-app update pill appears only when a newer release exists in your channel.

## [Agent controls in the desktop app](docs/RC19.md)

Choose **Agent** for short or long tasks. Type an update while it works and press **Enter** to change the current task. The square button stops work. **Continue** prepares an editable draft after an interruption. The agent can ask up to three helpers to work in parallel. Each proposed edit goes through the main agent.

Switch between up to three active chats above the conversation. **Settings → Updates** lets you include beta releases or use stable releases only.

## Installation on Apple Silicon

Use macOS 13.5 or later. Close older versions before sharing the same profile. The DMG contains a locally signed app for evaluation. Copy `EARAI.app` to Applications. This build bundles Node.js, Chromium Headless Shell and Playwright. Docker with local images is required for Lab and agent commands. The editor and chat can run without Docker.

## First task

1. Launch `EARAI.app`. Click **English** in the welcome screen, or use **⌘, → Интерфейс → Язык · Language → English → Сохранить**. A new profile opens Playground with a discount bug and two tests. Save any open drafts before switching languages. Use **⌘O** to select a small project you trust.
2. Open **Settings → Models**. Pick a running local service, click **Check**, select a model ID and save. The Qwen4 shortcut requires a separate local driver. LM Studio and Ollama must already be serving their OpenAI-compatible endpoints.
3. Open a file. Select the relevant code and add it to a new chat. Start with **Plan** and ask “Where does this value come from? Propose a regression test before changing it.” Switch to **Agent** to approve a specific patch. Use **Chat** for questions with only your supplied context.
4. Inspect the diff, current file and full command before approving. Use a disposable checkout. Approved agent commands run on a disposable offline Docker snapshot. The manual terminal still runs as your account. For untrusted projects disable agent commands in **Security**. Automatic undo only covers file-tool edits whose contents still match.
5. To test a site, press **⌘3**, enter a URL, then enable agent access in the browser toolbar for one request. In manual mode, each action needs approval. Avoid entering secrets.

## Updates and recovery

- **Settings → Updates** checks GitHub for newer packages for this platform with a SHA256SUMS file. Save drafts first. An update preserves the profile. macOS keeps an adjacent `.old-….app` copy. Linux keeps an `earai.previous-…` executable and requires manual restart. Quit EarCode before switching back. A checksum from the same release does not authenticate the publisher.
- **Restore settings** swaps the last two saved engine configurations. This excludes keys, project permissions and browser-local font size. The editor can undo one manual save per file for up to 12 files in the current project session. The Changes panel handles agent edits separately. Both require matching file contents.
- **Memory** shortens older history, large attachments and tool observations. Large excerpts show their beginning and end, so check omitted lines before applying edits. Context savings are estimates. A provider may count tokens differently.
- If recovery blocks writes, preserve the profile and project together. Resolve external edits, then reopen the project. Avoid deleting the transaction journal.

## Autonomous mode

On the host, select a trusted project. An explicitly confirmed cloud provider also supports autonomy. Cloud turns can make multiple paid requests and do not run the local independent verifier. Use **Agent → Autonomous mode** below the prompt or the lightning icon in the chat header. Confirm the folder once. The agent can now write files without further approval. Use a disposable checkout. If you need tests before every write, enable the passing-test requirement in Lab first. Otherwise the agent can save without running tests. With that requirement enabled, the engine sends failed comparisons back for revision and checks the snapshot before applying a passing patch. Recognized existing test paths and hidden files stay protected. Commands, if enabled, only run in offline Docker copies.

Browser access remains opt-in per request. Opening a local site yourself and granting browser access auto-approves only reads, scrolling, find and hover on the original tab and local origin; clicks, fills and selections always require approval. These can have real side effects. Other sites and actions still require review. Escape stops the task. Click the lightning icon again to end the grant. Changing the project, model or mode, or reloading the app clears the grant. Undo only restores eligible file changes.

## EarCode Lab

With protected writes enabled, only `Verified` authorizes a patch. Independent checking currently supports simple Python unittest examples with integer inputs and expected integer results. Node, Rust and other Python reports can still be inspected, but a passing project log alone cannot authorize protected writes. [Coverage and limitations](docs/SECURITY_MATRIX.md).

Press **⌘4 → Try the discount example** for two real Python test runs on temporary code. This works without a model. In a patch card, use **Test before applying → Compare**. The same test runs in separate containers on the original and proposed contents. Reject a failed patch or send its report back for revision. Inspect the output first, especially with cloud providers.

You can require a passing test report for agent writes in the current project. This is opt-in, persists immediately and uses the selected runtime’s standard command. A clean exit with zero reported tests does not satisfy this rule. Tests are still project-controlled and need review. Start Docker and use the image download button in Lab when an image is missing. Choose **Prepare dependencies** for projects with Cargo.lock and Cargo.toml, npm lockfile v3 and package.json, or fully pinned requirements.txt with all transitive wheels. Check the manifests before confirming. A separate networked container receives only those files and contacts public package registries. The cache remains in local Docker images. Test containers have no external network or host mounts. See [LAB.md](LAB.md).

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

OpenAI, Gemini and OpenRouter profiles use their compatible Chat Completions endpoints. Enter a key only for the selected service. Checking a connection sends the key. By default a key stays in memory for the current session, scoped to the exact endpoint. Enable **Remember key on this device** to use macOS Keychain or Linux Secret Service (requires `/usr/bin/secret-tool`). In the RC.15 source build, choose **Unlock key** once per session or enter a temporary key. **Forget** followed by **Save** removes the stored key. A confirmed cloud turn may send conversation history, attachments, source files and tool results across several billable calls. Use a new chat with a small selection to limit disclosure. Cloud generation is disabled for paired devices. Live provider credentials have not been tested in this build.

Preferences, chats, command outputs and undo data are stored unencrypted under `~/Library/Application Support/EARAI` by default. Protect that directory. Paired clients require an active host, a trusted local network and HTTPS. Check the certificate fingerprint, compare both pairing numbers and grant only the access required. Keep access off outside your own network.

## Linux ARM64 and x86-64 preview

Extract the archive on a compatible GNU/Linux system with glibc. Keep `node_modules` next to the binary. Run `./earai --web /path/to/project` and open the private URL locally. For embedded browsing, install Node.js and Chrome or Chromium with sandbox support. Lab requires access to a local Docker engine. The Firefox test covers the web client and the no-Docker error path.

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
