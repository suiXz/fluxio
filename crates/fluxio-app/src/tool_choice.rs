//! Which application shows a diff or a conflict instead of Fluxio.

use fluxio_git::external_tools::{NamedTools, Tool, ToolKind};
use fluxio_git::identity::UserConfig;
use gpui_kit::{App, AppContext, Global};

use crate::git_choice::{current_git, known_gits};
use crate::host::tools::shown_name;
use crate::open_with::known_tools;
use crate::settings::{Settings, change_settings, settings_dir};

/// What the settings of git name, once they were read.
#[derive(Default)]
struct InGit(NamedTools);

impl Global for InGit {}

/// Reads the settings of git in the background; nothing while no git is known.
pub fn read_tools(cx: &mut App) {
    let env = known_gits(cx).env();
    let Some((program, env)) = current_git(cx).zip(env) else {
        return;
    };
    let config = UserConfig {
        program: program.path,
        env,
    };
    let task = cx.background_spawn(async move { config.tools() });
    cx.spawn(async move |cx| {
        let tools = task.await;
        cx.update(|cx| {
            cx.set_global(InGit(tools));
            cx.refresh_windows();
        });
    })
    .detach();
}

/// The tool git is set to use.
fn tool_of_git(kind: ToolKind, cx: &App) -> Option<Tool> {
    let named = &cx.try_global::<InGit>()?.0;
    let key = match kind {
        ToolKind::Diff => named.diff.clone(),
        ToolKind::Merge => named.merge.clone(),
    };
    // The settings of git also say where it is.
    key.map(|key| Tool { key, program: None })
}

/// The tool that git names, then those found on this computer.
pub fn tool_choices(kind: ToolKind, cx: &App) -> Vec<Tool> {
    let mut tools: Vec<_> = tool_of_git(kind, cx).into_iter().collect();
    for tool in known_tools(kind, cx) {
        if !tools.iter().any(|known| known.key == tool.key) {
            tools.push(tool);
        }
    }
    tools
}

/// The tool to use: the one picked in Settings, or the one of git as long as none was.
pub fn current_tool(kind: ToolKind, cx: &App) -> Option<Tool> {
    let settings = Settings::load(&settings_dir(cx));
    let picked = match kind {
        ToolKind::Diff => settings.diff_tool,
        ToolKind::Merge => settings.merge_tool,
    };
    match picked {
        None => tool_of_git(kind, cx),
        Some(key) => {
            let mut tools = tool_choices(kind, cx).into_iter();
            tools.find(|tool| tool.key == key)
        }
    }
}

/// What the user reads for a tool.
pub fn tool_name(tool: &Tool) -> String {
    shown_name(&tool.key).to_owned()
}

/// Saves the tool to use from now on; no name for none.
pub fn change_tool(kind: ToolKind, key: &str, cx: &mut App) {
    let (dir, picked) = (settings_dir(cx), Some(key.to_owned()));
    let change = |settings: &mut Settings| match kind {
        ToolKind::Diff => settings.diff_tool = picked,
        ToolKind::Merge => settings.merge_tool = picked,
    };
    change_settings(&dir, change, cx);
    cx.refresh_windows();
}
