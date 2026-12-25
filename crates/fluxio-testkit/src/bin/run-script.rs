//! Runs the script that has its name, next to it: Windows starts no script as a program.

use std::process::{Command, exit};

fn main() {
    let program = std::env::current_exe().expect("the path of the program");
    let status = Command::new(fluxio_testkit::bash())
        .arg(fluxio_testkit::slashed(&program.with_extension("sh")))
        .args(std::env::args_os().skip(1))
        .status()
        .expect("run the script");
    exit(status.code().unwrap_or(1));
}
