use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Processor, Rgb as Asked};
use portable_pty::{Child, ChildKiller, MasterPty, PtySize, native_pty_system};

use crate::screen::wheel_is_arrows;
use crate::{Button, Colors, Cursor, Key, Mouse, Screen, Shell};

/// Lines kept above the screen.
const HISTORY: usize = 10_000;
/// Read at once; the drawing takes its turn between two pieces.
const PIECE: usize = 64 * 1024;
/// Pieces read ahead: a program that writes too fast waits.
const AHEAD: usize = 4;

/// What a terminal says while it lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Its screen changed; said once until the screen is read.
    Changed,
    /// The shell is gone.
    Ended,
}

/// A place on the screen: a cell, and which half of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub column: usize,
    pub row: usize,
    pub right_half: bool,
}

/// How a selection grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Letters,
    Words,
    Lines,
}

/// A shell and its screen. The shell ends with it.
pub struct Terminal {
    term: Arc<FairMutex<Term<Ears>>>,
    ears: Ears,
    pty: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    shell_id: Option<u32>,
    ended: Arc<AtomicBool>,
}

struct Size {
    columns: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// Hears what the screen has to answer.
#[derive(Clone)]
struct Ears {
    to_shell: Sender<Vec<u8>>,
    colors: Arc<Mutex<Colors>>,
    news: Arc<dyn Fn(News) + Send + Sync>,
    /// `Changed` was said, and nobody has looked yet.
    said: Arc<AtomicBool>,
}

impl EventListener for Ears {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => self.send(text.into_bytes()),
            Event::ColorRequest(number, written) => {
                let [r, g, b] = lock(&self.colors).numbered(number);
                self.send(written(Asked { r, g, b }).into_bytes());
            }
            _ => {}
        }
    }
}

impl Ears {
    fn send(&self, bytes: Vec<u8>) {
        // The writer is gone with the shell.
        let _ = self.to_shell.send(bytes);
    }

    fn changed(&self) {
        if !self.said.swap(true, Ordering::AcqRel) {
            (self.news)(News::Changed);
        }
    }
}

