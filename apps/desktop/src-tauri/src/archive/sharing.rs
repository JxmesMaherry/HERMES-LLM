use super::{
    memory, open_directory, private_dir, read_json, write_json, Access, Archive, Location,
};
use crate::error::{message, Error, Result};
use cap_std::fs::Dir;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::ErrorKind, path::PathBuf};
use uuid::Uuid;

const DIRECTORY: &str = "Approved";
const PUBLISHED: &str = "Published";
const INBOX: &str = "Inbox";
const CATALOGUE: &str = "catalogue.json";
const VERSION: u32 = 1;
const MAX_CATALOGUE: usize = 4 * 1024 * 1024;
const MAX_ITEMS: usize = 200;
const MAX_INBOX: usize = 200;
const MAX_DRAFT_BYTES: usize = 48 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    version: u32,
    items: Vec<ApprovedPassage>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ApprovedPassage {
    id: Uuid,
    title: String,
    text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Suggestion {
    version: u32,
    id: Uuid,
    title: String,
    text: String,
    submitted_by: String,
    submitted_at: u64,
    approved_source_ids: Vec<Uuid>,
}

#[derive(Serialize)]
pub struct SharingStatus {
    directory: Option<PathBuf>,
    approved: Vec<ApprovedPassage>,
    suggestions: Vec<Suggestion>,
    unreadable: usize,
}

#[cfg(target_os = "macos")]
impl SharingStatus {
    pub(super) fn has_unreadable_items(&self) -> bool {
        self.unreadable > 0
    }
}

struct Projection {
    published: Dir,
    inbox: Dir,
}

impl Location {
    pub fn sharing(&self, expected: Uuid) -> Result<SharingStatus> {
        let archive = self.sharing_archive(expected, Access::Read)?;
        let Some(projection) = Projection::open(&archive)? else {
            return Ok(SharingStatus {
                directory: None,
                approved: Vec::new(),
                suggestions: Vec::new(),
                unreadable: 0,
            });
        };
        let catalogue = projection.catalogue()?;
        let (suggestions, unreadable) = projection.suggestions()?;
        Ok(SharingStatus {
            directory: Some(self.path.join(DIRECTORY)),
            approved: catalogue.items,
            suggestions,
            unreadable,
        })
    }

    pub fn prepare_sharing(&self, expected: Uuid) -> Result<()> {
        let archive = self.sharing_archive(expected, Access::Write)?;
        Projection::prepare(&archive)?;
        Ok(())
    }

    pub fn approve_passage(&self, expected: Uuid, title: String, text: String) -> Result<()> {
        let title = title.trim().to_owned();
        let text = text.trim().to_owned();
        validate_text(&title, &text)?;
        let archive = self.sharing_archive(expected, Access::Write)?;
        let projection = Projection::prepare(&archive)?;
        let mut catalogue = projection.catalogue()?;
        if catalogue
            .items
            .iter()
            .any(|item| item.title == title && item.text == text)
        {
            return Err(message("This copy is already approved for sharing."));
        }
        if catalogue.items.len() >= MAX_ITEMS {
            return Err(message(
                "The approved collection is full. Revoke an existing copy before adding another.",
            ));
        }
        catalogue.items.push(ApprovedPassage {
            id: Uuid::new_v4(),
            title,
            text,
        });
        projection.write_catalogue(&catalogue)
    }

    pub fn revoke_passage(&self, expected: Uuid, id: Uuid) -> Result<()> {
        let archive = self.sharing_archive(expected, Access::Write)?;
        let projection = Projection::require(&archive)?;
        let mut catalogue = projection.catalogue()?;
        catalogue.items.retain(|item| item.id != id);
        projection.write_catalogue(&catalogue)
    }

    pub fn resolve_suggestion(
        &self,
        expected: Uuid,
        id: Uuid,
        decision: SuggestionDecision,
    ) -> Result<()> {
        if id.is_nil() {
            return Err(message("Invalid suggestion ID."));
        }
        let archive = self.sharing_archive(expected, Access::Write)?;
        let projection = Projection::require(&archive)?;
        let name = suggestion_filename(id);
        match decision {
            SuggestionDecision::Accept { title, text } => {
                // Confirm the inbox item exists and is valid. Accepted notes have
                // a stable ID so a failure removing the inbox item is retryable.
                projection.read_suggestion(id)?;
                memory::accept_suggestion(&archive, id, title, text)?;
            }
            SuggestionDecision::Dismiss => {}
        }
        match projection.inbox.remove_file(name) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn sharing_archive(&self, expected: Uuid, access: Access) -> Result<Archive> {
        if self.id != expected {
            return Err(message(
                "The selected archive changed. Reopen sharing in the current archive.",
            ));
        }
        Archive::open(self, access)
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum SuggestionDecision {
    Accept { title: String, text: String },
    Dismiss,
}

impl Projection {
    fn require(archive: &Archive) -> Result<Self> {
        Self::open(archive)?.ok_or_else(|| message("Prepare MCP sharing in the archive first."))
    }

    fn open(archive: &Archive) -> Result<Option<Self>> {
        let shared = match open_directory(&archive.dir, DIRECTORY) {
            Ok(dir) => dir,
            Err(Error::Io(error)) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let published = open_directory(&shared, PUBLISHED)?;
        let inbox = open_directory(&shared, INBOX)?;
        Ok(Some(Self { published, inbox }))
    }

    fn prepare(archive: &Archive) -> Result<Self> {
        let shared = ensure_directory(&archive.dir, DIRECTORY)?;
        let projection = Self {
            published: ensure_directory(&shared, PUBLISHED)?,
            inbox: ensure_directory(&shared, INBOX)?,
        };
        if matches!(projection.published.symlink_metadata(CATALOGUE), Err(error) if error.kind() == ErrorKind::NotFound)
        {
            projection.write_catalogue(&Catalogue {
                version: VERSION,
                items: Vec::new(),
            })?;
        }
        projection.catalogue()?;
        Ok(projection)
    }

    fn catalogue(&self) -> Result<Catalogue> {
        let catalogue: Catalogue = read_json(&self.published, CATALOGUE, MAX_CATALOGUE)?;
        let mut seen = HashSet::new();
        if catalogue.version != VERSION
            || catalogue.items.len() > MAX_ITEMS
            || catalogue.items.iter().any(|item| {
                item.id.is_nil()
                    || !seen.insert(item.id)
                    || validate_text(&item.title, &item.text).is_err()
            })
        {
            return Err(message(
                "The approved projection has an unsupported format.",
            ));
        }
        Ok(catalogue)
    }

    fn write_catalogue(&self, catalogue: &Catalogue) -> Result<()> {
        write_json(&self.published, CATALOGUE, catalogue, MAX_CATALOGUE)
    }

    fn read_suggestion(&self, id: Uuid) -> Result<Suggestion> {
        let suggestion: Suggestion =
            read_json(&self.inbox, &suggestion_filename(id), MAX_DRAFT_BYTES)?;
        if suggestion.version != VERSION
            || suggestion.id != id
            || !matches!(
                suggestion.submitted_by.as_str(),
                "ChatGPT" | "Claude" | "Remote MCP" | "Local MCP"
            )
            || suggestion.approved_source_ids.len() > 5
            || suggestion.approved_source_ids.iter().any(Uuid::is_nil)
        {
            return Err(message("This memory suggestion has an unsupported format."));
        }
        validate_text(&suggestion.title, &suggestion.text)?;
        Ok(suggestion)
    }

    fn suggestions(&self) -> Result<(Vec<Suggestion>, usize)> {
        let mut suggestions = Vec::new();
        let mut unreadable = 0;
        // Give the owner access to valid inbox items even if a file is damaged.
        for entry in self.inbox.entries()?.take(MAX_INBOX + 1) {
            let filename = entry?.file_name();
            let Some(stem) = filename
                .to_str()
                .and_then(|name| name.strip_suffix(".json"))
            else {
                continue;
            };
            if suggestions.len() + unreadable == MAX_INBOX {
                break;
            }
            match Uuid::parse_str(stem)
                .ok()
                .filter(|id| id.to_string() == stem && !id.is_nil())
            {
                Some(id) => match self.read_suggestion(id) {
                    Ok(suggestion) => suggestions.push(suggestion),
                    Err(_) => unreadable += 1,
                },
                None => unreadable += 1,
            }
        }
        suggestions.sort_by_key(|entry| std::cmp::Reverse((entry.submitted_at, entry.id)));
        Ok((suggestions, unreadable))
    }
}

fn suggestion_filename(id: Uuid) -> String {
    format!("{id}.json")
}

fn ensure_directory(parent: &Dir, name: &str) -> Result<Dir> {
    match private_dir(parent, name) {
        Err(Error::Io(error)) if error.kind() == ErrorKind::AlreadyExists => {}
        result => result?,
    }
    open_directory(parent, name)
}

fn validate_text(title: &str, text: &str) -> Result<()> {
    if title.trim().is_empty()
        || title.chars().count() > 160
        || text.trim().is_empty()
        || text.chars().count() > 4000
        || title.chars().any(char::is_control)
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(message(
            "Enter a title of up to 160 characters and text of up to 4,000 characters.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn separates_approved_text_and_requires_review_before_saving_a_memory() {
        let fixture = tempfile::tempdir().unwrap();
        let archive = Location::create(fixture.path()).unwrap();
        let secret = fixture.path().join("private-case.md");
        fs::write(&secret, "Confidential fixture: CASE-PRIVATE-73").unwrap();
        archive.import(&[secret]).unwrap();
        assert!(archive.sharing(archive.id).unwrap().directory.is_none());

        assert!(archive
            .approve_passage(Uuid::new_v4(), "Wrong archive".into(), "Rejected.".into())
            .is_err());
        archive.prepare_sharing(archive.id).unwrap();
        archive
            .approve_passage(
                archive.id,
                "Approved summary".into(),
                "The public hearing is on Friday.".into(),
            )
            .unwrap();
        let state = archive.sharing(archive.id).unwrap();
        assert_eq!(state.approved.len(), 1);
        let approved_id = state.approved[0].id;
        let directory = state.directory.unwrap();
        let published = fs::read_to_string(directory.join(PUBLISHED).join(CATALOGUE)).unwrap();
        assert!(published.contains("The public hearing"));
        assert!(!published.contains("CASE-PRIVATE-73"));
        assert!(!published.contains("private-case.md"));

        let id = Uuid::new_v4();
        let bytes = serde_json::to_vec(&Suggestion {
            version: VERSION,
            id,
            title: "Unreviewed title".into(),
            text: "A draft from Claude.".into(),
            submitted_by: "Claude".into(),
            submitted_at: crate::sync::now(),
            approved_source_ids: vec![approved_id],
        })
        .unwrap();
        let inbox_item = directory.join(INBOX).join(suggestion_filename(id));
        fs::write(&inbox_item, &bytes).unwrap();
        assert_eq!(archive.sharing(archive.id).unwrap().suggestions.len(), 1);
        let private_before = serde_json::to_value(archive.memories("", 0).unwrap()).unwrap();
        assert_eq!(private_before["total"], 0);
        archive
            .resolve_suggestion(
                archive.id,
                id,
                SuggestionDecision::Accept {
                    title: "Owner's wording".into(),
                    text: "Check the date against the public notice.".into(),
                },
            )
            .unwrap();
        let saved = serde_json::to_value(archive.memory(id).unwrap()).unwrap();
        assert_eq!(saved["revisions"][0]["title"], "Owner's wording");
        assert!(archive.sharing(archive.id).unwrap().suggestions.is_empty());
        assert_eq!(
            fs::read_to_string(directory.join(PUBLISHED).join(CATALOGUE)).unwrap(),
            published
        );

        // Replaying a completed inbox file cannot create or replace a note.
        fs::write(inbox_item, bytes).unwrap();
        archive
            .resolve_suggestion(
                archive.id,
                id,
                SuggestionDecision::Accept {
                    title: "Duplicate".into(),
                    text: "Should not replace the accepted memory.".into(),
                },
            )
            .unwrap();
        assert_eq!(
            serde_json::to_value(archive.memory(id).unwrap()).unwrap(),
            saved
        );

        archive.revoke_passage(archive.id, approved_id).unwrap();
        assert!(archive.sharing(archive.id).unwrap().approved.is_empty());
        assert_eq!(archive.verify().unwrap().failed, 0);
    }
}
