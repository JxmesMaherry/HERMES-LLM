#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    #[cfg(target_os = "macos")]
    if hermes_lib::backup::run_cli() || hermes_lib::remote::run_cli() {
        return;
    }
    if !hermes_lib::run_vault_cli() {
        hermes_lib::run();
    }
}
