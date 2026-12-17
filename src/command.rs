//! FFmpeg に渡す引数を組み立てる (Electron 版の `src/utils/ffmpeg-command-generator.js` の移植)。
//!
//! 引数は Electron 版と 1 つずつ同じになるようにしてあり、`tests/fixtures/ffmpeg_args.json`
//! (Electron 版の生成器から `tools/gen_fixtures.js` で作った期待値) と突き合わせて確かめる。

/// 身内配布版だけに入れるサーバー (`private/servers.rs`。git に入れないので、公開のソースにも公開版の exe にも入らない)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivateServer {
    pub key: &'static str,
    pub label: &'static str,
    pub rtmp: Option<&'static str>,
    pub rtsp: Option<&'static str>,
}

/// 身内配布版のサーバーの一覧 (公開版は空)
#[cfg(feature = "private")]
pub const PRIVATE_SERVERS: &[PrivateServer] = include!(concat!(env!("CARGO_MANIFEST_DIR"), "/private/servers.rs"));
#[cfg(not(feature = "private"))]
pub const PRIVATE_SERVERS: &[PrivateServer] = &[];

/// 配信先のサーバー
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Server {
    TopazChat,
    Vrcdn,
    Nyan01,
    Nyan02,
    YouTube,
    Twitch,
    /// 身内配布版のサーバー (`PRIVATE_SERVERS` の番号)
    Private(u8),
    Custom,
}

impl Server {
    const BUILT_IN: [Server; 7] =
        [Server::TopazChat, Server::Vrcdn, Server::Nyan01, Server::Nyan02, Server::YouTube, Server::Twitch, Server::Custom];

    /// サーバー選択の一覧に出す順 (Electron 版の `index.html` と同じ)。
    /// YouTube は安定しないので一覧に出さない。身内配布版のサーバーは「カスタム」の前に並ぶ
    pub fn menu() -> Vec<Server> {
        let mut v = vec![Server::TopazChat, Server::Vrcdn, Server::Nyan01, Server::Nyan02, Server::Twitch];
        v.extend((0..PRIVATE_SERVERS.len().min(u8::MAX as usize)).map(|i| Server::Private(i as u8)));
        v.push(Server::Custom);
        v
    }

    fn private(self) -> Option<&'static PrivateServer> {
        match self {
            Server::Private(i) => PRIVATE_SERVERS.get(i as usize),
            _ => None,
        }
    }

    /// 設定ファイルに書く名前 (Electron 版の `<option value>` と同じ)
    pub fn key(self) -> &'static str {
        match self {
            Server::TopazChat => "TopazChat",
            Server::Vrcdn => "VRCDN",
            Server::Nyan01 => "Nyan01",
            Server::Nyan02 => "Nyan02",
            Server::YouTube => "YouTube",
            Server::Twitch => "Twitch",
            Server::Private(_) => self.private().map(|p| p.key).unwrap_or(""),
            Server::Custom => "Custom",
        }
    }

    /// 設定ファイルの名前から。公開版で身内配布版のサーバーの名前が来たら None (TopazChat にする)
    pub fn from_key(key: &str) -> Option<Server> {
        Server::BUILT_IN.into_iter().find(|s| s.key() == key).or_else(|| {
            PRIVATE_SERVERS.iter().position(|p| p.key == key).map(|i| Server::Private(i as u8))
        })
    }

    /// 一覧に出す名前
    pub fn label(self) -> &'static str {
        match self {
            Server::TopazChat => "TopazChat",
            Server::Vrcdn => "VRCDN",
            Server::Nyan01 => crate::tr!(server_nyan01),
            Server::Nyan02 => crate::tr!(server_nyan02),
            Server::YouTube => "YouTube",
            Server::Twitch => "Twitch",
            Server::Private(_) => self.private().map(|p| p.label).unwrap_or(""),
            Server::Custom => crate::tr!(server_custom),
        }
    }

    /// (RTMP の URL, RTSP の URL)。末尾にストリームキーを付けて使う
    fn urls(self) -> (Option<&'static str>, Option<&'static str>) {
        match self {
            Server::TopazChat => (Some("rtmp://topaz.chat/live/"), Some("rtsp://topaz.chat/live/")),
            Server::Vrcdn => (Some("rtmp://ingest.vrcdn.live/live/"), None),
            Server::Nyan01 => (Some("rtmp://stream-01.nyst.live/live/"), Some("rtsp://stream-01.nyst.live/")),
            Server::Nyan02 => (Some("rtmp://ingress.nyst.live/live/"), Some("rtsp://ingress.nyst.live/")),
            Server::YouTube => (Some("rtmp://a.rtmp.youtube.com/live2/"), None),
            Server::Twitch => (Some("rtmp://live-tyo.twitch.tv/app/"), None),
            Server::Private(_) => self.private().map(|p| (p.rtmp, p.rtsp)).unwrap_or((None, None)),
            Server::Custom => (None, None),
        }
    }

    /// AAC (RTMP) しか受け付けないサーバー
    pub fn forces_aac(self) -> bool {
        matches!(self, Server::YouTube | Server::Twitch | Server::Vrcdn)
    }

    /// 映像 (画像) が無いと配信できないサーバー
    pub fn requires_video(self) -> bool {
        matches!(self, Server::YouTube | Server::Twitch)
    }
}

