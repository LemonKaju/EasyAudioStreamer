//! CoreAudio AAC: 利用者の PC にある `CoreAudioToolbox.dll` (音楽管理ソフトのデスクトップ版が入れるもの) を直接呼んで、
//! 配信中の音声を AAC (CBR) にする。
//!
//! ffmpeg の `aac_at` は Mac 専用なので、Windows では「ffmpeg で取り込んだ PCM → ここで AAC (ADTS) → ffmpeg で `-c:a copy` で送る」
//! とつなぐ (`stream.rs`)。DLL は配布できないので同梱せず、レジストリに登録された場所で見つかったときだけ使う。
//!
//! 作者の別のプロジェクトの CoreAudio AAC の符号化 (ファイル向け) をもとに、
//! ファイルではなく流れ (パイプ) を符号化するようにしたもの。

use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// 配信で使うビットレート (bps)
pub const BITRATE: u32 = 320_000;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Asbd {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}
#[repr(C)]
struct AudioBuffer {
    n_ch: u32,
    size: u32,
    data: *mut c_void,
}
#[repr(C)]
struct AudioBufferList {
    n: u32,
    buf: [AudioBuffer; 1],
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct PacketDesc {
    start: i64,
    var_frames: u32,
    size: u32,
}

type ConvRef = *mut c_void;
type InputProc = unsafe extern "C" fn(ConvRef, *mut u32, *mut AudioBufferList, *mut *mut PacketDesc, *mut c_void) -> i32;
type FnNew = unsafe extern "C" fn(*const Asbd, *const Asbd, *mut ConvRef) -> i32;
type FnSet = unsafe extern "C" fn(ConvRef, u32, u32, *const c_void) -> i32;
type FnGet = unsafe extern "C" fn(ConvRef, u32, *mut u32, *mut c_void) -> i32;
type FnGetInfo = unsafe extern "C" fn(ConvRef, u32, *mut u32, *mut u8) -> i32;
type FnFill = unsafe extern "C" fn(ConvRef, InputProc, *mut c_void, *mut u32, *mut AudioBufferList, *mut PacketDesc) -> i32;
type FnDispose = unsafe extern "C" fn(ConvRef) -> i32;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, name: *const u8) -> *mut c_void;
}
#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(hkey: isize, sub: *const u16, value: *const u16, flags: u32, ty: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
const fn fcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

struct Api {
    new: FnNew,
    set: FnSet,
    get: FnGet,
    get_info: FnGetInfo,
    fill: FnFill,
    dispose: FnDispose,
}
// 関数ポインタだけなのでスレッドをまたいで使ってよい
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

/// レジストリから `InstallDir` を読む (HKEY_LOCAL_MACHINE)
#[cfg(windows)]
fn reg_install_dir(sub: &str) -> Option<PathBuf> {
    const HKLM: isize = 0x8000_0002u32 as i32 as isize;
    const RRF_RT_REG_SZ: u32 = 0x2;
    let (sub, val) = (wide(sub), wide("InstallDir"));
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKLM, sub.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as _, &mut size)
    };
    if r != 0 {
        return None;
    }
    let n = (size as usize / 2).saturating_sub(1);
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

/// `CoreAudioToolbox.dll` の場所 (新しい構成は音楽管理ソフトのフォルダに直接、古い構成は共通のサポートのフォルダ)
#[cfg(windows)]
pub fn dll_path() -> Option<PathBuf> {
    ["SOFTWARE\\Apple Computer, Inc.\\iTunes", "SOFTWARE\\Apple Inc.\\Apple Application Support"]
        .iter()
        .filter_map(|k| reg_install_dir(k))
        .map(|d| d.join("CoreAudioToolbox.dll"))
        .find(|p| p.is_file())
}
#[cfg(not(windows))]
pub fn dll_path() -> Option<PathBuf> {
    None
}

