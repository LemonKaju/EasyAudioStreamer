//! 設定の読み書き。
//!
//! Electron 版と同じ場所 (`%APPDATA%\かんたん音声配信ソフト\config.json`) と同じ項目名を使うので、
//! Electron 版からそのまま乗り換えても前回の設定が引き継がれる。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Electron 版の `app.getPath('userData')` と同じフォルダ名 (package.json の productName)
pub const APP_DIR_NAME: &str = "かんたん音声配信ソフト";

const KNOWN_KEYS: [&str; 13] = [
    "lastStreamKey",
    "lastServer",
    "lastCustomUrl",
    "lastAudioDevice",
    "lastManualDeviceName",
    "lastUseManualDevice",
    "lastQuality",
    "lastUseVideo",
    "lastImagePath",
    "launchCount",
    "cpuPlacement",
    "logOpen",
    "videoVersion",
];

/// 「OBS配信に挑戦してみませんか？」を出し始める起動回数
pub const PROMOTION_LAUNCH_COUNT: u64 = 3;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub last_stream_key: String,
    pub last_server: String,
    pub last_custom_url: String,
    pub last_audio_device: String,
    pub last_manual_device_name: String,
    pub last_use_manual_device: bool,
    pub last_quality: String,
    pub last_use_video: bool,
    /// Electron 版は未選択のとき `null` を書くことがある
    pub last_image_path: Option<String>,
    pub launch_count: u64,
    /// CPU の配置 (`cpu.rs`): "auto" (既定) か "off" (OS に任せる)。画面には出さない。Electron 版にはない項目
    pub cpu_placement: String,
    /// ログ欄を開いているか。項目が無いとき: 設定ファイルも無い (初めて) なら閉じる、
    /// 前の版の設定ファイルから移ってきたなら開く (`load` で決める)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_open: Option<bool>,
    /// video.mp4 をどの作り方で作ったか (`video::FORMAT_VERSION`)。違えば作り直す
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_version: Option<u32>,
    /// 知らない項目も消さずに書き戻す
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            last_stream_key: String::new(),
            last_server: "TopazChat".into(),
            last_custom_url: String::new(),
            last_audio_device: String::new(),
            last_manual_device_name: String::new(),
            last_use_manual_device: false,
            last_quality: "PCM".into(),
            last_use_video: false,
            last_image_path: None,
            launch_count: 0,
            cpu_placement: "auto".into(),
            log_open: None,
            video_version: None,
            extra: Default::default(),
        }
    }
}

impl Config {
    /// 読み込む。無い・壊れているときは既定値 (Electron 版と同じ)。項目ごとに型が違うものは既定値にする
    pub fn load(path: &Path) -> Config {
        Self::load_with_status(path).0
    }

