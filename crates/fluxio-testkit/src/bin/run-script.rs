//! Runs the script beside it that has its name, with the shell that the first line names.

use std::process::{Command, exit};

fn main() {
    let program = std::env::current_exe().expect("the path of the program");
    let script = program.with_extension("sh");
    let text = std::fs::read_to_string(&script).expect("a script beside the program");
    let shell = text.lines().next().and_then(|line| line.strip_prefix("#!"));
    let status = Command::new(shell.expect("a shell in the first line"))
        .arg(fluxio_testkit::slashed(&script))
        .args(std::env::args_os().skip(1))
        .status()
        .expect("run the script");
    exit(status.code().unwrap_or(1));
}
