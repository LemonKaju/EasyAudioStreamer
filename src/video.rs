//! 画像から、配信中にループする 2 秒の動画を作る。
//!
//! 2 秒全体が `VIDEO_BUDGET_BYTES` (92 KB。1 秒ごとに数えても TopazChat の上限に収まる量) に収まる、いちばん良い CRF を探して何回か作る。
//! CRF と大きさはおおよそ「CRF が 6 上がると半分」なので、その関係で次の CRF を見積もり、少ない回数で詰める。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::StreamExt as _;

use crate::command::{self, VIDEO_BUDGET_BYTES, VIDEO_SECONDS};
use crate::process::{FfmpegProcess, Priority, ProcEvent};

/// 動画の作り方の版。作り方を変えたら上げる (設定の videoVersion と違う video.mp4 は作り直す)。
/// 1 = Electron 版と前の版 (VBV)、2 = キーフレームに画質を集め P フレームをスキップ・92 KB
pub const FORMAT_VERSION: u32 = 2;

/// 探す回数の上限
pub const MAX_TRIES: usize = 6;
/// 予算の何割まで使えたら探すのをやめるか
const GOOD_ENOUGH: f64 = 0.95;
/// これより細かくは探さない (CRF の差)
const MIN_STEP: f32 = 0.1;

#[derive(Clone, Debug, PartialEq)]
pub enum VideoEvent {
    /// 全体の進み具合 (0.0〜1.0) と、何回目か
    Progress { fraction: f32, attempt: usize },
    Log(String),
}

/// できた動画
#[derive(Clone, Debug, PartialEq)]
pub struct VideoResult {
    pub crf: f32,
    pub bytes: u64,
    pub attempts: usize,
}

/// 1 回作った結果
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attempt {
    pub crf: f32,
    pub bytes: u64,
    /// 何回目に作ったか (0 から)
    pub index: usize,
}

/// 次に試す CRF を決める (作った結果の並びから)。もう探さなくてよいなら None
pub fn next_crf(attempts: &[Attempt], budget: u64) -> Option<f32> {
    let fits = |a: &&Attempt| a.bytes <= budget;
    let best_fit = attempts.iter().filter(fits).min_by(|a, b| a.crf.total_cmp(&b.crf));
    let worst_miss = attempts.iter().filter(|a| a.bytes > budget).max_by(|a, b| a.crf.total_cmp(&b.crf));
    if attempts.len() >= MAX_TRIES {
        return None;
    }
    // いちばん良い CRF (1) で収まった / 予算をほぼ使えた
    if let Some(f) = best_fit
        && (f.crf <= 1.0 || f.bytes as f64 >= budget as f64 * GOOD_ENOUGH)
    {
        return None;
    }
    let log_ratio = |bytes: u64| (bytes as f64 / budget as f64).log2();
    let next = match (best_fit, worst_miss) {
        // 収まるものと収まらないものの間: 大きさの対数で内挿
        (Some(f), Some(m)) => {
            if f.crf - m.crf <= MIN_STEP {
                return None;
            }
            let t = log_ratio(m.bytes) / (log_ratio(m.bytes) - log_ratio(f.bytes));
            let c = m.crf + (f.crf - m.crf) * t as f32;
            // 端に寄りすぎないように (内挿が外れても必ず狭まる)
            c.clamp(m.crf + MIN_STEP, f.crf - MIN_STEP)
        }
        // まだ収まらない: CRF 6 で半分として、少し余裕を持って上げる
        (None, Some(m)) => m.crf + 6.0 * log_ratio(m.bytes) as f32 + 0.5,
        // 収まったが余っている: 6 で倍として下げる (少し控えめに)
        (Some(f), None) => f.crf + 6.0 * log_ratio(f.bytes) as f32 + 0.3,
        (None, None) => 1.0,
    };
    let next = (next.clamp(1.0, 51.0) * 10.0).round() / 10.0;
    // 同じ CRF をもう一度は作らない
    if attempts.iter().any(|a| (a.crf - next).abs() < 0.05) {
        return None;
    }
    Some(next)
}

/// 探して作る (\`encode\` で 1 回作り、大きさを返す)。いちばん良かった CRF の結果を返す
pub fn search(budget: u64, mut encode: impl FnMut(f32, usize) -> Result<u64, String>) -> Result<(Attempt, usize), String> {
    let mut attempts: Vec<Attempt> = Vec::new();
    let mut crf = 1.0f32;
    loop {
        let index = attempts.len();
        let bytes = encode(crf, index)?;
        attempts.push(Attempt { crf, bytes, index });
        match next_crf(&attempts, budget) {
            Some(c) => crf = c,
            None => break,
        }
    }
    let best = attempts
        .iter()
        .filter(|a| a.bytes <= budget)
        .min_by(|a, b| a.crf.total_cmp(&b.crf))
        // どれも収まらなければ、いちばん小さいもの
        .or_else(|| attempts.iter().min_by_key(|a| a.bytes))
        .copied()
        .ok_or(crate::tr!(video_failed))?;
    Ok((best, attempts.len()))
}

