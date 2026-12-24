use crate::{
    archive::{ImportReport, Location, Status, Verification},
    error::{message, Result},
    AppState,
};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

async fn on_disk<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| message("The archive operation was interrupted."))?
}

#[tauri::command]
pub async fn archive_status(state: State<'_, AppState>) -> Result<Status> {
    let app_data = state.root.clone();
    on_disk(move || Ok(Location::load(&app_data)?.map_or(Status::Unconfigured, Location::status)))
        .await
}

#[tauri::command]
pub async fn choose_archive(
    app: AppHandle,
    state: State<'_, AppState>,
    create: bool,
) -> Result<Option<Status>> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current operation before changing the archive."))?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(if create {
            "Choose a folder or drive for the new Anamnesis archive"
        } else {
            "Select the existing Anamnesis archive folder"
        })
        .pick_folder(move |selected| {
            let _ = sender.send(selected);
        });
    let Some(selected) = receiver
        .await
        .map_err(|_| message("The archive folder picker closed unexpectedly."))?
    else {
        return Ok(None);
    };
    let selected = selected
        .into_path()
        .map_err(|_| message("Select a local or directly attached archive folder."))?;
    let home = app
        .path()
        .home_dir()
        .map_err(|_| message("Cannot locate your home directory."))?;
    let app_data = state.root.clone();
    on_disk(move || {
        let location = Location::select(&selected, &home, &app_data, create)?;
        location.save(&app_data)?;
        Ok(Some(location.status()))
    })
    .await
}

#[tauri::command]
pub async fn import_archive_files(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<ImportReport>> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current operation before importing documents."))?;
    let app_data = state.root.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Choose original documents to copy into your archive")
        .add_filter("Documents", &["pdf", "txt", "md", "markdown"])
        .pick_files(move |selected| {
            let _ = sender.send(selected);
        });
    let Some(selected) = receiver
        .await
        .map_err(|_| message("The document picker closed unexpectedly."))?
    else {
        return Ok(None);
    };
    let files = selected
        .into_iter()
        .map(|file| {
            file.into_path()
                .map_err(|_| message("Select local files for the archive."))
        })
        .collect::<Result<Vec<PathBuf>>>()?;
    on_disk(move || {
        let location = Location::load(&app_data)?
            .ok_or_else(|| message("Create or open an archive first."))?;
        location.import(&files).map(Some)
    })
    .await
}

#[tauri::command]
pub async fn verify_archive(state: State<'_, AppState>) -> Result<Verification> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current operation before verifying the archive."))?;
    let app_data = state.root.clone();
    on_disk(move || {
        let location = Location::load(&app_data)?
            .ok_or_else(|| message("Create or open an archive first."))?;
        location.verify()
    })
    .await
}

#[tauri::command]
pub async fn import_archive_conversations(
    app: AppHandle,
    state: State<'_, AppState>,
    provider: crate::conversation_import::Provider,
) -> Result<Option<crate::archive::ConversationReport>> {
    use crate::conversation_import::Provider;
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current archive operation before importing."))?;
    let app_data = state.root.clone();
    let title = match provider {
        Provider::Chatgpt => "Select a ChatGPT export ZIP or conversation JSON files",
        Provider::Claude => "Select a Claude export ZIP or conversation JSON files",
    };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(title)
        .add_filter("Conversation exports", &["zip", "json"])
        .pick_files(move |selected| {
            let _ = sender.send(selected);
        });
    let Some(selected) = receiver
        .await
        .map_err(|_| message("The export picker closed unexpectedly."))?
    else {
        return Ok(None);
    };
    let paths = selected
        .into_iter()
        .map(|file| {
            file.into_path()
                .map_err(|_| message("Select export files on this Mac."))
        })
        .collect::<Result<Vec<PathBuf>>>()?;
    on_disk(move || {
        let location = Location::load(&app_data)?
            .ok_or_else(|| message("Create or open an archive first."))?;
        location.import_conversations(provider, &paths).map(Some)
    })
    .await
}

