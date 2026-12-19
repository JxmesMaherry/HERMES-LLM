use super::{
    ambient_directory, open_directory, open_file, private_dir, read_bounded, read_json,
    record_issue, valid_hash, write_bytes, write_json, Access, Archive, Location, Verification,
    CATALOGUE, MAX_CATALOGUE_BYTES,
};
use crate::{
    conversation_import::{self, Conversation, Provider, MAX_EXPORT_BYTES},
    error::{message, Result},
    sync,
};
use cap_std::fs::Dir;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::ErrorKind, path::PathBuf};
use uuid::Uuid;

const DIRECTORY: &str = "Conversations";
const VERSION: u32 = 1;
const MAX_STORED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_INPUTS: usize = 32;
const PAGE_SIZE: usize = 20;

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) title: String,
    provider: Provider,
    messages: usize,
    bytes: u64,
    imported_at: u64,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Catalogue {
    version: u32,
    archive_id: Uuid,
    pub(super) entries: Vec<Entry>,
}

pub(super) struct Store {
    dir: Dir,
    pub(super) catalogue: Catalogue,
}

#[derive(Default, Serialize)]
pub struct ConversationReport {
    added: usize,
    unchanged: usize,
    failed: usize,
    issues: Vec<String>,
}

#[derive(Default, Serialize)]
pub struct ConversationPage {
    total: usize,
    entries: Vec<Entry>,
}

impl Location {
    pub fn import_conversations(
        &self,
        provider: Provider,
        paths: &[PathBuf],
    ) -> Result<ConversationReport> {
        if paths.len() > MAX_INPUTS {
            return Err(message(
                "Select up to 32 conversation export files at a time.",
            ));
        }
        let archive = Archive::open(self, Access::Write)?;
        let mut store = Store::open(&archive)?.map_or_else(|| Store::create(&archive), Ok)?;
        let mut known: HashSet<_> = store
            .catalogue
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        let mut report = ConversationReport::default();
        for path in paths {
            let filename = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Selected export");
            let result = (|| -> Result<()> {
                let parent = path
                    .parent()
                    .ok_or_else(|| message("Select an export file on this Mac."))?;
                let file = open_file(&ambient_directory(parent)?, filename, MAX_EXPORT_BYTES)?;
                conversation_import::visit_export(file, filename, |member, index, raw| {
                    match conversation_import::parse(provider, raw)
                        .and_then(|snapshot| store.insert(snapshot, &mut known))
                    {
                        Ok(true) => report.added += 1,
                        Ok(false) => report.unchanged += 1,
                        Err(error) => report.failure(&format!("{member}, record {index}"), error),
                    }
                })
            })();
            if let Err(error) = result {
                report.failure(filename, error);
            }
        }
        if report.added > 0 {
            store.save_catalogue()?;
        }
        Ok(report)
    }

    pub fn conversations(&self, page: usize) -> Result<ConversationPage> {
        let archive = Archive::open(self, Access::Read)?;
        let Some(store) = Store::open(&archive)? else {
            return Ok(ConversationPage::default());
        };
        let entries = &store.catalogue.entries;
        Ok(ConversationPage {
            total: entries.len(),
            entries: entries
                .iter()
                .rev()
                .skip(page.saturating_mul(PAGE_SIZE))
                .take(PAGE_SIZE)
                .cloned()
                .collect(),
        })
    }

    pub fn conversation(&self, id: &str) -> Result<Conversation> {
        let archive = Archive::open(self, Access::Read)?;
        let store = Store::open(&archive)?
            .ok_or_else(|| message("This archive has no imported conversations."))?;
        let entry = store
            .catalogue
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| message("That conversation is not in the open archive."))?;
        store.read_conversation(entry)
    }
}

impl ConversationReport {
    fn failure(&mut self, name: &str, error: crate::error::Error) {
        self.failed += 1;
        // ZIP members are data, including their display names.
        let name: String = name.chars().filter(|c| !c.is_control()).take(200).collect();
        record_issue(&mut self.issues, &name, error);
    }
}

