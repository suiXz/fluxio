//! The menus of the application behind one button, where the system has no bar for them.

use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::{
    AnyElement, Context, DismissEvent, Entity, FocusHandle, Focusable, MouseButton, OwnedMenuItem,
    Role, SharedString, Subscription, TestSupportExt, Window, anchored, deferred, div, prelude::*,
    px,
};
use rust_i18n::t;

use super::actions::ToggleMenu;
use super::shortcuts::written_for;
use super::theme::skin;
use super::workspace::Workspace;
use super::{icons, shell, zoomed};

const MIN_WIDTH: f32 = 240.0;

/// The menus while they are on screen.
pub(super) struct OpenMenu {
    view: Entity<PopupMenu>,
    /// Where the keyboard was: an entry acts there.
    from: Option<FocusHandle>,
    _closing: Subscription,
}

impl Workspace {
    pub(super) fn on_toggle_menu(
        &mut self,
        _: &ToggleMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_menu(window, cx);
    }

    /// Opens the menus of the application, or closes them.
    fn toggle_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if let Some(open) = self.menu.take() {
            if let Some(from) = open.from {
                from.focus(window, cx);
            }
            self.answer_first(window, cx);
            return;
        }
        let mut menus = cx.get_menus().unwrap_or_default().into_iter();
        // The one named after the application: its entries come last, not one level further.
        let Some(own) = menus.next() else {
            return;
        };
        let from = window.focused(cx);
        let view = PopupMenu::build(window, cx, |menu, window, cx| {
            let menu = menu.min_w(px(MIN_WIDTH));
            // The keyboard goes back there when the menus close.
            let menu = match from.clone() {
                Some(from) => menu.action_context(from),
                None => menu,
            };
            let menu = menus.fold(menu, |menu, next| {
                let from = from.clone();
                menu.submenu(next.name, window, cx, move |menu, window, cx| {
                    fill(menu.min_w(px(MIN_WIDTH)), &next.items, &from, window, cx)
                })
            });
            fill(menu.separator(), &own.items, &from, window, cx)
        });
        let closing = cx.subscribe_in(
            &view,
            window,
            |workspace, _, _: &DismissEvent, window, cx| {
                workspace.menu = None;
                // Once the menus have given the keyboard back.
                cx.defer_in(window, |workspace, window, cx| {
                    workspace.answer_first(window, cx)
                });
                cx.notify();
            },
        );
        view.focus_handle(cx).focus(window, cx);
        self.menu = Some(OpenMenu {
            view,
            from,
            _closing: closing,
        });
    }
}

/// An entry with its keys at the end, as this system writes them.
pub(super) fn named_item(name: impl Into<SharedString>, keys: Option<String>) -> PopupMenuItem {
    let name = name.into();
    let Some(keys) = keys else {
        return PopupMenuItem::new(name);
    };
    let shown = name.clone();
    let entry = PopupMenuItem::element(move |_, _| {
        div()
            .w_full()
            .flex()
            .justify_between()
            .gap_6()
            .child(shown.clone())
            .child(div().opacity(0.6).child(keys.clone()))
    });
    entry.accessibility_label(name)
}

/// Adds the entries of a menu, each with its keys, grey when it has nothing to act on; an entry acts
/// where the keyboard was.
fn fill(
    menu: PopupMenu,
    items: &[OwnedMenuItem],
    from: &Option<FocusHandle>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    items.iter().fold(menu, |menu, item| match item {
        OwnedMenuItem::Separator => menu.separator(),
        OwnedMenuItem::Action { name, action, .. } => {
            let works =
                window.is_action_available(&**action, cx) || cx.is_action_available(&**action);
            let (shown, keys) = (name.clone(), written_for(&**action, cx));
            let entry = named_item(shown, keys);
            // Its action itself would write the keys a second time, as the kit spells them.
            let (action, from) = (action.boxed_clone(), from.clone());
            let entry = entry.on_click(move |_, window, cx| {
                if let Some(from) = &from {
                    from.focus(window, cx);
                }
                window.dispatch_action(action.boxed_clone(), cx);
            });
            menu.item(entry.disabled(!works))
        }
        OwnedMenuItem::Submenu(_) | OwnedMenuItem::SystemMenu(_) => menu,
    })
}

/// The button of the menus, with what it opens; it lies on the color of the tabs, if any.
pub(super) fn button(
    workspace: &Workspace,
    has_tabs: bool,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let header = shell::header(cx);
    let (quiet, hover) = match has_tabs {
        true => (header.quiet, header.hover),
        false => (shell::quiet_text(cx), cx.theme().list_hover),
    };
    let button = div()
        .id("app-menu")
        .test_support()
        .role(Role::Button)
        .aria_label(t!("menu.button"))
        .occlude()
        .h(zoomed(28.))
        .px_2()
        .flex()
        .items_center()
        .rounded(zoomed(skin(cx).row_radius))
        .text_color(quiet)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .when(workspace.menu.is_some(), |button| button.bg(hover))
        // On the press: a click ends after the press has closed the menus.
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|workspace, _, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                workspace.toggle_menu(window, cx);
            }),
        )
        .child(Icon::new(icons::MENU).small());
    let menus = workspace.menu.as_ref().map(|menu| {
        let menus = div().occlude().pt_1().child(menu.view.clone());
        deferred(anchored().snap_to_window_with_margin(px(8.)).child(menus))
    });
    div()
        .flex_none()
        .pl(zoomed(skin(cx).gutter))
        .child(button)
        .children(menus)
        .into_any_element()
}
