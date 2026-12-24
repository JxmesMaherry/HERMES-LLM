use crate::{
    archive::{Location, Status},
    backup::{self, SetupStatus},
    error::{message, Result},
    tailscale, AppState,
};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

enum Selection {
    Folder,
    Key,
    SaveKey,
}

async fn pick(app: &AppHandle, title: &str, kind: Selection) -> Result<Option<PathBuf>> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let dialog = app.dialog().file().set_title(title);
    let show = move |value| {
        let _ = sender.send(value);
    };
    match kind {
        Selection::Folder => dialog.pick_folder(show),
        Selection::Key => dialog.pick_file(show),
        Selection::SaveKey => dialog
            .set_file_name("Anamnesis-Archive-Recovery.key")
            .save_file(show),
    }
    receiver
        .await
        .map_err(|_| message("The file dialog closed unexpectedly."))?
        .map(|path| {
            path.into_path()
                .map_err(|_| message("Choose a file or folder on a local drive."))
        })
        .transpose()
}

fn home(app: &AppHandle) -> Result<PathBuf> {
    app.path()
        .home_dir()
        .map_err(|_| message("Could not find your Mac home folder."))
}

fn installed_for_background() -> Result<()> {
    let executable = std::env::current_exe()?;
    if executable.starts_with("/Volumes")
        || executable
            .components()
            .any(|part| part.as_os_str() == "AppTranslocation")
    {
        return Err(message("Drag Anamnesis to Applications, then open that copy to set up the background services."));
    }
    Ok(())
}

async fn run_on_disk<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|_| message("The setup operation was interrupted."))?
}

#[tauri::command]
pub async fn setup_backup_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<SetupStatus>> {
    let home = home(&app)?;
    let root = state.root.clone();
    run_on_disk(move || backup::setup_status(&home, &root)).await
}

#[tauri::command]
pub async fn setup_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    existing: bool,
) -> Result<Option<SetupStatus>> {
    installed_for_background()?;
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current archive operation."))?;
    let prompt = if existing {
        "Select the existing Anamnesis backup repository"
    } else {
        "Choose a folder on a separate backup drive"
    };
    let Some(folder) = pick(&app, prompt, Selection::Folder).await? else {
        return Ok(None);
    };
    let (repository, key) = if existing {
        let Some(key) = pick(
            &app,
            "Choose the Anamnesis recovery key file",
            Selection::Key,
        )
        .await?
        else {
            return Ok(None);
        };
        (folder, Some(key))
    } else {
        (folder.join("Anamnesis-Archive-Repository"), None)
    };
    let home = home(&app)?;
    let root = state.root.clone();
    run_on_disk(move || {
        backup::enable(&home, &root, &repository, key.as_deref())?;
        backup::setup_status(&home, &root)
    })
    .await
}

#[tauri::command]
pub async fn setup_resume_backup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<SetupStatus>> {
    installed_for_background()?;
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current archive operation."))?;
    let home = home(&app)?;
    let root = state.root.clone();
    run_on_disk(move || {
        backup::resume(&home, &root)?;
        backup::setup_status(&home, &root)
    })
    .await
}

#[tauri::command]
pub async fn setup_export_key(app: AppHandle, state: State<'_, AppState>) -> Result<bool> {
    let Some(path) = pick(
        &app,
        "Save a private copy of your recovery key",
        Selection::SaveKey,
    )
    .await?
    else {
        return Ok(false);
    };
    let root = state.root.clone();
    run_on_disk(move || backup::export_recovery_key(&root, &path)).await?;
    Ok(true)
}

#[tauri::command]
pub async fn setup_restore_archive(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Status>> {
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current archive operation."))?;
    let Some(repository) = pick(
        &app,
        "Select the Anamnesis backup repository",
        Selection::Folder,
    )
    .await?
    else {
        return Ok(None);
    };
    let Some(key) = pick(
        &app,
        "Choose the Anamnesis recovery key file",
        Selection::Key,
    )
    .await?
    else {
        return Ok(None);
    };
    let Some(target) = pick(
        &app,
        "Choose a folder on the replacement archive drive",
        Selection::Folder,
    )
    .await?
    else {
        return Ok(None);
    };
    let home = home(&app)?;
    let root = state.root.clone();
    run_on_disk(move || {
        let folder = backup::restore_latest(&root, &repository, &key, &target)?;
        let location = Location::select(&folder, &home, &root, false)?;
        location.save(&root)?;
        Ok(Some(location.status()))
    })
    .await
}

#[tauri::command]
pub async fn setup_tailscale_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<tailscale::Status> {
    tailscale::status(&home(&app)?, &state.root, &state.client).await
}

#[tauri::command]
pub async fn setup_enable_tailscale(
    app: AppHandle,
    state: State<'_, AppState>,
    model: String,
    owner: String,
) -> Result<String> {
    installed_for_background()?;
    let _operation = state
        .operation
        .try_lock()
        .map_err(|_| message("Wait for the current archive operation."))?;
    crate::archive_chat::check_local_setup_model(&state.client, &model).await?;
    tailscale::enable(
        home(&app)?,
        state.root.clone(),
        &state.client,
        model,
        &owner,
    )
    .await
}
