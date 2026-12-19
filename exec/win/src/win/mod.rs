//! Windows implementations of every tool in spec/tools.json.

pub mod apps;
pub mod audio;
pub mod browser;
pub mod capture;
pub mod display;
pub mod files;
pub mod input;
pub mod media_info;
pub mod pointer;
pub mod radios;
pub mod settings;
pub mod sys;
pub mod taskbar;
pub mod uia;
pub mod wm;

use crate::result::{ToolError, ToolResult};
use crate::tools::Args;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

pub fn process_init() {
    unsafe {
        // physical pixels everywhere: UI Automation, SendInput and capture agree
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    input::install_exit_release();
}

pub fn thread_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub fn thread_exit() {
    unsafe {
        CoUninitialize();
    }
}

pub fn dispatch(name: &str, a: &Args) -> ToolResult {
    match name {
        "app_open" => apps::app_open(a),
        "app_quit" => apps::app_quit(a),
        "app_focus" => apps::app_focus(a),
        "app_hide" => apps::app_hide(a),
        "app_list_running" => apps::app_list_running(a),
        "audio_get_volume" => audio::get_volume(a),
        "audio_set_volume" => audio::set_volume(a),
        "audio_change_volume" => audio::change_volume(a),
        "audio_mute" => audio::mute(a),
        "audio_set_output_device" => audio::set_output_device(a),
        "display_get_brightness" => display::get_brightness(a),
        "display_set_brightness" => display::set_brightness(a),
        "display_change_brightness" => display::change_brightness(a),
        "display_get_dark_mode" => display::get_dark_mode(a),
        "display_set_dark_mode" => display::set_dark_mode(a),
        "display_set_night_light" => display::set_night_light(a),
        "system_get_toggle" => radios::system_get_toggle(a),
        "system_toggle" => radios::system_toggle(a),
        "system_lock" => settings::system_lock(a),
        "system_sleep" => settings::system_sleep(a),
        "system_screenshot" => capture::system_screenshot(a),
        "settings_open" => settings::settings_open(a),
        "dock_list" => taskbar::dock_list(a),
        "dock_remove" => taskbar::dock_remove(a),
        "dock_add" => taskbar::dock_add(a),
        "window_list" => wm::window_list(a),
        "window_focus" => wm::window_focus(a),
        "window_close" => wm::window_close(a),
        "window_minimize" => wm::window_minimize(a),
        "window_maximize" => wm::window_maximize(a),
        "window_move_to_display" => wm::window_move_to_display(a),
        "browser_tab_list" => browser::tab_list(a),
        "browser_tab_switch" => browser::tab_switch(a),
        "browser_tab_close" => browser::tab_close(a),
        "browser_tab_new" => browser::tab_new(a),
        "browser_open_url" => browser::open_url(a),
        "browser_reload" => browser::reload(a),
        "media_play_pause" => input::media(a, input::Media::PlayPause),
        "media_next" => input::media(a, input::Media::Next),
        "media_previous" => input::media(a, input::Media::Previous),
        "camera_open" => settings::camera_open(a),
        "file_open" => files::file_open(a),
        "file_reveal" => files::file_reveal(a),
        "file_search" => files::file_search(a),
        "ui_tree" => uia::ui_tree(a),
        "ui_click" => uia::ui_click(a),
        "ui_type" => uia::ui_type(a),
        "ui_key" => input::ui_key(a),
        "ui_scroll" => uia::ui_scroll(a),
        "ui_move" => pointer::ui_move(a),
        "ui_drag" => pointer::ui_drag(a),
        "screen_capture" => capture::screen_capture(a),
        other => Err(ToolError::unsupported(format!("unknown tool {other}"))),
    }
}
