//! The `fluxio` command of Windows: fluxio [path], the current folder by default. The installer puts it
//! in `bin`, in the folder of Fluxio.
//!
//! It is not Fluxio itself: a program with windows says nothing in a terminal, and some shells wait
//! for its end.

use std::env;
use std::error::Error;
use std::process::{Command, ExitCode, Stdio};

fn main() -> ExitCode {
    match open() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("fluxio: {error}");
            ExitCode::FAILURE
        }
    }
}

fn open() -> Result<(), Box<dyn Error>> {
    let asked = env::args_os().nth(1).unwrap_or_else(|| ".".into());
    let folder = std::path::absolute(asked)?;
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()).into());
    }
    let command = env::current_exe()?;
    let place = command.ancestors().nth(2).ok_or("no Fluxio here")?;
    let app = place.join(format!("fluxio{}", env::consts::EXE_SUFFIX));
    Command::new(&app)
        .arg(folder)
        // Windows keeps the folder a program starts in: nobody could remove the one to open.
        .current_dir(env::home_dir().as_deref().unwrap_or(place))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{}: {error}", app.display()))?;
    Ok(())
}
