//! 画面 (Electron 版の `index.html` / `renderer.js` と、`index.js` の配信・動画づくりの部分)

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use easy_audio_streamer::command::{
    self, AacEncoder, AacEncoders, FallbackTrigger, Quality, QualityRestriction, Server, StreamPlan, StreamSettings,
};
use easy_audio_streamer::config::{Config, Paths};
use easy_audio_streamer::process;
use easy_audio_streamer::tr;
use easy_audio_streamer::stream::{Source, Stream, StreamEvent};
use easy_audio_streamer::util::{self, ImageKind};
use easy_audio_streamer::video::{self, VideoEvent, VideoResult};
use std::sync::atomic::{AtomicBool, Ordering};
use futures::StreamExt as _;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, ClickEvent, Context, Entity, FontWeight, Hsla, Image, ImageFormat,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription,
    Task, Window, div, img, prelude::FluentBuilder as _, px, rgb,
};
use gpui_component::{
    Disableable as _, IndexPath, Sizable as _,
    IconName,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    progress::Progress,
    select::{Select, SelectEvent, SelectItem, SelectState},
};

/// 「OBS配信に挑戦してみませんか？」の行き先
const PROMOTION_URL: &str = "https://kohavrog.com/topazchat/";
/// ストリームキーを表示してから自動で隠すまで
const KEY_REVEAL: Duration = Duration::from_secs(10);
/// 配信を止めるとき、ffmpeg が自分で終わるのを待つ長さ (過ぎたら強制終了)
const STOP_GRACE: Duration = Duration::from_secs(5);
/// ログ欄を閉じたときの窓の中身の高さ (論理の画素)。「OBS配信に挑戦」の行があるときはその分高くする
pub const CLOSED_HEIGHT: f32 = 469.0;
pub const PROMOTION_HEIGHT: f32 = 46.0;
/// ログ欄を開いたときの窓の中身の高さ (既定)
pub const OPEN_HEIGHT: f32 = 720.0;

/// ログ欄を閉じたときの窓の中身の高さ
pub fn closed_height(show_promotion: bool) -> f32 {
    CLOSED_HEIGHT + if show_promotion { PROMOTION_HEIGHT } else { 0.0 }
}

/// ログに残す行数
const LOG_MAX_LINES: usize = 1000;

const ORANGE: u32 = 0xff8c00;

// ---------------------------------------------------------------- 一覧の項目

#[derive(Clone)]
struct ServerItem(Server);

impl SelectItem for ServerItem {
    type Value = Server;
    fn title(&self) -> SharedString {
        self.0.label().into()
    }
    fn value(&self) -> &Server {
        &self.0
    }
}

#[derive(Clone)]
struct QualityItem {
    quality: Quality,
    disabled: bool,
}

impl SelectItem for QualityItem {
    type Value = Quality;
    fn title(&self) -> SharedString {
        self.quality.label().into()
    }
    fn value(&self) -> &Quality {
        &self.quality
    }
    fn disabled(&self) -> bool {
        self.disabled
    }
}

type ServerSelect = SelectState<Vec<ServerItem>>;
type DeviceSelect = SelectState<Vec<SharedString>>;
type QualitySelect = SelectState<Vec<QualityItem>>;

// ---------------------------------------------------------------- 状態

/// 音声デバイスの一覧の取得の状態
enum Devices {
    Loading,
    Loaded(Vec<SharedString>),
}

/// 画像から動画を作っているところ
struct VideoJob {
    /// 何番目の処理か (前の処理の知らせを無視するため)
    id: u64,
    cancel: Arc<AtomicBool>,
    /// 作った動画を置く場所 (できたら video.mp4 に置き換える)
    tmp: PathBuf,
    /// 0.0〜100.0
    progress: f32,
    /// 何回目の試行か
    attempt: usize,
    /// 動画のもとにする画像
    source: String,
    /// できあがったときに「選んだ画像」として覚える場所
    image_path: String,
    /// 失敗・キャンセルのときに戻すもの
    previous_preview: Option<Arc<Image>>,
    _task: Task<()>,
}

/// 動画づくりの別のスレッドからの知らせ
enum VideoJobEvent {
    Progress(VideoEvent),
    Done(Result<VideoResult, String>),
}

/// 配信中
struct StreamSession {
    stream: Stream,
    /// 今の配信の番号 (やり直すと増える。前の ffmpeg の知らせを無視するため)
    generation: u64,
    fallback_attempted: bool,
    /// CoreAudio AAC が使えず、ほかの AAC に替えた
    encoder_downgraded: bool,
    settings: StreamSettings,
    aac: AacEncoder,
    stopping: bool,
    _task: Task<()>,
    _stop_timer: Option<Task<()>>,
}

pub struct StreamerApp {
    window_handle: AnyWindowHandle,
    paths: Paths,
    ffmpeg: PathBuf,
    config: Config,
    encoders: AacEncoders,

