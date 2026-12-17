//! 本物の ffmpeg.exe と音声デバイスを使った通しのテスト。
//!
//! ローカルの ffmpeg を受け手 (RTSP / RTMP のサーバー) にして、このソフトと同じ引数で配信し、
//! 受け手に音声 (と映像) が届くこと、`q` で丁寧に止まることを確かめる。
//! 音声デバイスと ffmpeg.exe が要るので既定では走らない:
//!
//! ```text
//! cargo test --test e2e_ffmpeg -- --ignored --test-threads=1 --nocapture
//! ```

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use easy_audio_streamer::command::{self, AacEncoder, Quality, Server, StreamSettings};
use easy_audio_streamer::process::{self, FfmpegProcess, ProcEvent};
use easy_audio_streamer::stream::{Source, Stream, StreamEvent};
use futures::channel::mpsc::UnboundedReceiver;

fn ffmpeg() -> PathBuf {
    // EASY_AUDIO_STREAMER_FFMPEG・ソースのフォルダの ffmpeg\ などから探す (アプリと同じ探し方)
    process::find_ffmpeg()
}

fn work_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("eas-e2e-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn device() -> Option<String> {
    let devices = process::list_audio_devices(&ffmpeg());
    eprintln!("audio devices: {devices:?}");
    devices.into_iter().next()
}

/// 受け手の ffmpeg。標準エラー出力を集める
struct Receiver {
    child: Child,
    log: mpsc::Receiver<String>,
}

impl Receiver {
    fn start(input_args: &[&str]) -> Receiver {
        let mut cmd = Command::new(ffmpeg());
        cmd.arg("-hide_banner").args(input_args).args(["-f", "null", "-"]);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        let mut err = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = err.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let _ = tx.send(String::from_utf8_lossy(&buf[..n]).into_owned());
            }
        });
        // 待ち受けが始まるまで少し待つ
        std::thread::sleep(Duration::from_millis(800));
        Receiver { child, log: rx }
    }

    /// 受け手のログに `needles` がすべて出るまで待つ
    fn wait_for(&self, needles: &[&str], timeout: Duration, acc: &mut String) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Ok(s) = self.log.recv_timeout(Duration::from_millis(100)) {
                acc.push_str(&s);
            }
            if needles.iter().all(|n| acc.contains(n)) {
                return true;
            }
        }
        false
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// 送り手の知らせを集めて、終わるまで (か時間切れまで) 待つ。終了コードを返す
fn drain_until_exit(rx: &mut UnboundedReceiver<ProcEvent>, timeout: Duration, log: &mut Vec<String>) -> Option<Option<i32>> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(ProcEvent::Line(l)) => log.push(l),
            Ok(ProcEvent::Exit(code)) => return Some(code),
            Err(futures::channel::mpsc::TryRecvError::Closed) => return None,
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    None
}


fn settings(server: Server, custom_url: &str, quality: Quality, use_video: bool, video: &str, dev: &str) -> StreamSettings {
    StreamSettings {
        server,
        custom_url: custom_url.into(),
        stream_key: "testkey".into(),
        audio_device: dev.into(),
        quality,
        use_video,
        video_file_path: video.into(),
    }
}

/// 配信の知らせを集めて、終わるまで (か時間切れまで) 待つ
fn drain_stream(rx: &mut UnboundedReceiver<StreamEvent>, timeout: Duration, log: &mut Vec<String>) -> Option<Option<i32>> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match rx.try_recv() {
            Ok(StreamEvent::Line(src, l)) => log.push(format!("{} {l}", src.tag())),
            Ok(StreamEvent::EncoderFailed(e)) => panic!("encoder failed: {e}"),
            Ok(StreamEvent::Ended(code)) => return Some(code),
            Err(futures::channel::mpsc::TryRecvError::Closed) => return None,
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    None
}

/// 配信して、受け手に届くのを確かめてから丁寧に止める
fn stream_and_stop_with(s: &StreamSettings, aac: AacEncoder, receiver: &Receiver, expect: &[&str]) -> Vec<String> {
    let plan = command::stream_plan(s, false, aac);
    for c in plan.commands() {
        eprintln!("ffmpeg {}", c.join(" "));
    }
    let (mut stream, mut rx) = Stream::start(&ffmpeg(), &plan).unwrap();
    let mut log = Vec::new();
    let mut recv_log = String::new();
    let ok = receiver.wait_for(expect, Duration::from_secs(15), &mut recv_log);
    let early_exit = drain_stream(&mut rx, Duration::from_millis(2000), &mut log);
    assert!(early_exit.is_none(), "sender exited early: {early_exit:?}\n{}", log.join("\n"));
    assert!(ok, "receiver never saw {expect:?}\nreceiver:\n{recv_log}\nsender:\n{}", log.join("\n"));
    assert!(stream.is_running());

    let t = Instant::now();
    stream.request_stop();
    let code = drain_stream(&mut rx, Duration::from_secs(10), &mut log);
    eprintln!("stopped in {:?} with {code:?}", t.elapsed());
    assert_eq!(code, Some(Some(0)), "graceful stop should exit 0\n{}", log.join("\n"));
    eprintln!("receiver:\n{}", recv_log.lines().filter(|l| l.contains("Stream #") || l.contains("Input #")).collect::<Vec<_>>().join("\n"));
    log
}