impl Store {
    pub(super) fn open(archive: &Archive) -> Result<Option<Self>> {
        let dir = match open_directory(&archive.dir, DIRECTORY) {
            Ok(dir) => dir,
            Err(crate::error::Error::Io(error)) if error.kind() == ErrorKind::NotFound => {
                return Ok(None)
            }
            Err(error) => return Err(error),
        };
        let catalogue: Catalogue = read_json(&dir, CATALOGUE, MAX_CATALOGUE_BYTES)?;
        let mut seen = HashSet::new();
        if catalogue.version != VERSION
            || catalogue.archive_id != archive.catalogue.archive_id
            || catalogue.entries.iter().any(|e| {
                !valid_hash(&e.id)
                    || e.bytes == 0
                    || e.bytes > MAX_STORED_BYTES
                    || !seen.insert(&e.id)
            })
        {
            return Err(message(
                "The conversation catalogue is invalid or belongs to a different archive.",
            ));
        }
        Ok(Some(Self { dir, catalogue }))
    }

    fn create(archive: &Archive) -> Result<Self> {
        private_dir(&archive.dir, DIRECTORY)?;
        let store = Self {
            dir: open_directory(&archive.dir, DIRECTORY)?,
            catalogue: Catalogue {
                version: VERSION,
                archive_id: archive.catalogue.archive_id,
                entries: Vec::new(),
            },
        };
        store.save_catalogue()?;
        Ok(store)
    }

