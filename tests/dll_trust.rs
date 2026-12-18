//! CoreAudioToolbox.dll の探し方と、exe の隣の QTfiles64 の署名の確かめ方 (Windows だけ)。
//! 音楽管理ソフト (iTunes) が入っていない PC では、写しを作るテストは飛ばす。
#![cfg(windows)]

use std::path::{Path, PathBuf};

use easy_audio_streamer::coreaudio;

fn itunes_dir() -> Option<PathBuf> {
    coreaudio::dll_dirs().into_iter().filter(|d| !d.verify).map(|d| d.dir).find(|d| d.join("CoreAudioToolbox.dll").is_file())
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("easy-audio-streamer-dll-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// CoreAudioToolbox.dll と、それが読む DLL (音楽管理ソフトのフォルダにあるもの)。QTfiles64 に置くもの
const NEEDED: [&str; 11] = [
    "ASL.dll", "CoreAudioToolbox.dll", "CoreFoundation.dll", "icudt62.dll", "libdispatch.dll", "libicuin.dll",
    "libicuuc.dll", "objc.dll", "msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll",
];

/// 音楽管理ソフトのフォルダから、QTfiles64 に置く DLL を写す (無いものは飛ばす)
fn copy_dlls(from: &Path, to: &Path) -> usize {
    let mut n = 0;
    for name in NEEDED.iter().filter(|n| from.join(n).is_file()) {
        std::fs::copy(from.join(name), to.join(name)).unwrap();
        n += 1;
    }
    n
}

/// 探す順: レジストリ・Program Files (確かめない) → exe の隣の QTfiles64 (確かめる)。QTfiles64 は最後で 1 つだけ
#[test]
fn search_order() {
    let dirs = coreaudio::dll_dirs();
    eprintln!("{dirs:#?}");
    let last = dirs.last().expect("QTfiles64 は必ず入る");
    assert!(last.verify && last.dir.ends_with("QTfiles64"), "{last:?}");
    assert_eq!(dirs.iter().filter(|d| d.verify).count(), 1);
    let pf: Vec<_> = dirs.iter().filter(|d| d.dir.ends_with("iTunes") || d.dir.ends_with("Apple Application Support")).collect();
    assert!(pf.len() >= 2, "Program Files の決まった場所が入っていない: {dirs:?}");
    assert!(pf.iter().all(|d| !d.verify));
}

/// 署名の正しい DLL だけのフォルダは使え、そのフォルダから読み込める (一緒に読まれる DLL も同じフォルダから)
#[test]
fn signed_folder_is_accepted_and_loads() {
    let Some(src) = itunes_dir() else { return eprintln!("CoreAudioToolbox.dll が無いので飛ばします") };
    let d = temp_dir("signed");
    let n = copy_dlls(&src, &d);
    let locked = coreaudio::verify_dir(&d);
    assert!(locked.is_some(), "{} 個の DLL を写したフォルダが認められない ({})", n, src.display());
    // 確かめたあとは、読み込み終わるまで書き換えられない
    assert!(std::fs::OpenOptions::new().write(true).open(d.join("CoreAudioToolbox.dll")).is_err(), "確かめた DLL を書き換えられる");
    assert!(coreaudio::can_load(&d.join("CoreAudioToolbox.dll")), "写したフォルダから読み込めない");
    drop(locked);
}

/// 署名の無い DLL が 1 つでも混ざっていれば、そのフォルダは使わない
#[test]
fn unsigned_dll_rejects_folder() {
    let Some(src) = itunes_dir() else { return eprintln!("CoreAudioToolbox.dll が無いので飛ばします") };
    let d = temp_dir("unsigned");
    std::fs::copy(src.join("CoreAudioToolbox.dll"), d.join("CoreAudioToolbox.dll")).unwrap();
    assert!(coreaudio::verify_dir(&d).is_some());
    std::fs::write(d.join("evil.dll"), b"MZ not really a dll").unwrap();
    assert!(coreaudio::verify_dir(&d).is_none(), "署名の無い DLL が混ざっていても認めた");
    // 大文字の拡張子も DLL として見る
    std::fs::remove_file(d.join("evil.dll")).unwrap();
    std::fs::write(d.join("EVIL.DLL"), b"MZ").unwrap();
    assert!(coreaudio::verify_dir(&d).is_none(), "大文字の .DLL を見落とした");
}

/// 署名のある DLL を 1 バイトでも書き換えると認めない
#[test]
fn tampered_dll_rejects_folder() {
    let Some(src) = itunes_dir() else { return eprintln!("CoreAudioToolbox.dll が無いので飛ばします") };
    let d = temp_dir("tampered");
    let mut bytes = std::fs::read(src.join("CoreAudioToolbox.dll")).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    std::fs::write(d.join("CoreAudioToolbox.dll"), bytes).unwrap();
    assert!(coreaudio::verify_dir(&d).is_none(), "書き換えた DLL を認めた");
}

/// DLL の無いフォルダ・無いフォルダは使わない
#[test]
fn empty_or_missing_folder_is_rejected() {
    let d = temp_dir("empty");
    assert!(coreaudio::verify_dir(&d).is_none());
    assert!(coreaudio::verify_dir(&d.join("nope")).is_none());
}

/// 署名が正しくても、Apple・Microsoft 以外の署名の DLL があれば使わない (音楽管理ソフトのフォルダの Gracenote の DLL など)
#[test]
fn other_publisher_rejects_folder() {
    let Some(src) = itunes_dir() else { return eprintln!("CoreAudioToolbox.dll が無いので飛ばします") };
    let other = ["gnsdk_manager.dll", "gnsdk_dsp.dll"].iter().map(|n| src.join(n)).find(|p| p.is_file());
    let Some(other) = other else { return eprintln!("ほかの会社の署名の DLL が無いので飛ばします") };
    let d = temp_dir("other");
    copy_dlls(&src, &d);
    assert!(coreaudio::verify_dir(&d).is_some());
    std::fs::copy(&other, d.join(other.file_name().unwrap())).unwrap();
    assert!(coreaudio::verify_dir(&d).is_none(), "{} の署名を認めた", other.display());
}
