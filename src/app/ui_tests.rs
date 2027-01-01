//! Headless UI tests of chrome flows that used to be verified by hand: a real
//! `AppView` in gpui's test window, actions dispatched and keys simulated, the
//! outcome read back from the view. No pixels are inspected.
//!
//! `paths::data_dir` is a throwaway directory under `cfg(test)`, so the
//! database these open is never a real notebook.

use super::*;
use gpui::{TestAppContext, VisualTestContext};
use gpui_component::Root;

/// Run the UI tests one at a time. They share this process's one throwaway
/// data dir (`paths::data_dir` resolves once), so two opening its database at
/// once can hit "database is locked" — and the app's DB-error dialog then
/// swallows the clicks and keys the test sends.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `main` sets up before the window opens, minus the platform bits
/// (assets, cursors, fonts): the widget library, the keymap, and the globals
/// `AppView::new` reads.
fn boot(cx: &mut TestAppContext) -> (Entity<AppView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::actions::bind_keys(cx);
        let doc_signal = cx.new(|_| DocSignal);
        cx.set_global(GlobalDocSignal(doc_signal));
        cx.set_global(GlobalDraggingTab::default());
        cx.set_global(GlobalDropTarget::default());
        cx.set_global(GlobalAppWindows::default());
        cx.set_global(crate::updater::UpdateState::default());
    });
    let mut app = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new(window, cx));
        app = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app = app.expect("the window builder ran");
    // Actions dispatch along the focused element's path; the app's root div
    // (where the handlers live) is focused once the user interacts, so do it.
    cx.update(|window, cx| {
        let handle = app.read(cx).focus_handle.clone();
        window.focus(&handle, cx);
    });
    cx.run_until_parked();
    (app, cx)
}

fn dialog_open(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| window.has_active_dialog(cx))
}

#[gpui::test]
fn command_palette_opens_closes_and_runs_a_command(cx: &mut TestAppContext) {
    let _serial = serial();
    let (app, cx) = boot(cx);

    // ⌘⇧P's action opens the palette as a dialog…
    cx.dispatch_action(OpenCommandPalette);
    cx.run_until_parked();
    assert!(dialog_open(cx), "the palette should be open");

    // …and Esc on an empty query closes it (the app's own Esc binding must
    // propagate past the note editor while a dialog is up).
    cx.simulate_keystrokes("escape");
    assert!(!dialog_open(cx), "escape should close the palette");

    // Type to filter, Enter to confirm: the dialog closes first, then the
    // command runs — here the Navigate group's "Hide sidebar".
    assert!(!cx.update(|_, cx| app.read(cx).sidebar_collapsed));
    cx.dispatch_action(OpenCommandPalette);
    cx.run_until_parked();
    cx.simulate_input("Hide sidebar");
    cx.simulate_keystrokes("enter");
    assert!(!dialog_open(cx), "confirm should close the palette");
    assert!(
        cx.update(|_, cx| app.read(cx).sidebar_collapsed),
        "the confirmed command should have run"
    );
}

// Finds the tab by its `debug_selector`, which gpui-pre ≥0.3.9 compiles out
// without debug assertions — and the Nix build runs tests in release.
#[cfg(debug_assertions)]
#[gpui::test]
fn five_clicks_on_the_journal_tab_open_the_game(cx: &mut TestAppContext) {
    let _serial = serial();
    let (app, cx) = boot(cx);
    let tab = cx.debug_bounds("tab-0").expect("the Journal tab paints");
    // Four clicks just (re)select the journal…
    for _ in 0..4 {
        cx.simulate_click(tab.center(), gpui::Modifiers::default());
    }
    assert!(cx.update(|_, cx| app.read(cx).game.is_none()));
    // …the fifth opens the arcade. Through a real click, since the counter
    // once sat in a handler gpui-component silently ignored.
    cx.simulate_click(tab.center(), gpui::Modifiers::default());
    assert!(cx.update(|_, cx| app.read(cx).game.is_some()));
}