fn stream_and_stop(s: &StreamSettings, receiver: &Receiver, expect: &[&str]) {
    let aac = if process::has_fdk_aac(&ffmpeg()) { AacEncoder::Fdk } else { AacEncoder::Native };
    stream_and_stop_with(s, aac, receiver, expect);
}

#[test]
#[ignore]
fn pcm_over_rtsp_to_local_server() {
    let Some(dev) = device() else { return eprintln!("no audio device; skipped") };
    let receiver = Receiver::start(&["-rtsp_flags", "listen", "-i", "rtsp://127.0.0.1:18554/live/testkey"]);
    let s = settings(Server::Custom, "rtsp://127.0.0.1:18554/live/", Quality::Pcm, false, "", &dev);
    stream_and_stop(&s, &receiver, &["pcm_s16be", "48000 Hz", "stereo"]);
}

#[test]
#[ignore]
fn aac_over_rtmp_to_local_server() {
    let Some(dev) = device() else { return eprintln!("no audio device; skipped") };
    let receiver = Receiver::start(&["-listen", "1", "-i", "rtmp://127.0.0.1:11935/live/testkey"]);
    let s = settings(Server::Custom, "rtmp://127.0.0.1:11935/live", Quality::AacNormal, false, "", &dev);
    stream_and_stop(&s, &receiver, &["Audio: aac", "48000 Hz"]);
}

