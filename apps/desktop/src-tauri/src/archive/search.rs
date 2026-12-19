use super::{conversations, memory, Access, Archive, Entry, Location, ORIGINALS};
use crate::{
    conversation_import::Role,
    error::{message, Result},
    sync,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const CHUNK_BYTES: usize = 960;
const OVERLAP_BYTES: usize = 128;
const MAX_ITEM_BYTES: usize = 4 * 1024 * 1024;
const MAX_INDEX_BYTES: usize = 128 * 1024 * 1024;
const MAX_PDF_PAGES: usize = 2_500;
const MAX_PAGE_DECOMPRESSED: usize = 16 * 1024 * 1024;
const MAX_HITS: usize = 6;

#[derive(Clone, Copy, PartialEq, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Document,
    Conversation,
    Memory,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    archive_id: Uuid,
    pub kind: SourceKind,
    id: String,
    part: usize,
    chunk: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Citation {
    pub source: SourceRef,
    pub title: String,
    pub location: String,
    pub excerpt: String,
}

#[derive(Serialize)]
pub struct SourceView {
    pub title: String,
    location: String,
    pub text: String,
    can_open_original: bool,
}

pub struct SearchResult {
    pub citations: Vec<Citation>,
    pub incomplete_items: usize,
}

#[derive(Default)]
pub struct ArchiveIndex(Option<Index>);

struct Index {
    location: Location,
    db: Connection,
    indexed: HashMap<String, Indexed>,
}

#[derive(Clone)]
struct Indexed {
    version: String,
    bytes: usize,
    incomplete: bool,
}

enum Asset<'a> {
    Document(&'a Entry),
    Conversation(&'a conversations::Store, &'a conversations::Entry),
    Memory(&'a memory::Memory),
}

impl Asset<'_> {
    fn id(&self) -> String {
        match self {
            Self::Document(entry) => entry.id.clone(),
            Self::Conversation(_, entry) => entry.id.clone(),
            Self::Memory(note) => note.id.to_string(),
        }
    }

    fn kind(&self) -> SourceKind {
        match self {
            Self::Document(_) => SourceKind::Document,
            Self::Conversation(..) => SourceKind::Conversation,
            Self::Memory(_) => SourceKind::Memory,
        }
    }

    fn key(&self) -> String {
        format!("{:?}:{}", self.kind(), self.id())
    }

    fn title(&self) -> &str {
        match self {
            Self::Document(entry) => &entry.filename,
            Self::Conversation(_, entry) => &entry.title,
            Self::Memory(note) => &note.latest().title,
        }
    }

    fn version(&self) -> String {
        match self {
            Self::Memory(note) => {
                let current = note.latest();
                sync::hash(
                    format!(
                        "{}\0{}\0{}",
                        note.revisions.len(),
                        current.title,
                        current.text
                    )
                    .as_bytes(),
                )
            }
            _ => self.id(),
        }
    }

    fn label(&self, part: usize, chunk: usize) -> String {
        match self {
            Self::Document(entry) if is_pdf(entry) => format!("Page {}", part),
            Self::Document(_) => format!("Passage {}", chunk + 1),
            Self::Conversation(..) => format!("Imported chat · message {}", part),
            Self::Memory(_) => format!("Saved memory · version {}", part),
        }
    }

    fn visit(
        &self,
        archive: &Archive,
        cancel: &CancellationToken,
        mut emit: impl FnMut(usize, &str) -> Result<bool>,
    ) -> Result<bool> {
        match self {
            Self::Document(entry) if is_pdf(entry) => {
                let pdf = pdf(archive, entry)?;
                let pages = pdf.get_pages();
                let mut complete = pages.len() <= MAX_PDF_PAGES;
                for (page, _) in pages.into_iter().take(MAX_PDF_PAGES) {
                    check_cancel(cancel)?;
                    match pdf_page(&pdf, page) {
                        Ok(text) if !text.trim().is_empty() => {
                            if !emit(page as usize, &text)? {
                                return Ok(false);
                            }
                        }
                        _ => complete = false,
                    }
                }
                Ok(complete)
            }
            Self::Document(entry) => emit(0, &text_document(archive, entry)?),
            Self::Conversation(store, entry) => {
                let conversation = store.read_conversation(entry)?;
                for (index, message) in conversation.messages.iter().enumerate() {
                    check_cancel(cancel)?;
                    if message.text == "[No text in this message]" {
                        continue;
                    }
                    let role = match message.role {
                        Role::User => "User",
                        Role::Assistant => "Assistant",
                    };
                    if !emit(index + 1, &format!("{role}: {}", message.text))? {
                        return Ok(false);
                    }
                }
                Ok(conversation.transcript_note.is_none())
            }
            Self::Memory(note) => emit(note.revisions.len(), &note.latest().text),
        }
    }

    fn verify(&self, archive: &Archive) -> Result<()> {
        match self {
            Self::Document(entry) => archive.verify_entry(entry),
            Self::Conversation(store, entry) => store.read_entry(entry).map(|_| ()),
            Self::Memory(_) => Ok(()),
        }
    }

    fn read_part(&self, archive: &Archive, part: usize) -> Result<(String, String)> {
        match self {
            Self::Document(entry) if is_pdf(entry) => {
                let page = u32::try_from(part).map_err(|_| message("Invalid PDF page."))?;
                let document = pdf(archive, entry)?;
                Ok((entry.filename.clone(), pdf_page(&document, page)?))
            }
            Self::Document(entry) if part == 0 => {
                Ok((entry.filename.clone(), text_document(archive, entry)?))
            }
            Self::Conversation(store, entry) => {
                let conversation = store.read_conversation(entry)?;
                let item = part
                    .checked_sub(1)
                    .and_then(|index| conversation.messages.get(index))
                    .ok_or_else(|| message("This conversation message is unavailable."))?;
                let role = match item.role {
                    Role::User => "User",
                    Role::Assistant => "Assistant",
                };
                Ok((entry.title.clone(), format!("{role}: {}", item.text)))
            }
            Self::Memory(note) => {
                let revision = part
                    .checked_sub(1)
                    .and_then(|index| note.revisions.get(index))
                    .ok_or_else(|| message("This memory revision is unavailable."))?;
                Ok((revision.title.clone(), revision.text.clone()))
            }
            _ => Err(message("This source passage is unavailable.")),
        }
    }
}

fn is_pdf(entry: &Entry) -> bool {
    entry.filename.to_ascii_lowercase().ends_with(".pdf")
}

fn pdf(archive: &Archive, entry: &Entry) -> Result<lopdf::Document> {
    let bytes = archive.read_entry(entry)?;
    let doc = lopdf::Document::load_mem(&bytes).map_err(|_| message("Could not read this PDF."))?;
    if doc.is_encrypted() {
        return Err(message("This PDF is password protected."));
    }
    Ok(doc)
}

fn pdf_page(document: &lopdf::Document, page: u32) -> Result<String> {
    document
        .extract_text_with_limit(&[page], MAX_PAGE_DECOMPRESSED)
        .map_err(|_| message("Could not extract the text on this PDF page."))
}

fn text_document(archive: &Archive, entry: &Entry) -> Result<String> {
    let bytes = archive.read_entry(entry)?;
    String::from_utf8(bytes).map_err(|_| message("This document is not Unicode text."))
}

fn assets<'a>(
    archive: &'a Archive,
    chats: &'a Option<conversations::Store>,
    memories: &'a memory::Store,
) -> HashMap<String, Asset<'a>> {
    let originals = archive.catalogue.entries.iter().map(Asset::Document);
    let conversations = chats.iter().flat_map(|store| {
        store
            .catalogue
            .entries
            .iter()
            .map(|entry| Asset::Conversation(store, entry))
    });
    let memories = memories.memories.iter().map(Asset::Memory);
    originals
        .chain(conversations)
        .chain(memories)
        .map(|asset| (asset.key(), asset))
        .collect()
}

