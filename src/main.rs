//! かんたん音声配信ソフト (Rust + GPUI 版)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use easy_audio_streamer::config::{Config, LoadStatus, Paths};
use easy_audio_streamer::command::AacEncoders;
use easy_audio_streamer::{coreaudio, cpu, process, tr};
use gpui::{App, AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
use gpui_component::{Root, Theme};

fn main() {
    let paths = Paths::new();
    let config_path = paths.config();

    // 2 つ目は起動しない (動画づくりの途中のファイル・設定がぶつかる)。前に開いている窓を前に出して終わる
    if !single_instance::acquire(&paths) {
        return;
    }

    // 起動回数を数える (3 回目から「OBS配信に挑戦してみませんか？」を出す)
    let (mut config, status) = Config::load_with_status(&config_path);
    config.launch_count += 1;
    // 読めなかった (使用中など) ときは、本当の設定を既定値で上書きしないよう書き戻さない
    if status != LoadStatus::Unreadable {
        let _ = config.save(&config_path);
    }

    // CPU の配置: ほかのスレッドを作る前に、このソフト (CPU セット) と ffmpeg (ジョブ オブジェクト) を置く CPU を決める
    let mut startup_log = Vec::new();
    if status == LoadStatus::Unreadable {
        startup_log.push(tr!(log_config_unreadable, path = config_path.display()));
    }
    if config.cpu_placement_enabled() {
        match cpu::detect() {
            Some(t) => startup_log.extend(cpu::place_self(&t)),
            None => startup_log.push(tr!(log_cpu_unknown).to_string()),
        }
    } else {
        startup_log.push(tr!(log_cpu_disabled).to_string());
    }
    // 裏で動いていても省電力のために遅くされないようにする
    if !process::keep_self_full_speed() {
        startup_log.push(tr!(log_throttle_failed).to_string());
    }

    // テスト用: CoreAudio AAC を途中でわざと失敗させる (配信の途中でほかの AAC に替わるかを確かめる)
    if let Some(n) = std::env::var("EASY_AUDIO_STREAMER_TEST_COREAUDIO_FAIL_AFTER").ok().and_then(|v| v.parse::<u64>().ok()) {
        coreaudio::TEST_FAIL_AFTER_PACKETS.store(n, std::sync::atomic::Ordering::SeqCst);
    }
    // 使える AAC のエンコーダー (CoreAudio AAC・libfdk_aac) は、窓を開く準備と並べて調べる
    let ffmpeg = process::find_ffmpeg();
    let encoders = {
        let ffmpeg = ffmpeg.clone();
        std::thread::spawn(move || AacEncoders {
            coreaudio: coreaudio::available(),
            fdk: ffmpeg.is_file() && process::has_fdk_aac(&ffmpeg),
        })
    };

    let application = gpui_platform::application().with_assets(gpui_kit_assets::Assets);
    application.run(move |cx: &mut App| {
        gpui_component::init(cx);
        gpui_component::set_locale(tr!(component_locale));
        Theme::global_mut(cx).font_family = tr!(font).into();

        let encoders = encoders.join().unwrap_or_default();
        // ログ欄を閉じていれば、その分だけ低い窓で開く
        let height = if config.log_open() { app::OPEN_HEIGHT } else { app::closed_height(config.show_promotion()) };
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(850.), px(height)), cx))),
            window_min_size: Some(size(px(640.), px(app::closed_height(config.show_promotion())))),
            ..Default::default()
        };
        cx.open_window(opts, move |window, cx| {
            window.set_window_title(tr!(app_title));
            let view = cx.new(|cx| app::StreamerApp::new(paths, ffmpeg, config, encoders, startup_log, window, cx));
            #[cfg(feature = "selftest")]
            selftest::schedule(window, cx);
            cx.new(|cx| Root::new(view, window, cx))
        })
        .detach();
        // 窓を閉じたら終わる (動いている ffmpeg はジョブ オブジェクトでまとめて終わる)
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// 同じ設定のフォルダを使うソフトは 1 つだけ動かす (名前付きミューテックス)
mod single_instance {
    use easy_audio_streamer::config::Paths;

    /// 動いてよければ true。もう動いていれば、その窓を前に出して false
    #[cfg(windows)]
    pub fn acquire(paths: &Paths) -> bool {
        use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
        use windows::Win32::System::Threading::CreateMutexW;
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
        // 設定のフォルダごとに別の名前 (試し用のフォルダで動かすときは、ふだんのものとぶつからない)
        let dir = paths.data_dir.to_string_lossy().to_lowercase();
        let hash = dir.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        let name: Vec<u16> = format!("Local\\EasyAudioStreamer-{hash:016x}").encode_utf16().chain(Some(0)).collect();
        unsafe {
            let Ok(_handle) = CreateMutexW(None, true, windows::core::PCWSTR(name.as_ptr())) else {
                return true;
            };
            // ハンドルは閉じない (終わるまで持っておく)
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return true;
            }
            let title: Vec<u16> = easy_audio_streamer::tr!(app_title).encode_utf16().chain(Some(0)).collect();
            if let Ok(hwnd) = FindWindowW(None, windows::core::PCWSTR(title.as_ptr())) {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
        }
        false
    }

    #[cfg(not(windows))]
    pub fn acquire(_: &Paths) -> bool {
        true
    }
}