#[cfg(windows)]
fn load() -> Option<Api> {
    let path = dll_path()?;
    unsafe {
        // LOAD_WITH_ALTERED_SEARCH_PATH: DLL と同じフォルダの依存 DLL も読めるように
        let h = LoadLibraryExW(wide(&path.to_string_lossy()).as_ptr(), std::ptr::null_mut(), 0x8);
        if h.is_null() {
            return None;
        }
        let sym = |n: &str| {
            let p = GetProcAddress(h, format!("{n}\0").as_ptr());
            (!p.is_null()).then_some(p)
        };
        Some(Api {
            new: std::mem::transmute::<*mut c_void, FnNew>(sym("AudioConverterNew")?),
            set: std::mem::transmute::<*mut c_void, FnSet>(sym("AudioConverterSetProperty")?),
            get: std::mem::transmute::<*mut c_void, FnGet>(sym("AudioConverterGetProperty")?),
            get_info: std::mem::transmute::<*mut c_void, FnGetInfo>(sym("AudioConverterGetPropertyInfo")?),
            fill: std::mem::transmute::<*mut c_void, FnFill>(sym("AudioConverterFillComplexBuffer")?),
            dispose: std::mem::transmute::<*mut c_void, FnDispose>(sym("AudioConverterDispose")?),
        })
    }
}
#[cfg(not(windows))]
fn load() -> Option<Api> {
    None
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(load).as_ref()
}

/// この PC で CoreAudio AAC が使えるか (DLL が見つかって読み込め、実際に符号化の準備ができるか)
pub fn available() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| Encoder::new(48_000, 2, BITRATE).is_ok())
}

/// ADTS のヘッダー (7 バイト、CRC なし)
pub fn adts_header(len: usize, rate: u32, ch: u32) -> Option<[u8; 7]> {
    let rates = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let sf = rates.iter().position(|&r| r == rate)? as u8;
    let fl = len + 7;
    if fl >= 1 << 13 {
        return None;
    }
    Some([
        0xFF,
        0xF1,
        (1 << 6) | (sf << 2) | ((ch >> 2) as u8 & 1),
        (((ch & 3) as u8) << 6) | ((fl >> 11) as u8 & 3),
        (fl >> 3) as u8,
        (((fl & 7) as u8) << 5) | 0x1F,
        0xFC,
    ])
}

/// 符号化器 (AAC LC・CBR)
struct Encoder {
    conv: ConvRef,
    api: &'static Api,
    rate: u32,
    ch: u32,
    bitrate: u32,
    priming: u32,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            (self.api.dispose)(self.conv);
        }
    }
}

impl Encoder {
    fn new(rate: u32, ch: u32, bitrate: u32) -> Result<Encoder, String> {
        let api = api().ok_or(crate::tr!(ca_not_found))?;
        if adts_header(0, rate, ch).is_none() || !(1..=2).contains(&ch) {
            return Err(crate::tr!(ca_unsupported_format, rate = rate, channels = ch));
        }
        unsafe {
            let inf = Asbd {
                sample_rate: rate as f64,
                format_id: fcc(b"lpcm"),
                format_flags: 1 | 8, // 浮動小数点・詰めて並ぶ
                bytes_per_packet: 4 * ch,
                frames_per_packet: 1,
                bytes_per_frame: 4 * ch,
                channels_per_frame: ch,
                bits_per_channel: 32,
                reserved: 0,
            };
            let outf = Asbd {
                sample_rate: rate as f64,
                format_id: fcc(b"aac "),
                frames_per_packet: 1024,
                channels_per_frame: ch,
                ..Default::default()
            };
            let mut conv: ConvRef = std::ptr::null_mut();
            let st = (api.new)(&inf, &outf, &mut conv);
            if st != 0 || conv.is_null() {
                return Err(crate::tr!(ca_setup_failed, status = st));
            }
            let mut enc = Encoder { conv, api, rate, ch, bitrate: 0, priming: 0 };
            // 符号化の品質: kAudioConverterCodecQuality = Max
            let q: u32 = 0x7F;
            (api.set)(conv, fcc(b"cdqu"), 4, &q as *const _ as _);
            // ビットレートの決め方: kAudioCodecPropertyBitRateControlMode = CBR
            let mode: u32 = 0;
            let st = (api.set)(conv, fcc(b"acbf"), 4, &mode as *const _ as _);
            if st != 0 {
                return Err(crate::tr!(ca_no_cbr, status = st));
            }
            // 選べるビットレートのうち、指定以下で一番高いもの
            let mut b = bitrate;
            let mut sz = 0u32;
            let mut writable = 0u8;
            let mut list = Vec::new();
            if (api.get_info)(conv, fcc(b"aebr"), &mut sz, &mut writable) == 0 && sz >= 16 {
                list = vec![0f64; sz as usize / 8];
            }
            if !list.is_empty() && (api.get)(conv, fcc(b"aebr"), &mut sz, list.as_mut_ptr() as _) == 0 {
                let avail: Vec<u32> = list[..sz as usize / 8]
                    .chunks(2)
                    .map(|p| p.get(1).copied().unwrap_or(p[0]) as u32)
                    .filter(|&b| b > 0)
                    .collect();
                if let Some(x) = avail.iter().copied().filter(|&x| x <= b).max().or_else(|| avail.iter().copied().min()) {
                    b = x;
                }
            }
            let st = (api.set)(conv, fcc(b"brat"), 4, &b as *const _ as _);
            if st != 0 {
                return Err(crate::tr!(ca_bad_bitrate, kbps = b / 1000, status = st));
            }
            enc.bitrate = b;
            let mut prim = [0u32; 2];
            let mut sz = 8u32;
            enc.priming =
                if (api.get)(conv, fcc(b"prim"), &mut sz, prim.as_mut_ptr() as _) == 0 && prim[0] > 0 { prim[0] } else { 2112 };
            Ok(enc)
        }
    }
}

