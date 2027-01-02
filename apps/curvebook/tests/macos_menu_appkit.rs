//! Main-thread macOS AppKit `NSMenu` verification for [`curvebook::mac_menu::MacNativeMenuHost`].
//!
//! Runs with `harness = false` so `fn main` executes directly on the macOS OS main thread where
//! `NSApplication::sharedApplication` and `muda::Menu::init_for_nsapp` are valid. Verifies
//! top-level `mainMenu()` ordering and `NSApplication::windowsMenu()` registration across normal
//! and fallback menu builds.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> Result<(), String> {
    use curvebook::desktop_host::{DesktopHostConfig, DesktopHostRuntime, DesktopMenuChromeState, DesktopMenuSection, MenuChromeMode};
    use curvebook::mac_menu::{MacNativeMenuHost, NATIVE_MENU_BAR_TITLES, localized_window_submenu_title};
    use curvebook_ui_egui::interaction::ViewportMetrics;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    let mtm = MainThreadMarker::new().ok_or_else(|| String::from("macos_menu_appkit must execute on the macOS AppKit main thread"))?;
    let ns_app = NSApplication::sharedApplication(mtm);

    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { in_window_menus: false, recovery_root: None, ..DesktopHostConfig::default() });
    let wid = rt.open_window(None, ViewportMetrics::default())?;
    rt.window_mut(wid)?.app_mut().host_draws_menu_bar = true;
    let chrome = rt.window(wid)?.chrome_state();

    let mut mac_host = MacNativeMenuHost::new();
    mac_host.attach_to_nsapp_for_windowed_host(&chrome)?;
    if !mac_host.is_installed_for_nsapp() {
        return Err(String::from("MacNativeMenuHost did not mark installed_nsmenu after attach_to_nsapp_for_windowed_host"));
    }

    let main_menu = ns_app.mainMenu().ok_or_else(|| String::from("NSApplication::mainMenu() is None after MacNativeMenuHost install"))?;
    let top_items = main_menu.itemArray().to_vec();
    let observed_titles: Vec<String> =
        top_items.iter().map(|item| item.submenu().map_or_else(|| item.title().to_string(), |sub| sub.title().to_string())).collect();

    let mut expected_titles = Vec::with_capacity(NATIVE_MENU_BAR_TITLES.len() + 1);
    expected_titles.push(String::from("CurveBook"));
    expected_titles.extend(NATIVE_MENU_BAR_TITLES.iter().map(|&t| String::from(t)));
    if observed_titles != expected_titles {
        return Err(format!("NSApplication::mainMenu() top-level order mismatch: expected {expected_titles:?}, got {observed_titles:?}"));
    }

    let window_submenu = top_items
        .iter()
        .filter_map(|item| item.submenu())
        .find(|sub| sub.title().to_string() == "Window")
        .ok_or_else(|| String::from("Window submenu missing from NSApplication::mainMenu()"))?;
    let registered_win_menu =
        ns_app.windowsMenu().ok_or_else(|| String::from("NSApplication::windowsMenu() is None after MacNativeMenuHost install"))?;
    if !std::ptr::eq(&*registered_win_menu, &*window_submenu) {
        return Err(format!(
            "NSApplication::windowsMenu() (`{}`) does not match mainMenu Window submenu (`{}`)",
            registered_win_menu.title(),
            window_submenu.title()
        ));
    }
    let help_submenu = top_items
        .iter()
        .filter_map(|item| item.submenu())
        .find(|sub| sub.title().to_string() == "Help")
        .ok_or_else(|| String::from("Help submenu missing from NSApplication::mainMenu()"))?;
    let registered_help_menu = ns_app.helpMenu().ok_or_else(|| String::from("NSApplication::helpMenu() is None after MacNativeMenuHost install"))?;
    if !std::ptr::eq(&*registered_help_menu, &*help_submenu) {
        return Err(format!(
            "NSApplication::helpMenu() (`{}`) does not match mainMenu Help submenu (`{}`)",
            registered_help_menu.title(),
            help_submenu.title()
        ));
    }

    // Verify fallback branch 2 (synthesizing Window before Help when `menu.window` is absent)
    // still registers `NSApplication::windowsMenu()` under localized titles.
    let de_window_title = localized_window_submenu_title("de");
    let help_only_chrome = DesktopMenuChromeState {
        mode: MenuChromeMode::NativeMenuBar,
        in_window_menus: false,
        menu_bar_visible: false,
        menu_bar_height_pt: 0.0,
        active_menu_key: None,
        locale: String::from("de"),
        sections: vec![DesktopMenuSection {
            menu_key: String::from("menu.help"),
            title: String::from("Hilfe"),
            nodes: Vec::new(),
            items: Vec::new(),
        }],
        dispatched_actions: Vec::new(),
    };
    mac_host.sync_from_chrome(&help_only_chrome)?;
    let de_main_menu = ns_app.mainMenu().ok_or_else(|| String::from("NSApplication::mainMenu() is None after locale rebuild"))?;
    let de_items = de_main_menu.itemArray().to_vec();
    let de_titles: Vec<String> =
        de_items.iter().map(|item| item.submenu().map_or_else(|| item.title().to_string(), |sub| sub.title().to_string())).collect();
    let expected_de = vec![String::from("CurveBook"), String::from(de_window_title), String::from("Hilfe")];
    if de_titles != expected_de {
        return Err(format!("fallback Window-before-Help order mismatch: expected {expected_de:?}, got {de_titles:?}"));
    }
    let de_win_sub = de_items
        .iter()
        .filter_map(|item| item.submenu())
        .find(|sub| sub.title().to_string() == de_window_title)
        .ok_or_else(|| format!("synthesized `{de_window_title}` submenu missing from mainMenu()"))?;
    let de_registered_win = ns_app.windowsMenu().ok_or_else(|| String::from("NSApplication::windowsMenu() is None after fallback rebuild"))?;
    if !std::ptr::eq(&*de_registered_win, &*de_win_sub) {
        return Err(format!("NSApplication::windowsMenu() (`{}`) does not match synthesized `{de_window_title}` submenu", de_registered_win.title()));
    }

    // Verify fallback branch 3 (synthesizing Window at the end when neither Window nor Help exists).
    let empty_chrome = DesktopMenuChromeState {
        mode: MenuChromeMode::NativeMenuBar,
        in_window_menus: false,
        menu_bar_visible: false,
        menu_bar_height_pt: 0.0,
        active_menu_key: None,
        locale: String::from("en"),
        sections: Vec::new(),
        dispatched_actions: Vec::new(),
    };
    mac_host.sync_from_chrome(&empty_chrome)?;
    let empty_main = ns_app.mainMenu().ok_or_else(|| String::from("NSApplication::mainMenu() is None after empty rebuild"))?;
    let empty_items = empty_main.itemArray().to_vec();
    let tail_win_sub = empty_items
        .iter()
        .filter_map(|item| item.submenu())
        .find(|sub| sub.title().to_string() == "Window")
        .ok_or_else(|| String::from("synthesized trailing Window submenu missing from mainMenu()"))?;
    let tail_registered = ns_app.windowsMenu().ok_or_else(|| String::from("NSApplication::windowsMenu() is None after trailing rebuild"))?;
    if !std::ptr::eq(&*tail_registered, &*tail_win_sub) {
        return Err(String::from("NSApplication::windowsMenu() does not match synthesized trailing Window submenu"));
    }

    Ok(())
}
