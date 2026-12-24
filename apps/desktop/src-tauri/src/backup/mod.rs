mod restic;
#[cfg(test)]
mod tests;

use self::restic::Restic;
use crate::{
    archive::Location,
    archive_chat::selected_archive,
    config::atomic_write,
    error::{message, Error, Result},
    launch_agent::{app_data, LaunchAgent},
    sync,
};
use rand::{rngs::OsRng, RngCore};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    env, fs,
    io::{ErrorKind, Read},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;
use walkdir::WalkDir;
use zeroize::Zeroizing;

const LABEL: &str = "com.jxmesmaherry.hermesllm.backup";
const SETTINGS: &str = "archive-backup.json";
const PENDING_SETUP: &str = "archive-backup-pending.json";
const REPORT: &str = "archive-backup-status.json";
const CHECK_INTERVAL: u32 = 60 * 60;
const BACKUP_INTERVAL: u64 = 6 * 60 * 60;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    repository: PathBuf,
    repository_id: String,
    archive_id: Uuid,
    key_id: Uuid,
    executable: PathBuf,
}

#[derive(Deserialize, Serialize)]
struct Report {
    repository_id: String,
    archive_id: Uuid,
    last_attempt: u64,
    last_success: Option<u64>,
    last_snapshot: Option<String>,
    error: Option<String>,
}

impl Report {
    fn for_settings(root: &Path, settings: &Settings) -> Result<Self> {
        Ok(read_record::<Self>(&root.join(REPORT))?
            .filter(|old| {
                old.repository_id == settings.repository_id && old.archive_id == settings.archive_id
            })
            .unwrap_or_else(|| Self {
                repository_id: settings.repository_id.clone(),
                archive_id: settings.archive_id,
                last_attempt: 0,
                last_success: None,
                last_snapshot: None,
                error: None,
            }))
    }
}

pub fn run_cli() -> bool {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(
        mode @ ("--backup-enable" | "--backup-disable" | "--backup-now" | "--backup-run"
        | "--backup-status" | "--backup-list" | "--backup-restore"),
    ) = args.first().map(String::as_str)
    else {
        return false;
    };
    if let Err(error) = cli(mode, &args[1..]) {
        eprintln!("Anamnesis backup: {error}");
        std::process::exit(1);
    }
    true
}