/// 入力 (f32le のインターリーブ) を少しずつ渡す
struct Input<'a> {
    reader: &'a mut dyn Read,
    ch: u32,
    buf: Vec<f32>,
    bytes: Vec<u8>,
    eof: bool,
    frames_in: u64,
    /// 読み取りの失敗・処理の中の問題 (終わりと区別して、成功扱いにしない)
    error: Option<String>,
}

/// 一度に渡す最大のフレーム数。生の配信なので小さくして遅れを抑える (48 kHz で約 21 ms)
const MAX_FRAMES_PER_PULL: u32 = 1024;

unsafe extern "C" fn input_proc(_c: ConvRef, n: *mut u32, data: *mut AudioBufferList, _d: *mut *mut PacketDesc, user: *mut c_void) -> i32 {
    // C (CoreAudio) から呼ばれるので、中でパニックしてもプロセスごと落ちないよう受け止める
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { pull_input(n, data, &mut *(user as *mut Input)) }));
    match r {
        Ok(st) => st,
        Err(_) => unsafe {
            let inp = &mut *(user as *mut Input);
            inp.error = Some(crate::tr!(ca_input_panic).into());
            inp.eof = true;
            *n = 0;
            (*data).buf[0].size = 0;
            -1
        },
    }
}

/// 頼まれた分の PCM を読んで渡す (`input_proc` の中身)
unsafe fn pull_input(n: *mut u32, data: *mut AudioBufferList, inp: &mut Input) -> i32 {
    unsafe {
        let want = (*n).clamp(1, MAX_FRAMES_PER_PULL) as usize;
        if inp.eof {
            *n = 0;
            (*data).buf[0].size = 0;
            return 0;
        }
        let fb = inp.ch as usize * 4;
        inp.bytes.resize(want * fb, 0);
        // パイプは少しずつ届くので、頼まれた分がそろうか終わるまで読む。
        // 0 バイトは入力の終わり (子のプロセスの標準出力は、パイプが閉じたときだけ 0 を返す。tests/pipe.rs)
        let mut got = 0;
        while got < inp.bytes.len() {
            match inp.reader.read(&mut inp.bytes[got..]) {
                Ok(0) => break,
                Ok(k) => got += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    // 読めなくなった: ここまでの分は符号化して、あとで失敗として知らせる
                    inp.error = Some(e.to_string());
                    break;
                }
            }
        }
        let frames = got / fb;
        if frames == 0 {
            inp.eof = true;
            *n = 0;
            (*data).buf[0].size = 0;
            return 0;
        }
        if got < inp.bytes.len() {
            inp.eof = true;
        }
        inp.buf.clear();
        inp.buf.extend(inp.bytes[..frames * fb].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
        inp.frames_in += frames as u64;
        *n = frames as u32;
        (*data).buf[0].n_ch = inp.ch;
        (*data).buf[0].size = (frames * fb) as u32;
        (*data).buf[0].data = inp.buf.as_mut_ptr() as *mut c_void;
        0
    }
}

