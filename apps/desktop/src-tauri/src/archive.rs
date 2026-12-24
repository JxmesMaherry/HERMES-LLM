mod conversations;
mod memory;
mod ocr;
mod search;
mod semantic;
mod sharing;

pub use conversations::{ConversationPage, ConversationReport};
pub use memory::{Memory, MemoryDraft, MemoryPage};
pub use search::{ArchiveIndex, Citation, SourceRef, SourceView};
pub use semantic::{SemanticRequest, MODEL as EMBEDDING_MODEL};
pub use sharing::{SharingStatus, SuggestionDecision};

use crate::{
    error::{message, Result},
    sync,
};
use cap_std::{
    ambient_authority,
    fs::{Dir, DirBuilder, File, OpenOptions},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

// The format identifier belongs to the on-disk schema, independent of the product name.
const FORMAT: &str = "hermes-archive";
const ARCHIVE_FOLDER: &str = "Anamnesis";
const VERSION: u32 = 1;
const MARKER: &str = "archive.json";
const CATALOGUE: &str = "catalogue.json";
const ORIGINALS: &str = "Originals";
const LOCK: &str = ".archive.lock";
const LOCATION: &str = "archive-location.json";
const MAX_CATALOGUE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_FILES: usize = 100;
const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_ISSUES: usize = 20;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Location {
    path: PathBuf,
    id: Uuid,
}

#[derive(Deserialize, Serialize)]
struct Manifest {
    format: String,
    version: u32,
    id: Uuid,
    created_at: u64,
}

#[derive(Deserialize, Serialize)]
struct Entry {
    id: String,
    filename: String,
    sha256: String,
    size: u64,
    imported_at: u64,
}

#[derive(Deserialize, Serialize)]
struct Catalogue {
    archive_id: Uuid,
    entries: Vec<Entry>,
}

#[derive(Serialize)]
pub struct Summary {
    documents: usize,
    bytes: u64,
    recent: Vec<RecentFile>,
}

#[derive(Serialize)]
struct RecentFile {
    id: String,
    filename: String,
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Unconfigured,
    Unavailable {
        location: Location,
        detail: String,
    },
    Ready {
        location: Location,
        summary: Summary,
    },
}

#[derive(Default, Serialize)]
pub struct ImportReport {
    added: usize,
    unchanged: usize,
    failed: usize,
    issues: Vec<String>,
}

#[derive(Default, Serialize)]
pub struct Verification {
    checked: usize,
    failed: usize,
    issues: Vec<String>,
}

struct Archive {
    dir: Dir,
    originals: Dir,
    _lock: ArchiveLock,
    catalogue: Catalogue,
}

enum Access {
    Read,
    Write,
}

struct ArchiveLock(fs::File);

impl ArchiveLock {
    fn acquire(dir: &Dir, access: Access) -> Result<Self> {
        let file = open_file(dir, LOCK, 0)?.into_std();
        let result = match access {
            Access::Read => file.try_lock_shared(),
            Access::Write => file.try_lock(),
        };
        result.map_err(|_| message("The archive is in use or cannot be locked. Wait for the other operation and retry."))?;
        Ok(Self(file))
    }
}

impl Drop for ArchiveLock {
    fn drop(&mut self) {
        // Release explicitly even if a subprocess briefly inherited the descriptor.
        let _ = self.0.unlock();
    }
}

fn new_file(dir: &Dir, name: impl AsRef<Path>) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(dir.open_with(name, &options)?)
}

fn private_dir(dir: &Dir, name: &str) -> Result<()> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    {
        use cap_std::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    Ok(dir.create_dir_with(name, &builder)?)
}

fn open_directory(dir: &Dir, name: &str) -> Result<Dir> {
    if !dir.symlink_metadata(name)?.is_dir() {
        return Err(message("An archive directory has an unexpected file type."));
    }
    Ok(dir.open_dir(name)?)
}

fn open_file(dir: &Dir, name: &str, limit: u64) -> Result<File> {
    let metadata = dir.symlink_metadata(name)?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(message("An archive file has an unexpected type or size."));
    }
    let file = dir.open(name)?;
    if !file.metadata()?.is_file() {
        return Err(message("An archive file is not a regular file."));
    }
    Ok(file)
}