fn cli(mode: &str, args: &[String]) -> Result<()> {
    let home = env::home_dir().ok_or_else(|| message("Could not find your Mac home folder."))?;
    let root = app_data(&home);
    match (mode, args) {
        ("--backup-enable", [repository]) => enable(&home, &root, Path::new(repository), None),
        ("--backup-enable", [repository, key]) => enable(&home, &root, Path::new(repository), Some(Path::new(key))),
        ("--backup-disable", []) => {
            let _lock = job_lock(&root)?;
            let agent = LaunchAgent::new(&home, LABEL)?;
            agent.stop()?;
            match fs::remove_file(agent.path) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            println!("Automatic backups are paused. Your snapshots and recovery key are preserved.");
            Ok(())
        }
        ("--backup-now" | "--backup-run", []) => {
            let _lock = job_lock(&root)?;
            let settings = load_settings(&root)?;
            if let Some(snapshot) = run(&root, &settings, mode == "--backup-run")? {
                println!("Backup completed. Snapshot {}", &snapshot[..8]);
            }
            Ok(())
        }
        ("--backup-status", []) => {
            let settings = load_settings(&root)?;
            let report = Report::for_settings(&root, &settings)?;
            let agent = LaunchAgent::new(&home, LABEL)?;
            println!("Automatic backups {}", if agent.path.is_file() { "configured" } else { "paused" });
            println!("Repository: {}", settings.repository.display());
            println!("Recovery key file: {}", key_path(&root, settings.key_id).display());
            if let (Some(last), Some(snapshot)) = (report.last_success, report.last_snapshot) {
                println!("Last complete snapshot: {snapshot} ({} minutes ago)", sync::now().saturating_sub(last) / 60);
            } else {
                println!("No completed backup recorded on this Mac.");
            }
            if let Some(error) = report.error {
                println!("Last attempt failed {} minutes ago: {error}", sync::now().saturating_sub(report.last_attempt) / 60);
            }
            Ok(())
        }
        ("--backup-list", [repository, key]) => {
            let executable = restic::executable()?;
            let repository = existing_folder(Path::new(repository))?;
            let key = fs::canonicalize(key)?;
            read_key(&key)?;
            let restic = Restic::new(&executable, &repository, &key);
            for entry in restic.completed_snapshots(None, false)? {
                println!("{}  {}", &entry.id[..8], entry.time);
            }
            Ok(())
        }
        ("--backup-restore", [repository, key, target, selection @ ..]) if selection.len() <= 1 => {
            let executable = restic::executable()?;
            let repository = existing_folder(Path::new(repository))?;
            let key = fs::canonicalize(key)?;
            read_key(&key)?;
            let restic = Restic::new(&executable, &repository, &key);
            let (restored, verified) = restore(&restic, &root, Path::new(target), selection.first().map(String::as_str))?;
            println!("Restored and verified {verified} archive items.");
            println!("In Anamnesis, choose Archive → Open existing archive and select:");
            println!("{}", restored.display());
            Ok(())
        }
        _ => Err(message("Use --backup-enable REPOSITORY [KEY-FILE], --backup-now, --backup-status, --backup-disable, --backup-list REPOSITORY KEY-FILE, or --backup-restore REPOSITORY KEY-FILE TARGET-FOLDER [SNAPSHOT-ID].")),
    }
}