fn chunks(text: &str) -> impl Iterator<Item = &str> {
    let mut remaining = text;
    std::iter::from_fn(move || {
        if remaining.is_empty() {
            return None;
        }
        let mut end = remaining.len().min(CHUNK_BYTES);
        while !remaining.is_char_boundary(end) {
            end -= 1;
        }
        let chunk = &remaining[..end];
        if end == remaining.len() {
            remaining = "";
        } else {
            let mut next = end.saturating_sub(OVERLAP_BYTES);
            while !remaining.is_char_boundary(next) {
                next += 1;
            }
            remaining = &remaining[next..];
        }
        Some(chunk)
    })
}

fn query(question: &str) -> String {
    const COMMON: &[&str] = &[
        "is", "it", "or", "of", "to", "on", "we", "me", "be", "in", "do", "the", "and", "are",
        "was", "were", "with", "for", "what", "which", "when", "where", "who", "why", "how",
        "that", "this", "have", "has", "does", "did", "can", "could", "should", "would", "about",
        "please", "from", "archive", "hermes", "tell", "find", "show", "give", "you", "your",
        "our", "all", "not", "its", "into", "there",
    ];
    let mut seen = HashSet::new();
    question
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|term| {
            (term.chars().count() >= 2 || term.bytes().all(|b| b.is_ascii_digit()))
                && !term.is_empty()
        })
        .filter(|term| {
            term.len() <= 64 && !COMMON.contains(&term.as_str()) && seen.insert(term.clone())
        })
        .take(24)
        .map(|term| format!("\"{term}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn check_cancel(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        Err(message("Response cancelled."))
    } else {
        Ok(())
    }
}