fn read_bounded(file: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(message("File exceeds the archive size limit."));
    }
    Ok(bytes)
}

fn read_json<T: DeserializeOwned>(dir: &Dir, name: &str, limit: usize) -> Result<T> {
    let bytes = read_bounded(open_file(dir, name, limit as u64)?, limit as u64)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn write_json(dir: &Dir, name: &str, value: &impl Serialize, limit: usize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    if bytes.len() > limit {
        return Err(message("The archive catalogue has reached its size limit."));
    }
    write_bytes(dir, name, &bytes)
}

fn write_bytes(dir: &Dir, name: &str, bytes: &[u8]) -> Result<()> {
    let temporary = format!(".{}.tmp", Uuid::new_v4());
    let mut file = new_file(dir, &temporary)?;
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        dir.rename(&temporary, dir, name)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = dir.remove_file(temporary);
    }
    result
}

fn read_manifest(dir: &Dir) -> Result<Manifest> {
    let manifest: Manifest = read_json(dir, MARKER, 4096)?;
    if manifest.format != FORMAT || manifest.version != VERSION || manifest.id.is_nil() {
        return Err(message(
            "This folder uses an unsupported Anamnesis archive format.",
        ));
    }
    Ok(manifest)
}

fn ambient_directory(path: &Path) -> Result<Dir> {
    Ok(Dir::open_ambient_dir(path, ambient_authority())?)
}