pub(crate) fn enable(
    home: &Path,
    root: &Path,
    path: &Path,
    recovery_key: Option<&Path>,
) -> Result<()> {
    let agent = LaunchAgent::new(home, LABEL)?;
    let executable = restic::executable()?;
    let archive = selected_archive(root)?;
    let _lock = job_lock(root)?;
    let previous = read_record::<Settings>(&root.join(SETTINGS))?;
    let repository = archive
        .with_backup_source(|source| repository_path(path, source, recovery_key.is_none()))?;
    let pending = read_record::<Settings>(&root.join(PENDING_SETUP))?;
    let previous = previous
        .into_iter()
        .chain(pending)
        .find(|settings| settings.repository == repository);
    if previous
        .as_ref()
        .is_some_and(|settings| settings.archive_id != archive.id())
    {
        return Err(message(
            "Choose a separate backup repository for this archive.",
        ));
    }
    let key_id = match (recovery_key, previous.as_ref()) {
        (None, Some(existing)) => existing.key_id,
        (None, None) if repository.join("config").exists() => {
            return Err(message(
                "This repository already exists. Supply its recovery key file to resume backups.",
            ));
        }
        (provided, _) => {
            let id = Uuid::new_v4();
            let bytes = if let Some(provided) = provided {
                read_selected_key(provided)?
            } else {
                let mut random = Zeroizing::new([0u8; 32]);
                OsRng
                    .try_fill_bytes(random.as_mut())
                    .map_err(|_| message("Could not generate a recovery key."))?;
                let mut bytes = Zeroizing::new(Vec::with_capacity(65));
                use std::io::Write;
                for value in random.as_ref() {
                    write!(&mut *bytes, "{value:02x}")?;
                }
                bytes.push(b'\n');
                bytes
            };
            let key = key_path(root, id);
            atomic_write(&key, &bytes)?;
            println!("Save a private copy of this recovery key file away from this Mac and the backup drive:");
            println!("{}", key.display());
            id
        }
    };

    let key = key_path(root, key_id);
    read_key(&key)?;
    let restic = Restic::new(&executable, &repository, &key);
    if !repository.join("config").exists() {
        if previous.is_some()
            || recovery_key.is_some()
            || fs::read_dir(&repository)?.next().is_some()
        {
            return Err(message("The expected repository is missing. Connect the correct backup drive or choose a new repository path."));
        }
        restic.initialize()?;
    }
    let repository_id = restic.repository_id()?;
    if previous.is_some_and(|old| old.repository_id != repository_id)
        || restic
            .completed_snapshots(None, true)?
            .first()
            .is_some_and(|snapshot| snapshot.archive_id() != Some(archive.id()))
    {
        return Err(message(
            "This backup repository is assigned to a different archive or drive.",
        ));
    }
    let settings = Settings {
        repository,
        repository_id,
        archive_id: archive.id(),
        key_id,
        executable,
    };
    let plist = launch_plist(&env::current_exe()?)?;
    fs::create_dir_all(agent.path.parent().expect("launch agent directory"))?;
    atomic_write(
        &root.join(PENDING_SETUP),
        &serde_json::to_vec_pretty(&settings)?,
    )?;
    println!("Running the first backup. Keep both drives connected.");
    let snapshot = run(root, &settings, false)?.expect("manual backup ran");
    agent.stop()?;
    atomic_write(&root.join(SETTINGS), &serde_json::to_vec_pretty(&settings)?)?;
    atomic_write(&agent.path, &plist)?;
    agent.start()?;
    fs::remove_file(root.join(PENDING_SETUP))?;
    println!(
        "Automatic backups enabled. First snapshot: {}",
        &snapshot[..8]
    );
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct SetupStatus {
    repository: PathBuf,
    scheduled: bool,
    last_success: Option<u64>,
    last_error: Option<String>,
}

pub(crate) fn setup_status(home: &Path, root: &Path) -> Result<Option<SetupStatus>> {
    let Some(settings) = read_record::<Settings>(&root.join(SETTINGS))? else {
        return Ok(None);
    };
    if Location::load(root)?.is_none_or(|archive| archive.id() != settings.archive_id) {
        return Ok(None);
    }
    let report = Report::for_settings(root, &settings)?;
    Ok(Some(SetupStatus {
        scheduled: LaunchAgent::new(home, LABEL)?.current(&launch_plist(&env::current_exe()?)?)?,
        repository: settings.repository,
        last_success: report.last_success,
        last_error: report.error,
    }))
}

pub(crate) fn resume(home: &Path, root: &Path) -> Result<()> {
    let settings = load_settings(root)?;
    if settings.archive_id != selected_archive(root)?.id() {
        return Err(message(
            "Reopen the archive that belongs to this backup first.",
        ));
    }
    enable(home, root, &settings.repository, None)
}

pub(crate) fn export_recovery_key(root: &Path, destination: &Path) -> Result<()> {
    use std::io::Write;
    let _lock = job_lock(root)?;
    let settings = load_settings(root)?;
    let archive = selected_archive(root)?;
    if archive.id() != settings.archive_id {
        return Err(message(
            "The selected archive changed. Open its backup setup again.",
        ));
    }
    let parent = existing_folder(
        destination
            .parent()
            .ok_or_else(|| message("Choose where to save the recovery key."))?,
    )?;
    let name = destination
        .file_name()
        .ok_or_else(|| message("Choose a recovery key filename."))?;
    archive.with_backup_source(|source| {
        if parent.starts_with(source) || parent.starts_with(&settings.repository) {
            return Err(message(
                "Save the key outside the archive and backup repository.",
            ));
        }
        Ok(())
    })?;
    if let Ok(repository) = fs::metadata(&settings.repository) {
        if fs::metadata(&parent)?.dev() == repository.dev() {
            return Err(message(
                "Save the recovery key somewhere separate from the backup drive.",
            ));
        }
    }
    let key = read_key(&key_path(root, settings.key_id))?;
    let mut file = tempfile::NamedTempFile::new_in(&parent)?;
    file.write_all(&key)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(parent.join(name)).map_err(|error| {
        if error.error.kind() == ErrorKind::AlreadyExists {
            message("A file with that name already exists. Choose a new filename.")
        } else {
            error.error.into()
        }
    })?;
    Ok(())
}

pub(crate) fn restore_latest(
    root: &Path,
    repository: &Path,
    key: &Path,
    target: &Path,
) -> Result<PathBuf> {
    use std::io::Write;
    let executable = restic::executable()?;
    let repository = existing_folder(repository)?;
    let secret = read_selected_key(key)?;
    let mut local_key = tempfile::NamedTempFile::new_in(root)?;
    local_key.write_all(&secret)?;
    let restic = Restic::new(&executable, &repository, local_key.path());
    restore(&restic, root, target, None).map(|(folder, _)| folder)
}

fn run(root: &Path, settings: &Settings, scheduled: bool) -> Result<Option<String>> {
    let mut report = Report::for_settings(root, settings)?;
    if scheduled
        && report.error.is_none()
        && report
            .last_success
            .and_then(|last| sync::now().checked_sub(last))
            .is_some_and(|age| age < BACKUP_INTERVAL)
    {
        return Ok(None);
    }
    report.last_attempt = sync::now();
    let result = perform_backup(root, settings);
    match &result {
        Ok(snapshot) => {
            report.last_snapshot = Some(snapshot.clone());
            report.last_success = Some(sync::now());
            report.error = None;
        }
        Err(error) => report.error = Some(error.to_string()),
    }
    atomic_write(&root.join(REPORT), &serde_json::to_vec_pretty(&report)?)?;
    result.map(Some)
}

fn perform_backup(root: &Path, settings: &Settings) -> Result<String> {
    let archive = selected_archive(root)?;
    if archive.id() != settings.archive_id {
        return Err(message(
            "The selected archive changed. Enable backups for it using a separate repository.",
        ));
    }
    let key = key_path(root, settings.key_id);
    read_key(&key)?;
    archive.with_backup_source(|source| {
        let repository = repository_path(&settings.repository, source, false)?;
        if repository != settings.repository {
            return Err(message(
                "Connect the original backup drive at its configured path.",
            ));
        }
        check_tree(source)?;
        let restic = Restic::new(&settings.executable, &repository, &key);
        if restic.repository_id()? != settings.repository_id {
            return Err(message(
                "The backup repository changed. Connect the configured backup drive.",
            ));
        }
        restic.backup(source, archive.id())
    })
}

fn restore(
    restic: &Restic<'_>,
    root: &Path,
    target: &Path,
    selected: Option<&str>,
) -> Result<(PathBuf, usize)> {
    let target = existing_folder(target)?;
    if target.starts_with(restic.repository) || target.starts_with(root) {
        return Err(message(
            "Choose a restore destination outside the backup repository and application data.",
        ));
    }
    let entries = restic.completed_snapshots(selected, selected.is_none())?;
    let snapshot = entries
        .first()
        .ok_or_else(|| message("No matching complete Anamnesis snapshot was found."))?;
    if target.join("archive.json").exists()
        || target
            .ancestors()
            .any(|dir| dir.join(".archive.lock").is_file())
    {
        return Err(message(
            "Choose a destination outside every current Anamnesis archive.",
        ));
    }
    // Verification happens in a private, newly allocated folder. A failed
    // recovery removes just this staging folder and never touches a live archive.
    let staging = tempfile::Builder::new()
        .prefix("Anamnesis-Recovered-")
        .tempdir_in(&target)?;
    restic.restore(snapshot, staging.path())?;
    check_tree(staging.path())?;
    let id = snapshot
        .archive_id()
        .ok_or_else(|| message("The snapshot is missing an archive identity."))?;
    let checked = Location::verify_recovery(staging.path(), id)?;
    Ok((staging.keep(), checked))
}

fn repository_path(path: &Path, source: &Path, create: bool) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Err(message(
            "Use an absolute path to a folder on the backup drive.",
        ));
    }
    let repository = match fs::canonicalize(path) {
        Ok(path) => path,
        Err(error) if create && error.kind() == ErrorKind::NotFound => {
            let parent = existing_folder(
                path.parent()
                    .ok_or_else(|| message("Choose a backup folder."))?,
            )?;
            parent.join(
                path.file_name()
                    .ok_or_else(|| message("Choose a backup folder."))?,
            )
        }
        Err(_) => return Err(message("Connect and unlock the configured backup drive.")),
    };
    let exists = repository.try_exists()?;
    let destination = if exists {
        repository.as_path()
    } else {
        repository
            .parent()
            .ok_or_else(|| message("Choose a backup folder."))?
    };
    if !destination.is_dir()
        || repository.starts_with(source)
        || source.starts_with(&repository)
        || fs::metadata(source)?.dev() == fs::metadata(destination)?.dev()
    {
        return Err(message(
            "Use a separate physical drive for the backup repository.",
        ));
    }
    if create && !exists {
        fs::DirBuilder::new().mode(0o700).create(&repository)?;
    }
    Ok(repository)
}