    server: Server,
    server_select: Entity<ServerSelect>,
    custom_url: Entity<InputState>,
    stream_key: Entity<InputState>,
    key_visible: bool,
    key_hide_timer: Option<Task<()>>,
    devices: Devices,
    device_select: Entity<DeviceSelect>,
    device_task: Option<Task<()>>,
    use_manual_device: bool,
    manual_device: Entity<InputState>,
    quality: Quality,
    quality_select: Entity<QualitySelect>,
    use_video: bool,
    picking_image: bool,

    /// 選んだ画像 (設定の lastImagePath)
    image_path: Option<String>,
    preview: Option<Arc<Image>>,
    video_ready: bool,
    video_job: Option<VideoJob>,
    next_video_job: u64,

    stream: Option<StreamSession>,
    next_generation: u64,

    log: Entity<TextareaState>,
    log_lines: VecDeque<String>,
    log_flush: Option<Task<()>>,

    show_promotion: bool,
    /// ログ欄を開いているか (設定に保存する)
    log_open: bool,
    /// ログ欄を開いていたときの窓の中身の高さ (閉じてまた開くときに戻す)
    log_open_height: f32,
    _subscriptions: Vec<Subscription>,
}

impl StreamerApp {
    pub fn new(
        paths: Paths,
        ffmpeg: PathBuf,
        config: Config,
        encoders: AacEncoders,
        startup_log: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // サーバー (一覧に無いもの (YouTube など) は TopazChat にする)
        let server = Server::from_key(&config.last_server)
            .filter(|s| Server::menu().contains(s))
            .unwrap_or(Server::TopazChat);
        let menu = Server::menu();
        let server_items: Vec<ServerItem> = menu.iter().map(|s| ServerItem(*s)).collect();
        let server_ix = menu.iter().position(|s| *s == server).map(IndexPath::new);
        let server_select = cx.new(|cx| SelectState::new(server_items, server_ix, window, cx));

        let custom_url = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(tr!(custom_url_placeholder));
            s.set_value(config.last_custom_url.clone(), window, cx);
            s
        });
        let stream_key = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(tr!(stream_key_placeholder)).masked(true);
            s.set_value(config.last_stream_key.clone(), window, cx);
            s
        });
        let manual_device = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder(tr!(manual_device_placeholder));
            s.set_value(config.last_manual_device_name.clone(), window, cx);
            s
        });
        let device_select = cx.new(|cx| SelectState::new(Vec::<SharedString>::new(), None, window, cx));

        // 音質 (前回が AAC なら、使える方の AAC にする)
        let quality = match Quality::from_key(&config.last_quality) {
            Some(q) if q.is_aac() => Quality::default_aac(encoders.has_high()),
            Some(q) => q,
            None => Quality::Pcm,
        };
        let quality_select = cx.new(|cx| SelectState::new(Vec::<QualityItem>::new(), None, window, cx));

        let log = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx);
            s.set_readonly(true, cx);
            s
        });

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(&server_select, window, Self::on_server_event));
        subscriptions.push(cx.subscribe_in(&quality_select, window, |this, _, ev: &SelectEvent<Vec<QualityItem>>, _, cx| {
            if let SelectEvent::Confirm(Some(q)) = ev {
                this.quality = *q;
                this.save_settings(cx);
            }
        }));
        subscriptions.push(cx.subscribe_in(&device_select, window, |this, _, ev: &SelectEvent<Vec<SharedString>>, _, cx| {
            if let SelectEvent::Confirm(Some(_)) = ev {
                this.save_settings(cx);
            }
        }));
        subscriptions.push(cx.subscribe_in(&custom_url, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Change) {
                this.apply_quality_restriction(window, cx);
                this.save_settings(cx);
            }
        }));
        for input in [&stream_key, &manual_device] {
            subscriptions.push(cx.subscribe_in(input, window, |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.save_settings(cx);
                }
            }));
        }

        // 前回の画像と動画。動画は今の作り方 (`video::FORMAT_VERSION`) で作ったものだけ使う
        // (Electron 版や前の版が作った video.mp4 は、画像を使うときに作り直す)
        let image_path = config.image_path().map(str::to_string);
        let video_ready = image_path.is_some() && paths.video().is_file() && config.video_version == Some(video::FORMAT_VERSION);
        // プレビュー: 動画があれば、その動画のもとにした写しを出す (元の画像が後から書き換えられても、送る絵と合う)。
        // 無ければ元の画像 (作り直すもと)、それも無ければ写し
        let preview = image_path.as_ref().and_then(|p| {
            let copy = paths.preview_image();
            if video_ready {
                load_preview(&copy).or_else(|| load_preview(Path::new(p)))
            } else {
                load_preview(Path::new(p)).or_else(|| load_preview(&copy))
            }
        });

        let mut this = Self {
            window_handle: window.window_handle(),
            show_promotion: config.show_promotion(),
            log_open: config.log_open(),
            log_open_height: OPEN_HEIGHT,
            use_manual_device: config.last_use_manual_device,
            use_video: config.last_use_video,
            paths,
            ffmpeg,
            config,
            encoders,
            server,
            server_select,
            custom_url,
            stream_key,
            key_visible: false,
            key_hide_timer: None,
            devices: Devices::Loading,
            device_select,
            device_task: None,
            manual_device,
            quality,
            quality_select,
            picking_image: false,
            image_path,
            preview,
            video_ready,
            video_job: None,
            next_video_job: 0,
            stream: None,
            next_generation: 0,
            log,
            log_lines: VecDeque::new(),
            log_flush: None,
            _subscriptions: subscriptions,
        };
        this.apply_quality_restriction(window, cx);

        // 前に途中で終わった動画づくりの残り (video.tmpN.mp4・*.tryN.mp4) を消す
        if let Ok(entries) = std::fs::read_dir(&this.paths.data_dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("video.tmp") && name.ends_with(".mp4") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        for line in startup_log {
            this.append_log(line, cx);
        }
        if !this.ffmpeg.is_file() {
            this.append_log(tr!(log_ffmpeg_missing, path = this.ffmpeg.display()), cx);
        }
        let target = Some(this.config.last_audio_device.clone()).filter(|d| !d.is_empty());
        this.refresh_devices(target, window, cx);

        // 画像はあるのに動画が無い (消された・前回の処理が途中で終わった) ときは作り直す
        this.ensure_video(window, cx);
        this
    }

    // ------------------------------------------------------------ 状態の判定

    /// 配信中・動画の事前処理中は、ほかの操作を受け付けない
    fn locked(&self) -> bool {
        self.stream.is_some() || self.video_job.is_some() || self.picking_image
    }

    fn restriction(&self, cx: &App) -> QualityRestriction {
        QualityRestriction::for_server(self.server, &self.custom_url.read(cx).value())
    }

    fn selected_device(&self, cx: &App) -> Option<String> {
        match self.devices {
            Devices::Loaded(_) => self.device_select.read(cx).selected_value().map(|s| s.to_string()),
            Devices::Loading => None,
        }
    }

    // ------------------------------------------------------------ 設定

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        let c = &mut self.config;
        c.last_server = self.server.key().to_string();
        c.last_custom_url = self.custom_url.read(cx).value().to_string();
        c.last_stream_key = self.stream_key.read(cx).value().to_string();
        // 一覧を取っている途中は前回の値を残す
        if let Devices::Loaded(_) = self.devices {
            c.last_audio_device = self.device_select.read(cx).selected_value().map(|s| s.to_string()).unwrap_or_default();
        }
        c.last_manual_device_name = self.manual_device.read(cx).value().to_string();
        c.last_use_manual_device = self.use_manual_device;
        c.last_quality = self.quality.key().to_string();
        c.last_use_video = self.use_video;
        c.last_image_path = self.image_path.clone();
        c.log_open = Some(self.log_open);
        if let Err(e) = c.save(&self.paths.config()) {
            self.append_log(tr!(log_save_failed, error = e), cx);
        }
    }

    // ------------------------------------------------------------ ログ

    fn append_log(&mut self, message: impl AsRef<str>, cx: &mut Context<Self>) {
        let time = util::local_time_hms();
        for line in message.as_ref().lines() {
            self.log_lines.push_back(format!("[{time}] {line}"));
        }
        while self.log_lines.len() > LOG_MAX_LINES {
            self.log_lines.pop_front();
        }
        // ffmpeg の出力は細かく届くので、まとめて画面に出す
        if self.log_flush.is_none() {
            let handle = self.window_handle;
            self.log_flush = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.log_flush = None;
                        // 文字を選んでいる間は書き換えない (選択が消えてコピーできなくなるため)
                        if this.log.read(cx).selected_range().is_empty() {
                            this.flush_log(window, cx);
                        } else {
                            this.append_log_deferred(cx);
                        }
                    });
                });
            }));
        }
    }

    /// 選択が外れるまで、ログを画面に出すのを待つ
    fn append_log_deferred(&mut self, cx: &mut Context<Self>) {
        let handle = self.window_handle;
        self.log_flush = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.log_flush = None;
                    if this.log.read(cx).selected_range().is_empty() {
                        this.flush_log(window, cx);
                    } else {
                        this.append_log_deferred(cx);
                    }
                });
            });
        }));
    }

    fn flush_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // 閉じている間は書き換えない (開いたときにまとめて出す)
        if !self.log_open {
            return;
        }
        let mut text = String::new();
        for (i, l) in self.log_lines.iter().enumerate() {
            if i > 0 {
                text.push('\n');
            }
            text.push_str(l);
        }
        self.log.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            // いちばん下まで送る (値は次の配置のときに範囲に収められる)
            s.set_scroll_y_f64(-1.0e12, cx);
        });
    }

    /// ログ欄を開く・閉じる。窓の高さもログ欄の分だけ変える (最大化・全画面のときは変えない)
    fn toggle_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = !self.log_open;
        if !window.is_maximized() && !window.is_fullscreen() {
            let s = window.viewport_size();
            let h = if open {
                self.log_open_height.max(f32::from(s.height) + 150.0)
            } else {
                self.log_open_height = f32::from(s.height);
                closed_height(self.show_promotion)
            };
            window.resize(gpui::size(s.width, px(h)));
        }
        self.log_open = open;
        if open {
            self.flush_log(window, cx);
        }
        self.save_settings(cx);
        cx.notify();
    }

    // ------------------------------------------------------------ サーバー・音質

    fn on_server_event(
        &mut self,
        _: &Entity<ServerSelect>,
        ev: &SelectEvent<Vec<ServerItem>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(server)) = ev else { return };
        self.server = *server;
        if server.requires_video() && !self.use_video {
            alert(window, cx, &tr!(alert_video_required_on, server = server.label()));
            self.use_video = true;
            // 「画像を使用」を手で入れたときと同じく、動画が無ければ作る
            self.ensure_video(window, cx);
        }
        self.apply_quality_restriction(window, cx);
        self.save_settings(cx);
        cx.notify();
    }

    /// 音質の一覧を、サーバー (カスタムなら URL) で使えるものに合わせる
    fn apply_quality_restriction(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.restriction(cx);
        let coerced = r.coerce(self.quality, self.encoders.has_high());
        let items: Vec<QualityItem> = Quality::menu(self.encoders.has_high())
            .into_iter()
            .map(|q| QualityItem { quality: q, disabled: !r.allows(q) })
            .collect();
        let changed = coerced != self.quality;
        self.quality = coerced;
        self.quality_select.update(cx, |s, cx| {
            s.set_items(items, window, cx);
            s.set_selected_value(&coerced, window, cx);
        });
        if changed {
            self.save_settings(cx);
        }
    }

    // ------------------------------------------------------------ 音声デバイス

    fn refresh_devices(&mut self, target: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.devices = Devices::Loading;
        self.device_select.update(cx, |s, cx| s.set_items(Vec::new(), window, cx));
        let ffmpeg = self.ffmpeg.clone();
        let list = cx.background_executor().spawn(async move { process::list_audio_devices(&ffmpeg) });
        self.device_task = Some(cx.spawn_in(window, async move |this, cx| {
            let devices = list.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let items: Vec<SharedString> = devices.into_iter().map(SharedString::from).collect();
                let ix = target
                    .as_ref()
                    .and_then(|t| items.iter().position(|d| d.as_ref() == t.as_str()))
                    .or(if items.is_empty() { None } else { Some(0) });
                this.device_select.update(cx, |s, cx| {
                    s.set_items(items.clone(), window, cx);
                    s.set_selected_index(ix.map(IndexPath::new), window, cx);
                });
                this.devices = Devices::Loaded(items);
                this.device_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    // ------------------------------------------------------------ ストリームキーの表示

    fn toggle_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_key_visible(!self.key_visible, window, cx);
        if self.key_visible {
            // 10 秒で自動的に隠す
            self.key_hide_timer = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(KEY_REVEAL).await;
                let _ = this.update_in(cx, |this, window, cx| this.set_key_visible(false, window, cx));
            }));
        } else {
            self.key_hide_timer = None;
        }
    }

    fn set_key_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.key_visible = visible;
        self.stream_key.update(cx, |s, cx| s.set_masked(!visible, window, cx));
        cx.notify();
    }

    // ------------------------------------------------------------ 画像と動画の事前処理

    fn on_use_video(&mut self, checked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !checked && self.server.requires_video() {
            alert(window, cx, &tr!(alert_video_required_off, server = self.server.label()));
            self.use_video = true;
        } else {
            self.use_video = checked;
        }
        self.save_settings(cx);
        self.ensure_video(window, cx);
        cx.notify();
    }

    /// 画像を使うのに配信用の動画が無いとき、作り直す。作り始めたら (か、もう作っていたら) true。
    /// 元の画像が消えていれば取っておいた写しから作る。どちらも無ければ画像の選択を外す
    fn ensure_video(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.video_job.is_some() {
            return true;
        }
        if !self.use_video || self.video_ready {
            return false;
        }
        let Some(image) = self.image_path.clone() else { return false };
        let copy = self.paths.preview_image();
        let source = if Path::new(&image).is_file() {
            Some(image.clone())
        } else if copy.is_file() {
            Some(copy.to_string_lossy().into_owned())
        } else {
            None
        };
        match source {
            Some(source) => {
                self.start_video_job(source, image, window, cx);
                self.video_job.is_some()
            }
            None => {
                self.append_log(tr!(log_image_missing, path = image), cx);
                self.image_path = None;
                self.preview = None;
                self.save_settings(cx);
                cx.notify();
                false
            }
        }
    }

    fn browse_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picking_image = true;
        cx.notify();
        let pick = rfd::AsyncFileDialog::new()
            .set_title(tr!(pick_image_title))
            .add_filter(tr!(image_filter), &["jpg", "png", "jpeg"])
            .set_parent(window)
            .pick_file();
        cx.spawn_in(window, async move |this, cx| {
            let picked = pick.await.map(|h| h.path().to_path_buf());
            let _ = this.update_in(cx, |this, window, cx| {
                this.picking_image = false;
                if let Some(path) = picked {
                    let path = path.to_string_lossy().into_owned();
                    this.start_video_job(path.clone(), path, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `source` から動画を作る。できたら `image_path` を選んだ画像として覚える
    /// (元の画像が消えて写しから作り直すときは、`source` が写しで `image_path` が元の場所)。
    /// 2 秒全体が予算に収まるいちばん良い画質を探すので、ffmpeg を何回か動かす (`video::create_loop_video`)
    fn start_video_job(&mut self, source: String, image_path: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.video_job.take() {
            old.cancel.store(true, Ordering::SeqCst);
        }
        if let Err(e) = std::fs::create_dir_all(&self.paths.data_dir) {
            self.append_log(tr!(log_image_failed, error = e), cx);
            return;
        }
        self.next_video_job += 1;
        let id = self.next_video_job;
        let tmp = self.paths.data_dir.join(format!("video.tmp{id}.mp4"));
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<VideoJobEvent>();
        {
            let (ffmpeg, source, tmp, cancel) = (self.ffmpeg.clone(), source.clone(), tmp.clone(), cancel.clone());
            let spawned = std::thread::Builder::new().name("video-job".into()).spawn(move || {
                let t = tx.clone();
                let r = video::create_loop_video(&ffmpeg, &source, &tmp, &cancel, |ev| {
                    let _ = t.unbounded_send(VideoJobEvent::Progress(ev));
                });
                let _ = tx.unbounded_send(VideoJobEvent::Done(r));
            });
            if let Err(e) = spawned {
                self.append_log(tr!(log_image_failed, error = e), cx);
                return;
            }
        }
        // 選んだ画像をすぐにプレビューに出す (失敗したら戻す)
        let previous_preview = self.preview.clone();
        if let Some(p) = load_preview(Path::new(&source)) {
            self.preview = Some(p);
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(ev) = rx.next().await {
                let done = this.update_in(cx, |this, window, cx| this.on_video_event(id, ev, window, cx)).unwrap_or(true);
                if done {
                    break;
                }
            }
        });
        self.video_job = Some(VideoJob {
            id,
            cancel,
            tmp,
            progress: 0.0,
            attempt: 1,
            source,
            image_path,
            previous_preview,
            _task: task,
        });
        cx.notify();
    }

    /// 終わったら true
    fn on_video_event(&mut self, id: u64, ev: VideoJobEvent, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(job) = self.video_job.as_mut().filter(|j| j.id == id) else {
            return true;
        };
        match ev {
            VideoJobEvent::Progress(VideoEvent::Progress { fraction, attempt }) => {
                job.progress = (fraction * 100.0).clamp(0.0, 100.0);
                job.attempt = attempt;
                cx.notify();
                false
            }
            VideoJobEvent::Progress(VideoEvent::Log(line)) => {
                self.append_log(line, cx);
                false
            }
            VideoJobEvent::Done(result) => {
                let job = self.video_job.take().expect("checked above");
                let cancelled = job.cancel.load(Ordering::SeqCst);
                match result {
                    Ok(r) if !cancelled => match std::fs::rename(&job.tmp, self.paths.video()) {
                        Ok(()) => {
                            // プレビュー用に画像の写しを取っておく (元の画像が消えても出せるように)
                            let copy = self.paths.preview_image();
                            if Path::new(&job.source) != copy.as_path()
                                && let Err(e) = std::fs::copy(&job.source, &copy)
                            {
                                // 古い写しが別の画像のまま残らないように消す
                                let _ = std::fs::remove_file(&copy);
                                self.append_log(tr!(log_preview_save_failed, error = e), cx);
                            }
                            self.image_path = Some(job.image_path);
                            self.video_ready = true;
                            self.config.video_version = Some(video::FORMAT_VERSION);
                            self.append_log(
                                tr!(log_image_done, crf = format!("{:.1}", r.crf), kb = r.bytes.div_ceil(1000), attempts = r.attempts),
                                cx,
                            );
                            self.save_settings(cx);
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&job.tmp);
                            self.preview = job.previous_preview;
                            self.append_log(tr!(log_image_failed, error = e), cx);
                        }
                    },
                    _ if cancelled => {
                        let _ = std::fs::remove_file(&job.tmp);
                        self.preview = job.previous_preview;
                        self.append_log(tr!(log_image_cancelled), cx);
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&job.tmp);
                        self.preview = job.previous_preview;
                        self.append_log(tr!(log_image_failed, error = e), cx);
                    }
                    Ok(_) => unreachable!("cancelled is handled above"),
                }
                cx.notify();
                true
            }
        }
    }

    fn cancel_video_job(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.video_job.as_ref() {
            job.cancel.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }

    // ------------------------------------------------------------ 配信

    fn on_start_clicked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.stream.as_mut() {
            if !session.stopping {
                self.stop_streaming(cx);
            }
            return;
        }
        if self.video_job.is_some() {
            return;
        }

        let stream_key = self.stream_key.read(cx).value().to_string();
        let audio_device = if self.use_manual_device {
            self.manual_device.read(cx).value().to_string()
        } else {
            self.selected_device(cx).unwrap_or_default()
        };
        if stream_key.is_empty() {
            return alert(window, cx, tr!(alert_enter_key));
        }
        if audio_device.is_empty() {
            return alert(window, cx, tr!(alert_select_device));
        }
        if self.use_video && self.image_path.is_none() {
            return alert(window, cx, tr!(alert_select_image));
        }
        // 動いている間に動画が消された (掃除のソフト・ウイルス対策など) なら作り直す
        if self.video_ready && !self.paths.video().is_file() {
            self.video_ready = false;
        }
        if self.use_video && !self.video_ready {
            // 前回の処理が失敗・キャンセルされた / 消されたなら作り直す
            if self.ensure_video(window, cx) {
                return alert(window, cx, tr!(alert_video_processing));
            }
            return alert(window, cx, tr!(alert_select_image));
        }

        let settings = StreamSettings {
            server: self.server,
            custom_url: self.custom_url.read(cx).value().to_string(),
            stream_key,
            audio_device,
            quality: self.quality,
            use_video: self.use_video,
            video_file_path: self.paths.video().to_string_lossy().into_owned(),
        };
        let aac = self.encoders.best();
        let plan = command::stream_plan(&settings, false, aac);
        match self.spawn_stream(&plan, window, cx) {
            Ok((stream, generation, task)) => {
                self.append_log(tr!(log_stream_start, server = settings.server.key()), cx);
                if !settings.is_rtsp() {
                    self.append_log(tr!(log_aac_encoder, encoder = aac_label(aac)), cx);
                }
                self.stream = Some(StreamSession {
                    stream,
                    generation,
                    fallback_attempted: false,
                    encoder_downgraded: false,
                    settings,
                    aac,
                    stopping: false,
                    _task: task,
                    _stop_timer: None,
                });
            }
            Err(e) => {
                alert(window, cx, &tr!(alert_start_failed, error = e));
            }
        }
        cx.notify();
    }

    fn spawn_stream(
        &mut self,
        plan: &StreamPlan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> std::io::Result<(Stream, u64, Task<()>)> {
        let (stream, mut rx) = Stream::start(&self.ffmpeg, plan).map_err(|e| {
            std::io::Error::new(e.kind(), tr!(ffmpeg_spawn_failed, path = self.ffmpeg.display(), error = e))
        })?;
        self.next_generation += 1;
        let generation = self.next_generation;
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(ev) = rx.next().await {
                let done = this
                    .update_in(cx, |this, window, cx| this.on_stream_event(generation, ev, window, cx))
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        });
        Ok((stream, generation, task))
    }

    /// この配信についての知らせが要らなくなったら true
    fn on_stream_event(&mut self, generation: u64, ev: StreamEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.stream.as_mut().filter(|s| s.generation == generation) else {
            return true;
        };
        match ev {
            StreamEvent::Line(source, line) => {
                let trigger = (!session.fallback_attempted && !session.stopping && source != Source::Encoder)
                    .then(|| command::detect_fallback(&line))
                    .flatten();
                self.append_log(format!("{} {line}", source.tag()), cx);
                if let Some(trigger) = trigger {
                    self.restart_with_fallback(trigger, window, cx);
                    return true;
                }
                false
            }
            StreamEvent::EncoderFailed(e) => {
                let retry = !session.encoder_downgraded && !session.stopping;
                self.append_log(format!("{} {e}", Source::Encoder.tag()), cx);
                // CoreAudio AAC が使えなかったので、この配信はほかの AAC でやり直す (1 回だけ。次の配信ではまた CoreAudio AAC を試す)
                if retry {
                    let next = AacEncoders { coreaudio: false, ..self.encoders }.best();
                    self.restart_with_encoder(next, window, cx);
                    return true;
                }
                false
            }
            StreamEvent::Ended(code) => {
                self.stream = None;
                self.append_log(tr!(log_stream_end, code = code_text(code)), cx);
                cx.notify();
                true
            }
        }
    }

    /// 音声デバイスの形式の指定 (48 kHz・16 bit)・libfdk_aac で失敗したので、指定を外して 1 回だけやり直す
    fn restart_with_fallback(&mut self, trigger: FallbackTrigger, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.stream.as_mut() else { return };
        session.fallback_attempted = true;
        if trigger == FallbackTrigger::Encoder {
            // ffmpeg のエンコーダー (libfdk_aac) が無かった: 標準の aac に
            session.aac = AacEncoder::Native;
        }
        let aac = session.aac;
        self.restart(true, aac, tr!(log_retry_fallback), window, cx);
    }

    /// エンコーダーを替えてやり直す
    fn restart_with_encoder(&mut self, aac: AacEncoder, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.stream.as_mut() else { return };
        session.encoder_downgraded = true;
        session.aac = aac;
        let fallback = session.fallback_attempted;
        self.restart(fallback, aac, &tr!(log_retry_encoder, encoder = aac_label(aac)), window, cx);
    }

    fn restart(&mut self, is_fallback: bool, aac: AacEncoder, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.stream.as_mut() else { return };
        session.stream.kill();
        let plan = command::stream_plan(&session.settings, is_fallback, aac);
        match self.spawn_stream(&plan, window, cx) {
            Ok((stream, generation, task)) => {
                let session = self.stream.as_mut().expect("checked above");
                session.stream = stream;
                session.generation = generation;
                session._task = task;
                self.append_log(message, cx);
            }
            Err(e) => {
                self.stream = None;
                self.append_log(tr!(log_error, error = e), cx);
                self.append_log(tr!(log_stream_end, code = tr!(none)), cx);
            }
        }
        cx.notify();
    }

    fn stop_streaming(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.stream.as_mut() else { return };
        session.stopping = true;
        session.stream.request_stop();
        let generation = session.generation;
        session._stop_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STOP_GRACE).await;
            let _ = this.update(cx, |this, _| {
                if let Some(s) = this.stream.as_mut().filter(|s| s.generation == generation) {
                    s.stream.kill();
                }
            });
        }));
        cx.notify();
    }
}

