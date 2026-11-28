//! Keyboard intents. Key bindings live in `keymap.rs`.

use gpui::{Action, actions};

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = theme, no_json)]
pub struct SelectTheme {
    pub id: String,
}

/// Note actions from a context menu: they name the note (its id) they act on.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = notes, no_json)]
pub struct RenameNote {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = notes, no_json)]
pub struct TrashNote {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = notes, no_json)]
pub struct RestoreNote {
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = notes, no_json)]
pub struct DeleteNoteForever {
    pub id: String,
}

actions!(trash, [ShowTrash, EmptyTrash]);

actions!(plugins, [ReloadPlugins, OpenPluginsFolder]);

actions!(
    editor,
    [
        MoveLeft,
        MoveRight,
        MoveUp,
        MoveDown,
        MoveWordLeft,
        MoveWordRight,
        MoveLineStart,
        MoveLineEnd,
        MoveDocStart,
        MoveDocEnd,
        PageUp,
        PageDown,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectLineStart,
        SelectLineEnd,
        SelectDocStart,
        SelectDocEnd,
        SelectPageUp,
        SelectPageDown,
        SelectAll,
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        Newline,
        Tab,
        Copy,
        Cut,
        Paste,
        Undo,
        Redo,
        Confirm,
        Cancel,
    ]
);

actions!(
    workspace,
    [
        NewNote,
        CloseTab,
        NextTab,
        PrevTab,
        ToggleSidebar,
        QuickSwitch,
        ToggleMenu,
        DeleteNote,
    ]
);

actions!(view, [ZoomIn, ZoomOut, ZoomReset, ToggleWordWrap]);

actions!(file, [OpenFile, Save, SaveAs]);

actions!(
    protect,
    [ProtectNote, UnprotectNote, LockNote, ChangePassword]
);

actions!(update, [CheckForUpdates, InstallUpdate, DismissUpdate]);
actions!(about, [ShowAbout]);