fn existing_folder(path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .map_err(|_| message("Connect and unlock the drive and select an existing folder."))?;
    if !path.is_dir() {
        return Err(message("Choose a local folder."));
    }
    Ok(path)
}

fn check_tree(root: &Path) -> Result<()> {
    let device = fs::metadata(root)?.dev();
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry.map_err(|_| message("An archive item could not be read."))?;
        let meta = entry
            .metadata()
            .map_err(|_| message("An archive item could not be read."))?;
        if !(meta.is_file() || meta.is_dir()) || meta.dev() != device {
            return Err(message("The archive contains a symlink, special file or nested volume. Keep only regular files and folders in the archive."));
        }
    }
    Ok(())
}

fn key_path(root: &Path, key_id: Uuid) -> PathBuf {
    root.join(format!("archive-backup-{key_id}.key"))
}

fn read_key(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let metadata = path.symlink_metadata()?;
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(message(
            "The recovery key must be a private file. Set its permissions with chmod 600.",
        ));
    }
    read_selected_key(path)
}

fn read_selected_key(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    if !path.symlink_metadata()?.is_file() {
        return Err(message("Choose the saved Anamnesis recovery key file."));
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(67));
    fs::File::open(path)?.take(67).read_to_end(&mut bytes)?;
    let text = std::str::from_utf8(&bytes).unwrap_or_default();
    if text.trim().len() != 64 || !text.trim().bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(message("The recovery key file is invalid."));
    }
    Ok(bytes)
}