// ---------------------------------------------------------------- 画面

impl Render for StreamerApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let locked = self.locked();
        let streaming = self.stream.is_some();
        let stopping = self.stream.as_ref().is_some_and(|s| s.stopping);
        let theme_border: Hsla = rgb(0x333333).into();

        let device_placeholder = match &self.devices {
            Devices::Loading => tr!(devices_loading),
            Devices::Loaded(d) if d.is_empty() => tr!(devices_none),
            Devices::Loaded(_) => tr!(devices_select),
        };

        // --- 1 行目: サーバー選択
        let server_row = row()
            .child(label(tr!(label_server)))
            .child(grow().child(Select::new(&self.server_select).disabled(locked)))
            .when(self.server == Server::Custom, |r| {
                r.child(grow().child(Input::new(&self.custom_url).disabled(locked)))
            });

        // --- 2 行目: ストリームキー
        let key_row = row()
            .child(label(tr!(label_stream_key)))
            .child(grow().child(Input::new(&self.stream_key).disabled(locked)))
            .child(
                Button::new("toggle-key")
                    .outline()
                    .label(if self.key_visible { tr!(key_hide) } else { tr!(key_show) })
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_key(window, cx))),
            );

        // --- 3 行目: 音声デバイス
        let device_row = row()
            .child(label(tr!(label_audio_device)))
            .child(grow().child(
                Select::new(&self.device_select)
                    .placeholder(device_placeholder)
                    .disabled(locked || self.use_manual_device || matches!(self.devices, Devices::Loading)),
            ))
            .child(
                Button::new("refresh-devices")
                    .outline()
                    .label(tr!(refresh))
                    .disabled(locked || matches!(self.devices, Devices::Loading))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        let target = this.selected_device(cx);
                        this.refresh_devices(target, window, cx);
                    })),
            );

        // --- 4 行目: 手動入力 (入力欄があってもなくても同じ高さ。ログ欄を閉じたときの窓の高さが変わらないように)
        let manual_row = row()
            .h(px(32.))
            .text_sm()
            .child(
                Checkbox::new("use-manual-device")
                    .label(tr!(manual_device))
                    .checked(self.use_manual_device)
                    .disabled(locked)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.use_manual_device = *checked;
                        this.save_settings(cx);
                        cx.notify();
                    })),
            )
            .when(self.use_manual_device, |r| {
                r.child(grow().ml_2().child(Input::new(&self.manual_device).disabled(locked)))
            });

        // --- 5 行目: 音質と画像
        let quality_row = row()
            .child(label(tr!(label_quality)))
            .child(grow().child(Select::new(&self.quality_select).disabled(locked)))
            .child(
                div()
                    .ml_5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Checkbox::new("use-video")
                            .label(tr!(use_image))
                            .checked(self.use_video)
                            .disabled(locked)
                            .on_click(cx.listener(|this, checked: &bool, window, cx| this.on_use_video(*checked, window, cx))),
                    )
                    .when(self.use_video, |d| {
                        d.child(
                            Button::new("browse-image")
                                .outline()
                                .label(tr!(browse))
                                .disabled(locked)
                                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.browse_image(window, cx))),
                        )
                    }),
            );

        // --- 配信開始ボタンとプレビュー
        let start_disabled = self.video_job.is_some() || self.picking_image || stopping;
        let ((line1, line2), border, bg) = if streaming {
            let lines = if stopping { (tr!(stopping_line1), tr!(stopping_line2)) } else { (tr!(stop_line1), tr!(stop_line2)) };
            (lines, rgb(0xff0000), rgb(0xffe6e6))
        } else {
            ((tr!(start_line1), tr!(start_line2)), rgb(ORANGE), rgb(0xffffff))
        };
        let start_button = div()
            .id("start-btn")
            .flex_1()
            .h(px(200.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .border_4()
            .border_color(border)
            .bg(bg)
            .text_color(rgb(0x333333))
            .text_size(px(40.))
            .font_weight(FontWeight::BOLD)
            .line_height(px(52.))
            .child(line1)
            .child(line2)
            .when(start_disabled, |d| d.opacity(0.5).cursor_not_allowed())
            .when(!start_disabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(if streaming { rgb(0xffd6d6) } else { rgb(0xfff4e6) }))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.on_start_clicked(window, cx)))
            });

        let preview = self.render_preview(theme_border, cx);

        let main_row = div().flex().gap(px(10.)).child(start_button).child(preview);

        // --- ログ (開閉できる。閉じていればボタンだけ)
        let log_toggle = div().flex().items_center().child(
            Button::new("toggle-log")
                .ghost()
                .small()
                .icon(if self.log_open { IconName::ChevronUp } else { IconName::ChevronDown })
                .label(if self.log_open { tr!(log_hide) } else { tr!(log_show) })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_log(window, cx))),
        );
        let log = self.log_open.then(|| {
            // 窓をいちばん小さくしても下の行 (OBS配信に挑戦) が隠れないよう、ログ欄の方を縮める
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .font_family("Consolas")
                .text_xs()
                .child(Textarea::new(&self.log).h_full())
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(10.))
            .gap(px(8.))
            .bg(rgb(0xf4f4f4))
            .text_color(rgb(0x222222))
            .font_family(tr!(font))
            .child(server_row)
            .child(key_row)
            .child(device_row)
            .child(manual_row)
            .child(quality_row)
            .child(main_row)
            .child(log_toggle)
            .children(log)
            // 閉じているときは、余った高さを「OBS配信に挑戦」の行の上に寄せる
            .when(!self.log_open, |d| d.child(div().flex_1()))
            .when(self.show_promotion, |d| {
                d.child(
                    div()
                        .id("promotion-link")
                        .mt(px(5.))
                        .p(px(5.))
                        .border_2()
                        .border_color(theme_border)
                        .bg(rgb(0xffffff))
                        .text_xs()
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0xfff4e6)))
                        .child(tr!(promotion))
                        .on_click(|_, _, cx| cx.open_url(PROMOTION_URL)),
                )
            })
    }
}

