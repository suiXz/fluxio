//! Real shells on real terminals: `sh` here, `cmd` on Windows.

use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use fluxio_terminal::{
    Colors, Key, Modifiers, News, Pick, Rgb, Screen, Shell, Span, Spot, Terminal,
};

const LIMIT: Duration = Duration::from_secs(30);
const RED: Rgb = [200, 0, 0];

fn colors() -> Colors {
    let mut named = [[128; 3]; 16];
    named[1] = RED;
    Colors {
        text: [220; 3],
        background: [10; 3],
        named,
    }
}

struct Tried {
    terminal: Terminal,
    news: Receiver<News>,
    _folder: tempfile::TempDir,
}

/// A shell that reads no file of this computer.
fn plain_shell(folder: &Path) -> Shell {
    let command = match cfg!(windows) {
        true => vec![
            "cmd.exe".into(),
            "/D".into(),
            "/K".into(),
            "prompt $$ ".into(),
        ],
        false => vec!["/bin/sh".into()],
    };
    let env = [("PS1", "$ "), ("LC_ALL", "C.UTF-8")];
    Shell {
        command,
        env: env.map(|(name, value)| (name.into(), value.into())).into(),
        ..Shell::of_user(folder, "en_US.UTF-8")
    }
}

fn start() -> Tried {
    let folder = tempfile::tempdir().unwrap();
    let (say, news) = mpsc::channel();
    let shell = plain_shell(folder.path());
    let terminal = Terminal::start(&shell, (80, 24), colors(), move |said| {
        let _ = say.send(said);
    });
    let tried = Tried {
        terminal: terminal.unwrap(),
        news,
        _folder: folder,
    };
    tried.wait_text(|text| text.iter().any(|row| row.starts_with('$')));
    tried
}

impl Tried {
    fn wait(&self, wanted: impl Fn(&Screen) -> bool) -> Screen {
        let limit = Instant::now() + LIMIT;
        loop {
            let screen = self.terminal.screen();
            if wanted(&screen) {
                return screen;
            }
            assert!(Instant::now() < limit, "still {:#?}", screen.text());
            let _ = self.news.recv_timeout(Duration::from_millis(50));
        }
    }

    fn wait_text(&self, wanted: impl Fn(&[String]) -> bool) -> Screen {
        self.wait(|screen| wanted(&screen.text()))
    }

    fn run(&self, line: &str) {
        self.terminal.type_text(line);
        assert!(self.terminal.press(key("enter")));
    }

    /// Runs a line, then waits for what it writes, alone on its row.
    fn run_until(&self, line: &str, row: &str) -> Screen {
        self.run(line);
        self.wait_text(|text| text.iter().any(|shown| shown == row))
    }

    fn write_file(&self, name: &str, text: &str) {
        std::fs::write(self._folder.path().join(name), text).unwrap();
    }
}

fn key(name: &str) -> Key<'_> {
    held(name, Modifiers::default())
}

fn held(name: &str, held: Modifiers) -> Key<'_> {
    Key { name, held }
}

fn control(name: &str) -> Key<'_> {
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    held(name, control)
}

fn spot(column: usize, row: usize) -> Spot {
    Spot {
        column,
        row,
        right_half: false,
    }
}

fn wait_until(wanted: impl Fn() -> bool) {
    let limit = Instant::now() + LIMIT;
    while !wanted() {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(10));
    }
}

const SHOW: &str = if cfg!(windows) { "type" } else { "cat" };
const SLEEP: &str = if cfg!(windows) {
    "ping -n 30 127.0.0.1"
} else {
    "sleep 30"
};

#[test]
fn a_command_runs_in_the_folder() {
    let tried = start();
    tried.write_file("here.txt", "found it\n");
    let screen = tried.run_until(&format!("{SHOW} here.txt"), "found it");
    assert!(screen.cursor.is_some());
}

#[test]
fn the_shell_of_the_user_has_a_name() {
    let name = Shell::of_user(Path::new("."), "en_US.UTF-8").name();
    assert!(
        !name.is_empty() && !name.contains(['/', '\\', '.']),
        "{name}"
    );
}