fn read_record<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut bytes = Vec::new();
    file.take(16 * 1024 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > 16 * 1024 {
        return Err(message("The backup settings or status file is too large."));
    }
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn load_settings(root: &Path) -> Result<Settings> {
    read_record(&root.join(SETTINGS))?.ok_or_else(|| message("Enable archive backups first."))
}

fn job_lock(root: &Path) -> Result<fs::File> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(root.join("archive-backup.lock"))
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => {
                message("Open or create an SSD archive in Anamnesis before using backup commands.")
            }
            _ => Error::Io(error),
        })?;
    file.try_lock()
        .map_err(|_| message("A backup is running. Wait for it to finish and retry."))?;
    Ok(file)
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Schedule<'a> {
    label: &'a str,
    program_arguments: [&'a str; 2],
    run_at_load: bool,
    start_interval: u32,
}

fn launch_plist(executable: &Path) -> Result<Vec<u8>> {
    let executable = executable
        .to_str()
        .ok_or_else(|| message("The Anamnesis app path is invalid."))?;
    let mut buffer = Vec::new();
    plist::to_writer_xml(
        &mut buffer,
        &Schedule {
            label: LABEL,
            program_arguments: [executable, "--backup-run"],
            run_at_load: true,
            start_interval: CHECK_INTERVAL,
        },
    )
    .map_err(|_| message("Could not create the backup schedule."))?;
    Ok(buffer)
}
