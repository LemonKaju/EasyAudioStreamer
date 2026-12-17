//! 画面・ログの言葉 (日本語・英語・簡体中国語・繁体中国語・韓国語)。
//!
//! OS の表示言語 (いちばん上に置いた言語) に合わせる。この 5 つ以外なら英語。
//! 環境変数 `EASY_AUDIO_STREAMER_LANG` (`ja` / `en` / `zh-Hans` / `zh-Hant` / `ko` など) で決めることもできる (試し用)。
//!
//! 文の中の `{name}` は [`tr!`] で値に置き換える。

use std::fmt::Display;
use std::sync::OnceLock;

mod en;
mod ja;
mod ko;
mod zh_hans;
mod zh_hant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Ja,
    En,
    ZhHans,
    ZhHant,
    Ko,
}

impl Lang {
    pub const ALL: [Lang; 5] = [Lang::Ja, Lang::En, Lang::ZhHans, Lang::ZhHant, Lang::Ko];

    /// 言語のタグ (`ja-JP`・`zh-Hant-TW`・`zh-HK` など) から選ぶ。この 5 つ以外は英語
    pub fn from_tag(tag: &str) -> Lang {
        let t = tag.trim().to_ascii_lowercase().replace('_', "-");
        let mut parts = t.split('-');
        match parts.next().unwrap_or("") {
            "ja" => Lang::Ja,
            "ko" => Lang::Ko,
            "zh" => {
                let rest: Vec<&str> = parts.collect();
                if rest.contains(&"hant") || (!rest.contains(&"hans") && rest.iter().any(|p| matches!(*p, "tw" | "hk" | "mo"))) {
                    Lang::ZhHant
                } else {
                    Lang::ZhHans
                }
            }
            _ => Lang::En,
        }
    }

    pub fn text(self) -> &'static Text {
        match self {
            Lang::Ja => &ja::TEXT,
            Lang::En => &en::TEXT,
            Lang::ZhHans => &zh_hans::TEXT,
            Lang::ZhHant => &zh_hant::TEXT,
            Lang::Ko => &ko::TEXT,
        }
    }
}

static LANG: OnceLock<Lang> = OnceLock::new();

/// 今の言語 (初めて呼んだときに決める)
pub fn lang() -> Lang {
    *LANG.get_or_init(|| {
        if let Some(tag) = std::env::var("EASY_AUDIO_STREAMER_LANG").ok().filter(|v| !v.trim().is_empty()) {
            return Lang::from_tag(&tag);
        }
        // 単体テストの決まった文 (CPU の配置の説明など) は日本語で確かめる
        if cfg!(test) {
            return Lang::Ja;
        }
        os_ui_language().map(|t| Lang::from_tag(&t)).unwrap_or(Lang::En)
    })
}

/// 言語を決める (まだ決まっていなければ)。決まったものを返す
pub fn set_lang(l: Lang) -> Lang {
    *LANG.get_or_init(|| l)
}

/// 今の言語の言葉
pub fn text() -> &'static Text {
    lang().text()
}

/// `template` の `{name}` を値に置き換える
pub fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) if args.iter().any(|(n, _)| *n == &after[..end]) => {
                let (_, v) = args.iter().find(|(n, _)| *n == &after[..end]).unwrap();
                out.push_str(&v.to_string());
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// 今の言語の言葉。`tr!(field)` は `&'static str`、`tr!(field, name = value, ...)` は置き換えた `String`
#[macro_export]
macro_rules! tr {
    ($field:ident) => {
        $crate::i18n::text().$field
    };
    ($field:ident, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::text().$field, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+])
    };
}

/// OS の表示言語のいちばん上のもの (`ja-JP` など)
#[cfg(windows)]
fn os_ui_language() -> Option<String> {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows::core::PWSTR;
    unsafe {
        let (mut count, mut len) = (0u32, 0u32);
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_ok() && len > 0 {
            let mut buf = vec![0u16; len as usize];
            if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_ok() {
                // NUL で区切った一覧。最初のものを使う
                let first: Vec<u16> = buf.iter().copied().take_while(|c| *c != 0).collect();
                if !first.is_empty() {
                    return Some(String::from_utf16_lossy(&first));
                }
            }
        }
        // 古い取り方: LANGID (下位 10 bit が言語、上位 6 bit が地域)
        let id = GetUserDefaultUILanguage();
        let tag = match (id & 0x3ff, id >> 10) {
            (0x11, _) => "ja",
            (0x12, _) => "ko",
            (0x04, 0x01 | 0x03 | 0x05) => "zh-Hant",
            (0x04, _) => "zh-Hans",
            _ => "en",
        };
        Some(tag.to_string())
    }
}

#[cfg(not(windows))]
fn os_ui_language() -> Option<String> {
    std::env::var("LANG").ok().map(|v| v.split('.').next().unwrap_or("").to_string())
}