#[gpui::test]
fn page_outline_scans_headings_and_jumps_to_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let (app, cx) = boot(cx);

    // Seed a page with two headings, then open it so its editor comes up.
    let page_id = cx.update(|_, cx| {
        let page = app.read(cx).db.get_or_create_page("Outline Test").unwrap();
        app.read(cx)
            .db
            .set_page_content(page.id, "# One\n\nbody\n\n## Two\n")
            .unwrap();
        page.id
    });
    cx.update(|window, cx| {
        app.update(cx, |a, cx| a.open_page_id(page_id, window, cx));
    });
    cx.run_until_parked();

    let headings = cx.update(|_, cx| {
        app.read(cx)
            .page_editor
            .as_ref()
            .map(|pe| pe.outline.clone())
            .unwrap_or_default()
    });
    assert_eq!(
        headings.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(),
        ["One", "Two"]
    );

    // The ≡ button flips this page's panel. Pin the settings default first —
    // the data dir is shared across this process's tests, so an earlier test
    // could have left it on.
    cx.update(|_, cx| {
        app.update(cx, |a, cx| a.set_page_outline(false, cx));
        assert!(!app.read(cx).outline_shown(page_id));
        app.update(cx, |a, cx| a.toggle_outline(page_id, cx));
        assert!(app.read(cx).outline_shown(page_id));
    });

    // Jumping to a row enters edit mode with the caret on that heading line
    // (the handler the row's click runs).
    let second = headings[1].offset;
    cx.update(|window, cx| {
        app.update(cx, |a, cx| a.jump_to_outline(1, second, window, cx));
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        let pe = a.page_editor.as_ref().expect("the page editor is open");
        assert!(a.is_page_editing(), "jumping enters edit mode");
        assert_eq!(pe.state.read(cx).cursor(), second);
        assert_eq!(pe.outline_active, Some(1));
        let _ = a.db.delete_page(page_id);
    });
}

// The boot above shares this process's one data dir; keep the "Open tabs"
// sidecar off so `restore_open_tabs` exercises the last-page fallback.
#[gpui::test]
fn relaunch_without_open_tabs_reopens_the_last_viewed_page(cx: &mut TestAppContext) {
    let _serial = serial();
    let (app, cx) = boot(cx);
    // The data dir is shared by every test in this process: wipe the DB
    // setting AND the in-memory recent list (loaded by `AppView::new`) so a
    // preceding test's page can't leak into the CSV this test asserts on.
    cx.update(|_, cx| {
        app.update(cx, |a, _cx| {
            let _ = a.db.set_setting("recent_pages", "");
            a.recent_pages.clear();
            crate::paths::clear_open_tabs();
        });
    });

    // View two pages: A first, then B — B is now the most recently viewed.
    let (a_id, b_id) = cx.update(|_, cx| {
        let a = app.read(cx).db.get_or_create_page("Relaunch A").unwrap();
        let b = app.read(cx).db.get_or_create_page("Relaunch B").unwrap();
        (a.id, b.id)
    });
    cx.update(|window, cx| {
        app.update(cx, |a, cx| {
            a.open_page_id(a_id, window, cx);
            a.open_page_id(b_id, window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(
            a.db.get_setting("recent_pages"),
            Some(format!("{b_id},{a_id}")),
            "the last-viewed page leads the recent list"
        );
    });

    // Simulate the relaunch: a fresh view restores its tabs with the sidecar
    // cleared, exactly like `main::open_main_window` does.
    let mut app2 = None;
    let (_root2, _) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| AppView::new(window, cx));
        view.update(cx, |this, cx| this.restore_open_tabs(None, window, cx));
        app2 = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app2 = app2.expect("the window builder ran");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app2.read(cx);
        assert_eq!(a.active, 1, "the last-viewed page is the active tab");
        assert!(matches!(
            a.tabs[a.active].kind,
            TabKind::Page(id) if id == b_id
        ));
        for id in [a_id, b_id] {
            let _ = a.db.delete_page(id);
        }
        // Leave the shared data dir as the other tests found it.
        let _ = a.db.set_setting("recent_pages", "");
    });
}
