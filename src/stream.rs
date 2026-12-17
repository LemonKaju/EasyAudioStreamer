//! 配信を動かす。ffmpeg 1 つのときも、CoreAudio AAC のとき
//! (取り込みの ffmpeg → このソフトで AAC → 送り出しの ffmpeg) も、同じ形で扱う。

use std::path::Path;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

use crate::command::StreamPlan;
use crate::coreaudio;
use crate::coreaudio::EncodeError;
use crate::process::{FfmpegProcess, Priority, ProcEvent};

/// ログの出どころ
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// 送り出しの ffmpeg (ffmpeg 1 つのときはそれ)
    Main,
    /// CoreAudio AAC のときの取り込みの ffmpeg
    Capture,
    /// CoreAudio AAC の符号化
    Encoder,
}

impl Source {
    /// ログの行の頭
    pub fn tag(self) -> &'static str {
        match self {
            Source::Main => "[FFMPEG]",
            Source::Capture => crate::tr!(tag_capture),
            Source::Encoder => "[CoreAudio AAC]",
        }
    }
}

#[derive(Debug)]
pub enum StreamEvent {
    Line(Source, String),
    /// CoreAudio AAC の準備ができなかった・途中で失敗した (ほかの AAC でやり直すとよい)
    EncoderFailed(String),
    /// 配信が終わった (送り出しの ffmpeg の終了コード)
    Ended(Option<i32>),
}

/// 動いている配信。落とすと中の ffmpeg を強制終了する
pub struct Stream {
    send: FfmpegProcess,
    capture: Option<FfmpegProcess>,
}

impl Stream {
    /// 始める。知らせは返した受け口に届く。`Ended` (送り出しの ffmpeg の終わり) は必ず 1 回届く。
    /// CoreAudio AAC のときは、取り込みの ffmpeg・符号化の知らせが `Ended` の後に届くことがある (受け手は無視してよい。
    /// 取り込みが失敗したときの理由の行は、それより前に届いている)
    pub fn start(ffmpeg: &Path, plan: &StreamPlan) -> std::io::Result<(Stream, UnboundedReceiver<StreamEvent>)> {
        let (tx, rx) = unbounded();
        match plan {
            StreamPlan::Single(args) => {
                let (send, events) = FfmpegProcess::spawn(ffmpeg, args, Priority::Realtime)?;
                forward(events, tx, Source::Main);
                Ok((Stream { send, capture: None }, rx))
            }
            StreamPlan::CoreAudio { capture, send, rate } => {
                // 送り出しを先に起動して、入り口 (標準入力) を受け取る
                let s = FfmpegProcess::spawn_with(ffmpeg, send, true, false, Priority::Realtime)?;
                let mut writer = s.stdin.ok_or_else(|| std::io::Error::other(crate::tr!(err_send_stdin)))?;
                let c = FfmpegProcess::spawn_with(ffmpeg, capture, false, true, Priority::Realtime)?;
                // 標準の ChildStdout は、パイプが閉じたときだけ Ok(0) を返す (途中の 0 バイトの書き込みでは返らない。tests/pipe.rs)
                let mut reader = c.stdout.ok_or_else(|| std::io::Error::other(crate::tr!(err_capture_stdout)))?;
                forward(s.events, tx.clone(), Source::Main);
                forward(c.events, tx.clone(), Source::Capture);
                let rate = *rate;
                std::thread::Builder::new().name("coreaudio-aac".into()).spawn(move || {
                    // 実時間の音声の処理として OS に知らせる (MMCSS の「Pro Audio」)
                    let _mmcss = Mmcss::pro_audio();
                    let t = tx.clone();
                    let result = coreaudio::encode_stream(&mut reader, &mut writer, rate, 2, coreaudio::BITRATE, move |info| {
                        let msg = crate::tr!(log_encoding, kbps = info.bitrate / 1000, rate = rate);
                        let _ = t.unbounded_send(StreamEvent::Line(Source::Encoder, msg));
                    });
                    let ev = match result {
                        Ok(_) => StreamEvent::Line(Source::Encoder, crate::tr!(log_encoding_done).into()),
                        // CoreAudio の準備・符号化の失敗: ほかの AAC でやり直せる (配信の途中でも)
                        Err(e @ (EncodeError::Setup(_) | EncodeError::Codec(_))) => StreamEvent::EncoderFailed(e.to_string()),
                        // 取り込み・送り出しの ffmpeg の側の問題: 配信はこのまま終わる (理由はそれぞれの ffmpeg の行にも出る)
                        Err(e) => StreamEvent::Line(Source::Encoder, e.to_string()),
                    };
                    // 入り口を閉じる前に知らせる (閉じると送り出しの ffmpeg が「入力を開けない」と言い出し、
                    // それより先に届くとフォールバックと取り違えるため)
                    let _ = tx.unbounded_send(ev);
                    // 入り口を閉じると送り出しの ffmpeg は残りを送って終わる
                    drop(writer);
                    drop(reader);
                })?;
                Ok((Stream { send: s.process, capture: Some(c.process) }, rx))
            }
        }
    }

    /// 丁寧に止める。CoreAudio AAC のときは取り込みを止める (残りを符号化して送り終えると送り出しも終わる)
    pub fn request_stop(&mut self) {
        match self.capture.as_mut() {
            Some(c) => c.request_stop(),
            None => self.send.request_stop(),
        }
    }

    pub fn kill(&mut self) {
        if let Some(c) = self.capture.as_mut() {
            c.kill();
        }
        self.send.kill();
    }

    pub fn is_running(&self) -> bool {
        self.send.is_running()
    }
}

/// 音声の処理のスレッドを MMCSS (マルチメディア クラス スケジューラ) に登録する。落とすと戻す
struct Mmcss(#[cfg(windows)] Option<windows::Win32::Foundation::HANDLE>);

impl Mmcss {
    fn pro_audio() -> Mmcss {
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
            let mut index = 0u32;
            let h = unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut index) }.ok();
            Mmcss(h)
        }
        #[cfg(not(windows))]
        Mmcss()
    }
}

impl Drop for Mmcss {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(h) = self.0 {
            unsafe {
                let _ = windows::Win32::System::Threading::AvRevertMmThreadCharacteristics(h);
            }
        }
    }
}

/// ffmpeg の知らせを配信の知らせにして送る
fn forward(mut events: UnboundedReceiver<ProcEvent>, tx: UnboundedSender<StreamEvent>, source: Source) {
    std::thread::spawn(move || {
        futures::executor::block_on(async move {
            while let Some(ev) = events.next().await {
                let out = match (ev, source) {
                    (ProcEvent::Line(l), s) => StreamEvent::Line(s, l),
                    (ProcEvent::Exit(code), Source::Main) => StreamEvent::Ended(code),
                    (ProcEvent::Exit(Some(0)), s) => StreamEvent::Line(s, crate::tr!(log_exited).into()),
                    (ProcEvent::Exit(code), s) => StreamEvent::Line(
                        s,
                        crate::tr!(log_exited_code, code = code.map(|c| c.to_string()).unwrap_or_else(|| crate::tr!(none).into())),
                    ),
                };
                let _ = tx.unbounded_send(out);
            }
        });
    });
}