/// 符号化の様子
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamInfo {
    /// 実際に使うビットレート (bps)
    pub bitrate: u32,
    /// 先頭の遅延 (サンプル)
    pub priming: u32,
}

/// `reader` の f32le (インターリーブ) の PCM を、終わるまで AAC (LC・CBR) の ADTS にして `writer` に書く。
/// 準備ができたら `on_ready` を 1 回呼ぶ。終わったら (入力の終わり) 書いたパケットの数を返す。
/// 書き込み先が閉じた (送る側の ffmpeg が終わった) ときは `Err`
pub fn encode_stream(
    reader: &mut dyn Read,
    writer: &mut dyn Write,
    rate: u32,
    ch: u32,
    bitrate: u32,
    on_ready: impl FnOnce(StreamInfo),
) -> Result<u64, EncodeError> {
    let enc = Encoder::new(rate, ch, bitrate).map_err(EncodeError::Setup)?;
    on_ready(StreamInfo { bitrate: enc.bitrate, priming: enc.priming });
    let fail_after = TEST_FAIL_AFTER_PACKETS.load(Ordering::SeqCst);
    let mut inp = Input { reader, ch: enc.ch, buf: Vec::new(), bytes: Vec::new(), eof: false, frames_in: 0, error: None };
    let mut buf = vec![0u8; 32768];
    let mut packet = Vec::with_capacity(4096);
    let mut packets = 0u64;
    loop {
        let mut abl = AudioBufferList { n: 1, buf: [AudioBuffer { n_ch: enc.ch, size: buf.len() as u32, data: buf.as_mut_ptr() as _ }] };
        let mut np: u32 = 1;
        let mut desc = [PacketDesc::default(); 1];
        let st = unsafe { (enc.api.fill)(enc.conv, input_proc, &mut inp as *mut Input as _, &mut np, &mut abl, desc.as_mut_ptr()) };
        if st != 0 {
            return Err(EncodeError::Codec(match inp.error.take() {
                Some(e) => e,
                None => crate::tr!(ca_encode_failed, status = st),
            }));
        }
        if packets >= fail_after {
            return Err(EncodeError::Codec(crate::tr!(ca_encode_failed_test, packets = packets)));
        }
        if np == 0 {
            break;
        }
        let (start, len) = (desc[0].start as usize, desc[0].size as usize);
        let Some(header) = adts_header(len, enc.rate, enc.ch) else {
            return Err(EncodeError::Codec(crate::tr!(ca_packet_too_big, bytes = len)));
        };
        // 1 回で書く (パイプに半端なフレームを残さない)
        packet.clear();
        packet.extend_from_slice(&header);
        packet.extend_from_slice(&buf[start..start + len]);
        writer.write_all(&packet).and_then(|_| writer.flush()).map_err(|e| EncodeError::Write(crate::tr!(ca_write_failed, error = e)))?;
        packets += 1;
    }
    // 入力が読めなくなって終わったなら、成功ではない
    if let Some(e) = inp.error {
        return Err(EncodeError::Read(e));
    }
    Ok(packets)
}

/// 符号化が終わった理由
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// 準備ができなかった (DLL・形式・ビットレート)
    Setup(String),
    /// 符号化の途中で CoreAudio が失敗した (ほかの AAC に替えればまだ配信を続けられる)
    Codec(String),
    /// 取り込みの音声を読めなくなった (取り込みの ffmpeg が失敗した)
    Read(String),
    /// 送り出しに書けなくなった (送り出しの ffmpeg が終わった)
    Write(String),
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EncodeError::Setup(e) | EncodeError::Codec(e) | EncodeError::Write(e) => f.write_str(e),
            EncodeError::Read(e) => f.write_str(&crate::tr!(ca_read_failed, error = e)),
        }
    }
}