#[test]
fn a_running_command_is_seen_and_ctrl_c_stops_it() {
    let tried = start();
    wait_until(|| !tried.terminal.is_busy());
    tried.run(SLEEP);
    wait_until(|| tried.terminal.is_busy());
    assert!(tried.terminal.press(control("c")));
    wait_until(|| !tried.terminal.is_busy());
    assert!(!tried.terminal.has_ended());
}

#[test]
fn leaving_the_shell_is_said() {
    let tried = start();
    tried.run("exit");
    let limit = Instant::now() + LIMIT;
    while tried.news.recv_timeout(LIMIT).unwrap() != News::Ended {
        assert!(Instant::now() < limit);
    }
    assert!(tried.terminal.has_ended());
    assert!(!tried.terminal.is_busy());
}

#[test]
fn a_flood_of_lines_keeps_the_last_ones() {
    let tried = start();
    let lines: String = (1..=100_000).map(|line| format!("line {line}\n")).collect();
    tried.write_file("flood.txt", &lines);
    let started = Instant::now();
    let screen = tried.run_until(&format!("{SHOW} flood.txt"), "line 100000");
    eprintln!("100 000 lines in {:?}", started.elapsed());
    assert_eq!(screen.history, 10_000);

    tried.terminal.scroll(5);
    let up = tried.terminal.screen();
    assert_eq!(up.scrolled, 5);
    assert_eq!(up.cursor, None);
    // Typing comes back to the bottom.
    tried.terminal.type_text("x");
    tried.wait(|screen| screen.scrolled == 0);
}

#[test]
fn a_new_size_reaches_the_screen() {
    let tried = start();
    tried.terminal.resize(100, 10);
    let screen = tried.terminal.screen();
    assert_eq!((screen.columns, screen.rows.len()), (100, 10));
    let (size, row) = match cfg!(windows) {
        true => ("mode con | findstr Columns", "    Columns:        100"),
        false => ("stty size", "10 100"),
    };
    tried.run_until(size, row);
}

#[test]
fn text_is_picked_with_the_mouse() {
    let tried = start();
    tried.write_file("words.txt", "one two three\n");
    let screen = tried.run_until(&format!("{SHOW} words.txt"), "one two three");
    let row = screen.text().iter().position(|row| row == "one two three");
    let row = row.unwrap();

    let terminal = &tried.terminal;
    terminal.start_selection(spot(4, row), Pick::Words);
    assert_eq!(terminal.selected_text().as_deref(), Some("two"));
    terminal.start_selection(spot(0, row), Pick::Letters);
    assert_eq!(terminal.selected_text(), None);
    terminal.move_selection(spot(7, row));
    assert_eq!(terminal.selected_text().as_deref(), Some("one two"));
    let picked = |span: &&Span| span.style.selected;
    let screen = terminal.screen();
    let picked: Vec<&Span> = screen.rows[row].iter().filter(picked).collect();
    assert_eq!(picked[0].text, "one two");
    terminal.select_all();
    assert!(terminal.selected_text().unwrap().contains("one two three"));
    // Typing forgets it.
    terminal.type_text("x");
    assert_eq!(terminal.selected_text(), None);
}

#[cfg(unix)]
mod unix {
    use fluxio_terminal::{Button, Mouse};

    use super::*;

