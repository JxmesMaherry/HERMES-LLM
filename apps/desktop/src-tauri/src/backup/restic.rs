use crate::error::{message, Result};
use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use uuid::Uuid;

const COMPLETE: &str = "hermes-complete";
const ARCHIVE_TAG: &str = "hermes-archive-";

pub(super) struct Restic<'a> {
    executable: &'a Path,
    pub repository: &'a Path,
    key: &'a Path,
}

#[derive(Deserialize)]
pub(super) struct Snapshot {
    pub id: String,
    pub time: String,
    tags: Option<Vec<String>>,
    original: Option<String>,
}

impl Snapshot {
    pub fn archive_id(&self) -> Option<Uuid> {
        let tags = self.tags.as_ref()?;
        if !tags.iter().any(|tag| tag == COMPLETE) {
            return None;
        }
        tags.iter()
            .find_map(|tag| Uuid::parse_str(tag.strip_prefix(ARCHIVE_TAG)?).ok())
            .filter(|id| !id.is_nil())
    }
}

impl<'a> Restic<'a> {
    pub fn new(executable: &'a Path, repository: &'a Path, key: &'a Path) -> Self {
        Self {
            executable,
            repository,
            key,
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(self.executable);
        let mut repo = std::ffi::OsString::from("local:");
        repo.push(self.repository);
        command
            .args(["--no-cache", "--repo"])
            .arg(repo)
            .arg("--password-file")
            .arg(self.key)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        for (name, _) in env::vars_os() {
            if name.to_string_lossy().starts_with("RESTIC_") {
                command.env_remove(name);
            }
        }
        command
    }

    pub fn initialize(&self) -> Result<()> {
        let output = self.command().arg("init").stdout(Stdio::null()).status()?;
        if !output.success() {
            return Err(message("Restic could not initialize the backup repository. Check the backup drive and free space."));
        }
        Ok(())
    }

    pub fn repository_id(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct Config {
            id: String,
        }
        let result = self.command().args(["cat", "config"]).output()?;
        if !result.status.success() {
            return Err(message(
                "Could not unlock the backup repository. Check the drive and recovery key file.",
            ));
        }
        let id = serde_json::from_slice::<Config>(&result.stdout)?.id;
        if !valid_snapshot_id(&id) || id.len() != 64 {
            return Err(message("The backup repository ID is invalid."));
        }
        Ok(id)
    }

    pub fn backup(&self, source: &Path, archive_id: Uuid) -> Result<String> {
        let result = self
            .command()
            .current_dir(source)
            .args([
                "backup",
                "--json",
                "--quiet",
                "--one-file-system",
                "--exclude",
                ".*.tmp",
            ])
            .args([
                "--tag",
                "hermes-pending",
                "--tag",
                &format!("{ARCHIVE_TAG}{archive_id}"),
                "--",
                ".",
            ])
            .output()?;
        if !result.status.success() {
            return Err(message("The backup did not complete. Check both drives, permissions and free space. The last complete snapshot is still available."));
        }
        let id = result
            .stdout
            .split(|byte| *byte == b'\n')
            .rev()
            .filter_map(|line| serde_json::from_slice::<serde_json::Value>(line).ok())
            .find_map(|event| {
                if event["message_type"] != "summary" {
                    return None;
                }
                event["snapshot_id"].as_str().map(str::to_owned)
            })
            .filter(|id| valid_snapshot_id(id))
            .ok_or_else(|| message("Restic did not report a completed snapshot."))?;
        // Restic can save an incomplete snapshot on a nonzero exit. Only
        // publish this exact snapshot after the backup command succeeds.
        let status = self
            .command()
            .args(["tag", "--add", COMPLETE, "--remove", "hermes-pending", &id])
            .stdout(Stdio::null())
            .status()?;
        if !status.success() {
            return Err(message(
                "Could not mark the snapshot complete. Run the backup again.",
            ));
        }
        // Updating Restic tags replaces the snapshot object and changes its ID.
        // Identify the new object by the original ID in its metadata.
        let published = self
            .completed_snapshots(None, false)?
            .into_iter()
            .find(|snapshot| {
                snapshot.archive_id() == Some(archive_id)
                    && snapshot.original.as_deref() == Some(&id)
            })
            .ok_or_else(|| message("Could not confirm the new snapshot in the repository."))?;
        Ok(published.id)
    }

    pub fn completed_snapshots(
        &self,
        selected: Option<&str>,
        latest: bool,
    ) -> Result<Vec<Snapshot>> {
        let mut command = self.command();
        command.args(["snapshots", "--json"]);
        if let Some(id) = selected {
            if !valid_snapshot_id(id) {
                return Err(message("Use a snapshot ID from --backup-list."));
            }
            command.arg(id);
        } else {
            command.args(["--tag", COMPLETE]);
            if latest {
                command.args(["--latest", "1", "--group-by", ""]);
            }
        }
        let output = command.output()?;
        if !output.status.success() {
            return Err(message(
                "Could not list complete snapshots. Check the recovery key and backup drive.",
            ));
        }
        let entries: Vec<Snapshot> = serde_json::from_slice(&output.stdout)?;
        Ok(entries
            .into_iter()
            .filter(|entry| valid_snapshot_id(&entry.id) && entry.archive_id().is_some())
            .collect())
    }

    pub fn restore(&self, snapshot: &Snapshot, target: &Path) -> Result<()> {
        let success = self
            .command()
            .args([
                "restore",
                &snapshot.id,
                "--verify",
                "--exclude-xattr",
                "*",
                "--target",
            ])
            .arg(target)
            .stdout(Stdio::null())
            .status()?
            .success();
        if !success {
            return Err(message("Restic could not verify the restore. Check the backup drive, available space and destination permissions."));
        }
        Ok(())
    }
}

fn valid_snapshot_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn executable() -> Result<PathBuf> {
    if let Ok(executable) = env::current_exe() {
        if let Some(parent) = executable
            .parent()
            .filter(|path| path.ends_with("Contents/MacOS"))
        {
            let bundled = parent.join("restic");
            if bundled.is_file() {
                return Ok(bundled);
            }
        }
    }
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .chain([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ])
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("restic"))
        .find(|binary| fs::metadata(binary).is_ok_and(|metadata| metadata.is_file()))
        .ok_or_else(|| message("Install Restic first, then run backup setup again."))
}