#[tauri::command]
pub async fn list_archive_conversations(
    state: State<'_, AppState>,
    page: usize,
) -> Result<crate::archive::ConversationPage> {
    let app_data = state.root.clone();
    on_disk(move || {
        let location = Location::load(&app_data)?
            .ok_or_else(|| message("Create or open an archive first."))?;
        location.conversations(page)
    })
    .await
}

#[tauri::command]
pub async fn read_archive_conversation(
    state: State<'_, AppState>,
    id: String,
) -> Result<crate::conversation_import::Conversation> {
    let app_data = state.root.clone();
    on_disk(move || {
        let location = Location::load(&app_data)?
            .ok_or_else(|| message("Create or open an archive first."))?;
        location.conversation(&id)
    })
    .await
}

async fn with_open_archive<T: Send + 'static>(
    state: &AppState,
    operation: impl FnOnce(Location) -> Result<T> + Send + 'static,
) -> Result<T> {
    let app_data = state.root.clone();
    on_disk(move || {
        let location = Location::load(&app_data)?
            .ok_or_else(|| message("Create or open an archive first."))?;
        operation(location)
    })
    .await
}

#[tauri::command]
pub async fn list_archive_memories(
    state: State<'_, AppState>,
    query: String,
    page: usize,
) -> Result<crate::archive::MemoryPage> {
    with_open_archive(&state, move |location| location.memories(&query, page)).await
}

#[tauri::command]
pub async fn read_archive_memory(
    state: State<'_, AppState>,
    id: uuid::Uuid,
) -> Result<crate::archive::Memory> {
    with_open_archive(&state, move |location| location.memory(id)).await
}

#[tauri::command]
pub async fn save_archive_memory(
    state: State<'_, AppState>,
    draft: crate::archive::MemoryDraft,
) -> Result<uuid::Uuid> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current archive operation before saving."))?;
    with_open_archive(&state, move |location| location.save_memory(draft)).await
}

#[tauri::command]
pub async fn delete_archive_memory(
    state: State<'_, AppState>,
    id: uuid::Uuid,
    expected_revision: usize,
) -> Result<()> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current archive operation before deleting."))?;
    with_open_archive(&state, move |location| {
        location.delete_memory(id, expected_revision)
    })
    .await
}

#[tauri::command]
pub async fn archive_sharing(
    state: State<'_, AppState>,
    archive_id: uuid::Uuid,
) -> Result<crate::archive::SharingStatus> {
    with_open_archive(&state, move |location| location.sharing(archive_id)).await
}

#[tauri::command]
pub async fn prepare_archive_sharing(
    state: State<'_, AppState>,
    archive_id: uuid::Uuid,
) -> Result<()> {
    with_open_archive(&state, move |location| location.prepare_sharing(archive_id)).await
}

#[tauri::command]
pub async fn approve_archive_passage(
    state: State<'_, AppState>,
    archive_id: uuid::Uuid,
    title: String,
    text: String,
) -> Result<()> {
    with_open_archive(&state, move |location| {
        location.approve_passage(archive_id, title, text)
    })
    .await
}

#[tauri::command]
pub async fn revoke_archive_passage(
    state: State<'_, AppState>,
    archive_id: uuid::Uuid,
    id: uuid::Uuid,
) -> Result<()> {
    with_open_archive(&state, move |location| {
        location.revoke_passage(archive_id, id)
    })
    .await
}

#[tauri::command]
pub async fn resolve_archive_suggestion(
    state: State<'_, AppState>,
    archive_id: uuid::Uuid,
    id: uuid::Uuid,
    decision: crate::archive::SuggestionDecision,
) -> Result<()> {
    with_open_archive(&state, move |location| {
        location.resolve_suggestion(archive_id, id, decision)
    })
    .await
}