impl Location {
    pub fn source(&self, reference: &SourceRef) -> Result<SourceView> {
        let archive = self.source_archive(reference)?;
        let chats = conversations::Store::open(&archive)?;
        let memories = memory::Store::open(&archive)?;
        let inventory = assets(&archive, &chats, &memories);
        let asset = inventory
            .get(&format!("{:?}:{}", reference.kind, reference.id))
            .ok_or_else(|| message("This source is no longer in the open archive."))?;
        let (title, text) = asset.read_part(&archive, reference.part)?;
        let text = chunks(&text)
            .nth(reference.chunk)
            .ok_or_else(|| message("This passage is unavailable."))?
            .to_owned();
        Ok(SourceView {
            title,
            text,
            location: asset.label(reference.part, reference.chunk),
            can_open_original: reference.kind == SourceKind::Document,
        })
    }

    pub fn original_path(&self, reference: &SourceRef) -> Result<PathBuf> {
        let archive = self.source_archive(reference)?;
        if reference.kind != SourceKind::Document {
            return Err(message(
                "Only an archived document can be opened in another app.",
            ));
        }
        let entry = archive
            .catalogue
            .entries
            .iter()
            .find(|entry| entry.id == reference.id)
            .ok_or_else(|| message("This document is no longer in the open archive."))?;
        archive.verify_entry(entry)?;
        let path = self
            .path
            .join(ORIGINALS)
            .join(&entry.id)
            .join(&entry.filename);
        if path.canonicalize()? != path {
            return Err(message(
                "The original document path changed. Reopen the archive and retry.",
            ));
        }
        Ok(path)
    }

    fn source_archive(&self, reference: &SourceRef) -> Result<Archive> {
        if self.id != reference.archive_id {
            return Err(message(
                "Open the archive used for this answer to view its source.",
            ));
        }
        Archive::open(self, Access::Read)
    }
}

impl ArchiveIndex {
    pub fn search(
        &mut self,
        location: &Location,
        question: &str,
        cancel: &CancellationToken,
    ) -> Result<SearchResult> {
        if self
            .0
            .as_ref()
            .is_some_and(|index| index.location != *location)
        {
            self.0 = None;
        }
        let archive = Archive::open(location, Access::Read)?;
        let chats = conversations::Store::open(&archive)?;
        let memories = memory::Store::open(&archive)?;
        let inventory = assets(&archive, &chats, &memories);
        let index = match self.0.as_mut() {
            Some(index) => index,
            None => self.0.insert(Index::new(location.clone())?),
        };
        index.refresh(&archive, &inventory, cancel)?;
        index.rank(&archive, &inventory, question)
    }
}

