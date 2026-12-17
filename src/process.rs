//! ffmpeg.exe を探して動かす。
//!
//! * 黒い窓 (コンソール) を出さずに起動する
//! * このソフトが落ちても ffmpeg が残らないように、ジョブ オブジェクトに入れる
//! * 標準エラー出力を行ごとに (進み具合の `\r` でも区切って) 知らせる

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

/// ffmpeg.exe の場所を探す。見つからないときは配布物での置き場所 (`<exe のフォルダ>\ffmpeg\ffmpeg.exe`) を返す
///
/// 1. 環境変数 `EASY_AUDIO_STREAMER_FFMPEG`
/// 2. `<exe のフォルダ>\ffmpeg\ffmpeg.exe` (配布物。パワーユーザーはここを差し替える)
/// 3. `<exe のフォルダ>\resources\ffmpeg\ffmpeg.exe` (Electron 版と同じ置き方)
/// 4. 開発中のビルドだけ: ソースのフォルダの `ffmpeg\ffmpeg.exe` (package.ps1 と同じ置き場所)、
///    元の Electron 版のソースが隣にあれば `..\sourcecode_v1\resources\ffmpeg\ffmpeg.exe`
pub fn find_ffmpeg() -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("EASY_AUDIO_STREAMER_FFMPEG") {
        candidates.push(PathBuf::from(p));
    }
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
    if let Some(dir) = &exe_dir {
        candidates.push(dir.join("ffmpeg").join("ffmpeg.exe"));
        candidates.push(dir.join("resources").join("ffmpeg").join("ffmpeg.exe"));
    }
    if cfg!(debug_assertions) {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        candidates.push(manifest.join("ffmpeg").join("ffmpeg.exe"));
        candidates.push(manifest.join("..").join("sourcecode_v1").join("resources").join("ffmpeg").join("ffmpeg.exe"));
    }
    candidates
        .iter()
        .find(|p| p.is_file())
        .cloned()
        .unwrap_or_else(|| exe_dir.unwrap_or_default().join("ffmpeg").join("ffmpeg.exe"))
}

/// ffmpeg の優先度
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    /// 一覧の取得など、すぐ終わるもの
    Normal,
    /// 配信 (途切れさせたくない)
    Realtime,
    /// 画像から動画を作るなど、重いが急がないもの
    Background,
}

fn command(ffmpeg: &Path) -> Command {
    command_with(ffmpeg, Priority::Normal)
}

fn command_with(ffmpeg: &Path, priority: Priority) -> Command {
    let mut cmd = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        let class = match priority {
            Priority::Normal => 0,
            Priority::Realtime => ABOVE_NORMAL_PRIORITY_CLASS,
            Priority::Background => BELOW_NORMAL_PRIORITY_CLASS,
        };
        cmd.creation_flags(CREATE_NO_WINDOW | class);
    }
    #[cfg(not(windows))]
    let _ = priority;
    cmd
}

/// 起動する。ジョブ オブジェクトに入れ、省電力の絞り込み (EcoQoS・タイマーの粗さ) を外す。
/// CPU の割り当ては、ジョブ オブジェクトに付けたもの (`place_children`。`cpu::place_self` が呼ぶ) になる。
/// このソフト自身は CPU セットで置いていて、それは子のプロセスに引き継がれない
/// (外から割り当てを絞られて配置をしなかったときだけ、その割り当てを引き継ぐ)
fn spawn(mut cmd: Command) -> std::io::Result<Child> {
    let child = cmd.spawn()?;
    job::assign(&child);
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        keep_full_speed(windows::Win32::Foundation::HANDLE(child.as_raw_handle()));
    }
    Ok(child)
}

/// このプロセス (`handle`) を、裏で動いていても省電力のために遅くされないようにする。
/// Windows は前面にない窓のプロセスを EcoQoS にして E コアの周波数を下げたり、(Windows 11 は) タイマーを粗くしたりするが、
/// 配信は実時間が大事なので外す。速さ (`EXECUTION_SPEED`、Windows 10 1709 から) が外せたら true。
/// タイマーの粗さ (`IGNORE_TIMER_RESOLUTION`) は Windows 11 からで、Windows 10 では一緒に渡すと全部失敗するので別に呼ぶ
#[cfg(windows)]
pub fn keep_full_speed(handle: windows::Win32::Foundation::HANDLE) -> bool {
    use windows::Win32::System::Threading::{
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
        SetProcessInformation,
    };
    let set = |control: u32| {
        let state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: control, StateMask: 0 };
        unsafe {
            SetProcessInformation(
                handle,
                ProcessPowerThrottling,
                &state as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
            .is_ok()
        }
    };
    let speed = set(PROCESS_POWER_THROTTLING_EXECUTION_SPEED);
    let _ = set(PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION);
    speed
}

