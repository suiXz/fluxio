//! Windows shows the icon that is in the program.
#![cfg(windows)]

/// The largest picture of an `.ico` file, whose entries tell where each one is.
fn largest(icon: &[u8]) -> &[u8] {
    let number = |at: usize| u32::from_le_bytes(icon[at..at + 4].try_into().unwrap()) as usize;
    let last = 6 + 16 * usize::from(icon[4] - 1);
    let (size, start) = (number(last + 8), number(last + 12));
    &icon[start..start + size]
}

#[test]
fn the_program_bears_its_icon() {
    let icon = largest(include_bytes!("../assets/icon.ico"));
    assert!(icon.starts_with(b"\x89PNG"));
    let program = std::fs::read(env!("CARGO_BIN_EXE_fluxio")).unwrap();
    // What the program shows is at its end.
    assert!(program.windows(icon.len()).rev().any(|part| part == icon));
}