/// 画像 \`image\` から動画を作って \`output\` に置く。\`cancel\` が立つと途中でやめる。
/// ffmpeg は優先度「通常以下」で動かす (配信のじゃまをしない)
pub fn create_loop_video(
    ffmpeg: &Path,
    image: &str,
    output: &Path,
    cancel: &Arc<AtomicBool>,
    mut on_event: impl FnMut(VideoEvent),
) -> Result<VideoResult, String> {
    // 試しに作る動画は、出力の名前から作る (同時に動く別の処理とぶつからないように)
    let dir = output.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = output.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "video".into());
    let try_path = |n: usize| -> PathBuf { dir.join(format!("{stem}.try{n}.mp4")) };
    let cleanup = || {
        for n in 0..MAX_TRIES {
            let _ = std::fs::remove_file(try_path(n));
        }
    };
    let result = search(VIDEO_BUDGET_BYTES, |crf, n| {
        if cancel.load(Ordering::SeqCst) {
            return Err(crate::tr!(cancelled).into());
        }
        let out = try_path(n);
        let _ = std::fs::remove_file(&out);
        let args = command::video_creation_args(image, &out.to_string_lossy(), crf);
        let (mut process, mut rx) =
            FfmpegProcess::spawn(ffmpeg, &args, Priority::Background).map_err(|e| crate::tr!(ffmpeg_spawn_failed, path = ffmpeg.display(), error = e))?;
        let mut code = None;
        futures::executor::block_on(async {
            while let Some(ev) = rx.next().await {
                if cancel.load(Ordering::SeqCst) {
                    process.kill();
                }
                match ev {
                    ProcEvent::Line(line) => {
                        if let Some(t) = command::parse_progress_seconds(&line) {
                            // 何回作るかは先に分からないので、だいたい 4 回として出す (99% で止める)
                            let fraction = ((n as f32 + (t / VIDEO_SECONDS).clamp(0.0, 1.0)) / 4.0).min(0.99);
                            on_event(VideoEvent::Progress { fraction, attempt: n + 1 });
                        } else if line.contains("Error") || line.contains("error") {
                            on_event(VideoEvent::Log(line));
                        }
                    }
                    ProcEvent::Exit(c) => code = c,
                }
            }
        });
        if cancel.load(Ordering::SeqCst) {
            return Err(crate::tr!(cancelled).into());
        }
        if code != Some(0) {
            return Err(crate::tr!(ffmpeg_failed_code, code = code.map(|c| c.to_string()).unwrap_or_else(|| crate::tr!(none).into())));
        }
        let bytes = std::fs::metadata(&out).map(|m| m.len()).map_err(|e| e.to_string())?;
        on_event(VideoEvent::Log(crate::tr!(video_try, n = n + 1, crf = format!("{crf:.1}"), kb = bytes.div_ceil(1000))));
        Ok(bytes)
    });
    let out = match result {
        Ok(_) if cancel.load(Ordering::SeqCst) => Err(crate::tr!(cancelled).into()),
        Ok((best, attempts)) => {
            // 試した中でいちばん良かったものを残す (失敗しても、下で試したものを片付ける)
            let _ = std::fs::remove_file(output);
            std::fs::rename(try_path(best.index), output)
                .map(|_| VideoResult { crf: best.crf, bytes: best.bytes, attempts })
                .map_err(|e| e.to_string())
        }
        Err(e) => Err(e),
    };
    cleanup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 大きさのモデル: CRF が 6 上がると半分 (少しずれた形)
    fn model(base: f64, k: f64) -> impl FnMut(f32, usize) -> Result<u64, String> {
        move |crf, _| Ok((base * 2f64.powf(-(crf as f64 - 1.0) / k)) as u64)
    }

    #[test]
    fn simple_image_fits_at_best_quality_in_one_try() {
        let (best, n) = search(92_000, model(80_000.0, 6.0)).unwrap();
        assert_eq!((best.crf, n), (1.0, 1));
    }

    #[test]
    fn finds_near_budget_in_few_tries() {
        for (base, k) in [(3_000_000.0, 6.0), (3_000_000.0, 4.5), (900_000.0, 7.5), (150_000.0, 6.0), (20_000_000.0, 5.0)] {
            let mut calls = Vec::new();
            let mut m = model(base, k);
            let (best, n) = search(92_000, |c, i| {
                let r = m(c, i);
                calls.push((c, *r.as_ref().unwrap()));
                r
            })
            .unwrap();
            assert!(best.bytes <= 92_000, "{base} {k}: {calls:?}");
            assert!(best.bytes as f64 >= 92_000.0 * 0.85, "予算を使い切れていない {base} {k}: {calls:?}");
            assert!(n <= MAX_TRIES, "{calls:?}");
            eprintln!("base {base} k {k}: {n} 回 {calls:?}");
        }
    }

    #[test]
    fn never_goes_below_crf_1_or_above_51() {
        // どうやっても収まらない画像: 51 まで上げて、いちばん小さいものを返す
        let mut seen = Vec::new();
        let (best, _) = search(1_000, |c, _| {
            seen.push(c);
            Ok(1_000_000)
        })
        .unwrap();
        assert!(seen.iter().all(|c| (1.0..=51.0).contains(c)), "{seen:?}");
        assert!(best.bytes == 1_000_000);
    }
}
