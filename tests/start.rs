//! The program itself, started where it cannot open its window.
#![cfg(target_os = "linux")]

use std::process::Command;

#[test]
fn without_a_display_it_says_so_and_leaves_no_file() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_providence"))
        .env_clear()
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("there is no display here"), "{said}");
    assert_eq!(home.path().read_dir().unwrap().count(), 0);
}