#[test]
#[ignore]
fn image_to_video_then_stream_with_video() {
    let Some(dev) = device() else { return eprintln!("no audio device; skipped") };
    let dir = work_dir("video");
    // 日本語を含むパスの画像 (4:3 なので黒い帯が付く)
    let image = dir.join("テスト画像.png");
    let st = Command::new(ffmpeg())
        .args(["-hide_banner", "-y", "-f", "lavfi", "-i", "testsrc=size=640x480:rate=1", "-frames:v", "1"])
        .arg(&image)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success());

    let video = dir.join("video.mp4");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut events = Vec::new();
    let r = easy_audio_streamer::video::create_loop_video(&ffmpeg(), &image.to_string_lossy(), &video, &cancel, |e| events.push(e))
        .unwrap_or_else(|e| panic!("{e}: {events:?}"));
    eprintln!("動画: {r:?}");
    assert!(video.is_file());
    assert!(r.bytes <= command::VIDEO_BUDGET_BYTES, "{r:?}");
    assert!(r.crf >= 1.0);
    assert!(events.iter().any(|e| matches!(e, easy_audio_streamer::video::VideoEvent::Progress { .. })));
    // 試しに作ったものは残らない
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(!left.iter().any(|n| n.to_string_lossy().contains(".try")), "{left:?}");
    // VRChat で再生できる形 (High・8 bit 4:2:0・BT.709・720p60・B フレームなし)
    let info = Command::new(ffmpeg()).arg("-hide_banner").arg("-i").arg(&video).output().unwrap();
    let info = String::from_utf8_lossy(&info.stderr).into_owned();
    assert!(info.contains("h264 (High)") && info.contains("yuv420p(tv, bt709, progressive)") && info.contains("1280x720") && info.contains("60 fps"), "{info}");
    let raw = std::fs::read(&video).unwrap();
    let raw = String::from_utf8_lossy(&raw);
    assert!(raw.contains("bframes=0") && raw.contains("qpmin=1"), "x264 の設定が違う");

    let receiver = Receiver::start(&["-listen", "1", "-i", "rtmp://127.0.0.1:11936/live/testkey"]);
    let s = settings(Server::Custom, "rtmp://127.0.0.1:11936/live/", Quality::AacNormal, true, &video.to_string_lossy(), &dev);
    stream_and_stop(&s, &receiver, &["Video: h264", "1280x720", "60 fps", "Audio: aac"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn unreachable_server_exits_with_error() {
    let Some(dev) = device() else { return eprintln!("no audio device; skipped") };
    let s = settings(Server::Custom, "rtmp://127.0.0.1:1/live", Quality::AacNormal, false, "", &dev);
    let (_proc, mut rx) = FfmpegProcess::spawn(&ffmpeg(), &command::stream_args(&s, false, AacEncoder::Native), process::Priority::Realtime).unwrap();
    let mut log = Vec::new();
    let code = drain_until_exit(&mut rx, Duration::from_secs(20), &mut log);
    assert!(matches!(code, Some(Some(c)) if c != 0), "expected failure exit, got {code:?}\n{}", log.join("\n"));
}

#[test]
#[ignore]
fn bad_device_triggers_fallback_pattern() {
    let s = settings(Server::Custom, "rtmp://127.0.0.1:1/live", Quality::AacNormal, false, "", "存在しないデバイス");
    let (_proc, mut rx) = FfmpegProcess::spawn(&ffmpeg(), &command::stream_args(&s, false, AacEncoder::Native), process::Priority::Realtime).unwrap();
    let mut log = Vec::new();
    let _ = drain_until_exit(&mut rx, Duration::from_secs(20), &mut log);
    assert!(
        log.iter().any(|l| command::detect_fallback(l).is_some()),
        "a missing device should produce an 'Error opening input' line that the app reacts to:\n{}",
        log.join("\n")
    );
}

#[test]
#[ignore]
fn coreaudio_aac_over_rtmp_to_local_server() {
    if !easy_audio_streamer::coreaudio::available() {
        return eprintln!("CoreAudio AAC が無いので飛ばします");
    }
    let Some(dev) = device() else { return eprintln!("no audio device; skipped") };
    let receiver = Receiver::start(&["-listen", "1", "-i", "rtmp://127.0.0.1:11937/live/testkey"]);
    let s = settings(Server::Custom, "rtmp://127.0.0.1:11937/live", Quality::AacHigh, false, "", &dev);
    let log = stream_and_stop_with(&s, AacEncoder::CoreAudio, &receiver, &["Audio: aac (LC)", "48000 Hz", "stereo"]);
    assert!(log.iter().any(|l| l.starts_with(Source::Encoder.tag()) && l.contains("CBR 320 kbps")), "{}", log.join("\n"));
}

#[test]
#[ignore]
fn coreaudio_aac_with_video_over_rtmp() {
    if !easy_audio_streamer::coreaudio::available() {
        return eprintln!("CoreAudio AAC が無いので飛ばします");
    }
    let Some(dev) = device() else { return eprintln!("no audio device; skipped") };
    let dir = work_dir("ca-video");
    let video = dir.join("video.mp4");
    let st = Command::new(ffmpeg())
        .args(["-hide_banner", "-y", "-f", "lavfi", "-i", "testsrc=size=1280x720:rate=60", "-t", "2", "-c:v", "libx264", "-g", "120", "-pix_fmt", "yuv420p"])
        .arg(&video)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success());
    let receiver = Receiver::start(&["-listen", "1", "-i", "rtmp://127.0.0.1:11938/live/testkey"]);
    let s = settings(Server::Custom, "rtmp://127.0.0.1:11938/live", Quality::AacHigh, true, &video.to_string_lossy(), &dev);
    stream_and_stop_with(&s, AacEncoder::CoreAudio, &receiver, &["Video: h264", "Audio: aac (LC)"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore]
fn coreaudio_fallback_pattern_on_bad_device() {
    if !easy_audio_streamer::coreaudio::available() {
        return eprintln!("CoreAudio AAC が無いので飛ばします");
    }
    let s = settings(Server::Custom, "rtmp://127.0.0.1:1/live", Quality::AacHigh, false, "", "存在しないデバイス");
    let (_stream, mut rx) = Stream::start(&ffmpeg(), &command::stream_plan(&s, false, AacEncoder::CoreAudio)).unwrap();
    let mut log = Vec::new();
    let code = drain_stream(&mut rx, Duration::from_secs(20), &mut log);
    assert!(
        log.iter().any(|l| l.starts_with(Source::Capture.tag()) && command::detect_fallback(l).is_some()),
        "the capture ffmpeg should report the device error that triggers the fallback:\n{}",
        log.join("\n")
    );
    assert!(matches!(code, Some(Some(c)) if c != 0), "the send side should end with an error: {code:?}");
}

/// 雑音の多い (重い) 画像: 何回か作って、予算 (`VIDEO_BUDGET_BYTES`、2 秒で 92 KB) をほぼ使い切る CRF を見つける
#[test]
#[ignore]
fn hard_image_uses_budget_in_few_attempts() {
    let dir = work_dir("hard");
    let image = dir.join("noisy.png");
    let st = Command::new(ffmpeg())
        .args(["-hide_banner", "-y", "-f", "lavfi", "-i", "testsrc2=s=1600x1200", "-vf", "noise=alls=12:allf=t", "-frames:v", "1"])
        .arg(&image)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success());
    let video = dir.join("video.mp4");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let t = Instant::now();
    let mut log = Vec::new();
    let r = easy_audio_streamer::video::create_loop_video(&ffmpeg(), &image.to_string_lossy(), &video, &cancel, |e| {
        if let easy_audio_streamer::video::VideoEvent::Log(l) = e {
            log.push(l)
        }
    })
    .unwrap();
    eprintln!("{r:?} in {:?}\n{}", t.elapsed(), log.join("\n"));
    assert!(r.bytes <= command::VIDEO_BUDGET_BYTES);
    assert!(r.bytes as f64 >= command::VIDEO_BUDGET_BYTES as f64 * 0.85, "予算を使い切れていない: {r:?}");
    assert!(r.attempts <= easy_audio_streamer::video::MAX_TRIES);
    let _ = std::fs::remove_dir_all(&dir);
}

/// キャンセルすると途中でやめ、何も残さない
#[test]
#[ignore]
fn video_creation_can_be_cancelled() {
    let dir = work_dir("cancel");
    let image = dir.join("noisy.png");
    let st = Command::new(ffmpeg())
        .args(["-hide_banner", "-y", "-f", "lavfi", "-i", "testsrc2=s=1600x1200", "-vf", "noise=alls=12:allf=t", "-frames:v", "1"])
        .arg(&image)
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success());
    let video = dir.join("video.mp4");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let c = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        c.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let t = Instant::now();
    let r = easy_audio_streamer::video::create_loop_video(&ffmpeg(), &image.to_string_lossy(), &video, &cancel, |_| {});
    eprintln!("{r:?} in {:?}", t.elapsed());
    assert!(r.is_err());
    assert!(t.elapsed() < Duration::from_secs(10), "キャンセルが遅い: {:?}", t.elapsed());
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, vec!["noisy.png".to_string()], "残ったもの: {left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 配信の途中で CoreAudio AAC が失敗すると EncoderFailed が届く (アプリはこれで、ほかの AAC に替えてやり直す)
#[test]
#[ignore]
fn coreaudio_failure_mid_stream_is_reported_as_encoder_failure() {
    use std::sync::atomic::Ordering;
    if !easy_audio_streamer::coreaudio::available() {
        return eprintln!("CoreAudio AAC が無いので飛ばします");
    }
    let Some(dev) = device() else { return eprintln!("no audio device; skipped") };
    let receiver = Receiver::start(&["-listen", "1", "-i", "rtmp://127.0.0.1:11939/live/testkey"]);
    let s = settings(Server::Custom, "rtmp://127.0.0.1:11939/live", Quality::AacHigh, false, "", &dev);
    // 約 3 秒 (48 kHz で 1 パケット 1024 サンプル) で失敗させる
    easy_audio_streamer::coreaudio::TEST_FAIL_AFTER_PACKETS.store(140, Ordering::SeqCst);
    let (_stream, mut rx) = Stream::start(&ffmpeg(), &command::stream_plan(&s, false, AacEncoder::CoreAudio)).unwrap();
    let mut recv_log = String::new();
    let started = receiver.wait_for(&["Audio: aac (LC)"], Duration::from_secs(15), &mut recv_log);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut failed = None;
    let mut log = Vec::new();
    while Instant::now() < deadline && failed.is_none() {
        match rx.try_recv() {
            Ok(StreamEvent::EncoderFailed(e)) => failed = Some(e),
            Ok(StreamEvent::Line(src, l)) => log.push(format!("{} {l}", src.tag())),
            Ok(StreamEvent::Ended(c)) => panic!("EncoderFailed より先に終わった ({c:?})\n{}", log.join("\n")),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    easy_audio_streamer::coreaudio::TEST_FAIL_AFTER_PACKETS.store(u64::MAX, Ordering::SeqCst);
    assert!(started, "失敗する前に配信が始まっていない\n{recv_log}");
    let e = failed.unwrap_or_else(|| panic!("EncoderFailed が届かない\n{}", log.join("\n")));
    assert_eq!(e, easy_audio_streamer::tr!(ca_encode_failed_test, packets = 140));
    assert!(log.iter().any(|l| l.contains("CBR 320 kbps")), "符号化が始まってから失敗したはず");
}
