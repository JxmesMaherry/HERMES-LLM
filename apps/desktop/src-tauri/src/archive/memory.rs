use super::{
    conversations, read_json, record_issue, valid_hash, write_json, Access, Archive, Location,
    Verification, MAX_CATALOGUE_BYTES,
};
use crate::{
    conversation_import::Provider,
    error::{message, Error, Result},
    sync,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::ErrorKind};
use uuid::Uuid;

const FILE: &str = "memory.json";
const VERSION: u32 = 1;
const PAGE_SIZE: usize = 20;
const MAX_TITLE: usize = 160;
const MAX_TEXT: usize = 8_000;

#[derive(Clone, Deserialize, Serialize)]
pub struct Source {
    snapshot_id: String,
    title: String,
    provider: Provider,
}

impl Source {
    pub(super) fn conversation(snapshot_id: String, title: String, provider: Provider) -> Self {
        Self {
            snapshot_id,
            title,
            provider,
        }
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Revision {
    pub(super) title: String,
    pub(super) text: String,
    saved_at: u64,
}

#[derive(Deserialize, Serialize)]
pub struct Memory {
    pub(super) id: Uuid,
    source: Option<Source>,
    pub(super) revisions: Vec<Revision>,
}

#[derive(Serialize)]
struct Summary {
    id: Uuid,
    title: String,
    saved_at: u64,
    revisions: usize,
}

#[derive(Serialize)]
pub struct MemoryPage {
    total: usize,
    entries: Vec<Summary>,
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum MemoryDraft {
    Create {
        title: String,
        text: String,
        source_id: Option<String>,
    },
    Edit {
        id: Uuid,
        expected_revision: usize,
        title: String,
        text: String,
    },
}

#[derive(Deserialize, Serialize)]
pub(super) struct Store {
    version: u32,
    archive_id: Uuid,
    fingerprint: String,
    pub(super) memories: Vec<Memory>,
}

impl Location {
    pub fn memories(&self, query: &str, page: usize) -> Result<MemoryPage> {
        if query.chars().count() > MAX_TITLE {
            return Err(message("Narrow your search to 160 characters."));
        }
        let archive = Archive::open(self, Access::Read)?;
        let store = Store::open(&archive)?;
        let query = query.trim().to_lowercase();
        let mut total = 0;
        let mut entries = Vec::new();
        let offset = page.saturating_mul(PAGE_SIZE);
        for memory in store.memories.iter().rev() {
            let revision = memory.latest();
            if query.is_empty()
                || revision.title.to_lowercase().contains(&query)
                || revision.text.to_lowercase().contains(&query)
            {
                if total >= offset && entries.len() < PAGE_SIZE {
                    entries.push(Summary {
                        id: memory.id,
                        title: revision.title.clone(),
                        saved_at: revision.saved_at,
                        revisions: memory.revisions.len(),
                    });
                }
                total += 1;
            }
        }
        Ok(MemoryPage { total, entries })
    }

    pub fn memory(&self, id: Uuid) -> Result<Memory> {
        let archive = Archive::open(self, Access::Read)?;
        Store::open(&archive)?
            .memories
            .into_iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| message("This memory is no longer in the archive."))
    }

    pub fn save_memory(&self, draft: MemoryDraft) -> Result<Uuid> {
        let archive = Archive::open(self, Access::Write)?;
        let mut store = Store::open(&archive)?;
        let memory = match draft {
            MemoryDraft::Create {
                title,
                text,
                source_id,
            } => Memory {
                id: Uuid::new_v4(),
                revisions: vec![Revision::new(title, text)?],
                source: source_id
                    .as_deref()
                    .map(|id| conversations::memory_source(&archive, id))
                    .transpose()?,
            },
            MemoryDraft::Edit {
                id,
                expected_revision,
                title,
                text,
            } => {
                let revision = Revision::new(title, text)?;
                let index = store.current_index(id, expected_revision)?;
                let current = store.memories[index].latest();
                if current.title == revision.title && current.text == revision.text {
                    return Ok(id);
                }
                let mut memory = store.memories.remove(index);
                memory.revisions.push(revision);
                memory
            }
        };
        let id = memory.id;
        store.memories.push(memory);
        store.save(&archive)?;
        Ok(id)
    }

    pub fn delete_memory(&self, id: Uuid, expected_revision: usize) -> Result<()> {
        let archive = Archive::open(self, Access::Write)?;
        let mut store = Store::open(&archive)?;
        let index = store.current_index(id, expected_revision)?;
        store.memories.remove(index);
        store.save(&archive)
    }
}

impl Memory {
    pub(super) fn latest(&self) -> &Revision {
        self.revisions.last().expect("validated memory revisions")
    }
}

impl Revision {
    fn new(title: String, text: String) -> Result<Self> {
        let revision = Self {
            title: title.trim().to_owned(),
            text: text.trim().to_owned(),
            saved_at: sync::now(),
        };
        if !revision.is_valid() {
            return Err(message(
                "Enter a title of up to 160 characters and a memory of up to 8,000 characters.",
            ));
        }
        Ok(revision)
    }

    fn is_valid(&self) -> bool {
        !self.title.trim().is_empty()
            && self.title.chars().count() <= MAX_TITLE
            && !self.text.trim().is_empty()
            && self.text.chars().count() <= MAX_TEXT
    }
}

impl Store {
    pub(super) fn open(archive: &Archive) -> Result<Self> {
        let store = match read_json::<Self>(&archive.dir, FILE, MAX_CATALOGUE_BYTES) {
            Ok(store) => store,
            Err(Error::Io(error)) if error.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    version: VERSION,
                    archive_id: archive.catalogue.archive_id,
                    fingerprint: String::new(),
                    memories: Vec::new(),
                });
            }
            Err(error) => return Err(error),
        };
        let mut ids = HashSet::new();
        if store.version != VERSION
            || store.archive_id != archive.catalogue.archive_id
            || store.fingerprint != store.fingerprint()?
            || store.memories.iter().any(|memory| {
                memory.id.is_nil()
                    || !ids.insert(memory.id)
                    || memory.revisions.is_empty()
                    || memory.revisions.iter().any(|revision| !revision.is_valid())
                    || memory
                        .source
                        .as_ref()
                        .is_some_and(|source| !valid_hash(&source.snapshot_id))
            })
        {
            return Err(message("The memory file has a different archive ID, unsupported format or failed integrity check."));
        }
        Ok(store)
    }

    fn fingerprint(&self) -> Result<String> {
        Ok(sync::hash(&serde_json::to_vec(&self.memories)?))
    }

    fn save(&mut self, archive: &Archive) -> Result<()> {
        self.fingerprint = self.fingerprint()?;
        write_json(&archive.dir, FILE, self, MAX_CATALOGUE_BYTES)
    }

    fn current_index(&self, id: Uuid, version: usize) -> Result<usize> {
        self.memories
            .iter()
            .position(|entry| entry.id == id && entry.revisions.len() == version)
            .ok_or_else(|| {
                message("This memory changed or was deleted. Reopen it before trying again.")
            })
    }
}

