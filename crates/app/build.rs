use tauri_build::{AppManifest, Attributes};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let commands = AppManifest::new().commands(&["available_update", "check_for_updates"]);
    tauri_build::try_build(Attributes::new().app_manifest(commands))?;
    Ok(())
}
