//! The native macOS app menu bar (File / Edit / Tools / Help).
//!
//! Only macOS gets one: there it lands in the system-wide bar, which is how a
//! Mac app exposes these commands. The ids match the titlebar's `⋯` menu —
//! `lib.rs`'s `on_menu_event` handles both. On GTK/Win32 `set_menu` would draw
//! a bar *inside* the window, stacked above the decorations-less titlebar, so
//! those platforms rely on the titlebar menu alone.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};

pub(crate) fn install(app: &tauri::App) {
    let open_app_data_dir_item = MenuItem::with_id(
        app,
        crate::OPEN_APP_DATA_DIR_MENU_ID,
        "Open App Data Directory",
        true,
        None::<&str>,
    )
    .expect("failed to create menu item");
    let open_workspace_dir_item = MenuItem::with_id(
        app,
        crate::OPEN_WORKSPACE_DIR_MENU_ID,
        "Open Workspace Directory",
        true,
        None::<&str>,
    )
    .expect("failed to create workspace menu item");
    let save_backup_item = MenuItem::with_id(
        app,
        crate::SAVE_BACKUP_MENU_ID,
        "Save Backup...",
        true,
        None::<&str>,
    )
    .expect("failed to create menu item");
    let restore_backup_item = MenuItem::with_id(
        app,
        crate::RESTORE_BACKUP_MENU_ID,
        "Restore Backup...",
        true,
        None::<&str>,
    )
    .expect("failed to create menu item");
    let markdown_edit_item = MenuItem::with_id(
        app,
        crate::MARKDOWN_EDIT_MENU_ID,
        "Markdown Edit...",
        true,
        None::<&str>,
    )
    .expect("failed to create tools menu item");
    let file_menu = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &save_backup_item,
            &restore_backup_item,
            &open_app_data_dir_item,
            &open_workspace_dir_item,
        ],
    )
    .expect("failed to create app menu");
    let tools_menu = Submenu::with_items(app, "Tools", true, &[&markdown_edit_item])
        .expect("failed to create tools menu");

    // Standard Edit menu for copy/paste/select-all keyboard shortcuts
    let edit_menu = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None::<&str>).expect("failed to create undo menu item"),
            &PredefinedMenuItem::redo(app, None::<&str>).expect("failed to create redo menu item"),
            &PredefinedMenuItem::separator(app).expect("failed to create separator"),
            &PredefinedMenuItem::cut(app, None::<&str>).expect("failed to create cut menu item"),
            &PredefinedMenuItem::copy(app, None::<&str>).expect("failed to create copy menu item"),
            &PredefinedMenuItem::paste(app, None::<&str>)
                .expect("failed to create paste menu item"),
            &PredefinedMenuItem::select_all(app, None::<&str>)
                .expect("failed to create select all menu item"),
        ],
    )
    .expect("failed to create edit menu");

    let issue_item = MenuItem::with_id(
        app,
        crate::OPEN_ISSUE_MENU_ID,
        "Report an Issue...",
        true,
        None::<&str>,
    )
    .expect("failed to create issue menu item");
    let help_menu = Submenu::with_items(app, "Help", true, &[&issue_item])
        .expect("failed to create help menu");
    let menu = Menu::with_items(app, &[&file_menu, &edit_menu, &tools_menu, &help_menu])
        .expect("failed to create app menu");
    app.set_menu(menu).expect("failed to set app menu");
}
