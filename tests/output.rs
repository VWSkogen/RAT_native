//! What the command line does when its output cannot be written. Uses no mouse.
use std::process::{Command, Stdio};

#[test]
fn output_that_nobody_reads_is_not_an_error() {
    for args in [&["presets"][..], &["help"], &["--version"]] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let o = Command::new(env!("CARGO_BIN_EXE_ratNative")).args(args).stdout(writer).stderr(Stdio::piped()).output().unwrap();
        assert!(o.status.success() && o.stderr.is_empty(), "{args:?}: {} {}", o.status, String::from_utf8_lossy(&o.stderr));
    }
}

#[test]
fn a_message_that_nobody_reads_does_not_change_the_result() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let s = Command::new(env!("CARGO_BIN_EXE_ratNative")).arg("no-such-command").stderr(writer).status().unwrap();
    assert_eq!(s.code(), Some(1));
}
