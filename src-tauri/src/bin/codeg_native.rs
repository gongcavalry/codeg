//! Standalone pure-Rust desktop binary (`codeg-native`) — no WebView, no React.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

fn main() {
    let preset = std::env::var_os("CODEG_DATA_DIR");
    let platform_dir = dirs::data_dir();
    let data_dir: PathBuf = codeg_lib::paths::desktop_data_dir(
        preset.as_deref(),
        platform_dir.as_deref(),
        "app.codeg.1",
    )
    .unwrap_or_else(codeg_lib::paths::codeg_home_dir);

    std::env::set_var("CODEG_DATA_DIR", &data_dir);
    let _log_guard = codeg_lib::logging::init::init_desktop();

    std::thread::spawn(|| {
        let _ = std::panic::catch_unwind(|| {
            codeg_lib::acp::binary_cache::migrate_legacy_root();
            codeg_lib::sweep_acp_binary_trash();
            codeg_lib::sweep_acp_scratch_dirs();
        });
    });

    let auto_smoke_exit_secs = std::env::var("CODEG_SMOKE_EXIT_SECS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|&v| v > 0.0);

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("CodeG1")
            .with_inner_size([1420.0, 920.0])
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };

    eframe::run_native(
        "CodeG1",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(codeg_lib::native_ui::CodegNativeApp::new(
                cc,
                data_dir.clone(),
                auto_smoke_exit_secs,
            )))
        }),
    )
    .expect("eframe native window failed");
}
