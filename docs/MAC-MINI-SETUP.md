# Install Hermes on a Mac mini

Use an Apple Silicon Mac mini, an external SSD for your archive, and a second physical drive for backups. The backup engine comes with Hermes. The wizard opens the official installers for Ollama and Tailscale when needed.

## Install

1. Double-click the Hermes DMG. Drag **HERMES-LLM** onto **Applications** in the window.
2. Eject the disk image. Open **HERMES-LLM** from **Applications**.
3. If macOS blocks this preview, verify that it came from the person who sent it. In **System Settings → Privacy & Security**, use **Open Anyway** if macOS offers it. Apple notarization is pending for this preview. [Apple’s guidance on opening verified apps](https://support.apple.com/en-us/102445)

## Follow Archive setup

**Archive setup** opens on first launch. It is also available in the sidebar.

1. **Archive SSD.** Connect and unlock the drive. Choose **Create on SSD** and select a folder on that drive, or **Open existing archive** and select the existing `HERMES` folder. For confidential work, use an **APFS (Encrypted)** volume. The wizard can open Disk Utility if you need to prepare a drive. [Apple’s storage encryption guide](https://support.apple.com/guide/disk-utility/encrypt-protect-a-storage-device-dskutl35612/mac)
2. **Encrypted backups.** Choose a folder on the second drive. Hermes runs the first encrypted backup and shows when it finished. Click **Save recovery key…** and keep that file separately from the Mac and backup drive. Hermes needs both the repository and the key to recover. Backups run every six hours when the Mac is logged in and the drives are available.
3. **Local model.** Install and open Ollama if prompted, then press **Check Ollama**. Choose an installed model or download **Qwen 3 4B**, a starting point for a 16 GB Mac mini. [Ollama for macOS](https://ollama.com/download/mac)
4. **Private access.** Install and open Tailscale, sign in, and click **Check connection** in Hermes. If prompted, enable MagicDNS and HTTPS Certificates in the Tailscale DNS settings. Return to Hermes, check the connection, then click **Enable private access**. Open the displayed address in Safari on your iPhone or iPad, signed into the same Tailscale account. Leave the Mac awake and logged in and both drives mounted. [Tailscale HTTPS setup](https://tailscale.com/docs/how-to/set-up-https-certificates), [Tailscale for iPhone and iPad](https://tailscale.com/docs/install/ios)

You can reopen the wizard later to finish any skipped steps. In **Archive**, import your documents and chat histories. In **Chat**, turn on **Use SSD archive** to ask questions and follow citations. Docker and a Hermes password are used only for the optional **Open WebUI setup**.

## Recover on a replacement Mac

Install the DMG on the new Mac. Connect the backup drive and a replacement encrypted archive drive. In **Archive setup → Restore from backup**, choose the backup repository, the recovery key file, and a folder on the replacement drive. Hermes verifies the newest complete snapshot, creates a new recovery folder, and selects it as the working archive. Choose **Use existing backup** in the next step to keep backing up to the same repository with its existing history.

The [backup reference](BACKUPS.md) also describes selecting older snapshots and recovering files with standalone Restic.
