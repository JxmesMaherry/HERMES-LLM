# Anamnesis

[![CI](https://github.com/JxmesMaherry/HERMES-LLM/actions/workflows/ci.yml/badge.svg)](https://github.com/JxmesMaherry/HERMES-LLM/actions/workflows/ci.yml)

**Your archive, on your Mac.** Anamnesis takes its name from the Greek word for recollection. Bring together documents, ChatGPT and Claude exports, and saved memories on an SSD you control. Ask a local model a question and follow the answer back to the source, down to the page of a scanned PDF.

> **Apple Silicon preview.** This build uses an ad-hoc signature and has no Apple notarization. macOS may ask you to approve it.

## Install

1. Get `Anamnesis_0.2.0_aarch64.dmg` and its matching `SHA256SUMS.txt` from [the v0.2.0 release](https://github.com/JxmesMaherry/HERMES-LLM/releases/tag/v0.2.0).
2. Open the DMG, drag **Anamnesis** into **Applications**, then launch it.
3. Follow **Archive setup** to connect the archive SSD, configure encrypted backups, choose a local model and enable private access. [Mac mini setup guide](docs/MAC-MINI-SETUP.md)

The app bundles the Restic backup engine and targets macOS 13+. Ollama runs the local model. Tailscale is installed separately for private access. The optional **Open WebUI setup** uses Docker Desktop and the desktop Library. [Open WebUI installation](docs/INSTALLATION.md)

If Gatekeeper blocks a verified download, use **System Settings → Privacy & Security → Open Anyway** when macOS offers it. Do not disable Gatekeeper or strip quarantine attributes. See the [simple installation guide](docs/QUICKSTART.md) for checksums and first-run help.

### Upgrading from HERMES-LLM

Quit the old app before you open Anamnesis. Existing archives, vault passwords and Open WebUI data stay in place. Keep the original `HERMES` folder name. In **Archive setup**, check the selected drive, resume automatic backups if prompted and re-enable private access if you use it. [Upgrade instructions](docs/MAC-MINI-SETUP.md#upgrading-from-hermes-llm)

## Which Mac and model?

These are conservative workload recommendations for quantised models with a short starting context and one active request. All levels use the same app and features. RAM, context length and concurrent requests determine what fits; model download size alone is insufficient.

| Workload | Suggested Mac | Unified memory | Starting model |
| --- | --- | --- | --- |
| Everyday study and document Q&A | Apple Silicon MacBook Air, Mac mini or iMac; a 16 GB M5 Air is the tested development configuration | 16 GB | `qwen3:4b-instruct` (~2.5 GB download) |
| More detailed explanations and coding | 24–32 GB Air for occasional use; Mac mini or MacBook Pro for sustained use | 24–32 GB | `qwen3:8b` (~5.2 GB); consider `qwen3:14b` (~9.3 GB) on 32 GB |
| Larger coding and reasoning models | MacBook Pro with Pro/Max chip, Mac mini Pro, or Mac Studio | 48–64 GB | `qwen3:30b` (~19 GB) or `qwen3:32b` (~20 GB) |
| Large-model workstation | Mac Studio Max/Ultra, or a suitably configured 96–128 GB Max MacBook Pro | 96–128+ GB | `llama3.3:70b` (~43 GB), subject to its licence |

**8 GB Macs:** experimental with small 0.6B–1.7B models; the full Docker/RAG stack has little memory headroom. We recommend 16 GB or more. Intel Macs do not have a packaged build in this release.

Start at **4,096 context tokens and concurrency 1**, then measure. The table is a planning estimate, not a benchmark or fit guarantee for every Mac. Reserve memory for macOS, Docker, embeddings and context cache. The [hardware guide](docs/HARDWARE.md) explains these choices and links the official [Qwen model sizes](https://ollama.com/library/qwen3/tags) and [Apple specifications](https://www.apple.com/mac/compare/).

## Optional Open WebUI Library

Choose a dedicated local folder. Anamnesis uses SHA-256 checksums to upload only new or changed documents and waits for indexing to finish. Deletions are previewed and require explicit confirmation; source documents are never deleted. Hidden files, sensitive paths and symlinks are excluded.

The Library uses manual sync. For built-in OCR on scanned PDFs, import them into **Archive**. The default file limit is 20 MB, adjustable up to 50 MB. Having eight textbooks indexed does not place all eight books into the model’s context; retrieval selects relevant passages for each question.

## Your portable archive

The **Archive** page keeps original documents,
ChatGPT and Claude export snapshots, and saved memories on a drive you can move
to another Mac. In **Chat**, **Use SSD archive** searches these sources
and links answers to the retrieved passages. See
[setup, archive search and migration](docs/PORTABLE-ARCHIVE.md).

For drive failure recovery, set up [automatic encrypted backups on a second drive](docs/BACKUPS.md).

## Approved archive sharing

Anamnesis can publish reviewed passage copies to a separate
MCP collection. Connected assistants can search those copies and send memory
suggestions to an inbox for review. See [MCP setup and permissions](docs/MCP.md).

## Private access from iPhone and iPad

Anamnesis can run archive chat in the background on your Mac.
Open it in Safari over Tailscale to ask questions and follow citations to their
source passages. See [Mac mini and Tailscale setup](docs/REMOTE-ACCESS.md).

## Stress-test your setup

For developers with Node.js 22.12+, run these from the repository after the backend is ready and indexing has completed:

```sh
# Preview the test plan without requests or password prompts.
node scripts/stress-test.mjs --knowledge --requests 3 --dry-run

# Exercise textbook retrieval through authenticated Open WebUI.
node scripts/stress-test.mjs --knowledge --requests 3 --concurrency 1

# Compare with the model runtime alone; this does not use your documents.
node scripts/stress-test.mjs --target ollama --requests 6 --concurrency 1
```

The tool reports first-token latency, total latency, p50/p95, errors and emitted retrieval sources. It is bounded, makes no configuration changes and does not save prompts or answers. See [stress testing](docs/STRESS-TESTING.md) for concurrency, soak tests, eight-book accuracy checks, Anamnesis password authentication and monitoring commands.

## Privacy and operation

The interface is React/TypeScript in Tauri 2. Rust manages local files, encrypted local credentials and services. Open WebUI v0.13.5 runs in Docker and connects to native Ollama for GPU-accelerated inference.

Models and documents stay local during chat/indexing. Starting the backend may download its official image; model and optional embedding downloads require explicit actions. Cloud model connections, web search and telemetry are disabled in the supported configuration. Desktop and Open WebUI browser chat histories are separate.

Closing Anamnesis leaves services running. Use **Settings → Stop** to stop the backend while preserving data. See [security and backups](docs/SECURITY.md) and [troubleshooting](docs/TROUBLESHOOTING.md).

## Build from source

Install Node.js 22.12+ (24 recommended), Rust stable and Apple Command Line Tools, alongside Docker Desktop and Ollama.

```sh
git clone https://github.com/JxmesMaherry/HERMES-LLM.git
cd HERMES-LLM
npm ci
npm run desktop
```

Complete setup in the app. Optional CLI setup uses `./scripts/bootstrap.sh`, `./scripts/start.sh`, `./scripts/doctor.sh` and `./scripts/stop.sh`; choose your Anamnesis password in the app before starting services from the CLI.

```sh
npm test        # Frontend and stress-tool contract tests
npm run build   # Frontend production build
npm run dmg     # Apple Silicon app and DMG
```

Read [development](docs/DEVELOPMENT.md), [architecture](docs/ARCHITECTURE.md), [actual verification results](docs/VERIFICATION.md), [release instructions](docs/RELEASE.md) and [the handover](docs/HANDOVER.md). GitHub CI and a build-only macOS installer workflow have passed. The release workflow supports manual artifact builds and `v*` tag releases; the first public release is still pending.

## Contributing and licences

Read the [contribution guide](CONTRIBUTING.md) for setup, checks and pull requests. Report bugs and feature requests through [GitHub Issues](https://github.com/JxmesMaherry/HERMES-LLM/issues); follow the [security policy](docs/SECURITY.md) for vulnerabilities. Keep private documents, credentials and local data out of Git. [MIT](LICENSE) covers Anamnesis code. [Open WebUI](https://github.com/open-webui/open-webui), [Ollama](https://github.com/ollama/ollama), Docker and downloaded models retain their own terms. Open WebUI’s original branding is preserved. See [third-party notices](docs/THIRD-PARTY.md).

## Passwords and recovery

The SSD archive works without an app password. Protect the drive with APFS encryption and keep a separate copy of the backup recovery key. For optional Open WebUI sign-ins, choose a password of at least 12 characters or use your existing vault password. The app unlocks that vault once per session without querying Keychain.

Connect your local Open WebUI account in Settings. If its old password is also forgotten, use **Forgot your local account password?**: select your local administrator, choose a new password and explicitly confirm recovery. A database backup is made first; books, chats, the user ID and knowledge permissions are preserved. You can choose the same password for Anamnesis and that local account. See [password recovery](docs/PASSWORDS.md).
