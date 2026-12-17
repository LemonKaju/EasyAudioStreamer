//! CPU の置き方が本当にそう働くかを、この PC で確かめる (Windows だけ)。
//! 別のテスト プログラムにしてあるのは、このプロセス自身の CPU セットを変えるため。
#![cfg(windows)]

use std::collections::BTreeSet;
use std::process::Command;
use std::time::{Duration, Instant};

use easy_audio_streamer::cpu;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessorNumberEx, GetProcessAffinityMask, GetProcessDefaultCpuSets, SetProcessDefaultCpuSets,
};

/// CPU セットで絞ると、このプロセスのスレッド (後から作るものも) はその CPU でだけ動き、
/// 子のプロセス (ブラウザなど) には引き継がれない
#[test]
fn cpu_sets_confine_threads_and_are_not_inherited() {
    let ids = cpu::cpu_set_ids();
    assert!(ids.len() >= 4, "CPU セットが少ない: {}", ids.len());
    // グループ 0 の後ろの 2 つ
    let chosen: Vec<((u16, u8), u32)> = ids.iter().filter(|((g, _), _)| *g == 0).rev().take(2).map(|(k, v)| (*k, *v)).collect();
    let set: Vec<u32> = chosen.iter().map(|(_, id)| *id).collect();
    let allowed: BTreeSet<u8> = chosen.iter().map(|((_, n), _)| *n).collect();
    unsafe {
        assert!(SetProcessDefaultCpuSets(GetCurrentProcess(), Some(&set)).as_bool());
    }

    // 後から作ったスレッドがどの CPU で動いたかを集める (2 本を 1 秒ずつ回す)
    let seen: BTreeSet<u8> = (0..2)
        .map(|_| {
            std::thread::spawn(|| {
                let mut s = BTreeSet::new();
                let t = Instant::now();
                while t.elapsed() < Duration::from_secs(1) {
                    s.insert(unsafe { GetCurrentProcessorNumberEx() }.Number);
                    std::hint::black_box((0..1000).sum::<u64>());
                }
                s
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    assert!(seen.is_subset(&allowed), "動いた CPU {seen:?} が {allowed:?} の外");

    // 子のプロセスには引き継がれない
    let mut child = Command::new("cmd").args(["/c", "ping", "-n", "3", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    use std::os::windows::io::AsRawHandle;
    let h = HANDLE(child.as_raw_handle());
    let (mut pm, mut sm) = (0usize, 0usize);
    let mut count = 0u32;
    unsafe {
        GetProcessAffinityMask(h, &mut pm, &mut sm).unwrap();
        let _ = GetProcessDefaultCpuSets(h, None, &mut count);
    }
    let _ = child.kill();
    let _ = child.wait();
    unsafe {
        let _ = SetProcessDefaultCpuSets(GetCurrentProcess(), None);
    }
    assert_eq!(pm, sm, "子のプロセスの CPU の割り当てが絞られている: 0x{pm:X}");
    assert_eq!(count, 0, "子のプロセスに CPU セットが引き継がれている");
}

/// ffmpeg を入れるジョブに割り当てを付けると、そのあと起動した ffmpeg はその CPU だけで動く
#[test]
fn job_affinity_applies_to_ffmpeg() {
    // EASY_AUDIO_STREAMER_FFMPEG・ソースのフォルダの ffmpeg\ などから探す (アプリと同じ探し方)
    let ffmpeg = easy_audio_streamer::process::find_ffmpeg();
    if !ffmpeg.is_file() {
        return eprintln!("ffmpeg.exe が無いので飛ばします");
    }
    let mut sys = 0usize;
    let mut proc_mask = 0usize;
    unsafe {
        GetProcessAffinityMask(GetCurrentProcess(), &mut proc_mask, &mut sys).unwrap();
    }
    // いちばん上の 2 つの CPU
    let top = 63 - (sys as u64).leading_zeros() as u64;
    let mask = (1u64 << top) | (1u64 << (top - 1));
    easy_audio_streamer::process::place_children(0, mask).unwrap();
    let args: Vec<String> = ["-hide_banner", "-re", "-f", "lavfi", "-i", "anullsrc", "-t", "5", "-f", "null", "-"].iter().map(|s| s.to_string()).collect();
    let (proc_, _rx) =
        easy_audio_streamer::process::FfmpegProcess::spawn(&ffmpeg, &args, easy_audio_streamer::process::Priority::Normal).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let pid = proc_.pid();
    let masks = thread_group_affinities(pid);
    eprintln!("ffmpeg のスレッドの (グループ, 割り当て): {masks:X?}");
    assert!(!masks.is_empty());
    for (g, m) in &masks {
        assert_eq!((*g, *m), (0, mask), "ffmpeg のスレッドの割り当てが違う");
    }
    // このテストのプロセス自身は変わらない
    let mut now = 0usize;
    unsafe {
        GetProcessAffinityMask(GetCurrentProcess(), &mut now, &mut sys).unwrap();
    }
    assert_eq!(now, proc_mask);
}

/// プロセスのすべてのスレッドの (グループ, 割り当て)
fn thread_group_affinities(pid: u32) -> Vec<(u16, u64)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
    use windows::Win32::System::SystemInformation::GROUP_AFFINITY;
    use windows::Win32::System::Threading::{GetThreadGroupAffinity, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut ok = Thread32First(snap, &mut e).is_ok();
        while ok {
            if e.th32OwnerProcessID == pid
                && let Ok(t) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID)
            {
                let mut ga = GROUP_AFFINITY::default();
                if GetThreadGroupAffinity(t, &mut ga).as_bool() {
                    out.push((ga.Group, ga.Mask as u64));
                }
                let _ = CloseHandle(t);
            }
            ok = Thread32Next(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}