impl Index {
    fn new(location: Location) -> Result<Self> {
        let db = Connection::open_in_memory()?;
        db.execute_batch("PRAGMA temp_store=MEMORY;
            CREATE VIRTUAL TABLE passages USING fts5(title, body, asset UNINDEXED, part UNINDEXED, chunk UNINDEXED);")?;
        Ok(Self {
            location,
            db,
            indexed: HashMap::new(),
        })
    }

    fn refresh(
        &mut self,
        archive: &Archive,
        inventory: &HashMap<String, Asset<'_>>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let mut indexed = self.indexed.clone();
        let tx = self.db.transaction()?;
        // Revisions and deletions must stop contributing as soon as the next query runs.
        for (key, old) in &self.indexed {
            if inventory
                .get(key)
                .is_none_or(|item| item.version() != old.version)
                || old.incomplete && old.bytes == 0
            {
                tx.execute("DELETE FROM passages WHERE asset=?1", [key])?;
                indexed.remove(key);
            }
        }
        let mut used: usize = indexed.values().map(|entry| entry.bytes).sum();
        let mut ordered: Vec<_> = inventory.iter().collect();
        ordered.sort_by_key(|(key, asset)| {
            (
                match asset.kind() {
                    SourceKind::Memory => 0,
                    SourceKind::Conversation => 1,
                    SourceKind::Document => 2,
                },
                *key,
            )
        });
        let mut insert = tx.prepare(
            "INSERT INTO passages(title, body, asset, part, chunk) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?;
        for (key, asset) in ordered {
            check_cancel(cancel)?;
            if indexed.contains_key(key) {
                continue;
            }
            let limit = MAX_INDEX_BYTES.saturating_sub(used).min(MAX_ITEM_BYTES);
            let mut size = 0;
            let mut db_error = None;
            let extraction = asset.visit(archive, cancel, |part, text| {
                for (offset, excerpt) in chunks(text).enumerate() {
                    if excerpt.trim().is_empty() {
                        continue;
                    }
                    let row_bytes = excerpt.len() + asset.title().len();
                    if size + row_bytes > limit {
                        return Ok(false);
                    }
                    if let Err(error) = insert.execute(params![
                        asset.title(),
                        excerpt,
                        key,
                        part as i64,
                        offset as i64
                    ]) {
                        db_error = Some(error);
                        return Ok(false);
                    }
                    size += row_bytes;
                }
                Ok(true)
            });
            check_cancel(cancel)?;
            if let Some(error) = db_error {
                return Err(error.into());
            }
            used += size;
            indexed.insert(
                key.clone(),
                Indexed {
                    version: asset.version(),
                    bytes: size,
                    incomplete: !matches!(extraction, Ok(true)) || size == 0,
                },
            );
        }
        drop(insert);
        tx.commit()?;
        self.indexed = indexed;
        Ok(())
    }

    fn rank(
        &self,
        archive: &Archive,
        inventory: &HashMap<String, Asset<'_>>,
        question: &str,
    ) -> Result<SearchResult> {
        let mut result = SearchResult {
            citations: Vec::new(),
            incomplete_items: self.indexed.values().filter(|item| item.incomplete).count(),
        };
        let terms = query(question);
        if terms.is_empty() {
            return Ok(result);
        }
        let mut statement = self.db.prepare(
            "WITH matches AS MATERIALIZED (
                SELECT rowid, asset, bm25(passages, 2.0, 1.0) AS score
                FROM passages WHERE passages MATCH ?1
             ), best AS (
                SELECT rowid, score, row_number() OVER (PARTITION BY asset ORDER BY score, rowid) AS rank
                FROM matches
             )
             SELECT passages.asset, passages.part, passages.chunk, passages.body
             FROM best JOIN passages ON passages.rowid = best.rowid
             WHERE best.rank = 1 ORDER BY best.score, best.rowid LIMIT 24"
        )?;
        let mut rows = statement.query([terms])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let asset = &inventory[&key];
            if asset.verify(archive).is_err() {
                result.incomplete_items += 1;
                continue;
            }
            let part = row.get::<_, i64>(1)? as usize;
            let chunk = row.get::<_, i64>(2)? as usize;
            result.citations.push(Citation {
                source: SourceRef {
                    archive_id: archive.catalogue.archive_id,
                    kind: asset.kind(),
                    id: asset.id(),
                    part,
                    chunk,
                },
                title: asset.title().to_owned(),
                location: asset.label(part, chunk),
                excerpt: row.get(3)?,
            });
            if result.citations.len() == MAX_HITS {
                break;
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{archive::MemoryDraft, conversation_import::Provider};
    use lopdf::{
        content::{Content, Operation},
        dictionary, Object, Stream,
    };
    use std::{fs, path::Path};

    fn fixture_pdf(path: &Path) {
        let mut doc = lopdf::Document::with_version("1.5");
        let pages = doc.new_object_id();
        let font = doc.add_object(dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding"});
        let resources = doc.add_object(dictionary! {"Font" => dictionary! {"F1" => font}});
        let mut kids = Vec::new();
        for text in [
            "First page background.",
            "Cerulean ruling: the hearing starts on Friday.",
        ] {
            let content = Content {
                operations: vec![
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), 12.into()]),
                    Operation::new("Td", vec![20.into(), 200.into()]),
                    Operation::new("Tj", vec![Object::string_literal(text)]),
                    Operation::new("ET", vec![]),
                ],
            };
            let stream = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
            let page = doc.add_object(
                dictionary! {"Type" => "Page", "Parent" => pages, "Contents" => stream},
            );
            kids.push(page.into());
        }
        doc.objects.insert(pages, Object::Dictionary(dictionary! {
            "Type" => "Pages", "Count" => 2, "Kids" => kids,
            "Resources" => resources, "MediaBox" => vec![0.into(), 0.into(), 300.into(), 300.into()],
        }));
        let catalogue = doc.add_object(dictionary! {"Type" => "Catalog", "Pages" => pages});
        doc.trailer.set("Root", catalogue);
        doc.save(path).unwrap();
    }

    #[test]
    fn retrieves_all_archive_types_and_resolves_exact_sources() {
        let fixture = tempfile::tempdir().unwrap();
        let location = Location::create(fixture.path()).unwrap();
        let pdf_path = fixture.path().join("ruling.pdf");
        fixture_pdf(&pdf_path);
        let note = fixture.path().join("docket.md");
        fs::write(&note, "Cerulean docket identifier J45.").unwrap();
        location.import(&[pdf_path, note]).unwrap();
        let export = fixture.path().join("conversations.json");
        fs::write(&export, r#"[{"uuid":"cerulean-chat","name":"Case chat","chat_messages":[{"sender":"human","text":"For Cerulean, check the docket first."}]}]"#).unwrap();
        location
            .import_conversations(Provider::Claude, &[export])
            .unwrap();
        let id = location
            .save_memory(MemoryDraft::Create {
                title: "Preparation preference".into(),
                text: "For Cerulean I prepare a timeline before reading briefs.".into(),
                source_id: None,
            })
            .unwrap();
        let mut index = ArchiveIndex::default();
        let cancel = CancellationToken::new();
        let result = index
            .search(&location, "What do I have about Cerulean?", &cancel)
            .unwrap();
        assert_eq!(result.citations.len(), 4);
        assert_eq!(result.incomplete_items, 0);
        let ruling = result
            .citations
            .iter()
            .find(|hit| hit.title == "ruling.pdf")
            .unwrap();
        assert_eq!(ruling.location, "Page 2");
        assert!(location
            .source(&ruling.source)
            .unwrap()
            .text
            .contains("starts on Friday"));
        assert!(location.original_path(&ruling.source).unwrap().is_file());
        let chat = result
            .citations
            .iter()
            .find(|hit| hit.source.kind == SourceKind::Conversation)
            .unwrap();
        assert!(location
            .source(&chat.source)
            .unwrap()
            .text
            .contains("check the docket"));
        let memory = result
            .citations
            .iter()
            .find(|hit| hit.source.kind == SourceKind::Memory)
            .unwrap();
        assert_eq!(memory.location, "Saved memory · version 1");

        location
            .save_memory(MemoryDraft::Edit {
                id,
                expected_revision: 1,
                title: "Preparation preference".into(),
                text: "Start from a fresh chronology.".into(),
            })
            .unwrap();
        assert!(index
            .search(&location, "timeline", &cancel)
            .unwrap()
            .citations
            .is_empty());
        assert!(location
            .source(&memory.source)
            .unwrap()
            .text
            .contains("timeline"));
        assert_eq!(
            index
                .search(&location, "chronology", &cancel)
                .unwrap()
                .citations
                .len(),
            1
        );
        location.delete_memory(id, 2).unwrap();
        assert!(index
            .search(&location, "chronology", &cancel)
            .unwrap()
            .citations
            .is_empty());
        assert!(location.source(&memory.source).is_err());
    }

    #[test]
    fn query_and_chunks_handle_untrusted_text_and_multibyte_boundaries() {
        assert_eq!(
            query(r#"What is "Court*" OR NEAR(art. 12)?"#),
            r#""court" OR "near" OR "art" OR "12""#
        );
        let text = "𐍈déposition ".repeat(500);
        let chunks = chunks(&text).collect::<Vec<_>>();
        assert!(chunks.iter().all(|chunk| chunk.len() <= CHUNK_BYTES));
        assert!(text.ends_with(chunks.last().unwrap()));
    }
}