/// 自己テスト (`--features selftest` のときだけ)
///
/// * `--screenshot <png>`: 3 秒後に窓の中身を撮って終わる
/// * `--scenario <dir>`: 合成のマウス・キーの入力で操作して、手順ごとに `<dir>\step-N.png` を撮って終わる
///   (カスタム URL での音質の切り替え、キーの表示、配信の開始と停止)
#[cfg(feature = "selftest")]
mod selftest {
    use std::time::Duration;

    use gpui::{
        AnyWindowHandle, AsyncApp, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
        PlatformInput, point, px,
    };

    fn arg(name: &str) -> Option<String> {
        std::env::args().skip_while(|a| a != name).nth(1)
    }

    pub fn schedule(window: &mut gpui::Window, cx: &mut gpui::App) {
        let handle = window.window_handle();
        // 自己テストは画面を勝手に操作して設定を書き換える・配信するので、試し用のフォルダでだけ動かす
        if (arg("--scenario").is_some() || arg("--scenario-log").is_some()) && std::env::var_os("EASY_AUDIO_STREAMER_DATA_DIR").is_none() {
            eprintln!("--scenario は EASY_AUDIO_STREAMER_DATA_DIR (試し用の設定のフォルダ) を指定したときだけ動きます");
            cx.quit();
            return;
        }
        if let Some(out) = arg("--screenshot") {
            cx.spawn(async move |cx| {
                wait(cx, 3000).await;
                shot(cx, handle, &out);
                cx.update(|cx| cx.quit());
            })
            .detach();
        } else if let Some(dir) = arg("--scenario") {
            cx.spawn(async move |cx| scenario(cx, handle, dir).await).detach();
        } else if let Some(dir) = arg("--scenario-log") {
            cx.spawn(async move |cx| scenario_log(cx, handle, dir).await).detach();
        }
    }

    async fn wait(cx: &mut AsyncApp, ms: u64) {
        cx.background_executor().timer(Duration::from_millis(ms)).await;
    }

    fn shot(cx: &mut AsyncApp, handle: AnyWindowHandle, out: &str) {
        let _ = handle.update(cx, |_, window, _| match window.render_to_image() {
            Ok(img) => match img.save(out) {
                Ok(()) => println!("screenshot: {out}"),
                Err(e) => eprintln!("save failed: {e}"),
            },
            Err(e) => eprintln!("render_to_image failed: {e:#}"),
        });
    }

    fn click(cx: &mut AsyncApp, handle: AnyWindowHandle, x: f32, y: f32) {
        let pos = point(px(x), px(y));
        let m = Modifiers::default();
        let _ = handle.update(cx, |_, w, cx| {
            w.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: pos, pressed_button: None, modifiers: m }), cx);
            w.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: pos, modifiers: m, click_count: 1, first_mouse: false }), cx);
            w.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: pos, modifiers: m, click_count: 1 }), cx);
        });
    }

    fn key(cx: &mut AsyncApp, handle: AnyWindowHandle, k: &str, ctrl: bool) {
        let ks = Keystroke {
            modifiers: Modifiers { control: ctrl, ..Default::default() },
            key: k.into(),
            key_char: if ctrl { None } else { Some(k.into()) },
        };
        let _ = handle.update(cx, |_, w, cx| {
            w.dispatch_keystroke(ks, cx);
        });
    }

    fn type_text(cx: &mut AsyncApp, handle: AnyWindowHandle, text: &str) {
        for ch in text.chars() {
            key(cx, handle, &ch.to_string(), false);
        }
    }

    /// ログ欄の開閉: 閉 → 開 → 閉 で撮る (窓の大きさも出す)
    async fn scenario_log(cx: &mut AsyncApp, h: AnyWindowHandle, dir: String) {
        let step = |n: u32| format!("{dir}\\log-{n}.png");
        let size = |cx: &mut AsyncApp| {
            let _ = h.update(cx, |_, w, _| println!("viewport: {:?}", w.viewport_size()));
        };
        let toggle = (57.0, 438.0);
        wait(cx, 2500).await;
        size(cx);
        shot(cx, h, &step(1));
        click(cx, h, toggle.0, toggle.1);
        wait(cx, 1200).await;
        size(cx);
        shot(cx, h, &step(2));
        click(cx, h, toggle.0, toggle.1);
        wait(cx, 1200).await;
        size(cx);
        shot(cx, h, &step(3));
        cx.update(|cx| cx.quit());
    }

    async fn scenario(cx: &mut AsyncApp, h: AnyWindowHandle, dir: String) {
        let step = |n: u32| format!("{dir}\\step-{n}.png");
        // 窓の中の位置 (論理の画素)。1 行目の右半分がカスタムの URL
        let (url, key_input, show_key, start) = ((668.0, 26.0), (450.0, 70.0), (815.0, 70.0), (215.0, 305.0));
        wait(cx, 2500).await;
        shot(cx, h, &step(1));

        click(cx, h, url.0, url.1);
        wait(cx, 200).await;
        type_text(cx, h, "rtsp://127.0.0.1:18556/live");
        wait(cx, 500).await;
        shot(cx, h, &step(2));

        key(cx, h, "a", true);
        type_text(cx, h, "rtmp://127.0.0.1:11941/live/");
        click(cx, h, key_input.0, key_input.1);
        wait(cx, 200).await;
        type_text(cx, h, "abc");
        click(cx, h, show_key.0, show_key.1);
        wait(cx, 500).await;
        shot(cx, h, &step(3));

        click(cx, h, start.0, start.1);
        wait(cx, 5000).await;
        shot(cx, h, &step(4));

        click(cx, h, start.0, start.1);
        wait(cx, 4000).await;
        shot(cx, h, &step(5));
        cx.update(|cx| cx.quit());
    }
}