/// 音質
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// PCM (最高音質)。RTSP で送る
    Pcm,
    /// AAC (高音質)。CoreAudio AAC (この PC にあれば優先) か libfdk_aac (差し替えた ffmpeg.exe にあれば) が使えるときだけ選べる
    AacHigh,
    /// AAC (並音質)。標準の aac エンコーダー
    AacNormal,
}

impl Quality {
    pub fn key(self) -> &'static str {
        match self {
            Quality::Pcm => "PCM",
            Quality::AacHigh => "AAC_HIGH",
            Quality::AacNormal => "AAC_NORMAL",
        }
    }

    pub fn from_key(key: &str) -> Option<Quality> {
        match key {
            "PCM" => Some(Quality::Pcm),
            "AAC_HIGH" => Some(Quality::AacHigh),
            "AAC_NORMAL" => Some(Quality::AacNormal),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Quality::Pcm => crate::tr!(quality_pcm),
            Quality::AacHigh => crate::tr!(quality_aac_high),
            Quality::AacNormal => crate::tr!(quality_aac_normal),
        }
    }

    pub fn is_aac(self) -> bool {
        !matches!(self, Quality::Pcm)
    }

    /// 音質の一覧 (Electron 版と同じく、AAC は高音質のエンコーダーの有無でどちらか 1 つだけ出す)
    pub fn menu(has_high: bool) -> [Quality; 2] {
        [Quality::Pcm, Quality::default_aac(has_high)]
    }

    /// PCM が選べないときに代わりに選ぶ AAC
    pub fn default_aac(has_high: bool) -> Quality {
        if has_high { Quality::AacHigh } else { Quality::AacNormal }
    }
}

/// 音質の一覧のうち、選べないもの
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QualityRestriction {
    pub disable_pcm: bool,
    pub disable_aac: bool,
}

impl QualityRestriction {
    /// サーバー (カスタムなら入力された URL) に合わせて、使えない音声コーデックを決める
    pub fn for_server(server: Server, custom_url: &str) -> Self {
        let mut r = QualityRestriction::default();
        if server == Server::Custom {
            match custom_url_protocol(custom_url) {
                Some(Protocol::Rtsp) => r.disable_aac = true,
                Some(Protocol::Rtmp) => r.disable_pcm = true,
                None => {}
            }
        } else {
            // 決まったサーバーは、URL の無い方の音声コーデックを選べなくする (身内配布版のサーバーは片方だけのこともある)
            let (rtmp, rtsp) = server.urls();
            r.disable_pcm = server.forces_aac() || rtsp.is_none();
            r.disable_aac = rtmp.is_none();
        }
        r
    }

    pub fn allows(self, q: Quality) -> bool {
        if q.is_aac() { !self.disable_aac } else { !self.disable_pcm }
    }

    /// 今の選択が使えないときに切り替える先 (使えるなら `current` のまま)
    pub fn coerce(self, current: Quality, has_fdk_aac: bool) -> Quality {
        if self.allows(current) {
            current
        } else if !self.disable_pcm {
            Quality::Pcm
        } else {
            Quality::default_aac(has_fdk_aac)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Rtmp,
    Rtsp,
}

/// カスタムの URL の種類 (大文字・小文字と前後の空白は区別しない)
pub fn custom_url_protocol(url: &str) -> Option<Protocol> {
    let u = url.trim().to_ascii_lowercase();
    if u.starts_with("rtsp://") {
        Some(Protocol::Rtsp)
    } else if u.starts_with("rtmp://") {
        Some(Protocol::Rtmp)
    } else {
        None
    }
}

/// AAC のエンコーダー (使えるうちで一番よいものを使う)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AacEncoder {
    /// CoreAudio AAC (CBR 320 kbps)。この PC の CoreAudioToolbox.dll をこのソフトが直接呼ぶ
    CoreAudio,
    /// libfdk_aac (差し替えた ffmpeg.exe にあるとき)
    Fdk,
    /// ffmpeg の標準の aac
    Native,
}

/// この PC・この ffmpeg.exe で使える AAC のエンコーダー
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AacEncoders {
    pub coreaudio: bool,
    pub fdk: bool,
}

impl AacEncoders {
    /// 使うエンコーダー: CoreAudio AAC > libfdk_aac > 標準の aac
    pub fn best(self) -> AacEncoder {
        if self.coreaudio {
            AacEncoder::CoreAudio
        } else if self.fdk {
            AacEncoder::Fdk
        } else {
            AacEncoder::Native
        }
    }

