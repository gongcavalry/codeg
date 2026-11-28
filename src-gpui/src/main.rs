//! CodeG1 pure-Rust GPUI desktop entry point.

mod backend_bridge;
mod badges;
mod composer;
mod feed;
mod sidebar;
mod theme;
mod workspace;

use std::path::PathBuf;

use gpui_kit::{AppContext as _, Bounds, Size, WindowBounds, WindowOptions, px, size};

fn main() {
    let preset = std::env::var_os("CODEG_DATA_DIR");
    let platform_dir = dirs::data_dir();
    let data_dir: PathBuf = codeg_lib::paths::desktop_data_dir(
        preset.as_deref(),
        platform_dir.as_deref(),
        "app.codeg.1",
    )
    .unwrap_or_else(codeg_lib::paths::codeg_home_dir);

    // Must run before any worker threads spawn (Rust 2024 requires unsafe).
    unsafe {
        std::env::set_var("CODEG_DATA_DIR", &data_dir);
    }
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

    let prefs = theme::UiPreferences::load(&data_dir);

    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    app.run(move |cx| {
        gpui_kit::init(cx);
        theme::apply_theme(cx, prefs.mode, prefs.font_offset_px);
        workspace::register_keybindings(cx);

        let bounds = Bounds::centered(None, size(px(1380.), px(880.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(Size {
                width: px(920.),
                height: px(600.),
            }),
            titlebar: Some(gpui_kit::TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: Some(gpui_kit::point(px(14.), px(13.))),
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |window, cx| {
            window.set_window_title("Codeg");
            let data_dir = data_dir.clone();
            let prefs = prefs.clone();
            cx.new(|cx| {
                workspace::CodegWorkspace::new(window, cx, data_dir, prefs, auto_smoke_exit_secs)
            })
        })
        .expect("failed to open CodeG1 GPUI window");

        cx.activate(true);
    });
}
