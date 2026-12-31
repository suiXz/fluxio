//! Shortcuts, written once for every system: `secondary` is ⌘ on a Mac, Ctrl elsewhere.

use gpui_kit::{
    Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke, Modifiers, OperatingSystem,
};
use rust_i18n::t;

/// The shortcut of an action, everywhere or in a key context.
pub fn shortcut(keys: &str, action: impl Action, context: Option<&str>, cx: &App) -> KeyBinding {
    let context = context.map(|context| {
        let context = KeyBindingContextPredicate::parse(context);
        context.expect("a valid key context").into()
    });
    KeyBinding::load(keys, Box::new(action), context, false, None, cx).expect("valid keys")
}

/// The main shortcut of an action, as this system writes it.
pub fn written_for(action: &dyn Action, cx: &App) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let main = keymap.bindings_for_action(action).next()?;
    let keys = main.keystrokes().first()?;
    Some(spelled(*keys.modifiers(), keys.key(), cx))
}

/// The same at one place, as the key context that names it; everywhere without one.
pub fn written_in(action: &dyn Action, place: Option<&str>, cx: &App) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let mut bindings = keymap.bindings_for_action(action);
    let main = bindings.find(|binding| {
        let bound = binding.predicate().map(|place| place.to_string());
        bound.as_deref() == place
    })?;
    let keys = main.keystrokes().first()?;
    Some(spelled(*keys.modifiers(), keys.key(), cx))
}

/// Keys as this system writes them: `⇧⌘O` on a Mac, `Ctrl+Shift+O` elsewhere.
pub fn written(keys: &str, cx: &App) -> String {
    let keys = Keystroke::parse_with_os(keys, cx.platform_info().os).expect("valid keys");
    spelled(keys.modifiers, &keys.key, cx)
}

/// The key held to add to a choice, as this system writes it.
pub fn adding_key(cx: &App) -> String {
    let held = spelled(Modifiers::secondary_key(cx), "", cx);
    held.trim_end_matches('+').to_owned()
}

fn spelled(held: Modifiers, key: &str, cx: &App) -> String {
    let key = match key {
        "enter" => "↵".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "escape" => t!("keys.escape").into_owned(),
        "tab" => "Tab".to_owned(),
        key => key.to_uppercase(),
    };
    let shift = t!("keys.shift");
    let (names, between) = match cx.platform_info().os {
        OperatingSystem::Mac => (["⌃", "⌥", "⇧", "⌘"], ""),
        OperatingSystem::Windows => (["Ctrl", "Alt", &shift, "Win"], "+"),
        _ => (["Ctrl", "Alt", &shift, "Super"], "+"),
    };
    let held = [held.control, held.alt, held.shift, held.platform];
    let held = names.into_iter().zip(held).filter(|(_, held)| *held);
    let held = held.map(|(name, _)| name);
    held.chain([key.as_str()]).collect::<Vec<_>>().join(between)
}
