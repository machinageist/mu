// Author: machinageist
// Date: 2026-11-09
// Description: The CLI honours --format and rejects unknown format names
// Notes: Drives the built binary so flag parsing and exit codes are covered end to end

use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_mu");
const EXIT_USAGE: i32 = 2;

// Run mu with args, feeding stdin, and return (exit code, stdout)
fn run(args: &[&str], stdin: &str) -> (i32, String) {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn mu");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait for mu");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn stdin_markdown_still_renders() {
    let (code, out) = run(&["-w", "40"], "# Hi\n");
    assert_eq!(code, 0);
    assert_eq!(out, "Hi\n══\n");
}

#[test]
fn format_flag_overrides_detection() {
    let (code, out) = run(&["--format=markdown", "-w", "40"], "# Hi\n");
    assert_eq!(code, 0);
    assert_eq!(out, "Hi\n══\n");
}

#[test]
fn unknown_format_is_a_usage_error() {
    let (code, _) = run(&["-f", "docx"], "x");
    assert_eq!(code, EXIT_USAGE);
}

const IMAGE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/images");
const IMAGE_MARKDOWN: &str = "![sun](wide.svg)\n";
const HALF_BLOCK: char = '▀';

#[test]
fn invalid_images_mode_is_a_usage_error() {
    let (code, _) = run(&["--images", "sometimes"], "x");
    assert_eq!(code, EXIT_USAGE);
}

#[test]
fn piped_markdown_draws_images_relative_to_base() {
    let (code, out) = run(&["--color", "always", "--base", IMAGE_DIR], IMAGE_MARKDOWN);
    assert_eq!(code, 0);
    assert!(out.contains(HALF_BLOCK), "{out:?}");
}

#[test]
fn images_never_and_color_never_keep_alt_text() {
    let (_, never) = run(
        &["--color=always", "--images=never", "--base", IMAGE_DIR],
        IMAGE_MARKDOWN,
    );
    assert!(
        !never.contains(HALF_BLOCK) && never.contains("[image: sun]"),
        "{never:?}"
    );
    let (_, plain) = run(&["--color", "never", "--base", IMAGE_DIR], IMAGE_MARKDOWN);
    assert_eq!(plain, "[image: sun]\n");
}

#[test]
fn shell_startup_files_are_verbatim_highlighted_and_respect_format_override() {
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = (0..1024)
        .find_map(|serial| {
            let path = std::env::temp_dir()
                .join(format!("mu-shell-startup-{}-{serial}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => Some(TempDir(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(error) => panic!("cannot create test directory: {error}"),
            }
        })
        .expect("cannot allocate test directory");
    for name in [
        ".bashrc",
        ".bash_profile",
        ".bash_login",
        ".bash_logout",
        ".profile",
        ".zshrc",
        ".zprofile",
        ".zshenv",
        ".zlogin",
        ".zlogout",
    ] {
        let path = dir.0.join(name);
        std::fs::write(&path, "# Heading\nfor x in a; do echo $x; done\n").unwrap();
        let path = path.to_str().unwrap();
        let (code, plain) = run(&["--color=never", path], "");
        assert_eq!(code, 0, "{name}");
        assert_eq!(plain, "# Heading\nfor x in a; do echo $x; done\n", "{name}");
        let (_, color) = run(&["--color=always", path], "");
        assert!(
            color.contains("\x1b[0;1;35mfor\x1b[0m"),
            "{name}: {color:?}"
        );
        let (_, markdown) = run(&["--format=markdown", "--color=never", path], "");
        assert!(markdown.starts_with("Heading\n"), "{name}: {markdown:?}");
    }
    let other = dir.0.join(".bashrc.backup");
    std::fs::write(&other, "# Heading\n").unwrap();
    let (_, out) = run(&["--color=never", other.to_str().unwrap()], "");
    assert!(out.starts_with("Heading\n"), "{out:?}");
    let script = dir.0.join("script");
    std::fs::write(&script, "#!/bin/sh\nfor x in a; do echo $x; done\n").unwrap();
    let (_, out) = run(&["--color=always", script.to_str().unwrap()], "");
    assert!(out.contains("\x1b[0;1;35mfor\x1b[0m"), "{out:?}");
}