    fn find<'a>(screen: &'a Screen, text: &str) -> &'a Span {
        let mut spans = screen.rows.iter().flatten();
        spans.find(|span| span.text == text).expect("this text")
    }

    #[test]
    fn colors_and_styles_are_kept() {
        let tried = start();
        let line = r"printf '\033[31mred\033[0;1mbold\033[0;38;5;196mcube\033[0;48;2;1;2;3mback\033[0;4mline\033[0m\nend\n'";
        let screen = tried.run_until(line, "end");
        assert_eq!(find(&screen, "red").style.color, RED);
        let bold = find(&screen, "bold").style;
        assert!(bold.bold && bold.color == [220; 3] && bold.background.is_none());
        assert_eq!(find(&screen, "cube").style.color, [255, 0, 0]);
        assert_eq!(find(&screen, "back").style.background, Some([1, 2, 3]));
        assert!(find(&screen, "line").style.underline);
    }

    #[test]
    fn wide_letters_stay_in_their_columns() {
        let tried = start();
        tried.write_file("wide.txt", "é🎉x e\u{301}y\n");
        let screen = tried.run_until("cat wide.txt", "é🎉x e\u{301}y");
        let row = screen
            .rows
            .iter()
            .find(|row| row.iter().any(|span| span.text == "🎉"));
        let places = row
            .unwrap()
            .iter()
            .map(|span| (span.column, span.text.trim_end()));
        let places: Vec<_> = places.collect();
        assert_eq!(
            places,
            [(0, "é"), (1, "🎉"), (3, "x"), (5, "e\u{301}"), (6, "y")]
        );
    }

    #[test]
    fn typed_accents_reach_the_shell() {
        let tried = start();
        tried.run_until("echo 'déjà 🎉' | wc -c | tr -d ' '", "12");
    }

    #[test]
    fn a_paste_of_several_lines_waits_when_the_program_asks() {
        let tried = start();
        tried.write_file("eat.sh", "stty raw -echo\nprintf '\\033[?2004hready'\ndd bs=1 count=15 2>/dev/null | od -c | head -2\nstty sane\n");
        tried.run("sh eat.sh");
        tried.wait_text(|text| text.iter().any(|row| row.contains("ready")));
        tried.terminal.paste("a\n\x1bb");
        let shown = |text: &[String]| text.iter().any(|row| row.contains(r"~   a  \r   b 033"));
        tried.wait_text(shown);
    }

    #[test]
    fn programs_that_ask_get_the_mouse_and_the_wheel() {
        let tried = start();
        assert!(!tried.terminal.mouse(Mouse::Press(Button::Left), spot(2, 3)));
        tried.write_file("mouse.sh", "stty raw -echo\nprintf '\\033[?1000h\\033[?1006hready'\ndd bs=1 count=10 2>/dev/null | od -c\nstty sane\n");
        tried.run("sh mouse.sh");
        tried.wait_text(|text| text.iter().any(|row| row.contains("ready")));
        tried.terminal.wheel(1, spot(2, 3));
        let shown = |text: &[String]| {
            text.iter()
                .any(|row| row.contains("6   4   ;   3   ;   4   M"))
        };
        tried.wait_text(shown);
    }

    #[test]
    fn programs_can_ask_for_the_background() {
        let tried = start();
        tried.write_file("ask.sh", "stty raw -echo\nprintf '\\033]11;?\\007'\ndd bs=1 count=20 2>/dev/null | od -c\nstty sane\n");
        tried.run("sh ask.sh");
        let shown = |text: &[String]| text.iter().any(|row| row.contains("r   g   b   :   0"));
        tried.wait_text(shown);
    }

    #[test]
    fn vim_takes_the_screen_and_gives_it_back() {
        let there = std::process::Command::new("vim").arg("--version").output();
        if there.is_err() {
            return;
        }
        let tried = start();
        tried.write_file("text.txt", "first\nsecond\n");
        tried.run("vim -u NONE -i NONE text.txt");
        // Vim hides the cursor while it draws.
        let screen = tried.wait(|screen| {
            let text = screen.text();
            text[0] == "first" && text[2] == "~" && screen.cursor.is_some()
        });
        assert!(tried.terminal.is_full_screen() && tried.terminal.is_busy());
        assert_eq!(
            screen.cursor.map(|cursor| (cursor.column, cursor.row)),
            Some((0, 0))
        );
        tried.terminal.press(key("down"));
        tried.terminal.type_text("ié🎉");
        tried.terminal.press(key("escape"));
        tried.terminal.type_text(":wq");
        tried.terminal.press(key("enter"));
        wait_until(|| !tried.terminal.is_full_screen());
        tried.run_until("cat text.txt", "é🎉second");
    }

    #[test]
    fn the_shell_ends_with_its_terminal() {
        let tried = start();
        tried.run("echo $$");
        let screen = tried.wait_text(|text| text.iter().any(|row| row.parse::<u32>().is_ok()));
        let id: u32 = screen
            .text()
            .iter()
            .find_map(|row| row.parse().ok())
            .unwrap();
        let there = move || {
            let asked = std::process::Command::new("ps")
                .args(["-p", &id.to_string()])
                .output();
            asked.unwrap().status.success()
        };
        assert!(there());
        drop(tried);
        wait_until(|| !there());
    }
}