    /// 「AAC (高音質)」を出すか
    pub fn has_high(self) -> bool {
        self.coreaudio || self.fdk
    }
}

/// 配信の設定
#[derive(Clone, Debug)]
pub struct StreamSettings {
    pub server: Server,
    pub custom_url: String,
    pub stream_key: String,
    pub audio_device: String,
    pub quality: Quality,
    pub use_video: bool,
    /// 事前に作ったループ用の動画 (`use_video` のとき)
    pub video_file_path: String,
}

impl StreamSettings {
    /// 配信先の URL (ストリームキー込み)
    pub fn url(&self) -> String {
        if self.server == Server::Custom {
            // 「rtmp://example.net」でも「rtmp://example.net/」でも「rtmp://example.net/キー」にする
            let base = self.custom_url.trim();
            let base = base.strip_suffix('/').unwrap_or(base);
            format!("{base}/{}", self.stream_key)
        } else {
            let pcm_requested = self.quality == Quality::Pcm && !self.server.forces_aac();
            let (rtmp, rtsp) = self.server.urls();
            let base = if pcm_requested { rtsp.or(rtmp) } else { rtmp.or(rtsp) };
            format!("{}{}", base.unwrap_or_default(), self.stream_key)
        }
    }

    pub fn is_rtsp(&self) -> bool {
        self.url().get(..7).is_some_and(|p| p.eq_ignore_ascii_case("rtsp://"))
    }
}

/// 送り出しの多重化の設定 (RTSP・RTMP で共通。RTSP 用の指定は flv では使われないだけで害はない)
pub const MUX_OPTIONS: [&str; 8] =
    ["-rtsp_transport", "tcp", "-flush_packets", "1", "-buffer_size", "65536", "-pkt_size", "1200"];

/// 声を取り込むときのサンプリング周波数 (フォールバックでは 44.1 kHz に変換する)
pub fn capture_rate(is_fallback: bool) -> u32 {
    if is_fallback { 44_100 } else { 48_000 }
}

/// どう ffmpeg を動かすか
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamPlan {
    /// ffmpeg 1 つで取り込み・符号化・送り出し
    Single(Vec<String>),
    /// CoreAudio AAC: `capture` の ffmpeg が f32le の PCM を標準出力に出し、このソフトが AAC (ADTS) にして、
    /// `send` の ffmpeg の標準入力に渡す (`-c:a copy` で送る)
    CoreAudio { capture: Vec<String>, send: Vec<String>, rate: u32 },
}

impl StreamPlan {
    /// ログ・テスト用に、ffmpeg の引数をまとめて見る
    pub fn commands(&self) -> Vec<&[String]> {
        match self {
            StreamPlan::Single(a) => vec![a],
            StreamPlan::CoreAudio { capture, send, .. } => vec![capture, send],
        }
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|x| x.to_string()).collect()
}

/// 音声デバイスの入力の指定 (`-f dshow ... -i audio=...`)
fn dshow_input(s: &StreamSettings, is_fallback: bool) -> Vec<String> {
    let mut a = strings(&["-f", "dshow"]);
    if !is_fallback {
        a.extend(strings(&["-sample_rate", "48000", "-sample_size", "16"]));
    }
    a.extend(["-i".to_string(), format!("audio={}", s.audio_device)]);
    a
}

/// 送り出しの部分 (`-strict 2` から URL まで)
fn output_tail(s: &StreamSettings) -> Vec<String> {
    let mut a = strings(&["-strict", "2"]);
    a.extend(strings(&MUX_OPTIONS));
    if s.is_rtsp() {
        a.extend(strings(&["-f", "rtsp"]));
    } else {
        a.extend(strings(&["-f", "flv"]));
    }
    a.push(s.url());
    a
}

/// 配信の ffmpeg の動かし方。
///
/// * `is_fallback`: 音声デバイスの形式の指定 (48 kHz・16 bit) で失敗したときの 2 回目 (指定を外して 44.1 kHz に変換する)
/// * `aac`: AAC で送るときに使うエンコーダー (RTSP は PCM なので使わない)
pub fn stream_plan(s: &StreamSettings, is_fallback: bool, aac: AacEncoder) -> StreamPlan {
    let is_rtsp = s.is_rtsp();
    if !is_rtsp && aac == AacEncoder::CoreAudio {
        let rate = capture_rate(is_fallback);
        // 取り込み: 進み具合は送る側だけが出す
        let mut capture = strings(&["-v", "verbose", "-nostats"]);
        capture.extend(dshow_input(s, is_fallback));
        capture.extend(strings(&["-map", "0:a:0", "-ac", "2", "-ar", &rate.to_string(), "-f", "f32le", "pipe:1"]));
        // 送り出し: 標準入力の ADTS を待たずに始めるよう、調べる量を小さくする
        let mut send = strings(&["-v", "verbose"]);
        if s.use_video {
            send.extend(strings(&["-re", "-stream_loop", "-1", "-i", &s.video_file_path]));
        }
        send.extend(strings(&["-f", "aac", "-probesize", "32", "-analyzeduration", "0", "-i", "pipe:0"]));
        if s.use_video {
            // 動画はループで終わらないので、音声 (標準入力) が終わったら送り終える (止めるとき)
            send.extend(strings(&["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-shortest"]));
        } else {
            send.extend(strings(&["-map", "0:a:0"]));
        }
        send.extend(strings(&["-c:a", "copy"]));
        send.extend(output_tail(s));
        return StreamPlan::CoreAudio { capture, send, rate };
    }
    StreamPlan::Single(stream_args(s, is_fallback, aac))
}

/// ffmpeg 1 つで配信するときの引数 (`aac` が CoreAudio のときは標準の aac にする。CoreAudio は `stream_plan` で)
pub fn stream_args(s: &StreamSettings, is_fallback: bool, aac: AacEncoder) -> Vec<String> {
    let is_rtsp = s.is_rtsp();
    let is_vrcdn = s.server == Server::Vrcdn;

    let mut a = strings(&["-v", "verbose"]);
    // 動画の入力 (事前に作った 2 秒の動画をループ)。-re はこの動画にだけ掛ける (音声デバイスはもともと実時間)
    if s.use_video {
        a.extend(strings(&["-re", "-stream_loop", "-1", "-i", &s.video_file_path]));
    }
    a.extend(dshow_input(s, is_fallback));

    if s.use_video {
        a.extend(strings(&["-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy"]));
    } else {
        a.extend(strings(&["-map", "0:a:0"]));
    }

    // 音声のエンコード (RTSP は PCM、RTMP は AAC)
    if is_rtsp {
        a.extend(strings(&["-c:a", "pcm_s16be", "-ac", "2"]));
    } else if aac == AacEncoder::Fdk {
        a.extend(strings(&["-c:a", "libfdk_aac"]));
        if is_vrcdn {
            a.extend(strings(&["-b:a", "320k", "-ac", "2"]));
        } else {
            a.extend(strings(&["-b:a", "512k", "-cutoff", "20000", "-ac", "2"]));
        }
    } else {
        a.extend(strings(&["-c:a", "aac", "-b:a", "320k", "-aac_coder", "twoloop", "-ac", "2"]));
    }
    if is_fallback {
        a.extend(strings(&["-ar", "44100"]));
    }

    a.extend(output_tail(s));
    a
}

/// 作る動画の長さ (秒)。進み具合の計算に使う
pub const VIDEO_SECONDS: f32 = 2.0;
/// 作る動画のフレーム数 (60 fps × 2 秒)
pub const VIDEO_FRAMES: u32 = 120;
/// 2 秒の動画の大きさの上限 (バイト)。
///
/// 画質はキーフレームに全部持たせるので、2 秒分のほぼ全部が 1 秒の中で送られる。
/// TopazChat の上限 2320 kbps から PCM の音声 1536 kbps を引いた 784 kbps の余裕を、1 秒ごとに数えても超えないようにする
/// (RTP / RTSP の分 1.3% ほどを引いて、映像は 1 秒で 736 kbps = 92 KB まで)。平均では約 368 kbps になる
pub const VIDEO_BUDGET_BYTES: u64 = 92_000;

/// 画像を 1280x720 にする絵の処理 (RGB のまま lanczos で縮小・拡大して黒で余白を付け、BT.709・限定範囲の 4:2:0 にする)。
/// 透明な部分は黒にする (premultiply)。色の情報 (BT.709) をフレームに付けて、エンコーダーが動画にも書くようにする
pub const VIDEO_FILTER: &str = concat!(
    "format=rgba,premultiply=inplace=1,",
    "scale=1280:720:force_original_aspect_ratio=decrease:flags=lanczos+accurate_rnd+full_chroma_int+full_chroma_inp,",
    "pad=1280:720:(ow-iw)/2:(oh-ih)/2:black,",
    "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p,",
    "setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv"
);

/// 画像から 720p60 の 2 秒の H.264 動画を作る ffmpeg の引数 (配信中はこれをループして軽くする)。
///
/// 静止画をループするので、画質はキーフレーム (先頭の I フレーム) にすべて持たせ、続く P フレームは QP を 51 に決めて
/// (`zones=1,119,q=51`) すべてスキップにする (1 フレーム 40 バイトほど)。前の版は VBV で I フレームを抑え、
/// P フレームが 2 秒かけて画質を上げていたので、ループのたびに画質が揺れた。P フレームの QP を決めないと、
/// mbtree で P フレームの QP が I より低くなり、変わらない絵に量を使ってしまう (同じ画質で 1.5〜2 倍の大きさ)。
/// `crf` は `video::create_loop_video` が、2 秒全体が `VIDEO_BUDGET_BYTES` に収まる、いちばん良い値を探す。
///
/// 再生の互換性 (VRChat の動画プレイヤー・Quest のハードウェア デコーダー):
/// High プロファイル・レベル 4.1・8 bit 4:2:0・B フレームなし・参照 1 枚。CRF は 1 以上・QP も 1 以上なので、
/// ロスレス (High 4:4:4 Predictive) にはならない
pub fn video_creation_args(image_path: &str, output_path: &str, crf: f32) -> Vec<String> {
    let crf = format!("{:.1}", crf.clamp(1.0, 51.0));
    [
        "-hide_banner", "-framerate", "60", "-loop", "1", "-i", image_path,
        "-vf", VIDEO_FILTER, "-frames:v", "120",
        "-c:v", "libx264", "-preset", "placebo", "-tune", "stillimage", "-threads", "1",
        // stillimage の強い psy (2.0:0.7) は、雑音の多い画像で P フレームごとに雑音を描き直して量を無駄にするので弱める
        "-x264-params", "psy-rd=1.0,0.0:qpmin=1:zones=1,119,q=51",
        "-profile:v", "high", "-level:v", "4.1", "-bf", "0", "-refs", "1",
        "-crf", &crf, "-g", "120", "-keyint_min", "120", "-sc_threshold", "0",
        "-f", "mp4", "-y", output_path,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// `ffmpeg -list_devices true -f dshow -i dummy` の出力から音声デバイスの名前を取り出す
pub fn parse_audio_devices(output: &str) -> Vec<String> {
    let mut devices = Vec::new();
    for line in output.lines() {
        if line.contains('"') && line.contains("(audio)") {
            let mut parts = line.splitn(3, '"');
            parts.next();
            if let (Some(name), Some(_)) = (parts.next(), parts.next())
                && !name.is_empty()
            {
                devices.push(name.to_string());
            }
        }
    }
    devices
}

/// ffmpeg の進み具合の行の `time=HH:MM:SS.xx` を秒にする
pub fn parse_progress_seconds(line: &str) -> Option<f32> {
    let rest = &line[line.find("time=")? + 5..];
    let t = rest.split_whitespace().next()?;
    let mut parts = t.split(':');
    let h: f32 = parts.next()?.parse().ok()?;
    let m: f32 = parts.next()?.parse().ok()?;
    let s: f32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(h * 3600.0 + m * 60.0 + s)
}

/// 配信の出力から、やり直しで直るかもしれない失敗を見つける
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackTrigger {
    /// 音声デバイスを 48 kHz で開けなかった
    Input,
    /// エンコーダー (libfdk_aac) が無かった
    Encoder,
}

pub fn detect_fallback(line: &str) -> Option<FallbackTrigger> {
    if line.contains("Unknown encoder") || line.contains("Encoder not found") {
        Some(FallbackTrigger::Encoder)
    } else if line.contains("Unknown input format") || line.contains("Error opening input") {
        Some(FallbackTrigger::Input)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../tests/fixtures/ffmpeg_args.json")).unwrap()
    }

    /// Electron 版の引数に、2026-12 の仕様変更を当てたもの:
    /// * 多重化の設定を `MUX_OPTIONS` に統一 (`-fflags nobuffer+flush_packets -buffer_size 0`・RTSP の
    ///   `-rtsp_transport tcp -pkt_size 1300`・`-rtpflags latm` (PCM では効かない) をやめる)
    /// * libfdk_aac の 544k を 512k に
    /// * `-re` はループする動画にだけ (仕様書どおり。音声だけの配信には付けない)
    /// * 音声デバイスに `-sample_size 16` も指定する (仕様書どおり。フォールバックでは外す)
    fn apply_spec_changes(old: &[String], use_video: bool, is_fallback: bool) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        let mut i = 0;
        while i < old.len() {
            let pair = (old[i].as_str(), old.get(i + 1).map(String::as_str));
            match pair {
                ("-fflags", Some("nobuffer+flush_packets")) | ("-buffer_size", Some("0")) | ("-rtsp_transport", Some("tcp"))
                | ("-pkt_size", Some("1300")) | ("-rtpflags", Some("latm")) => {
                    i += 2;
                    continue;
                }
                ("-re", _) if !use_video => {
                    i += 1;
                    continue;
                }
                ("544k", _) => a.push("512k".into()),
                ("-sample_rate", Some("48000")) if !is_fallback => {
                    a.extend(["-sample_rate", "48000", "-sample_size", "16"].map(String::from));
                    i += 2;
                    continue;
                }
                ("-strict", Some("2")) => {
                    a.extend(["-strict", "2"].map(String::from));
                    a.extend(MUX_OPTIONS.map(String::from));
                    i += 2;
                    continue;
                }
                _ => a.push(old[i].clone()),
            }
            i += 1;
        }
        a
    }

    /// Electron 版の生成器 (サーバー × 音質 × 画像 × フォールバック × libfdk_aac の 264 通り) に、
    /// 仕様変更 (`apply_spec_changes`) を当てたものと同じ引数になる
    #[test]
    fn stream_args_match_electron_version_with_spec_changes() {
        let f = fixture();
        let cases = f["cases"].as_array().unwrap();
        assert!(cases.len() > 200);
        for c in cases {
            let i = &c["input"];
            let server = Server::from_key(i["serverPreset"].as_str().unwrap()).unwrap();
            let s = StreamSettings {
                server,
                custom_url: i["customServerUrl"].as_str().unwrap().to_string(),
                stream_key: i["streamKey"].as_str().unwrap().to_string(),
                audio_device: i["audioDevice"].as_str().unwrap().to_string(),
                quality: Quality::from_key(i["audioQuality"].as_str().unwrap()).unwrap(),
                use_video: i["useVideo"].as_bool().unwrap(),
                video_file_path: i["videoFilePath"].as_str().unwrap().to_string(),
            };
            let old: Vec<String> =
                c["args"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
            let fallback = i["isFallback"].as_bool().unwrap();
            let expected = apply_spec_changes(&old, s.use_video, fallback);
            let aac = if i["hasFdkAac"].as_bool().unwrap() { AacEncoder::Fdk } else { AacEncoder::Native };
            let got = stream_args(&s, fallback, aac);
            assert_eq!(got, expected, "input: {i}");
            // CoreAudio が無ければ ffmpeg 1 つ
            assert_eq!(stream_plan(&s, fallback, aac), StreamPlan::Single(expected));
        }
    }

    /// VRChat で再生できる形: High・レベル 4.1・B フレームなし・ロスレスにならない・BT.709 の色
    #[test]
    fn video_args_are_vrchat_compatible() {
        let a = video_creation_args("in.png", "out.mp4", 0.0).join(" ");
        for must in [
            "-c:v libx264", "-profile:v high", "-level:v 4.1", "-bf 0", "-refs 1", "-g 120", "-sc_threshold 0",
            "-frames:v 120", "qpmin=1", "zones=1,119,q=51", "out_color_matrix=bt709", "colorspace=bt709",
        ] {
            assert!(a.contains(must), "{must} が無い: {a}");
        }
        // CRF は 1 より下げない (0 はロスレスになり VRChat で再生できない)
        assert!(a.contains("-crf 1.0"), "{a}");
        assert!(video_creation_args("in.png", "out.mp4", 24.84).join(" ").contains("-crf 24.8"));
        // ループ中に画質を揺らす VBV は使わない
        assert!(!a.contains("-maxrate") && !a.contains("-bufsize") && !a.contains("zerolatency"));
    }

    #[test]
    fn custom_url_joins_with_single_slash() {
        let mut s = StreamSettings {
            server: Server::Custom,
            custom_url: "rtmp://example.net".into(),
            stream_key: "StreamKey".into(),
            audio_device: "x".into(),
            quality: Quality::AacNormal,
            use_video: false,
            video_file_path: String::new(),
        };
        assert_eq!(s.url(), "rtmp://example.net/StreamKey");
        s.custom_url = "rtmp://example.net/".into();
        assert_eq!(s.url(), "rtmp://example.net/StreamKey");
        s.custom_url = "  RTSP://example.net/ ".into();
        assert_eq!(s.url(), "RTSP://example.net/StreamKey");
        assert!(stream_args(&s, false, AacEncoder::Native).contains(&"pcm_s16be".to_string()));
    }

    fn line(a: &[String]) -> String {
        a.join(" ")
    }

    /// 仕様書の形 (音声だけ・PCM・RTSP)
    #[test]
    fn audio_only_pcm_matches_spec_shape() {
        let s = StreamSettings {
            server: Server::TopazChat,
            custom_url: String::new(),
            stream_key: "KEY".into(),
            audio_device: "マイク".into(),
            quality: Quality::Pcm,
            use_video: false,
            video_file_path: String::new(),
        };
        assert_eq!(
            line(&stream_args(&s, false, AacEncoder::Native)),
            "-v verbose -f dshow -sample_rate 48000 -sample_size 16 -i audio=マイク -map 0:a:0 -c:a pcm_s16be -ac 2 \
             -strict 2 -rtsp_transport tcp -flush_packets 1 -buffer_size 65536 -pkt_size 1200 -f rtsp rtsp://topaz.chat/live/KEY"
        );
        assert_eq!(
            line(&stream_args(&s, true, AacEncoder::Native)),
            "-v verbose -f dshow -i audio=マイク -map 0:a:0 -c:a pcm_s16be -ac 2 -ar 44100 \
             -strict 2 -rtsp_transport tcp -flush_packets 1 -buffer_size 65536 -pkt_size 1200 -f rtsp rtsp://topaz.chat/live/KEY"
        );
        // PCM は CoreAudio があっても ffmpeg 1 つ
        assert!(matches!(stream_plan(&s, false, AacEncoder::CoreAudio), StreamPlan::Single(_)));
    }

    #[test]
    fn fdk_uses_512k_except_vrcdn() {
        let mut s = StreamSettings {
            server: Server::TopazChat,
            custom_url: String::new(),
            stream_key: "K".into(),
            audio_device: "d".into(),
            quality: Quality::AacHigh,
            use_video: false,
            video_file_path: String::new(),
        };
        assert!(line(&stream_args(&s, false, AacEncoder::Fdk)).contains("-c:a libfdk_aac -b:a 512k -cutoff 20000 -ac 2"));
        s.server = Server::Vrcdn;
        assert!(line(&stream_args(&s, false, AacEncoder::Fdk)).contains("-c:a libfdk_aac -b:a 320k -ac 2"));
    }

    /// CoreAudio AAC: 取り込みの ffmpeg → (このソフト) → 送り出しの ffmpeg
    #[test]
    fn coreaudio_plan() {
        let s = StreamSettings {
            server: Server::Vrcdn,
            custom_url: String::new(),
            stream_key: "K".into(),
            audio_device: "マイク".into(),
            quality: Quality::AacHigh,
            use_video: true,
            video_file_path: "C:\\v.mp4".into(),
        };
        let StreamPlan::CoreAudio { capture, send, rate } = stream_plan(&s, false, AacEncoder::CoreAudio) else {
            panic!("CoreAudio の形になるはず")
        };
        assert_eq!(rate, 48_000);
        assert_eq!(
            line(&capture),
            "-v verbose -nostats -f dshow -sample_rate 48000 -sample_size 16 -i audio=マイク -map 0:a:0 -ac 2 -ar 48000 -f f32le pipe:1"
        );
        assert_eq!(
            line(&send),
            "-v verbose -re -stream_loop -1 -i C:\\v.mp4 -f aac -probesize 32 -analyzeduration 0 -i pipe:0 \
             -map 0:v:0 -map 1:a:0 -c:v copy -shortest -c:a copy \
             -strict 2 -rtsp_transport tcp -flush_packets 1 -buffer_size 65536 -pkt_size 1200 -f flv rtmp://ingest.vrcdn.live/live/K"
        );
        // フォールバックは形式の指定を外して 44.1 kHz
        let StreamPlan::CoreAudio { capture, rate, .. } = stream_plan(&s, true, AacEncoder::CoreAudio) else { panic!() };
        assert_eq!(rate, 44_100);
        assert!(line(&capture).contains("-f dshow -i audio=マイク -map 0:a:0 -ac 2 -ar 44100 -f f32le pipe:1"));
    }

    #[test]
    fn encoder_priority() {
        assert_eq!(AacEncoders { coreaudio: true, fdk: true }.best(), AacEncoder::CoreAudio);
        assert_eq!(AacEncoders { coreaudio: false, fdk: true }.best(), AacEncoder::Fdk);
        assert_eq!(AacEncoders::default().best(), AacEncoder::Native);
        assert!(!AacEncoders::default().has_high());
    }

    /// URL が片方しか無いサーバーは、そちらの音声コーデックだけ選べる
    #[test]
    fn restriction_follows_available_urls() {
        assert_eq!(QualityRestriction::for_server(Server::TopazChat, ""), QualityRestriction::default());
        for s in [Server::Vrcdn, Server::Twitch, Server::YouTube] {
            assert_eq!(QualityRestriction::for_server(s, ""), QualityRestriction { disable_pcm: true, disable_aac: false });
        }
        for (i, p) in PRIVATE_SERVERS.iter().enumerate() {
            let r = QualityRestriction::for_server(Server::Private(i as u8), "");
            assert_eq!(r.disable_pcm, p.rtsp.is_none());
            assert_eq!(r.disable_aac, p.rtmp.is_none());
        }
    }

    #[test]
    fn private_servers_only_in_private_build() {
        assert_eq!(PRIVATE_SERVERS.is_empty(), !cfg!(feature = "private"));
        let menu = Server::menu();
        assert!(!menu.contains(&Server::YouTube));
        assert_eq!(menu.last(), Some(&Server::Custom));
        // 身内配布版のサーバーは「カスタム」の前に並び、名前で行き来でき、URL にストリームキーが付く
        for (i, p) in PRIVATE_SERVERS.iter().enumerate() {
            let s = Server::Private(i as u8);
            assert!(menu.contains(&s));
            assert_eq!(Server::from_key(p.key), Some(s));
            let settings = StreamSettings {
                server: s,
                custom_url: String::new(),
                stream_key: "K".into(),
                audio_device: "d".into(),
                quality: Quality::Pcm,
                use_video: false,
                video_file_path: String::new(),
            };
            assert_eq!(settings.url(), format!("{}K", p.rtsp.or(p.rtmp).unwrap()));
        }
    }

    #[test]
    fn quality_restrictions() {
        let r = QualityRestriction::for_server(Server::Vrcdn, "");
        assert!(r.disable_pcm && !r.disable_aac);
        assert_eq!(r.coerce(Quality::Pcm, true), Quality::AacHigh);
        assert_eq!(r.coerce(Quality::Pcm, false), Quality::AacNormal);
        let r = QualityRestriction::for_server(Server::Custom, " RTSP://a");
        assert!(r.disable_aac && !r.disable_pcm);
        assert_eq!(r.coerce(Quality::AacNormal, false), Quality::Pcm);
        let r = QualityRestriction::for_server(Server::Custom, "http://a");
        assert_eq!(r, QualityRestriction::default());
        let r = QualityRestriction::for_server(Server::TopazChat, "");
        assert_eq!(r.coerce(Quality::AacNormal, false), Quality::AacNormal);
    }

    #[test]
    fn parses_device_list() {
        let out = r#"[dshow @ 000001] "HD Webcam" (video)
[dshow @ 000001]   Alternative name "@device_pnp_\\?\usb#vid"
[dshow @ 000001] "マイク (Realtek(R) Audio)" (audio)
[dshow @ 000001]   Alternative name "@device_cm_{33D9A762}\wave_{1234}"
[dshow @ 000001] "CABLE Output (VB-Audio Virtual Cable)" (audio)
dummy: Immediate exit requested"#;
        assert_eq!(parse_audio_devices(out), vec!["マイク (Realtek(R) Audio)", "CABLE Output (VB-Audio Virtual Cable)"]);
    }

    #[test]
    fn parses_progress() {
        let line = "frame=   60 fps= 12 q=-1.0 size=  256kB time=00:00:01.50 bitrate=1398.1kbits/s speed=0.3x";
        assert_eq!(parse_progress_seconds(line), Some(1.5));
        assert_eq!(parse_progress_seconds("time=N/A bitrate=N/A"), None);
        assert_eq!(parse_progress_seconds("no time here"), None);
    }

    #[test]
    fn fallback_detection() {
        assert_eq!(detect_fallback("[in#1 @ 0] Error opening input: I/O error"), Some(FallbackTrigger::Input));
        assert_eq!(detect_fallback("Unknown encoder 'libfdk_aac'"), Some(FallbackTrigger::Encoder));
        assert_eq!(detect_fallback("Stream mapping:"), None);
    }
}
