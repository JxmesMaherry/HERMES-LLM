# Automatic encrypted SSD archive backups

The packaged app includes Restic. Use **Archive setup** to configure backups, save the recovery key and restore the latest snapshot without Terminal. [Mac mini setup guide](MAC-MINI-SETUP.md)

Anamnesis uses [Restic](https://restic.net/) to write encrypted, versioned backups to a separate drive. Each complete snapshot covers the whole SSD archive, including original documents, imported ChatGPT and Claude snapshots, saved memories with their revisions and sources, approved MCP copies, and suggestions still waiting for review. Search rebuilds from the recovered files. This backup covers the SSD archive. The desktop chat database, Open WebUI, app credentials, downloaded models and Tailscale configuration have separate lifecycles.

## Set it up on the Mac mini

1. Connect a **second physical drive** for backups. Use a folder on that drive for the repository. A second folder or partition on the same SSD cannot protect against that SSD failing. Leave the encrypted archive drive and backup drive mounted for scheduled runs.
2. If you are using a source build without the bundled backup engine, install a current Restic release. On a Mac with Homebrew, run `brew install restic`. [Restic installation options](https://restic.readthedocs.io/en/stable/020_installation.html), [Homebrew formula](https://formulae.brew.sh/formula/restic)
3. Open the SSD archive in Anamnesis. In Terminal, run the commands below with the backup drive’s actual name. Use a repository folder that doesn’t yet exist for the first setup.

   ```sh
   anamnesis="/Applications/Anamnesis.app/Contents/MacOS/anamnesis"
   repo="/Volumes/Anamnesis Backup/Anamnesis-Archive-Repository"
   "$anamnesis" --backup-enable "$repo"
   "$anamnesis" --backup-status
   ```

4. Save a private copy of the **recovery key file** printed by Anamnesis. Keep it somewhere you can access independently of this Mac and the backup drive, such as an encrypted password manager or a separate encrypted drive. **You need this key and the repository to recover.** The key is generated during setup. It is separate from the Anamnesis app password, and scheduled runs do not use Keychain.

Anamnesis runs the first snapshot during setup. Its per-user background job checks at login and hourly, takes a backup every six hours when both drives are available, and retries on its next check after a failure. The Mac needs to be logged in. The Anamnesis window can be closed. If the system is asleep, logged out, or the drives are unavailable, check the last completed snapshot after reconnecting. The status command reports the last successful snapshot and any later failure.

```sh
"$anamnesis" --backup-now       # Take a snapshot before unplugging the drives
"$anamnesis" --backup-status    # Check the last completed snapshot
"$anamnesis" --backup-disable   # Pause scheduled backups and keep the snapshots and key
```

Restic reuses stored data between snapshots. Anamnesis keeps historical snapshots and does not automatically delete them. Monitor space on the backup drive. The archive read lock prevents Anamnesis writes while a snapshot is in progress. Incoming MCP suggestions are saved as individual atomic files. Suggestions that arrive during a backup may appear in the next snapshot.

## Recover on a replacement Mac

1. Install the Anamnesis DMG, which includes Restic. Connect the backup drive and your replacement archive drive. Use **APFS (Encrypted)** for the replacement drive because the restored files are an ordinary working archive. Recover the key file from its separate storage and restrict it to your Mac user. [Apple’s external-drive encryption guide](https://support.apple.com/guide/disk-utility/encrypt-protect-a-storage-device-dskutl35612/mac)
2. Choose an existing folder on the replacement drive as the destination. Enter the actual repository, recovery key, and destination paths below.

   ```sh
   anamnesis="/Applications/Anamnesis.app/Contents/MacOS/anamnesis"
   repo="/Volumes/Anamnesis Backup/Anamnesis-Archive-Repository"
   key="/path/to/your/archived-recovery.key"
   destination="/Volumes/Anamnesis Replacement"

   chmod 600 "$key"
   "$anamnesis" --backup-list "$repo" "$key"
   "$anamnesis" --backup-restore "$repo" "$key" "$destination"
   ```

   The restore defaults to the latest complete snapshot. To recover an earlier version, add the snapshot ID from `--backup-list` as the last argument. Anamnesis verifies the restored files and archive ID, then prints a new `Anamnesis-Recovered-…` folder. Existing archives are left intact.

3. In Anamnesis, choose **Archive → Open existing archive** and select the folder it printed. Run **Verify archive**, ask a question whose answer you know and open its citation. Review the pending suggestion inbox if you use MCP.
4. Resume the same backup history from the replacement Mac after opening the recovered archive. Pass the recovery key file when registering the existing repository.

   ```sh
   "$anamnesis" --backup-enable "$repo" "$key"
   ```

Restic can also recover the files independently of Anamnesis. Use `restic -r "local:$repo" --password-file "$key" snapshots --tag hermes-complete` to list snapshots and `restic -r "local:$repo" --password-file "$key" restore latest --tag hermes-complete --verify --target "$empty_folder"` to verify and restore into a new private folder. [Restic restore manual](https://restic.readthedocs.io/en/stable/050_restore.html)

## Repeat the development recovery test

Use two writable scratch volumes on macOS. Temporary APFS disk images are suitable. Set `HERMES_TEST_RESTIC` to the full path to Restic, `HERMES_TEST_BACKUP_VOLUME` to the mount point of the backup test volume, and `HERMES_TEST_RECOVERY_VOLUME` to the mount point of the restore test volume. Run from the repository:

```sh
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml \
  restores_verified_archive_to_a_fresh_mac_profile -- --ignored
```

The test uses a synthetic archive, snapshots two revisions, makes the source archive and its profile unavailable, restores into a fresh profile, and checks source resolution. It also tests wrong-key rejection, preservation of the last successful snapshot after a failed backup, and exclusion of an unconfirmed snapshot.