impl Location {
    #[cfg(target_os = "macos")]
    pub fn id(&self) -> Uuid {
        self.id
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn with_backup_source<T>(
        &self,
        backup: impl FnOnce(&Path) -> Result<T>,
    ) -> Result<T> {
        let _archive = Archive::open(self, Access::Read)?;
        backup(&self.path)
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn verify_recovery(path: &Path, expected: Uuid) -> Result<usize> {
        let archive = Self {
            path: path.canonicalize()?,
            id: expected,
        };
        let verification = archive.verify()?;
        if verification.failed > 0 || archive.sharing(expected)?.has_unreadable_items() {
            return Err(message("The restored archive failed its integrity checks."));
        }
        Ok(verification.checked)
    }

    pub fn load(app_data: &Path) -> Result<Option<Self>> {
        let dir = ambient_directory(app_data)?;
        match read_json(&dir, LOCATION, 8192) {
            Ok(location) => Ok(Some(location)),
            Err(crate::error::Error::Io(error)) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, app_data: &Path) -> Result<()> {
        write_json(&ambient_directory(app_data)?, LOCATION, self, 8192)
    }

    pub fn select(folder: &Path, home: &Path, app_data: &Path, create: bool) -> Result<Self> {
        let folder = folder.canonicalize()?;
        let home = home.canonicalize()?;
        let app_data = app_data.canonicalize()?;
        if home.starts_with(&folder)
            || folder.starts_with(&app_data)
            || app_data.starts_with(&folder)
        {
            return Err(message(
                "Choose a dedicated archive location outside Anamnesis application data.",
            ));
        }
        let location = if create {
            Self::create(&folder)?
        } else {
            let dir = ambient_directory(&folder)?;
            Self {
                path: folder,
                id: read_manifest(&dir)?.id,
            }
        };
        Archive::open(&location, Access::Read)?;
        Ok(location)
    }

    fn create(parent: &Path) -> Result<Self> {
        let parent = parent.canonicalize()?;
        let parent_dir = ambient_directory(&parent)?;
        if let Ok(legacy) = open_directory(&parent_dir, "HERMES") {
            if legacy.symlink_metadata(MARKER).is_ok() {
                return Err(message("This drive already has a HERMES archive. Choose Open existing archive and select that folder, or choose another location."));
            }
        }
        match private_dir(&parent_dir, ARCHIVE_FOLDER) {
            Err(crate::error::Error::Io(e)) if e.kind() == ErrorKind::AlreadyExists => {
                return Err(message(
                    "This folder already contains an Anamnesis item. Use Open existing archive to select a valid archive, or choose a different parent folder.",
                ));
            }
            other => other?,
        }
        let dir = open_directory(&parent_dir, ARCHIVE_FOLDER)?;
        let id = Uuid::new_v4();
        private_dir(&dir, ORIGINALS)?;
        new_file(&dir, LOCK)?.sync_all()?;
        write_json(
            &dir,
            CATALOGUE,
            &Catalogue {
                archive_id: id,
                entries: Vec::new(),
            },
            MAX_CATALOGUE_BYTES,
        )?;
        // Publish the marker last. A failed initialization cannot open as an empty archive.
        write_json(
            &dir,
            MARKER,
            &Manifest {
                format: FORMAT.into(),
                version: VERSION,
                id,
                created_at: sync::now(),
            },
            4096,
        )?;
        Ok(Self {
            path: parent.join(ARCHIVE_FOLDER),
            id,
        })
    }

    pub fn status(self) -> Status {
        match Archive::open(&self, Access::Read) {
            Ok(archive) => Status::Ready {
                location: self,
                summary: archive.summary(),
            },
            Err(error) => Status::Unavailable {
                location: self,
                detail: error.to_string(),
            },
        }
    }

    pub fn import(&self, files: &[PathBuf]) -> Result<ImportReport> {
        if files.len() > MAX_FILES {
            return Err(message("Select up to 100 documents at a time."));
        }
        let mut archive = Archive::open(self, Access::Write)?;
        let mut report = ImportReport::default();
        for path in files {
            match archive.import_one(path) {
                Ok(true) => report.added += 1,
                Ok(false) => report.unchanged += 1,
                Err(error) => {
                    report.failed += 1;
                    record_issue(
                        &mut report.issues,
                        path.file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("Selected file"),
                        error,
                    );
                }
            }
        }
        if report.added > 0 {
            // One catalogue commit per batch. Published originals can be verified and
            // reused on retry if the drive fails before this update is committed.
            write_json(
                &archive.dir,
                CATALOGUE,
                &archive.catalogue,
                MAX_CATALOGUE_BYTES,
            )?;
        }
        Ok(report)
    }

    pub fn verify(&self) -> Result<Verification> {
        let archive = Archive::open(self, Access::Read)?;
        let mut result = Verification::default();
        for entry in &archive.catalogue.entries {
            result.checked += 1;
            if let Err(error) = archive.verify_entry(entry) {
                result.failed += 1;
                record_issue(&mut result.issues, &entry.filename, error);
            }
        }
        conversations::verify(&archive, &mut result)?;
        memory::verify(&archive, &mut result)?;
        Ok(result)
    }
}

fn record_issue(issues: &mut Vec<String>, name: &str, error: crate::error::Error) {
    if issues.len() < MAX_ISSUES {
        issues.push(format!("{name} — {error}"));
    }
}

fn valid_filename(name: &str) -> bool {
    matches!(Path::new(name).components().next(), Some(Component::Normal(n)) if n == std::ffi::OsStr::new(name))
        && name.len() <= 255
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
        && sync::supported(Path::new(name))
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn entry_id(filename: &str, sha256: &str) -> String {
    sync::hash(format!("{sha256}:{filename}").as_bytes())
}

impl Archive {
    fn open(location: &Location, access: Access) -> Result<Self> {
        if location.path.canonicalize().ok().as_ref() != Some(&location.path) {
            return Err(message("The archive is unavailable at its saved location. Connect and unlock the drive, or open the archive at its new location."));
        }
        let dir = ambient_directory(&location.path)?;
        if read_manifest(&dir)?.id != location.id {
            return Err(message("This folder contains a different Anamnesis archive. Open it explicitly to switch archives."));
        }
        let lock = ArchiveLock::acquire(&dir, access)?;
        let originals = open_directory(&dir, ORIGINALS)?;
        let catalogue: Catalogue = read_json(&dir, CATALOGUE, MAX_CATALOGUE_BYTES)?;
        let mut ids = HashSet::new();
        if catalogue.archive_id != location.id
            || catalogue.entries.iter().any(|e| {
                !valid_filename(&e.filename)
                    || !valid_hash(&e.sha256)
                    || e.id != entry_id(&e.filename, &e.sha256)
                    || e.size == 0
                    || e.size > MAX_FILE_BYTES
                    || !ids.insert(&e.id)
            })
        {
            return Err(message(
                "The archive catalogue is invalid or belongs to a different archive.",
            ));
        }
        Ok(Self {
            dir,
            originals,
            _lock: lock,
            catalogue,
        })
    }

    fn summary(&self) -> Summary {
        Summary {
            documents: self.catalogue.entries.len(),
            bytes: self.catalogue.entries.iter().map(|e| e.size).sum(),
            recent: self
                .catalogue
                .entries
                .iter()
                .rev()
                .take(8)
                .map(|e| RecentFile {
                    id: e.id.clone(),
                    filename: e.filename.clone(),
                })
                .collect(),
        }
    }

    fn import_one(&mut self, path: &Path) -> Result<bool> {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| valid_filename(n))
            .ok_or_else(|| {
                message("Choose a PDF, TXT or Markdown file with a supported filename.")
            })?;
        let parent = path
            .parent()
            .ok_or_else(|| message("Select a local file."))?;
        let dir = ambient_directory(parent)?;
        let data = read_bounded(open_file(&dir, name, MAX_FILE_BYTES)?, MAX_FILE_BYTES)?;
        if data.is_empty() {
            return Err(message("This document is empty."));
        }
        let sha256 = sync::hash(&data);
        let entry = Entry {
            id: entry_id(name, &sha256),
            filename: name.into(),
            sha256,
            size: data.len() as u64,
            imported_at: sync::now(),
        };
        if let Some(existing) = self.catalogue.entries.iter().find(|e| e.id == entry.id) {
            self.verify_entry(existing)?;
            return Ok(false);
        }
        self.store_original(&entry, &data)?;
        self.catalogue.entries.push(entry);
        Ok(true)
    }

    fn store_original(&self, entry: &Entry, data: &[u8]) -> Result<()> {
        match self.originals.symlink_metadata(&entry.id) {
            // An interrupted import can leave an original published before its catalogue entry.
            Ok(_) => return self.verify_entry(entry),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let stage = format!(".import-{}", Uuid::new_v4());
        private_dir(&self.originals, &stage)?;
        let result = (|| -> Result<()> {
            let folder = open_directory(&self.originals, &stage)?;
            let mut file = new_file(&folder, &entry.filename)?;
            file.write_all(data)?;
            file.sync_all()?;
            drop(file);
            self.originals.rename(&stage, &self.originals, &entry.id)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = self.originals.remove_dir_all(stage);
        }
        result
    }

    fn read_entry(&self, entry: &Entry) -> Result<Vec<u8>> {
        let dir = open_directory(&self.originals, &entry.id)?;
        let bytes = read_bounded(open_file(&dir, &entry.filename, entry.size)?, entry.size)?;
        if bytes.len() as u64 != entry.size || sync::hash(&bytes) != entry.sha256 {
            return Err(message(
                "The stored original does not match its recorded fingerprint.",
            ));
        }
        Ok(bytes)
    }

    fn verify_entry(&self, entry: &Entry) -> Result<()> {
        self.read_entry(entry).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_preserves_originals_and_revisions_after_moving_the_archive() {
        let disk = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let next_disk = tempfile::tempdir_in(disk.path()).unwrap();
        let app_data = disk.path().join("old-app");
        let next_app = disk.path().join("new-app");
        let parent = disk.path().join("drive");
        for path in [&app_data, &next_app, &parent] {
            fs::create_dir(path).unwrap();
        }
        let home = tempfile::tempdir().unwrap();
        assert!(Location::load(&app_data).unwrap().is_none());
        let first = Location::select(&parent, home.path(), &app_data, true).unwrap();
        first.save(&app_data).unwrap();
        assert_eq!(Location::load(&app_data).unwrap().unwrap().id, first.id);
        let file = source.path().join("Case note.md");
        fs::write(&file, "First account of the invented case.").unwrap();
        assert_eq!(first.import(std::slice::from_ref(&file)).unwrap().added, 1);
        assert_eq!(
            first.import(std::slice::from_ref(&file)).unwrap().unchanged,
            1
        );
        fs::write(&file, "Revised account of the invented case.").unwrap();
        assert_eq!(first.import(&[file]).unwrap().added, 1);

        assert_eq!(first.path.file_name().unwrap(), "Anamnesis");
        // An existing archive can still use the old folder name on the next Mac.
        let new_path = next_disk.path().join("HERMES");
        fs::rename(&first.path, &new_path).unwrap();
        assert!(Location::select(next_disk.path(), home.path(), &next_app, true).is_err());
        assert!(!next_disk.path().join("Anamnesis").exists());
        assert!(matches!(first.clone().status(), Status::Unavailable { .. }));
        assert!(!first.path.exists());

        assert!(Location::load(&next_app).unwrap().is_none());
        let reopened = Location::select(&new_path, home.path(), &next_app, false).unwrap();
        reopened.save(&next_app).unwrap();
        assert_eq!(
            Location::load(&next_app).unwrap().unwrap().path,
            reopened.path
        );
        assert_eq!(first.id, reopened.id);
        let archive = Archive::open(&reopened, Access::Read).unwrap();
        let entries = &archive.catalogue.entries;
        assert_eq!(entries.len(), 2);
        assert_ne!(entries[0].sha256, entries[1].sha256);
        assert_eq!(
            fs::read_to_string(
                new_path
                    .join(ORIGINALS)
                    .join(&entries[0].id)
                    .join("Case note.md")
            )
            .unwrap(),
            "First account of the invented case."
        );
        let damaged = new_path
            .join(ORIGINALS)
            .join(&entries[1].id)
            .join("Case note.md");
        drop(archive);
        assert_eq!(reopened.verify().unwrap().failed, 0);
        fs::remove_file(damaged).unwrap();
        let verification = reopened.verify().unwrap();
        assert_eq!((verification.checked, verification.failed), (2, 1));
    }

    #[test]
    fn creation_and_reopening_never_replace_existing_data_or_use_the_wrong_archive() {
        let parent = tempfile::tempdir().unwrap();
        let location = Location::create(parent.path()).unwrap();
        let manifest = fs::read(location.path.join(MARKER)).unwrap();
        assert!(Location::create(parent.path()).is_err());
        assert_eq!(fs::read(location.path.join(MARKER)).unwrap(), manifest);
        assert!(Archive::open(
            &Location {
                id: Uuid::new_v4(),
                ..location.clone()
            },
            Access::Read
        )
        .is_err());
        let opened = Archive::open(&location, Access::Write).unwrap();
        assert!(Archive::open(&location, Access::Write).is_err());
        assert!(Archive::open(&location, Access::Read).is_err());
        drop(opened);
        let reader = Archive::open(&location, Access::Read).unwrap();
        assert!(Archive::open(&location, Access::Read).is_ok());
        assert!(Archive::open(&location, Access::Write).is_err());
        drop(reader);
        assert!(Archive::open(&location, Access::Write).is_ok());

        let incomplete = tempfile::tempdir().unwrap();
        fs::create_dir(incomplete.path().join("Anamnesis")).unwrap();
        assert!(Location::create(incomplete.path()).is_err());
        assert!(!incomplete.path().join("Anamnesis").join(MARKER).exists());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_and_a_catalogue_with_traversal() {
        use std::os::unix::fs::symlink;

        let parent = tempfile::tempdir().unwrap();
        let location = Location::create(parent.path()).unwrap();
        let source = tempfile::tempdir().unwrap();
        let original = source.path().join("original.txt");
        let link = source.path().join("link.txt");
        fs::write(&original, "Fictional note").unwrap();
        symlink(&original, &link).unwrap();
        let report = location.import(&[original, link]).unwrap();
        assert_eq!((report.added, report.failed), (1, 1));

        let mut catalogue: Catalogue =
            serde_json::from_slice(&fs::read(location.path.join(CATALOGUE)).unwrap()).unwrap();
        catalogue.entries[0].filename = "../test.txt".into();
        fs::write(
            location.path.join(CATALOGUE),
            serde_json::to_vec(&catalogue).unwrap(),
        )
        .unwrap();
        assert!(Archive::open(&location, Access::Read).is_err());
    }
}