macro_rules! text_struct {
    ($($(#[$doc:meta])* $field:ident),* $(,)?) => {
        /// 1 つの言語の言葉
        pub struct Text {
            $($(#[$doc])* pub $field: &'static str,)*
        }

        impl Text {
            /// (名前, 文) の一覧 (テスト用)
            pub fn entries(&self) -> Vec<(&'static str, &'static str)> {
                vec![$((stringify!($field), self.$field)),*]
            }
        }
    };
}

text_struct! {
    /// 画面の文字のフォント (同じ漢字でも言語で字形が違うため、言語ごとに選ぶ)
    font,
    /// gpui-component の言語 (入力欄の右クリックのメニューなど)。韓国語は無いので英語
    component_locale,
    /// 一覧の区切り
    list_sep,
    /// 「1〜4」の「〜」
    range_sep,
    none,

    // --- 画面
    app_title,
    label_server,
    label_stream_key,
    label_audio_device,
    label_quality,
    custom_url_placeholder,
    stream_key_placeholder,
    manual_device_placeholder,
    key_show,
    key_hide,
    refresh,
    devices_loading,
    devices_none,
    devices_select,
    manual_device,
    use_image,
    browse,
    /// 配信開始ボタンの 2 行 (配信していないとき)
    start_line1,
    start_line2,
    /// 配信中
    stop_line1,
    stop_line2,
    /// 止めているところ
    stopping_line1,
    stopping_line2,
    log_show,
    log_hide,
    promotion,
    video_progress,
    cancel,
    pick_image_title,
    image_filter,

    // --- 知らせ
    alert_video_required_on,
    alert_video_required_off,
    alert_enter_key,
    alert_select_device,
    alert_select_image,
    alert_video_processing,
    alert_start_failed,

    // --- 一覧の名前
    server_nyan01,
    server_nyan02,
    server_custom,
    quality_pcm,
    quality_aac_high,
    quality_aac_normal,
    encoder_native,

    // --- ログ (画面)
    log_ffmpeg_missing,
    log_save_failed,
    log_image_missing,
    log_image_failed,
    log_preview_save_failed,
    log_image_done,
    log_image_cancelled,
    log_stream_start,
    log_aac_encoder,
    ffmpeg_spawn_failed,
    log_stream_end,
    log_retry_fallback,
    log_retry_encoder,
    log_error,

    // --- ログ (起動)
    log_config_unreadable,
    log_cpu_unknown,
    log_cpu_disabled,
    log_throttle_failed,

    // --- 配信
    tag_capture,
    err_send_stdin,
    err_capture_stdout,
    log_encoding,
    log_encoding_done,
    log_exited,
    log_exited_code,

    // --- CoreAudio AAC
    ca_not_found,
    ca_unsupported_format,
    ca_setup_failed,
    ca_no_cbr,
    ca_bad_bitrate,
    ca_input_panic,
    ca_encode_failed,
    ca_encode_failed_test,
    ca_packet_too_big,
    ca_write_failed,
    ca_read_failed,

    // --- 動画
    video_failed,
    cancelled,
    ffmpeg_failed_code,
    video_try,

    // --- CPU の配置
    cpu_summary,
    cpu_class,
    cpu_too_few,
    cpu_smt_only,
    cpu_no_split,
    cpu_lpe,
    cpu_e,
    cpu_eff_amd,
    cpu_eff,
    cpu_other_socket,
    cpu_other_node,
    cpu_ccd,
    cpu_no_vcache,
    cpu_other_l3,
    cpu_l2_module,
    cpu_physical,
    cpu_cores,
    cpu_group_prefix,
    cpu_runs_on,
    cpu_affinity_unreadable,
    cpu_affinity_preset,
    cpu_placement,
    cpu_unusable,
    cpu_partial,
    cpu_self_failed,
    cpu_ffmpeg_failed,
    job_failed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            let after = &rest[i + 1..];
            let Some(j) = after.find('}') else { break };
            out.insert(after[..j].to_string());
            rest = &after[j + 1..];
        }
        out
    }

    #[test]
    fn tags() {
        for (tag, want) in [
            ("ja-JP", Lang::Ja),
            ("ja", Lang::Ja),
            ("en-US", Lang::En),
            ("en-GB", Lang::En),
            ("zh-CN", Lang::ZhHans),
            ("zh-SG", Lang::ZhHans),
            ("zh-Hans-HK", Lang::ZhHans),
            ("zh", Lang::ZhHans),
            ("zh-TW", Lang::ZhHant),
            ("zh-HK", Lang::ZhHant),
            ("zh-MO", Lang::ZhHant),
            ("zh-Hant", Lang::ZhHant),
            ("zh_TW", Lang::ZhHant),
            ("ko-KR", Lang::Ko),
            ("fr-FR", Lang::En),
            ("de", Lang::En),
            ("", Lang::En),
        ] {
            assert_eq!(Lang::from_tag(tag), want, "{tag}");
        }
    }

    /// どの言語も、日本語と同じ置き換え (`{name}`) を持ち、空の文が無い
    #[test]
    fn every_language_matches_japanese() {
        let ja = Lang::Ja.text().entries();
        for l in Lang::ALL {
            let e = l.text().entries();
            assert_eq!(e.len(), ja.len());
            for ((name, a), (_, b)) in ja.iter().zip(&e) {
                assert_eq!(placeholders(a), placeholders(b), "{l:?} {name}: {b}");
                // 2 行目が空でよいもの以外は空にしない
                assert!(!b.is_empty() || *name == "none", "{l:?} {name} が空");
            }
        }
    }

    #[test]
    fn fill_replaces_names() {
        assert_eq!(fill("a {x} b {y} {x}", &[("x", &1), ("y", &"z")]), "a 1 b z 1");
        assert_eq!(fill("{unknown} {", &[("x", &1)]), "{unknown} {");
        assert_eq!(fill("CRF {crf}", &[("crf", &format!("{:.1}", 17.26))]), "CRF 17.3");
    }
}