    fn insert(
        &mut self,
        snapshot: conversation_import::Snapshot,
        known: &mut HashSet<String>,
    ) -> Result<bool> {
        let bytes = serde_json::to_vec(&snapshot)?;
        if bytes.len() as u64 > MAX_STORED_BYTES {
            return Err(message(
                "This conversation is too large to store as a readable snapshot.",
            ));
        }
        let entry = Entry {
            id: sync::hash(&bytes),
            title: snapshot.conversation.title,
            provider: snapshot.conversation.provider,
            messages: snapshot.conversation.messages.len(),
            bytes: bytes.len() as u64,
            imported_at: sync::now(),
        };
        let filename = snapshot_name(&entry);
        match self.dir.symlink_metadata(&filename) {
            Ok(_) => {
                self.read_entry(&entry)?;
            }
            Err(error) if error.kind() == ErrorKind::NotFound && !known.contains(&entry.id) => {
                write_bytes(&self.dir, &filename, &bytes)?;
            }
            Err(error) => return Err(error.into()),
        }
        if known.insert(entry.id.clone()) {
            self.catalogue.entries.push(entry);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(super) fn read_conversation(&self, entry: &Entry) -> Result<Conversation> {
        #[derive(Deserialize)]
        struct ReadableSnapshot {
            conversation: Conversation,
        }
        let snapshot: ReadableSnapshot = serde_json::from_slice(&self.read_entry(entry)?)?;
        Ok(snapshot.conversation)
    }

    pub(super) fn read_entry(&self, entry: &Entry) -> Result<Vec<u8>> {
        let bytes = read_bounded(
            open_file(&self.dir, &snapshot_name(entry), entry.bytes)?,
            entry.bytes,
        )?;
        if bytes.len() as u64 != entry.bytes || sync::hash(&bytes) != entry.id {
            return Err(message(
                "The stored conversation does not match its fingerprint.",
            ));
        }
        Ok(bytes)
    }

    fn save_catalogue(&self) -> Result<()> {
        write_json(&self.dir, CATALOGUE, &self.catalogue, MAX_CATALOGUE_BYTES)
    }
}

fn snapshot_name(entry: &Entry) -> String {
    format!("{}.json", entry.id)
}

pub(super) fn memory_source(archive: &Archive, id: &str) -> Result<super::memory::Source> {
    let store = Store::open(archive)?
        .ok_or_else(|| message("The source conversation is not in this archive."))?;
    let entry = store
        .catalogue
        .entries
        .iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| message("The source conversation is not in this archive."))?;
    store.read_entry(entry)?;
    Ok(super::memory::Source::conversation(
        entry.id.clone(),
        entry.title.clone(),
        entry.provider,
    ))
}

pub(super) fn verify(archive: &Archive, verification: &mut Verification) -> Result<()> {
    if let Some(store) = Store::open(archive)? {
        for entry in &store.catalogue.entries {
            verification.checked += 1;
            if let Err(error) = store.read_entry(entry) {
                verification.failed += 1;
                record_issue(&mut verification.issues, &entry.title, error);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

    const CHATGPT: &str = include_str!("../../../../../tests/fixtures/conversations/chatgpt.json");
    const CLAUDE: &str = include_str!("../../../../../tests/fixtures/conversations/claude.json");

    #[test]
    fn imports_both_providers_without_duplicates_and_reads_from_a_moved_archive() {
        let fixture = tempfile::tempdir().unwrap();
        let location = Location::create(fixture.path()).unwrap();
        let export = fixture.path().join("chatgpt.zip");
        let mut zip = ZipWriter::new(fs::File::create(&export).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, contents) in [
            ("export/conversations-000.json", CHATGPT),
            (
                "export/conversations-001.json",
                &CHATGPT.replace("fixture-chatgpt-a", "fixture-chatgpt-b"),
            ),
            ("../conversations-002.json", "This path must never be read"),
            ("user.json", "Account information outside the import scope"),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(contents.as_bytes()).unwrap();
        }
        zip.finish().unwrap();

        let first = location
            .import_conversations(Provider::Chatgpt, std::slice::from_ref(&export))
            .unwrap();
        assert_eq!((first.added, first.unchanged, first.failed), (2, 0, 0));
        let repeated = location
            .import_conversations(Provider::Chatgpt, &[export])
            .unwrap();
        assert_eq!(
            (repeated.added, repeated.unchanged, repeated.failed),
            (0, 2, 0)
        );

        let claude_path = fixture.path().join("conversations.json");
        fs::write(&claude_path, CLAUDE).unwrap();
        let claude = location
            .import_conversations(Provider::Claude, std::slice::from_ref(&claude_path))
            .unwrap();
        assert_eq!((claude.added, claude.failed), (1, 0));
        fs::write(
            &claude_path,
            CLAUDE.replace("further details", "more details"),
        )
        .unwrap();
        let revised = location
            .import_conversations(Provider::Claude, &[claude_path])
            .unwrap();
        assert_eq!((revised.added, revised.failed), (1, 0));

        let moved = fixture.path().canonicalize().unwrap().join("Moved archive");
        fs::rename(&location.path, &moved).unwrap();
        let moved = Location {
            path: moved,
            id: location.id,
        };
        let overview = moved.conversations(0).unwrap();
        assert_eq!(overview.total, 4);
        let conversation = moved.conversation(&overview.entries[0].id).unwrap();
        let claude_view = serde_json::to_string(&conversation).unwrap();
        assert!(claude_view.contains("Étude") && claude_view.contains("more details"));
        assert!(!claude_view.contains("Raw source metadata only"));
        let chatgpt_entry = overview
            .entries
            .iter()
            .find(|e| e.provider == Provider::Chatgpt)
            .unwrap();
        let chatgpt_view =
            serde_json::to_string(&moved.conversation(&chatgpt_entry.id).unwrap()).unwrap();
        assert!(chatgpt_view.contains("selected branch"));
        assert!(!chatgpt_view.contains("other branch"));
        let saved = moved
            .path
            .join(DIRECTORY)
            .join(snapshot_name(chatgpt_entry));
        assert!(fs::read_to_string(&saved).unwrap().contains("other branch"));
        assert_eq!(moved.verify().unwrap().checked, 4);
        assert_eq!(moved.verify().unwrap().failed, 0);
        fs::write(saved, "Changed snapshot").unwrap();
        assert_eq!(moved.verify().unwrap().failed, 1);
        assert!(moved.conversation(&chatgpt_entry.id).is_err());
        assert!(moved.conversation("../catalogue").is_err());
    }

    #[test]
    fn reports_incompatible_exports_and_malformed_records_without_losing_valid_chats() {
        let fixture = tempfile::tempdir().unwrap();
        let location = Location::create(fixture.path()).unwrap();
        let bad_json = fixture.path().join("bad.json");
        fs::write(&bad_json, "{invalid").unwrap();
        let mixed = fixture.path().join("mixed.json");
        let alternate = CLAUDE.trim().strip_suffix(']').unwrap();
        fs::write(
            &mixed,
            format!(r#"{alternate}, {{"uuid":"missing-messages"}}]"#),
        )
        .unwrap();
        let report = location
            .import_conversations(Provider::Claude, &[bad_json, mixed])
            .unwrap();
        assert_eq!((report.added, report.failed), (1, 2));
        assert_eq!(report.issues.len(), 2);
        assert_eq!(location.conversations(0).unwrap().total, 1);

        let wrong_provider = fixture.path().join("chatgpt.json");
        fs::write(&wrong_provider, CHATGPT).unwrap();
        let report = location
            .import_conversations(Provider::Claude, &[wrong_provider])
            .unwrap();
        assert_eq!((report.added, report.failed), (0, 1));
        assert_eq!(location.conversations(0).unwrap().total, 1);
    }
}
