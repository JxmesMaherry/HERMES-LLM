# Anamnesis v0.2.1 for Apple Silicon

HERMES-LLM is now **Anamnesis**. This preview brings the portable SSD archive and a guided Mac mini setup into the desktop app.

## Install

Download `Anamnesis_0.2.1_aarch64.dmg` and its matching `SHA256SUMS.txt`. Open the disk image, drag **Anamnesis** to **Applications**, eject the image, then open the installed app. [Follow the setup guide](https://github.com/JxmesMaherry/HERMES-LLM/blob/v0.2.1/docs/MAC-MINI-SETUP.md).

The app targets Apple Silicon and macOS 13 or later. Ollama and Tailscale have their own system requirements. This build is ad-hoc signed and has no Apple notarization. macOS may require manual approval.

## What's included

- Import documents and exported ChatGPT or Claude conversations. Save memories with their revision history and supporting sources.
- Ask questions locally with Ollama. Follow citations to source passages and PDF pages. Apple Vision reads scanned pages. Semantic search uses a separately downloaded embedding model.
- Set up encrypted backups with bundled Restic. Use a second physical drive and save the recovery key separately. Restore the latest complete snapshot on a replacement Mac.
- Enable private iPhone and iPad access with Tailscale. Sign in to Tailscale on each device and keep the Mac logged in and awake.
- Share only reviewed excerpts through the optional [MCP server](https://github.com/JxmesMaherry/HERMES-LLM/blob/v0.2.1/docs/MCP.md). Memory suggestions wait for your review. Connector deployment is separate from the desktop setup.

This build includes the updated JSON parser for imported data. The earlier v0.2.0 tag did not pass the release checks. Use the installer attached to v0.2.1.

## Upgrading

Quit HERMES-LLM first. Keep your existing `HERMES` folder, backup repository and recovery key. The app recognizes existing vault credentials and Open WebUI data. Check **Archive setup** for **Resume automatic backups**, then enable private access again if prompted. The background services need the path to the installed app.

The working archive relies on drive encryption. Use an encrypted SSD for sensitive material. Archive snapshots cover the SSD archive only. Back up other Mac data, including the optional Open WebUI library, separately.
