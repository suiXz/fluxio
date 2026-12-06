use std::rc::Rc;

use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, v_virtual_list};
use gpui_kit::{
    AnyElement, Context, ElementId, FontWeight, TestSupportExt, Window, div, prelude::*, px, size,
};

use super::repo_view::RepoView;
use crate::model::ref_tree::{PanelRow, section_label, section_title};

const INDENT: f32 = 12.0;
const ROW: f32 = 24.0;

pub fn render(view: &mut RepoView, _: &mut Window, cx: &mut Context<RepoView>) -> AnyElement {
    let rows = view.refs_rows(cx);
    let sizes = Rc::new(vec![size(px(1.), px(ROW)); rows.len()]);
    let list = v_virtual_list(
        cx.entity(),
        "refs-rows",
        sizes,
        move |view, range, _, cx| {
            let rows = view.cached_refs_rows();
            range.map(|i| render_row(&rows[i], cx)).collect()
        },
    )
    .flex_1();

    div()
        .id("refs-panel")
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .bg(cx.theme().sidebar)
        .child(
            div()
                .p_2()
                .child(Input::new(&view.refs_filter).id("refs-filter")),
        )
        .child(list)
        .into_any_element()
}

fn render_row(row: &PanelRow, cx: &mut Context<RepoView>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    match row {
        PanelRow::Section {
            kind,
            count,
            collapsed,
        } => {
            let label = section_label(*kind);
            let kind = *kind;
            div()
                .id(ElementId::Name(
                    format!("section:{}", section_title(kind)).into(),
                ))
                .test_support()
                .aria_label(format!("{label} {count}"))
                .h(px(ROW))
                .w_full()
                .px_2()
                .flex()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(muted)
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_section(kind, cx)))
                .child(format!(
                    "{} {}",
                    if *collapsed { "▸" } else { "▾" },
                    label.to_uppercase()
                ))
                .child(count.to_string())
                .into_any_element()
        }
        PanelRow::Folder {
            key,
            name,
            depth,
            expanded,
        } => {
            let toggled = key.clone();
            line(ElementId::Name(format!("folder:{key}").into()), *depth)
                .on_click(cx.listener(move |view, _, _, cx| view.toggle_folder(&toggled, cx)))
                .child(format!("{} {name}", if *expanded { "▾" } else { "▸" }))
                .into_any_element()
        }
        PanelRow::Leaf {
            git_ref,
            name,
            depth,
            is_head,
        } => {
            let target = git_ref.clone();
            let label = if *is_head {
                format!("✓ {name}")
            } else {
                name.clone()
            };
            line(
                ElementId::Name(format!("ref:{}", git_ref.name).into()),
                *depth,
            )
            .test_support()
            .aria_label(git_ref.name.clone())
            .when(*is_head, |row| row.font_weight(FontWeight::BOLD))
            .on_click(cx.listener(move |view, _, window, cx| view.reveal_ref(&target, window, cx)))
            .child(label)
            .into_any_element()
        }
    }
}

fn line(id: ElementId, depth: usize) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .h(px(ROW))
        .pl(px(8.0 + INDENT * depth as f32))
        .pr_2()
        .flex()
        .items_center()
        .text_sm()
        .truncate()
}