    /// 読み込む。ファイルはあるのに読めなかった (使用中・権限など) ときは `LoadStatus::Unreadable`
    /// (このときは起動時に書き戻さない。本当の設定を既定値で上書きしないように)
    pub fn load_with_status(path: &Path) -> (Config, LoadStatus) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            // 初めて: ログ欄は閉じておく
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return (Config { log_open: Some(false), ..Config::default() }, LoadStatus::Missing);
            }
            Err(_) => return (Config { log_open: Some(true), ..Config::default() }, LoadStatus::Unreadable),
        };
        // UTF-8 でない文字 (別の文字コードで手で直したなど) は置き換えて読む (Electron 版と同じく読めるところは読む)
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_start_matches('\u{feff}');
        let mut c = match serde_json::from_str::<Config>(text) {
            Ok(c) => c,
            Err(_) => Self::load_lenient(text),
        };
        // 前の版 (Electron 版・ログ欄を畳めなかった版) から移ってきた: 今までどおり開いておく
        c.log_open.get_or_insert(true);
        (c, LoadStatus::Loaded)
    }

    /// 一部の項目の型が違っても、読める項目は読む
    fn load_lenient(text: &str) -> Config {
        let mut c = Config::default();
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text) else {
            return c;
        };
        let s = |k: &str| map.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let b = |k: &str| map.get(k).and_then(|v| v.as_bool());
        if let Some(v) = s("lastStreamKey") { c.last_stream_key = v; }
        if let Some(v) = s("lastServer") { c.last_server = v; }
        if let Some(v) = s("lastCustomUrl") { c.last_custom_url = v; }
        if let Some(v) = s("lastAudioDevice") { c.last_audio_device = v; }
        if let Some(v) = s("lastManualDeviceName") { c.last_manual_device_name = v; }
        if let Some(v) = b("lastUseManualDevice") { c.last_use_manual_device = v; }
        if let Some(v) = s("lastQuality") { c.last_quality = v; }
        if let Some(v) = b("lastUseVideo") { c.last_use_video = v; }
        c.last_image_path = s("lastImagePath");
        if let Some(v) = s("cpuPlacement") { c.cpu_placement = v; }
        if let Some(v) = b("logOpen") { c.log_open = Some(v); }
        if let Some(v) = map.get("videoVersion").and_then(|v| v.as_u64()) { c.video_version = Some(v as u32); }
        if let Some(v) = map.get("launchCount").and_then(|v| v.as_f64()) {
            c.launch_count = if v.is_finite() && v > 0.0 { v as u64 } else { 0 };
        }
        // 知らない項目は書き戻すために残す (Electron 版は読んだ内容をそのままマージしていた)
        for (k, v) in map {
            if !KNOWN_KEYS.contains(&k.as_str()) {
                c.extra.insert(k, v);
            }
        }
        c
    }

    /// 書き込む (一時ファイルに書いてから置き換えるので、途中で落ちても壊れない)
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, path)
    }

    /// ログ欄を開くか
    pub fn log_open(&self) -> bool {
        self.log_open.unwrap_or(false)
    }

    pub fn show_promotion(&self) -> bool {
        self.launch_count >= PROMOTION_LAUNCH_COUNT
    }

    /// CPU の配置を自動で決めるか。環境変数 `EASY_AUDIO_STREAMER_CPU` (auto / off) があればそちらを優先する
    pub fn cpu_placement_enabled(&self) -> bool {
        let v = std::env::var("EASY_AUDIO_STREAMER_CPU").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| self.cpu_placement.clone());
        !v.eq_ignore_ascii_case("off")
    }

    pub fn image_path(&self) -> Option<&str> {
        self.last_image_path.as_deref().filter(|p| !p.is_empty())
    }
}

/// 設定ファイルを読めたか
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadStatus {
    Loaded,
    /// 無かった (初めて)
    Missing,
    /// あるのに読めなかった
    Unreadable,
}

/// 設定・作った動画を置くフォルダ
#[derive(Clone, Debug)]
pub struct Paths {
    pub data_dir: PathBuf,
}

impl Paths {
    /// 環境変数 `EASY_AUDIO_STREAMER_DATA_DIR` があればそこを使う (試すとき、本物の設定を変えないように)
    pub fn new() -> Paths {
        if let Some(dir) = std::env::var_os("EASY_AUDIO_STREAMER_DATA_DIR").filter(|d| !d.is_empty()) {
            return Paths { data_dir: PathBuf::from(dir) };
        }
        let base = dirs::config_dir().unwrap_or_else(std::env::temp_dir);
        Paths { data_dir: base.join(APP_DIR_NAME) }
    }

    pub fn config(&self) -> PathBuf {
        self.data_dir.join("config.json")
    }

    /// 配信中にループする動画 (Electron 版と同じ名前)
    pub fn video(&self) -> PathBuf {
        self.data_dir.join("video.mp4")
    }

    /// 作っている途中の動画 (できあがったら `video()` に置き換える)
    pub fn video_tmp(&self) -> PathBuf {
        self.data_dir.join("video.tmp.mp4")
    }

    /// プレビュー用に取っておく、選んだ画像の写し
    pub fn preview_image(&self) -> PathBuf {
        self.data_dir.join("preview-image")
    }
}

