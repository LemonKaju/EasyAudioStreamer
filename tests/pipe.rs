//! 子のプロセスの標準出力の読み取り: 途中の 0 バイトの書き込みを、入力の終わりと取り違えないことを確かめる (Windows だけ)
#![cfg(windows)]

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::Duration;


/// 書き手になる: "AAAA" → 0 バイト → 少し待つ → "BBBB" → 終わる。
/// このテスト プログラムを、環境変数を付けて自分で起動したときだけ動く
#[test]
fn pipe_writer_helper() {
    if std::env::var_os("EAS_PIPE_WRITER").is_none() {
        return;
    }
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::WriteFile;
    let out = std::io::stdout();
    let mut lock = out.lock();
    lock.write_all(b"<<AAAA").unwrap();
    lock.flush().unwrap();
    let h = HANDLE(lock.as_raw_handle());
    let mut n = 0u32;
    unsafe { WriteFile(h, Some(&[]), Some(&mut n), None) }.unwrap();
    std::thread::sleep(Duration::from_millis(200));
    lock.write_all(b"BBBB>>").unwrap();
    lock.flush().unwrap();
}

fn spawn_writer() -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pipe_writer_helper", "--nocapture", "--test-threads=1"])
        .env("EAS_PIPE_WRITER", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// 子のプロセスの標準出力 (標準の ChildStdout) は、途中の 0 バイトの書き込みを入力の終わりと取り違えず、
/// 書き手が終わるまで読める (CoreAudio AAC の取り込みは、0 バイトの読み取りを入力の終わりと見なしている)
#[test]
fn zero_byte_write_is_not_end_of_input() {
    let mut child = spawn_writer();
    let mut stdout = child.stdout.take().unwrap();
    let mut all = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => all.extend_from_slice(&buf[..n]),
            Err(e) => panic!("{e}"),
        }
    }
    let _ = child.wait();
    let all = String::from_utf8_lossy(&all).into_owned();
    assert!(all.contains("<<AAAA") && all.contains("BBBB>>"), "途中で終わった: {all:?}");
}
