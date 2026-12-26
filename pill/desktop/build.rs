// The app's commands are named here, so a capability can grant them: `retry`
// (from the page shown when Pill could not start) to that page alone, in
// capabilities/default.json, and the notification commands and `host_proof`
// to the hub's own page in the main window alone, granted at run time for the
// hub's port (`notify::capability`, `host_proof::capability`), and so is
// `media_proxy_info` (`media_proxy::capability`, for the pop-outs too), the
// Finder interop commands (`files_native::capability`, the main window alone),
// the sign-in catcher (`oauth_capture::capability`, the main window alone),
// and the `pill_window_*` commands to the hub's page in the main window and its
// pop-outs (`windows::capability`). The Menu Bar companion's
// (`tray::capabilities`): its settings for the main window alone, reading its
// state, opening the main window, hiding the popover and quitting for the main
// window and the popover. The `pill_workspace_*` commands (which device Pill
// is connected to) are the main window's alone (`workspace::capability`), and
// so are the `pill_updater_*` ones, the app's own update
// (`update::capability`). No other page gets IPC.
fn main() {
    // A build with Rust's static C runtime (`-C target-feature=+crt-static`)
    // links the whole of it, UCRT included: tauri-build's own static
    // vcruntime (which keeps the UCRT a DLL) would leave neither UCRT linked.
    let crt_static = std::env::var("CARGO_CFG_TARGET_FEATURE").is_ok_and(|features| features.split(',').any(|feature| feature == "crt-static"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(tauri_build::WindowsAttributes::new().static_vc_runtime(!crt_static)).app_manifest(tauri_build::AppManifest::new().commands(&[
        "retry",
        "host_proof",
        "media_proxy_info",
        "pill_notify_permission",
        "pill_notify_request_permission",
        "pill_notify_show",
        "pill_notify_dismiss",
        "pill_notify_set_badge",
        "pill_window_is_focused",
        "pill_notify_quick_replies",
        "pill_notify_quick_replies_done",
        "pill_files_reveal",
        "pill_files_open_default",
        "pill_files_stage_drag",
        "pill_files_start_drag",
        "pill_companion_get_state",
        "pill_companion_set_tray",
        "pill_companion_set_close_to_tray",
        "pill_companion_set_hotkey",
        "pill_hotkey_set_recording",
        "pill_hotkey_open_permissions",
        "pill_tray_set_status",
        "pill_tray_open_main",
        "pill_tray_hide",
        "pill_app_quit",
        "pill_window_open",
        "pill_window_focus_main",
        "pill_window_close",
        "pill_window_set_theme",
        "pill_window_list",
        "oauth_capture_start",
        "oauth_capture_cancel",
        "pill_workspace_connect",
        "pill_workspace_disconnect",
        "pill_workspace_use_this_computer",
        "pill_workspace_retry",
        "pill_workspace_rename",
        "pill_updater_get_state",
        "pill_updater_check",
        "pill_updater_download",
        "pill_updater_cancel",
        "pill_updater_restart",
        "pill_updater_set_channel",
    ])))
    .expect("tauri-build");
}