impl StreamerApp {
    fn render_preview(&self, border: Hsla, cx: &mut Context<Self>) -> AnyElement {
        let mut area = div()
            .id("preview")
            .relative()
            .flex_1()
            .h(px(200.))
            .border_2()
            .border_color(border)
            .bg(rgb(0x000000))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center();

        if let Some(image) = self.preview.clone() {
            area = area.child(img(image).size_full().object_fit(ObjectFit::Contain));
        }

        if let Some(job) = &self.video_job {
            area = area
                .child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .px_2()
                                .rounded_sm()
                                .bg(gpui::black().opacity(0.6))
                                .text_color(gpui::white())
                                .text_xs()
                                .child(tr!(video_progress, attempt = job.attempt, percent = format!("{:.0}", job.progress))),
                        ),
                )
                .child(
                    div().absolute().top_0().bottom_0().left_0().right_0().flex().items_center().justify_center().child(
                        Button::new("cancel-video")
                            .label(tr!(cancel))
                            .small()
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_video_job(cx))),
                    ),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .child(Progress::new("video-progress").value(job.progress).color(rgb(ORANGE))),
                );
        }
        area.into_any_element()
    }
}

/// 行の残りを分け合う入れ物 (中身が広がろうとしても、隣と同じ幅ずつに収める)
fn grow() -> gpui::Div {
    div().flex_1().min_w_0().flex_basis(px(0.))
}