impl Terminal {
    /// Starts a shell on a screen of this size; `news` is called from other threads.
    pub fn start(
        shell: &Shell,
        (columns, rows): (usize, usize),
        colors: Colors,
        news: impl Fn(News) + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let pair = native_pty_system()
            .openpty(pty_size(columns, rows))
            .map_err(io::Error::other)?;
        let child = pair.slave.spawn_command(shell.builder());
        let child = child.map_err(io::Error::other)?;
        // Kept open, it would hide the end of the shell.
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(io::Error::other)?;
        let writer = pair.master.take_writer().map_err(io::Error::other)?;

        let (to_shell, written) = mpsc::channel();
        let ears = Ears {
            to_shell,
            colors: Arc::new(Mutex::new(colors)),
            news: Arc::new(news),
            said: Arc::default(),
        };
        let config = Config {
            scrolling_history: HISTORY,
            // A file shown by `cat` could otherwise change the clipboard.
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        let term = Term::new(config, &Size { columns, rows }, ears.clone());
        let term = Arc::new(FairMutex::new(term));
        let terminal = Self {
            term: term.clone(),
            ears: ears.clone(),
            pty: Mutex::new(pair.master),
            killer: Mutex::new(child.clone_killer()),
            shell_id: child.process_id(),
            ended: Arc::default(),
        };
        let (pieces, read) = mpsc::sync_channel(AHEAD);
        thread::spawn(move || read_all(reader, |piece| pieces.send(piece).is_ok()));
        thread::spawn({
            let ears = ears.clone();
            move || show_all(&read, &term, &ears)
        });
        thread::spawn(move || write_all(writer, &written));
        let ended = terminal.ended.clone();
        thread::spawn(move || wait(child, &ended, &ears));
        Ok(terminal)
    }

    /// What it shows now.
    pub fn screen(&self) -> Screen {
        // Before reading: what comes meanwhile is said again.
        self.ears.said.store(false, Ordering::Release);
        let colors = lock(&self.ears.colors).clone();
        Screen::of(&self.term.lock(), &colors)
    }

    pub fn set_colors(&self, colors: Colors) {
        *lock(&self.ears.colors) = colors;
    }

    /// Where the text goes, when it is in view.
    pub fn cursor(&self) -> Option<Cursor> {
        Cursor::of(&self.term.lock())
    }

    /// Fits the screen to its place.
    pub fn resize(&self, columns: usize, rows: usize) {
        let mut term = self.term.lock();
        if (term.columns(), term.screen_lines()) == (columns, rows) {
            return;
        }
        term.resize(Size { columns, rows });
        // The shell may be gone.
        let _ = lock(&self.pty).resize(pty_size(columns, rows));
    }

    /// Text typed by the user.
    pub fn type_text(&self, text: &str) {
        self.answer(text.as_bytes().to_vec());
    }

    /// Presses a key; false when it only types its text.
    pub fn press(&self, key: Key) -> bool {
        let bytes = key.bytes(self.mode());
        let known = bytes.is_some();
        if let Some(bytes) = bytes {
            self.answer(bytes);
        }
        known
    }

    /// Text from the clipboard: the shell is told where it ends, so that no line runs by itself.
    pub fn paste(&self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bytes = match self.mode().contains(TermMode::BRACKETED_PASTE) {
            // An escape inside could say that the paste is over.
            true => format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")),
            false => text,
        };
        self.answer(bytes.into_bytes());
    }

    /// Gives the mouse to the program; false when it did not ask for it.
    pub fn mouse(&self, mouse: Mouse, spot: Spot) -> bool {
        let bytes = mouse.bytes(spot.column, spot.row, self.mode());
        let asked = bytes.is_some();
        if let Some(bytes) = bytes {
            self.ears.send(bytes);
        }
        asked
    }

    /// Turns the wheel, up when positive: in the program, or in the history.
    pub fn wheel(&self, lines: i32, spot: Spot) {
        let mode = self.mode();
        let button = if lines > 0 {
            Button::WheelUp
        } else {
            Button::WheelDown
        };
        for _ in 0..lines.unsigned_abs() {
            if self.mouse(Mouse::Press(button), spot) {
                continue;
            }
            if !wheel_is_arrows(mode) {
                self.scroll(lines);
                break;
            }
            let name = if lines > 0 { "up" } else { "down" };
            let held = Default::default();
            let key = Key { name, held };
            self.ears.send(key.bytes(mode).unwrap_or_default());
        }
    }

    /// Moves in the history, up when positive.
    pub fn scroll(&self, lines: i32) {
        self.term.lock().scroll_display(Scroll::Delta(lines));
        self.ears.changed();
    }

    /// Tells the programs that ask for it whether the keyboard is here.
    pub fn focus(&self, here: bool) {
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            let bytes = if here { b"\x1b[I" } else { b"\x1b[O" };
            self.ears.send(bytes.to_vec());
        }
    }

    pub fn start_selection(&self, spot: Spot, pick: Pick) {
        let kind = match pick {
            Pick::Letters => SelectionType::Simple,
            Pick::Words => SelectionType::Semantic,
            Pick::Lines => SelectionType::Lines,
        };
        let mut term = self.term.lock();
        let (point, side) = place(&term, spot);
        term.selection = Some(Selection::new(kind, point, side));
        drop(term);
        self.ears.changed();
    }

    pub fn move_selection(&self, spot: Spot) {
        let mut term = self.term.lock();
        let (point, side) = place(&term, spot);
        if let Some(selection) = &mut term.selection {
            selection.update(point, side);
        }
        drop(term);
        self.ears.changed();
    }

