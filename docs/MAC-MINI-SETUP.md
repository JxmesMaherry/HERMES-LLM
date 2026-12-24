# Install Anamnesis on a Mac mini

Use an Apple Silicon Mac mini, an external SSD for your archive, and a second physical drive for backups. The backup engine comes with Anamnesis. The wizard opens the official installers for Ollama and Tailscale when needed.

## Install

1. Double-click the Anamnesis DMG. Drag **Anamnesis** onto **Applications** in the window.
2. Eject the disk image. Open **Anamnesis** from **Applications**.
3. If macOS blocks this preview, verify that it came from the person who sent it. In **System Settings → Privacy & Security**, use **Open Anyway** if macOS offers it. This preview uses an ad-hoc signature and has no Apple notarization. [Apple’s guidance on opening verified apps](https://support.apple.com/en-us/102445)

## Follow Archive setup

**Archive setup** opens on first launch. It is also available in the sidebar.

1. **Archive SSD.** Connect and unlock the drive. Choose **Create on SSD** and select a folder on that drive, or **Open existing archive** and select the existing archive folder. For confidential work, use an **APFS (Encrypted)** volume. The wizard can open Disk Utility. It never formats or encrypts the drive for you. Erasing a drive in Disk Utility destroys its existing files. [Apple’s storage encryption guide](https://support.apple.com/guide/disk-utility/encrypt-protect-a-storage-device-dskutl35612/mac)
2. **Encrypted backups.** Choose a folder on the second drive. Anamnesis runs the first encrypted backup and shows when it finished. Click **Save recovery key…** and keep that file separately from the Mac and backup drive. Anamnesis needs both the repository and the key to recover. Backups run every six hours when the Mac is logged in and the drives are available.
3. **Local model.** Install and open Ollama if prompted, then press **Check Ollama**. Choose an installed model or download **Qwen 3 4B**, a starting point for a 16 GB Mac mini. [Ollama for macOS](https://ollama.com/download/mac)
4. **Private access.** Install and open Tailscale, sign in, and click **Check connection** in Anamnesis. If prompted, enable MagicDNS and HTTPS Certificates in the Tailscale DNS settings. Return to Anamnesis, check the connection, then click **Enable private access**. Open the displayed address in Safari on your iPhone or iPad, signed into the same Tailscale account. Leave the Mac awake and logged in and both drives mounted. [Tailscale HTTPS setup](https://tailscale.com/docs/how-to/set-up-https-certificates), [Tailscale for iPhone and iPad](https://tailscale.com/docs/install/ios)

You can reopen the wizard later to finish any skipped steps. In **Archive**, import your documents and chat histories. In **Chat**, turn on **Use SSD archive** to ask questions and follow citations. Docker and an Anamnesis password are used only for the optional **Open WebUI setup**.

## Upgrading from HERMES-LLM

1. Quit HERMES-LLM and install Anamnesis in Applications. Keep the old archive, backup repository, recovery key and password. Only run one version at a time.
2. Open **Archive setup** from the sidebar. If you need to reconnect the SSD, choose **Open existing archive** and select the original `HERMES` folder. New archives use `Anamnesis`. Both use the same format.
3. If the Mac already has your backup settings, select **Resume automatic backups** when offered. Check the latest snapshot time. On another Mac choose **Use existing backup** and select the original repository and recovery key.
4. If you use private access, confirm the Tailscale account and choose **Enable private access** when offered. Test the link on your phone. Keep the new app in Applications so macOS can find its background services.

## Recover on a replacement Mac

Install the DMG on the new Mac. Connect the backup drive and a replacement encrypted archive drive. In **Archive setup → Restore from backup**, choose the backup repository, the recovery key file, and a folder on the replacement drive. Anamnesis verifies the newest complete snapshot, creates a new recovery folder, and selects it as the working archive. Choose **Use existing backup** in the next step to keep backing up to the same repository with its existing history.

The [backup reference](BACKUPS.md) also describes selecting older snapshots and recovering files with standalone Restic.