fn row() -> gpui::Div {
    div().flex().items_center().gap(px(5.))
}

fn label(text: &'static str) -> gpui::Div {
    div()
        .w(px(132.))
        .flex_none()
        .px(px(8.))
        .py(px(4.))
        .flex()
        .justify_center()
        .font_weight(FontWeight::BOLD)
        .child(text)
}

/// Electron 版の `alert()` の代わり (ソフトの名前の付いた、窓に対して模様のある (モーダルな) 知らせ)
fn alert(window: &mut Window, cx: &mut App, message: &str) {
    let dialog = rfd::AsyncMessageDialog::new()
        .set_title(tr!(app_title))
        .set_description(message)
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::Ok)
        .set_parent(window)
        .show();
    cx.foreground_executor()
        .spawn(async move {
            let _ = dialog.await;
        })
        .detach();
}

fn code_text(code: Option<i32>) -> String {
    code.map(|c| c.to_string()).unwrap_or_else(|| tr!(none).into())
}

/// プレビュー用に画像を読む (同じ場所のファイルが変わっても古い絵が出ないよう、毎回中身から作る)
fn load_preview(path: &Path) -> Option<Arc<Image>> {
    let bytes = std::fs::read(path).ok()?;
    let format = match util::sniff_image(&bytes)? {
        ImageKind::Png => ImageFormat::Png,
        ImageKind::Jpeg => ImageFormat::Jpeg,
        ImageKind::Gif => ImageFormat::Gif,
        ImageKind::Webp => ImageFormat::Webp,
        ImageKind::Bmp => ImageFormat::Bmp,
    };
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// ログに出すエンコーダーの名前
fn aac_label(aac: AacEncoder) -> &'static str {
    match aac {
        AacEncoder::CoreAudio => "CoreAudio AAC (CBR 320 kbps)",
        AacEncoder::Fdk => "libfdk_aac",
        AacEncoder::Native => tr!(encoder_native),
    }
}