pub(super) fn accept_suggestion(
    archive: &Archive,
    id: Uuid,
    title: String,
    text: String,
) -> Result<()> {
    let mut store = Store::open(archive)?;
    if store.memories.iter().any(|memory| memory.id == id) {
        return Ok(());
    }
    store.memories.push(Memory {
        id,
        source: None,
        revisions: vec![Revision::new(title, text)?],
    });
    store.save(archive)
}

pub(super) fn verify(archive: &Archive, result: &mut Verification) -> Result<()> {
    match archive.dir.symlink_metadata(FILE) {
        Ok(_) => {
            result.checked += 1;
            if let Err(error) = Store::open(archive) {
                result.failed += 1;
                record_issue(&mut result.issues, "Saved memories", error);
            }
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn keeps_a_conversation_source_and_revision_history_after_moving_the_archive() {
        let fixture = tempfile::tempdir().unwrap();
        let original = Location::create(fixture.path()).unwrap();
        assert_eq!(original.memories("", 0).unwrap().total, 0);
        let export = fixture.path().join("claude-export.json");
        fs::write(
            &export,
            include_str!("../../../../../tests/fixtures/conversations/claude.json"),
        )
        .unwrap();
        original
            .import_conversations(Provider::Claude, &[export])
            .unwrap();
        let conversations = serde_json::to_value(original.conversations(0).unwrap()).unwrap();
        let snapshot = conversations["entries"][0]["id"].as_str().unwrap();
        let id = original
            .save_memory(MemoryDraft::Create {
                title: "Research practice".into(),
                text: "Read the judgment first.".into(),
                source_id: Some(snapshot.into()),
            })
            .unwrap();
        original
            .save_memory(MemoryDraft::Edit {
                id,
                expected_revision: 1,
                title: "Research practice".into(),
                text: "Read and compare both judgments.".into(),
            })
            .unwrap();
        assert!(original
            .save_memory(MemoryDraft::Edit {
                id,
                expected_revision: 1,
                title: "Stale copy".into(),
                text: "This should never replace the revision.".into(),
            })
            .is_err());

        let path = fixture.path().canonicalize().unwrap().join("Moved archive");
        fs::rename(&original.path, &path).unwrap();
        let moved = Location {
            path,
            id: original.id,
        };
        let hits = moved.memories("COMPARE BOTH", 0).unwrap();
        assert_eq!(hits.total, 1);
        assert_eq!(hits.entries[0].id, id);
        assert_eq!(hits.entries[0].revisions, 2);
        assert_eq!(moved.memories("judgment first", 0).unwrap().total, 0);
        let note = moved.memory(id).unwrap();
        assert_eq!(note.revisions[0].text, "Read the judgment first.");
        assert_eq!(note.source.unwrap().snapshot_id, snapshot);
        assert_eq!(
            moved.conversation(snapshot).unwrap().provider,
            Provider::Claude
        );
        let verification = moved.verify().unwrap();
        assert_eq!((verification.checked, verification.failed), (2, 0));

        assert!(moved.delete_memory(id, 1).is_err());
        moved.delete_memory(id, 2).unwrap();
        assert_eq!(moved.memories("", 0).unwrap().total, 0);
        assert!(moved.memory(id).is_err());
        assert!(moved.conversation(snapshot).is_ok());
        assert!(!fs::read_to_string(moved.path.join(FILE))
            .unwrap()
            .contains("judgments"));
    }

    #[test]
    fn rejects_unknown_sources_and_detects_a_damaged_memory_file() {
        let fixture = tempfile::tempdir().unwrap();
        let location = Location::create(fixture.path()).unwrap();
        let draft = |source_id| MemoryDraft::Create {
            title: "Local preference".into(),
            text: "Read the source.".into(),
            source_id,
        };
        assert!(location.save_memory(draft(Some("0".repeat(64)))).is_err());
        assert_eq!(location.memories("", 0).unwrap().total, 0);
        let id = location.save_memory(draft(None)).unwrap();
        let file = location.path.join(FILE);
        let data = fs::read_to_string(&file)
            .unwrap()
            .replace("Read the source.", "Skip the source.");
        fs::write(file, data).unwrap();
        assert_eq!(location.verify().unwrap().failed, 1);
        assert!(location.memory(id).is_err());
        assert!(location.save_memory(draft(None)).is_err());
    }
}
