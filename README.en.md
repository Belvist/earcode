# EarCode

**A coding agent that lets you test a patch before applying it.**

Open a project, connect a local or hosted model, and ask for a change. **Lab** can run the same command against the original code and the proposed patch without changing the original files.

[Download EarCode](https://github.com/Belvist/earcode/releases/latest) · [What's new in 0.3.3](https://github.com/Belvist/earcode/releases/tag/v0.3.3) · [Русский](README.md)

![EarCode 0.3.3: editor, agent chat, and a proposed patch awaiting validation](https://github.com/Belvist/earcode/releases/download/v0.3.3/EarCode-0.3.3-Editor.png)

## Download

| Platform | Package |
| --- | --- |
| macOS 13.5+ · Apple Silicon | [DMG](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-macOS-arm64-local.dmg) |
| Linux · x86-64 | [tar.gz](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-linux-x86_64.tar.gz) |
| Linux · ARM64 | [tar.gz](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-linux-arm64.tar.gz) |

On Mac, move `EarCode.app` from the disk image to Applications. The build is ad hoc signed, not notarized by Apple. On Linux, extract the full archive, run `./earai --web /path/to/project`, and open the local URL printed in your terminal. [Checksums](https://github.com/Belvist/earcode/releases/download/v0.3.3/SHA256SUMS).

Already using EarCode? Check for updates in Settings. On macOS, the 0.3.3 updater may keep the existing `EARAI.app` filename.

## Try a first task

1. Open a project folder or use the built-in Playground.
2. In **Settings → Models**, connect Ollama, LM Studio, or an OpenAI-compatible provider such as OpenRouter. EarCode does not include a model. Hosted providers receive the context included in requests.
3. In **Agent** mode, ask for a specific fix. Inspect the proposed change, run the before-and-after check in **Lab**, then decide whether to apply it. Lab requires Docker.

In 0.3.3, select **Settings → Appearance → Workspace layout → Editor** for the new layout and Ear mascot. The embedded web browser is separate from Computer Use: native macOS window control is disabled in this release.

[Lab guide](LAB.md) · [Workspace and parallel tasks](docs/WORKSPACE.md) · [Context and limits](docs/CONTEXT.md) · [Earlier documentation and setup details](https://github.com/Belvist/earcode/blob/v0.3.3/README.en.md)