impl Default for Paths {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_electron_config() {
        let json = r#"{
  "lastStreamKey": "abc",
  "lastServer": "VRCDN",
  "lastCustomUrl": "",
  "lastAudioDevice": "マイク (Realtek(R) Audio)",
  "lastManualDeviceName": "",
  "lastUseManualDevice": false,
  "lastQuality": "AAC_NORMAL",
  "lastUseVideo": true,
  "lastImagePath": null,
  "launchCount": 5
}"#;
        let dir = std::env::temp_dir().join(format!("eas-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(&p, json).unwrap();
        let c = Config::load(&p);
        assert_eq!(c.last_server, "VRCDN");
        assert_eq!(c.last_audio_device, "マイク (Realtek(R) Audio)");
        assert_eq!(c.last_quality, "AAC_NORMAL");
        assert!(c.last_use_video);
        assert_eq!(c.image_path(), None);
        assert_eq!(c.launch_count, 5);
        assert!(c.show_promotion());

        // 書き戻しても Electron 版と同じ項目名
        c.save(&p).unwrap();
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["lastServer"], "VRCDN");
        assert_eq!(v["launchCount"], 5);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn lenient_on_wrong_types_and_keeps_unknown_keys() {
        let c = Config::load_lenient(r#"{"lastServer":"Nyan01","launchCount":"x","lastUseVideo":1,"other":true}"#);
        assert_eq!(c.last_server, "Nyan01");
        assert_eq!(c.extra["other"], true);
        assert!(!c.extra.contains_key("launchCount"));
        assert_eq!(c.launch_count, 0);
        assert!(!c.last_use_video);

        let c: Config = serde_json::from_str(r#"{"lastServer":"Nyan02","windowBounds":{"x":1}}"#).unwrap();
        assert_eq!(c.extra["windowBounds"]["x"], 1);
        let back = serde_json::to_value(&c).unwrap();
        assert_eq!(back["windowBounds"]["x"], 1);
    }

    #[test]
    fn log_panel_default_closed_but_open_when_migrating() {
        let dir = std::env::temp_dir().join(format!("eas-test-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        // 初めて (設定ファイルが無い): 閉じる
        assert!(!Config::load(&p).log_open());
        // 前の版の設定ファイル (logOpen が無い): 開く
        std::fs::write(&p, r#"{"lastServer":"VRCDN","launchCount":4}"#).unwrap();
        let c = Config::load(&p);
        assert!(c.log_open());
        // 保存すると logOpen が書かれ、次からはその値
        let mut c = c;
        c.log_open = Some(false);
        c.save(&p).unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().contains("\"logOpen\": false"));
        assert!(!Config::load(&p).log_open());
        // 型の違う項目があっても読める
        std::fs::write(&p, r#"{"launchCount":"x","logOpen":false}"#).unwrap();
        assert!(!Config::load(&p).log_open());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn non_utf8_file_is_read_lossily_and_keeps_other_settings() {
        let dir = std::env::temp_dir().join(format!("eas-test-sjis-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        // Shift-JIS の「マイク」(0x83 0x7d 0x83 0x43 0x83 0x4e) をデバイス名に含む
        let mut bytes = br#"{"lastServer":"VRCDN","lastStreamKey":"abc","lastAudioDevice":""#.to_vec();
        bytes.extend([0x83, 0x7d, 0x83, 0x43, 0x83, 0x4e]);
        bytes.extend(br#""}"#);
        std::fs::write(&p, bytes).unwrap();
        let (c, status) = Config::load_with_status(&p);
        assert_eq!(status, LoadStatus::Loaded);
        assert_eq!(c.last_server, "VRCDN");
        assert_eq!(c.last_stream_key, "abc");
        assert_eq!(Config::load_with_status(&dir.join("none.json")).1, LoadStatus::Missing);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_or_broken_file_gives_defaults() {
        let c = Config::load(Path::new("Z:\\no\\such\\config.json"));
        assert_eq!(c, Config { log_open: Some(false), ..Config::default() });
        assert_eq!(Config::load_lenient("not json"), Config::default());
    }
}