/// テスト用: このパケット数を符号化したところで、わざと CoreAudio の失敗にする (既定は無効)。
/// 環境変数 `EASY_AUDIO_STREAMER_TEST_COREAUDIO_FAIL_AFTER` (起動時に読む) でも決められる
#[doc(hidden)]
pub static TEST_FAIL_AFTER_PACKETS: AtomicU64 = AtomicU64::new(u64::MAX);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adts_header_fields() {
        let h = adts_header(853, 48000, 2).unwrap();
        assert_eq!(h[0], 0xFF);
        assert_eq!(h[1], 0xF1);
        // サンプリング周波数の番号 3 (48 kHz)、チャンネル 2
        assert_eq!((h[2] >> 2) & 0xF, 3);
        assert_eq!(((h[2] & 1) << 2) | (h[3] >> 6), 2);
        // フレームの長さ (ヘッダー込み)
        let fl = (((h[3] & 3) as usize) << 11) | ((h[4] as usize) << 3) | ((h[5] >> 5) as usize);
        assert_eq!(fl, 860);
        assert!(adts_header(10, 12345, 2).is_none());
    }

    /// テスト用の失敗の設定はプロセス全体で共有するので、符号化するテストは 1 つずつ動かす
    static ENCODE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// 読み取りが途中で失敗したら、成功扱いにせずエラーを返す
    #[test]
    fn read_error_is_reported() {
        if !available() {
            return;
        }
        let _lock = ENCODE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        struct Failing(usize);
        impl Read for Failing {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0 == 0 {
                    return Err(std::io::Error::other("読み取りの失敗"));
                }
                let n = buf.len().min(self.0);
                buf[..n].fill(0);
                self.0 -= n;
                Ok(n)
            }
        }
        let mut out = Vec::new();
        let r = encode_stream(&mut Failing(48000 * 8), &mut out, 48000, 2, BITRATE, |_| {});
        assert!(matches!(r, Err(EncodeError::Read(_))), "{r:?}");
        // 読めた分は送ってある
        assert!(!out.is_empty());
    }

    /// テスト用の失敗の設定で、途中で CoreAudio の失敗になる
    #[test]
    fn injected_codec_failure() {
        if !available() {
            return;
        }
        let _lock = ENCODE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        TEST_FAIL_AFTER_PACKETS.store(10, Ordering::SeqCst);
        let pcm = vec![0u8; 48000 * 8];
        let mut out = Vec::new();
        let r = encode_stream(&mut &pcm[..], &mut out, 48000, 2, BITRATE, |_| {});
        TEST_FAIL_AFTER_PACKETS.store(u64::MAX, Ordering::SeqCst);
        assert!(matches!(r, Err(EncodeError::Codec(_))), "{r:?}");
    }

    /// 実際に符号化する (CoreAudio AAC がある PC だけ。ない PC では何もしない)
    #[test]
    fn encodes_a_stream_at_cbr_320k() {
        if !available() {
            eprintln!("CoreAudio AAC がないので飛ばします");
            return;
        }
        let _lock = ENCODE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let rate = 48000u32;
        let mut pcm = Vec::new();
        for i in 0..rate * 2 {
            let t = i as f32 / rate as f32;
            let s = 0.3 * (t * 440.0 * std::f32::consts::TAU).sin();
            pcm.extend(s.to_le_bytes());
            pcm.extend((-s).to_le_bytes());
        }
        let mut out = Vec::new();
        let mut info = None;
        let packets = encode_stream(&mut &pcm[..], &mut out, rate, 2, BITRATE, |i| info = Some(i)).unwrap();
        let info = info.unwrap();
        assert_eq!(info.bitrate, 320_000);
        // 2 秒 = 93.75 フレーム + 先頭の遅延の分
        assert!((94..=100).contains(&packets), "{packets}");
        // CBR: 平均のビットレートが 320 kbps 近く
        let payload = out.len() as f64 - packets as f64 * 7.0;
        let kbps = payload * 8.0 * rate as f64 / (packets as f64 * 1024.0) / 1000.0;
        assert!((300.0..=330.0).contains(&kbps), "{kbps} kbps");
        // どのフレームも ADTS の同期語で始まる
        let mut p = 0;
        while p < out.len() {
            assert_eq!(&out[p..p + 2], &[0xFF, 0xF1]);
            let fl = (((out[p + 3] & 3) as usize) << 11) | ((out[p + 4] as usize) << 3) | ((out[p + 5] >> 5) as usize);
            p += fl;
        }
        assert_eq!(p, out.len());
    }
}