/// このソフト自身にも `keep_full_speed` を当てる。できたら true
pub fn keep_self_full_speed() -> bool {
    #[cfg(windows)]
    {
        keep_full_speed(unsafe { windows::Win32::System::Threading::GetCurrentProcess() })
    }
    #[cfg(not(windows))]
    false
}

/// これから起動する ffmpeg をすべて、プロセッサ グループ `group` の `mask` の CPU に置く
/// (ffmpeg を入れるジョブ オブジェクトに割り当てを付ける。このソフト自身や、このソフトから開いたブラウザなどには付かない)
pub fn place_children(group: u16, mask: u64) -> Result<(), String> {
    job::set_affinity(group, mask)
}

/// 短く終わる ffmpeg を動かして、標準出力 (`stderr` なら標準エラー出力) を集める。
/// `timeout` を過ぎたら強制終了して `None`
fn run_capture(ffmpeg: &Path, args: &[&str], stderr: bool, timeout: Duration) -> Option<Vec<u8>> {
    if !ffmpeg.is_file() {
        return None;
    }
    let mut cmd = command(ffmpeg);
    cmd.args(args).stdin(Stdio::null());
    if stderr {
        cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    } else {
        cmd.stdout(Stdio::piped()).stderr(Stdio::null());
    }
    let mut child = spawn(cmd).ok()?;
    let mut pipe: Box<dyn Read + Send> = if stderr {
        Box::new(child.stderr.take()?)
    } else {
        Box::new(child.stdout.take()?)
    };
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

/// `ffmpeg -encoders` に libfdk_aac があるか (5 秒で打ち切る)
pub fn has_fdk_aac(ffmpeg: &Path) -> bool {
    run_capture(ffmpeg, &["-hide_banner", "-encoders"], false, Duration::from_secs(5))
        .is_some_and(|out| String::from_utf8_lossy(&out).contains("libfdk_aac"))
}

/// DirectShow の音声デバイスの一覧 (5 秒で打ち切る)
pub fn list_audio_devices(ffmpeg: &Path) -> Vec<String> {
    let args = ["-hide_banner", "-list_devices", "true", "-f", "dshow", "-i", "dummy"];
    run_capture(ffmpeg, &args, true, Duration::from_secs(5))
        .map(|out| crate::command::parse_audio_devices(&String::from_utf8_lossy(&out)))
        .unwrap_or_default()
}

/// 動いている ffmpeg から届く知らせ
#[derive(Debug)]
pub enum ProcEvent {
    /// 標準エラー出力の 1 行 (進み具合の `\r` でも区切る)
    Line(String),
    /// 終わった (終了コード。強制終了などで無いときは `None`)
    Exit(Option<i32>),
}

/// `FfmpegProcess::spawn_with` の結果
pub struct Spawned {
    pub process: FfmpegProcess,
    pub events: UnboundedReceiver<ProcEvent>,
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<std::process::ChildStdout>,
}

/// 動いている ffmpeg。落とすと (止めていなければ) 強制終了する
pub struct FfmpegProcess {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    pid: u32,
}

impl FfmpegProcess {
    /// 起動する。知らせは返した受け口に届く (最後に必ず `Exit` が 1 回届く)
    pub fn spawn(ffmpeg: &Path, args: &[String], priority: Priority) -> std::io::Result<(FfmpegProcess, UnboundedReceiver<ProcEvent>)> {
        let s = Self::spawn_with(ffmpeg, args, false, false, priority)?;
        Ok((s.process, s.events))
    }

    /// 起動する。`data_stdin` なら標準入力をデータの入り口として返す (このときは `q` で止められないので、
    /// 止めるときは入力を閉じるか強制終了)。`data_stdout` なら標準出力を返す
    pub fn spawn_with(
        ffmpeg: &Path,
        args: &[String],
        data_stdin: bool,
        data_stdout: bool,
        priority: Priority,
    ) -> std::io::Result<Spawned> {
        let mut cmd = command_with(ffmpeg, priority);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(if data_stdout { Stdio::piped() } else { Stdio::null() })
            .stderr(Stdio::piped());
        let mut child = spawn(cmd)?;
        let mut stdin = child.stdin.take();
        let data_in = if data_stdin { stdin.take() } else { None };
        let data_out = child.stdout.take();
        let stderr = child.stderr.take();
        let pid = child.id();
        let child = Arc::new(Mutex::new(child));
        let (tx, rx) = unbounded();
        let waiter = child.clone();
        std::thread::Builder::new()
            .name(format!("ffmpeg-{pid}"))
            .spawn(move || {
                if let Some(stderr) = stderr {
                    read_lines(stderr, &tx);
                }
                // 出力が閉じた = 終わった (か、終わるところ)
                let code = loop {
                    let r = waiter.lock().map(|mut c| c.try_wait());
                    match r {
                        Ok(Ok(Some(status))) => break status.code(),
                        Ok(Ok(None)) => std::thread::sleep(Duration::from_millis(20)),
                        _ => break None,
                    }
                };
                let _ = tx.unbounded_send(ProcEvent::Exit(code));
            })?;
        Ok(Spawned { process: FfmpegProcess { child, stdin, pid }, events: rx, stdin: data_in, stdout: data_out })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// 丁寧に止める (ffmpeg に `q` を送る。送れなければ強制終了)
    pub fn request_stop(&mut self) {
        let sent = self.stdin.as_mut().is_some_and(|s| s.write_all(b"q").and_then(|_| s.flush()).is_ok());
        self.stdin = None;
        if !sent {
            self.kill();
        }
    }

    /// 強制終了する
    pub fn kill(&mut self) {
        self.stdin = None;
        if let Ok(mut c) = self.child.lock()
            && let Ok(None) = c.try_wait()
        {
            let _ = c.kill();
        }
    }

    pub fn is_running(&self) -> bool {
        self.child.lock().map(|mut c| matches!(c.try_wait(), Ok(None))).unwrap_or(false)
    }
}

impl Drop for FfmpegProcess {
    fn drop(&mut self) {
        self.kill();
    }
}

/// `\r` と `\n` で区切って 1 行ずつ送る (空の行は送らない)
fn read_lines(mut r: impl Read, tx: &UnboundedSender<ProcEvent>) {
    let mut buf = [0u8; 8192];
    let mut line: Vec<u8> = Vec::new();
    let flush = |line: &mut Vec<u8>| {
        if !line.is_empty() {
            let s = String::from_utf8_lossy(line).trim_end().to_string();
            if !s.trim().is_empty() {
                let _ = tx.unbounded_send(ProcEvent::Line(s));
            }
            line.clear();
        }
    };
    loop {
        match r.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\n' || b == b'\r' {
                        flush(&mut line);
                    } else {
                        line.push(b);
                    }
                }
            }
        }
    }
    flush(&mut line);
}

