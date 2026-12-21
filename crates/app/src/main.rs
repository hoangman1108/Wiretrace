//! Wiretrace for macOS: runs the hub in-process and shows its web UI in a window. Closing the
//! window keeps the hub running in the menu bar; Quit stops it.

mod updates;

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, Manager, RunEvent, TitleBarStyle, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry,
};
use tracing_subscriber::EnvFilter;
use wiretrace::hub::{self, DEFAULT_PORT, HubOptions};
use wiretrace::store::DataDir;

const WINDOW: &str = "main";
const CHECK_FOR_UPDATES: &str = "check-for-updates";
const HUB_START_TIMEOUT: Duration = Duration::from_secs(5);

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    let port = std::env::var("WIRETRACE_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_PORT);
    let dir = DataDir::resolve(std::env::var_os("WIRETRACE_DIR").map(PathBuf::from))?;

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            updates::available_update,
            updates::check_for_updates
        ])
        .menu(app_menu)
        .on_menu_event(|app, event| on_menu_event(app, event.id().as_ref()))
        .setup(move |app| {
            start_hub(port, dir);
            wait_for_hub(port)?;
            open_window(app.handle(), port)?;
            add_tray(app.handle())?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .context("start the app")?;
    app.run(|app, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == WINDOW => {
            api.prevent_close();
            if let Some(window) = app.get_webview_window(WINDOW)
                && let Err(error) = window.hide()
            {
                tracing::warn!(%error, "hide the window");
            }
        }
        RunEvent::Reopen { .. } => show_window(app),
        _ => {}
    });
    Ok(())
}

/// Runs the hub on all interfaces so devices on the LAN can reach it. When the port is taken,
/// another hub (such as `bun run hub`) already serves it, and the window shows that one.
fn start_hub(port: u16, dir: DataDir) {
    tauri::async_runtime::spawn(async move {
        let options = HubOptions {
            host: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port,
            dir,
            bonjour: true,
        };
        if let Err(error) = hub::run(options).await {
            tracing::warn!("{error:#}; showing the hub already on port {port}");
        }
    });
}

fn wait_for_hub(port: u16) -> Result<()> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let started = Instant::now();
    while started.elapsed() < HUB_START_TIMEOUT {
        if TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!("no hub answered on port {port} within {HUB_START_TIMEOUT:?}")
}

fn open_window(app: &AppHandle, port: u16) -> Result<()> {
    let url = format!("http://127.0.0.1:{port}/")
        .parse()
        .context("hub URL")?;
    WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(url))
        .title("Wiretrace")
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .inner_size(1280.0, 820.0)
        .min_inner_size(720.0, 480.0)
        .build()
        .context("open the window")?;
    Ok(())
}

/// The default macOS menu, with "Check for Updates…" under "About Wiretrace".
fn app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::default(app)?;
    if let Some(first) = menu.items()?.first().and_then(|item| item.as_submenu()) {
        first.insert(&check_for_updates_item(app)?, 1)?;
    }
    Ok(menu)
}

fn check_for_updates_item(app: &AppHandle) -> tauri::Result<MenuItem<Wry>> {
    MenuItem::with_id(
        app,
        CHECK_FOR_UPDATES,
        "Check for Updates…",
        true,
        None::<&str>,
    )
}

fn on_menu_event(app: &AppHandle, id: &str) {
    match id {
        "open" => show_window(app),
        CHECK_FOR_UPDATES => updates::prompt(app),
        "quit" => app.exit(0),
        _ => {}
    }
}

fn add_tray(app: &AppHandle) -> Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Wiretrace", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &check_for_updates_item(app)?, &quit])?;
    TrayIconBuilder::with_id("tray")
        .icon_templated(Image::from_bytes(include_bytes!("../icons/tray.png"))?)
        .tooltip("Wiretrace")
        .menu(&menu)
        .build(app)?;
    Ok(())
}

fn show_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window(WINDOW) else {
        return;
    };
    if let Err(error) = window.show().and_then(|()| window.set_focus()) {
        tracing::warn!(%error, "show the window");
    }
}
