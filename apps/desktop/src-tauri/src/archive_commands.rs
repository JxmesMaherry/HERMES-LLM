use crate::{
    archive::{self, ImportReport, Status, Verification},
    config,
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
    let location = state.settings().archive;
    on_disk(move || Ok(location.map_or(Status::Unconfigured, archive::Location::status))).await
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
            "Choose a folder or drive for the new HERMES archive"
        } else {
            "Select the existing HERMES archive folder"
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
    let mut settings = state.settings();
    let (updated, status) = on_disk(move || {
        let location = archive::Location::select(&selected, &home, &app_data, create)?;
        settings.archive = Some(location.clone());
        config::save(&app_data, &settings)?;
        Ok((settings, location.status()))
    })
    .await?;
    *state.config.lock().expect("config lock") = updated;
    Ok(Some(status))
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
    let location = state
        .settings()
        .archive
        .ok_or_else(|| message("Create or open an archive first."))?;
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
    on_disk(move || location.import(&files).map(Some)).await
}

#[tauri::command]
pub async fn verify_archive(state: State<'_, AppState>) -> Result<Verification> {
    let _guard = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current operation before verifying the archive."))?;
    let location = state
        .settings()
        .archive
        .ok_or_else(|| message("Create or open an archive first."))?;
    on_disk(move || location.verify()).await
}