/// このソフトが終わる (落ちる) と中の ffmpeg もまとめて終わるジョブ オブジェクト
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::OnceLock;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, JobObjectGroupInformationEx,
        SetInformationJobObject,
    };
    use windows::Win32::System::SystemInformation::GROUP_AFFINITY;

    struct Job(HANDLE);
    // ジョブのハンドルはどのスレッドから使ってもよい
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    fn job() -> Option<&'static Job> {
        static JOB: OnceLock<Option<Job>> = OnceLock::new();
        JOB.get_or_init(|| unsafe {
            let h = CreateJobObjectW(None, None).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .ok()?;
            // ハンドルは閉じない (プロセスが終わると閉じ、そのとき中のプロセスが終わる)
            Some(Job(h))
        })
        .as_ref()
    }

    /// ジョブの中のプロセス (これから入れるものも) を、グループ `group` の `mask` の CPU だけで動かす。
    /// グループが違っても効く (論理 CPU が 64 を超える PC で、別のソケットに置くとき)
    pub fn set_affinity(group: u16, mask: u64) -> Result<(), String> {
        let j = job().ok_or(crate::tr!(job_failed))?;
        let ga = GROUP_AFFINITY { Mask: mask as usize, Group: group, Reserved: [0; 3] };
        unsafe {
            SetInformationJobObject(
                j.0,
                JobObjectGroupInformationEx,
                &ga as *const _ as *const _,
                std::mem::size_of::<GROUP_AFFINITY>() as u32,
            )
        }
        .map_err(|e| e.to_string())
    }

    pub fn assign(child: &Child) {
        if let Some(j) = job() {
            unsafe {
                let _ = AssignProcessToJobObject(j.0, HANDLE(child.as_raw_handle()));
            }
        }
    }
}

#[cfg(not(windows))]
mod job {
    pub fn assign(_: &std::process::Child) {}
    pub fn set_affinity(_: u16, _: u64) -> Result<(), String> {
        Err("Windows only".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_cr_and_lf() {
        let (tx, mut rx) = unbounded();
        read_lines(&b"a\r\nframe=1 time=00:00:00.50\rframe=2 time=00:00:01.00\r\n\r\nlast"[..], &tx);
        drop(tx);
        let mut got = Vec::new();
        while let Ok(ProcEvent::Line(l)) = rx.try_recv() {
            got.push(l);
        }
        assert_eq!(got, vec!["a", "frame=1 time=00:00:00.50", "frame=2 time=00:00:01.00", "last"]);
    }
}