    /// Selects everything, history included.
    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let first = Point::new(term.topmost_line(), Column(0));
        let last = Point::new(term.bottommost_line(), term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, first, Side::Left);
        selection.update(last, Side::Right);
        term.selection = Some(selection);
        drop(term);
        self.ears.changed();
    }

    pub fn selected_text(&self) -> Option<String> {
        let text = self.term.lock().selection_to_string()?;
        (!text.is_empty()).then_some(text)
    }

    /// Whether the shell is gone.
    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Whether a command runs, that the end of the terminal would stop.
    pub fn is_busy(&self) -> bool {
        !self.has_ended() && self.runs_a_command()
    }

    /// The shell leaves the front to what it runs.
    #[cfg(unix)]
    fn runs_a_command(&self) -> bool {
        let front = lock(&self.pty).process_group_leader();
        let front = front.and_then(|front| u32::try_from(front).ok());
        front.is_some() && front != self.shell_id
    }

    /// Windows has no front: anything the shell started counts.
    #[cfg(windows)]
    fn runs_a_command(&self) -> bool {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

        let Ok(mut system) = System::new() else {
            return false;
        };
        let kind = ProcessRefreshKind::nothing();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let shell = self.shell_id.map(Pid::from_u32);
        let mut all = system.processes().values();
        shell.is_some() && all.any(|process| process.parent() == shell && !is_console(process))
    }

    /// Whether the program draws the whole screen, like `vim`.
    pub fn is_full_screen(&self) -> bool {
        self.mode().contains(TermMode::ALT_SCREEN)
    }

    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    /// Sends what the user typed, back at the bottom and without a selection.
    fn answer(&self, bytes: Vec<u8>) {
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        self.ears.send(bytes);
        self.ears.changed();
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if !self.has_ended() {
            // It may end by itself meanwhile.
            let _ = lock(&self.killer).kill();
        }
    }
}

/// The window that Windows puts behind each console.
#[cfg(windows)]
fn is_console(process: &sysinfo::Process) -> bool {
    process.name().eq_ignore_ascii_case("conhost.exe")
}

fn lock<T: ?Sized>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn pty_size(columns: usize, rows: usize) -> PtySize {
    PtySize {
        rows: rows.try_into().unwrap_or(u16::MAX),
        cols: columns.try_into().unwrap_or(u16::MAX),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn place(term: &Term<Ears>, spot: Spot) -> (Point, Side) {
    let row = spot.row.min(term.screen_lines() - 1) as i32;
    let line = Line(row - term.grid().display_offset() as i32);
    let column = Column(spot.column).min(term.last_column());
    let side = if spot.right_half {
        Side::Right
    } else {
        Side::Left
    };
    (Point::new(line, column), side)
}

fn read_all(mut reader: impl Read, mut keep: impl FnMut(Vec<u8>) -> bool) {
    let mut piece = vec![0; PIECE];
    loop {
        match reader.read(&mut piece) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            // Linux ends a terminal with an error.
            Ok(0) | Err(_) => return,
            Ok(size) if !keep(piece[..size].to_vec()) => return,
            Ok(_) => {}
        }
    }
}

fn show_all(pieces: &Receiver<Vec<u8>>, term: &FairMutex<Term<Ears>>, ears: &Ears) {
    let mut parser = Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new();
    loop {
        // A program may ask to be shown only once it has drawn everything, for a short while.
        let piece = match parser.sync_timeout().sync_timeout() {
            Some(limit) => pieces.recv_timeout(limit.saturating_duration_since(Instant::now())),
            None => pieces.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match piece {
            Ok(piece) => parser.advance(&mut *term.lock(), &piece),
            Err(RecvTimeoutError::Timeout) => parser.stop_sync(&mut *term.lock()),
            Err(RecvTimeoutError::Disconnected) => return,
        }
        ears.changed();
    }
}

fn write_all(mut writer: impl Write, written: &Receiver<Vec<u8>>) {
    while let Ok(bytes) = written.recv() {
        if writer
            .write_all(&bytes)
            .and_then(|()| writer.flush())
            .is_err()
        {
            return;
        }
    }
}

fn wait(mut child: Box<dyn Child + Send + Sync>, ended: &AtomicBool, ears: &Ears) {
    // Whatever it says, the shell can no longer be followed.
    let _ = child.wait();
    ended.store(true, Ordering::Release);
    (ears.news)(News::Ended);
}
