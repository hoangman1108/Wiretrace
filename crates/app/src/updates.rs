//! Updates the app in place from the latest GitHub release. An update must be signed with the
//! key whose public half is in `tauri.conf.json`.

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogBuilder, MessageDialogButtons, MessageDialogKind,
};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{WINDOW, show_window};

/// Set while a check or an install runs, so a second click cannot start another one.
static BUSY: AtomicBool = AtomicBool::new(false);

/// The version of the update there is, for the hub's page to announce.
#[tauri::command]
pub async fn available_update(app: AppHandle) -> Option<String> {
    match find_update(&app).await {
        Ok(update) => update.map(|update| update.version),
        Err(error) => {
            tracing::warn!("{error:#}");
            None
        }
    }
}

/// [`prompt`], for the hub's page.
#[tauri::command]
pub async fn check_for_updates(app: AppHandle) {
    prompt(&app);
}

/// Checks for an update and asks to install it, or says why there is none.
pub fn prompt(app: &AppHandle) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match find_update(&app).await {
            Ok(Some(update)) => offer(&app, update).await,
            Ok(None) => {
                let version = &app.package_info().version;
                let message = format!("Wiretrace {version} is the latest version.");
                show(&app, "You're up to date", message, MessageDialogKind::Info);
            }
            Err(error) => {
                tracing::warn!("{error:#}");
                let message = format!("{error:#}");
                show(
                    &app,
                    "Update check failed",
                    message,
                    MessageDialogKind::Error,
                );
            }
        }
        BUSY.store(false, Ordering::Release);
    });
}

async fn find_update(app: &AppHandle) -> Result<Option<Update>> {
    let updater = app.updater().context("set up the updater")?;
    updater.check().await.context("check for updates")
}

async fn offer(app: &AppHandle, update: Update) {
    if !confirm(app, &update).await {
        return;
    }
    tracing::info!(version = update.version, "installing the update");
    let installed = update
        .download_and_install(|_, _| {}, || {})
        .await
        .context("install the update");
    match installed {
        Ok(()) => app.request_restart(),
        Err(error) => {
            tracing::warn!("{error:#}");
            let message = format!("{error:#}");
            show(app, "Update failed", message, MessageDialogKind::Error);
        }
    }
}

async fn confirm(app: &AppHandle, update: &Update) -> bool {
    let message = format!(
        "You have {}. Wiretrace will download the update and restart. Recorded sessions are kept.",
        update.current_version
    );
    let (answer, mut answered) = tauri::async_runtime::channel(1);
    let title = format!("Wiretrace {} is available", update.version);
    dialog(app, &title, message)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Install and Restart".to_owned(),
            "Later".to_owned(),
        ))
        .show(move |accepted| {
            if answer.try_send(accepted).is_err() {
                tracing::warn!("the update prompt closed after its check ended");
            }
        });
    answered.recv().await.unwrap_or(false)
}

fn show(app: &AppHandle, title: &str, message: String, kind: MessageDialogKind) {
    dialog(app, title, message).kind(kind).show(|_| {});
}

/// A dialog attached to the app's window, which is brought back first if it was closed.
fn dialog(app: &AppHandle, title: &str, message: String) -> MessageDialogBuilder<Wry> {
    show_window(app);
    let dialog = app.dialog().message(message).title(title);
    match app.get_webview_window(WINDOW) {
        Some(window) => dialog.parent(&window),
        None => dialog,
    }
}
