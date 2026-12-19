use crate::error::{message, Result};
use serde::{Deserialize, Serialize};
use serde_json::{value::RawValue, Value};
use std::{
    collections::HashSet,
    io::{BufReader, Read, Seek},
    path::{Component, Path},
};

pub const MAX_EXPORT_BYTES: u64 = 20 * 1024 * 1024 * 1024;
pub const MAX_RECORD_BYTES: usize = 32 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ZIP_JSON_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Chatgpt,
    Claude,
}

#[derive(Deserialize, Serialize)]
pub struct Conversation {
    pub provider: Provider,
    pub source_id: String,
    pub title: String,
    pub created_at: Option<Value>,
    pub messages: Vec<Message>,
    pub transcript_note: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct Message {
    pub(crate) role: Role,
    pub(crate) text: String,
    created_at: Option<Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Role {
    User,
    Assistant,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub conversation: Conversation,
    source: Value,
}

pub fn visit_export(
    mut file: impl Read + Seek,
    name: &str,
    mut visit: impl FnMut(&str, usize, &RawValue),
) -> Result<()> {
    if name.to_ascii_lowercase().ends_with(".json") {
        return visit_json(&mut file, name, MAX_JSON_BYTES, &mut visit).map(|_| ());
    }
    if !name.to_ascii_lowercase().ends_with(".zip") {
        return Err(message(
            "Select a data export ZIP or conversation JSON file.",
        ));
    }
    let mut zip = zip::ZipArchive::new(BufReader::new(file))
        .map_err(|_| message("This ZIP export could not be opened."))?;
    let mut entries = Vec::new();
    for (index, name) in zip.file_names().enumerate() {
        let Ok(name) = name else { continue };
        let path = Path::new(name.as_ref());
        if !name.contains('\\')
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_conversation_json)
        {
            entries.push((name.into_owned(), index));
        }
    }
    if entries.is_empty() {
        return Err(message(
            "No conversation JSON was found in this ZIP. If it contains another ZIP, open that file or select the extracted conversation JSON files.",
        ));
    }
    if entries.len() > 256 {
        return Err(message("This ZIP contains too many conversation files. Import the extracted JSON files in batches."));
    }
    entries.sort_unstable();
    let mut expanded_bytes = 0u64;
    for (path, index) in entries {
        let mut entry = zip.by_index(index).map_err(|_| {
            message("A conversation file in the ZIP is unreadable or uses unsupported compression.")
        })?;
        if !entry.is_file() {
            return Err(message(
                "An export entry is not a regular conversation file.",
            ));
        }
        let limit = (MAX_ZIP_JSON_BYTES - expanded_bytes).min(MAX_JSON_BYTES);
        if entry.size() > limit {
            return Err(message("This ZIP exceeds the conversation import size limit. Import the extracted JSON files individually."));
        }
        // Only conversation JSON is read. ZIP paths never become archive paths.
        expanded_bytes += visit_json(&mut entry, &path, limit, &mut visit)?;
    }
    Ok(())
}

fn is_conversation_json(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "conversations.json"
        || name
            .strip_prefix("conversations-")
            .and_then(|name| name.strip_suffix(".json"))
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

fn visit_json(
    file: impl Read,
    name: &str,
    limit: u64,
    visit: &mut impl FnMut(&str, usize, &RawValue),
) -> Result<u64> {
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|_| {
        message("A conversation file could not be read or failed its ZIP checksum.")
    })?;
    let size = bytes.len() as u64;
    if size > limit {
        return Err(message(
            "The conversation JSON exceeds the import size limit.",
        ));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let records: Vec<&RawValue> = serde_json::from_slice(bytes).map_err(|error| {
        message(format!(
            "Expected a conversation JSON array. Check the export near line {}.",
            error.line()
        ))
    })?;
    for (index, record) in records.into_iter().enumerate() {
        visit(name, index + 1, record);
    }
    Ok(size)
}

pub fn parse(provider: Provider, raw: &RawValue) -> Result<Snapshot> {
    if raw.get().len() > MAX_RECORD_BYTES {
        return Err(message(
            "This conversation exceeds the per-record size limit.",
        ));
    }
    let mut source: Value = serde_json::from_str(raw.get())?;
    source.sort_all_objects();
    let (id, title, created_at, messages, transcript_note) = match provider {
        Provider::Chatgpt => {
            let id = source["conversation_id"]
                .as_str()
                .or_else(|| source["id"].as_str());
            let mapping = source["mapping"].as_object().ok_or_else(|| {
                message("This record is missing the ChatGPT conversation mapping.")
            })?;
            let (messages, note) = chatgpt_messages(mapping, source["current_node"].as_str());
            (
                id,
                source["title"].as_str(),
                timestamp(&source["create_time"]),
                messages,
                note,
            )
        }
        Provider::Claude => {
            let records = source["chat_messages"]
                .as_array()
                .ok_or_else(|| message("This record is missing Claude's chat messages."))?;
            let messages = records.iter().filter_map(claude_message).collect();
            (
                source["uuid"].as_str(),
                source["name"].as_str(),
                timestamp(&source["created_at"]),
                messages,
                None,
            )
        }
    };
    let source_id = id
        .filter(|id| !id.trim().is_empty() && id.len() <= 256)
        .ok_or_else(|| message("This conversation has no usable provider ID."))?;
    let title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled conversation")
        .chars()
        .take(240)
        .collect();
    Ok(Snapshot {
        conversation: Conversation {
            provider,
            source_id: source_id.into(),
            title,
            created_at,
            messages,
            transcript_note,
        },
        source,
    })
}

fn timestamp(value: &Value) -> Option<Value> {
    match value {
        Value::Number(_) => Some(value.clone()),
        Value::String(value) if value.len() <= 64 => Some(Value::String(value.clone())),
        _ => None,
    }
}

fn chatgpt_messages(
    mapping: &serde_json::Map<String, Value>,
    selected: Option<&str>,
) -> (Vec<Message>, Option<String>) {
    if mapping.is_empty() {
        return (Vec::new(), None);
    }
    fn chain<'a>(
        mapping: &'a serde_json::Map<String, Value>,
        mut node: &'a str,
    ) -> Option<Vec<Message>> {
        let mut seen = HashSet::new();
        let mut messages = Vec::new();
        loop {
            if !seen.insert(node) {
                return None;
            }
            let value = mapping.get(node)?;
            if let Some(message) = chatgpt_message(&value["message"]) {
                messages.push(message);
            }
            match &value["parent"] {
                Value::String(parent) => node = parent,
                Value::Null => break,
                _ => return None,
            }
        }
        messages.reverse();
        Some(messages)
    }
    let head = selected.or_else(|| {
        let parents: HashSet<_> = mapping
            .values()
            .filter_map(|node| node["parent"].as_str())
            .collect();
        let mut leaves = mapping
            .keys()
            .map(String::as_str)
            .filter(|id| !parents.contains(id));
        let leaf = leaves.next()?;
        leaves.next().is_none().then_some(leaf)
    });
    match head.and_then(|node| chain(mapping, node)) {
        Some(messages) => (messages, None),
        None => (Vec::new(), Some("The export did not identify a readable ChatGPT branch. The complete source record is retained in the archive.".into())),
    }
}

fn chatgpt_message(entry: &Value) -> Option<Message> {
    let role = match entry["author"]["role"].as_str()? {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        _ => return None,
    };
    if entry["metadata"]["is_visually_hidden_from_conversation"].as_bool() == Some(true)
        || matches!(entry["recipient"].as_str(), Some(recipient) if recipient != "all")
    {
        return None;
    }
    let text = entry["content"]["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    Some(Message {
        role,
        text: if text.trim().is_empty() {
            "[No text in this message]".into()
        } else {
            text
        },
        created_at: timestamp(&entry["create_time"]),
    })
}

fn claude_message(entry: &Value) -> Option<Message> {
    let role = match entry["sender"].as_str()? {
        "human" | "user" => Role::User,
        "assistant" => Role::Assistant,
        _ => return None,
    };
    let text = entry["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .filter(|text| !text.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let text = if text.is_empty() {
        entry["text"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("[No text in this message]")
            .to_owned()
    } else {
        text
    };
    Some(Message {
        role,
        text,
        created_at: timestamp(&entry["created_at"]),
    })
}
