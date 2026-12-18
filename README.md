# かんたん音声配信ソフト (Rust + GPUI 版)

元の Electron 版 (FLA_fluffy さん作) を Rust と [GPUI](https://github.com/zed-industries/gpui) (+ gpui-component) に移したもの。
画面の配置・動作・設定ファイルは Electron 版と同じ。

## コードは AI 製です

かんたん音声配信ソフト (Rust + GPUI 版) のコードと文書は、AI (Anthropic の Claude Code を使用) が書きました。
LemonKaju が手で書いたコードはありません。LemonKaju は目標を決め、判断をしました。
元の仕様書「かんたん音声配信ソフト(仮称).txt」は LemonKaju が書きました。Electron 版は、LemonKaju の依頼で、FLA_fluffy さんがこれをもとに Claude を使って作ったものです。
画面の配置や ffmpeg に渡す引数などの仕様は、この仕様書と Electron 版から引き継いでいます。
同梱の ffmpeg と、使っているライブラリ (GPUI・gpui-component など) は、それぞれの作者によるものです。

## ビルド・配布物

要るもの: Windows 10 / 11 (64 bit)、Rust (stable、edition 2024)、Visual Studio の C++ ビルド ツール (MSVC・Windows SDK)、
配布物を作るときは Node.js と PowerShell 7 (`pwsh`)。

```powershell
cargo build --release              # target\release\EasyAudioStreamer.exe
pwsh -File package.ps1             # 公開版: dist\EasyAudioStreamer-<版>-win64.zip と dist\EasyAudioStreamer-<版>-src.zip
pwsh -File package.ps1 -Private    # 身内配布版 (private\servers.rs のサーバーを一覧に出す): dist\EasyAudioStreamer-private-<版>-win64.zip
```

同梱する ffmpeg は、[gyan.dev](https://www.gyan.dev/ffmpeg/builds/) の release essentials (GPL) の zip から
`bin\ffmpeg.exe`・`LICENSE`・`README.txt` を、このフォルダの `ffmpeg\` に置く (git には入れない。`-FfmpegDir` で別の場所も指定できる)。
`package.ps1` は、exe に作った人の PC のフォルダの名前 (ユーザー名など) が入らないよう、ソースの場所を書き換えてビルドし (`--remap-path-prefix`)、
残っていないことを確かめてから zip にする。

配布物 (`EasyAudioStreamer-<版>-win64.zip`) の中身:

```
EasyAudioStreamer\
  EasyAudioStreamer.exe
  README.txt                          ← 利用者向けの説明 (resources\README-dist.txt)
  LICENSE                             ← このソフト (Unlicense)
  ffmpeg\ffmpeg.exe, LICENSE, README.txt   ← パワーユーザーは ffmpeg.exe を差し替えられる (libfdk_aac 入りなら「AAC (高音質)」が出る)
  licenses\THIRD-PARTY-LICENSES.txt   ← exe に入っている Rust のクレートのライセンス
```

ffmpeg.exe は次の順に探す: 環境変数 `EASY_AUDIO_STREAMER_FFMPEG` → `<exe>\ffmpeg\ffmpeg.exe` → `<exe>\resources\ffmpeg\ffmpeg.exe` →
(開発中のビルドのみ) ソースのフォルダの `ffmpeg\ffmpeg.exe`。

## AAC のエンコーダー

「AAC (高音質)」は次の順に、使えるものを使う (どれも無ければ「AAC (並音質)」= ffmpeg の aac 320 kbps)。

1. **CoreAudio AAC (CBR 320 kbps)**: この PC に `CoreAudioToolbox.dll` (音楽管理ソフト (iTunes) が入れるもの) が見つかるとき (下の「CoreAudioToolbox.dll の探し方」)。
   DLL は同梱しない。ffmpeg の `aac_at` は Mac 専用なので、「取り込みの ffmpeg (PCM) → このソフトで AAC → 送り出しの ffmpeg (`-c:a copy`)」とつなぐ
   (`src/coreaudio.rs`・`src/stream.rs`。作者の別のプロジェクトの CoreAudio AAC の符号化をもとにした)。
2. **libfdk_aac**: 差し替えた ffmpeg.exe に入っているとき (512 kbps、VRCDN は 320 kbps)。

PCM (RTSP) は今までどおり ffmpeg 1 つで送る。

CoreAudioToolbox.dll の探し方 (`src/coreaudio.rs` の `dll_dirs`。見つかった最初のものを使う):

1. レジストリ (音楽管理ソフト・共通のサポートの `InstallDir`)
2. Program Files の決まった場所 (`iTunes`、`Common Files\Apple\Apple Application Support`。場所は環境変数ではなく OS に聞く)
3. exe の隣の `QTfiles64` (音楽管理ソフトを入れずに、DLL だけを置いて使う場合)

悪意のある DLL を読まないための対策:

- 1 と 2 は管理者しか書き込めない場所なので、そのまま読む。
- 3 の `QTfiles64` は誰でも書き込める場所なので、フォルダの中の DLL が 1 つ残らず Apple か Microsoft の正しい署名 (埋め込みの署名か、Windows のカタログの署名。証明書の組織名で見る) のときだけ使う。
  署名の無いもの・書き換えられたもの・ほかの会社の署名のものが 1 つでもあれば、そのフォルダは使わない。
  確かめてから読み込み終わるまでは、DLL を書き換えられないように開いたままにする。失効の確認はしない (起動を待たせないため)。
- 一緒に読まれる DLL は、その DLL のフォルダと Windows のシステムのフォルダからだけ読む (`LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`)。
- `QTfiles64` に置くのは、音楽管理ソフトのフォルダの `ASL.dll`・`CoreAudioToolbox.dll`・`CoreFoundation.dll`・`icudt62.dll`・`libdispatch.dll`・`libicuin.dll`・`libicuuc.dll`・`objc.dll`
  (Visual C++ のランタイムの `msvcp140.dll`・`vcruntime140.dll`・`vcruntime140_1.dll` は、置いても置かなくてもよい)。
  フォルダごと写すと、ほかの会社 (Gracenote) の署名の DLL が混ざって使われない。
- テストは `tests/dll_trust.rs` (正しい署名・署名なし・1 バイト書き換え・ほかの会社の署名・空のフォルダ)。

CoreAudio AAC の失敗の扱い (`src/coreaudio.rs`・`src/stream.rs`):

- 準備でも配信の途中でも、CoreAudio が失敗したら、その配信はほかの AAC (libfdk_aac か ffmpeg の aac) に替えて自動でやり直す
  (つなぎ直す間、1 秒ほど途切れる)。次の配信ではまた CoreAudio AAC を試す。
- 取り込みの音声が読めなくなった (取り込みの ffmpeg の失敗) ときは、成功扱いにせず理由をログに出して配信を終える。
- CoreAudio から呼ばれる入力の処理の中でパニックしても、プロセスごと落ちず、CoreAudio の失敗として扱う。
- 子のプロセスの標準出力は、途中の 0 バイトの書き込みでは終わりにならない (パイプが閉じたときだけ。`tests/pipe.rs`)。
- 送り出しが詰まった (回線が遅い) ときに、取り込んだ音声を大きくため込むことはしない。ため込むと、その分の遅れが配信の終わりまで残るため。
  詰まった分は取り込みの ffmpeg が捨てる (ffmpeg 1 つで配信するときと同じ)。
- テスト用に、環境変数 `EASY_AUDIO_STREAMER_TEST_COREAUDIO_FAIL_AFTER=<パケット数>` で途中の失敗を起こせる。

## CPU の配置

処理は軽いが実時間が大事なので、このソフト (画面・CoreAudio AAC の符号化) と ffmpeg を、ゲームなどの重い処理のじゃまにならない
CPU のまとまりに置き、その中から出ないようにする (`src/cpu.rs`)。またぐと遅くなる境目を外側から順に見る。

1. ソケット・NUMA ノード: 1 つのノードの中だけ
2. L3 キャッシュ: 1 つの L3 を共有する CPU だけ (AMD の CCD / CCX はここで分かれる)
3. コアの種類: Intel は E コア (無ければ LP E コア)。AMD は 3D V-Cache の無い CCD、2 つ目以降の CCD、Zen c コア
   - E コアは 4 個ずつ L2 を共有する組になっているので、その組 1 つにまとめる
4. HT / SMT: 自分だけのまとまりがあれば各コアの物理スレッドだけ。無ければ (CCD 1 つ・P コアだけ) 仮想スレッドだけ

例: i9-14900K → E コアの最後の組 (論理 CPU 28〜31)、7950X3D → V-Cache の無い CCD の物理スレッド、7800X3D → SMT の仮想スレッド。
決めた内容は起動時にログに出る。

- このソフト自身は CPU セット (子のプロセスに引き継がれないので、このソフトから開いたブラウザなどは絞られない)、
  ffmpeg はすべて入れているジョブ オブジェクトの CPU の割り当てで置く。
  ほかのソフト (Process Lasso・`start /affinity` など) で既に絞られていれば変えない。
- 論理 CPU が 64 を超える PC (プロセッサ グループが複数) では、Windows 11 ならグループをまたいで選ぶ
  (ソケットごとにグループが分かれた 2 ソケット機でも別のソケットを選べる)。Windows 10 は今のグループの中だけ。
- 裏で動いていても遅くされないよう、このソフトと ffmpeg の省電力の絞り込みを外す
  (速さは Windows 10 から、タイマーの粗さは Windows 11 から。別々に外すので Windows 10 でも速さは外れる)。
- 優先度: 配信の ffmpeg は「通常以上」、画像から動画を作る ffmpeg は「通常以下」。CoreAudio AAC の符号化のスレッドは MMCSS の「Pro Audio」。
- 切るとき: config.json に `"cpuPlacement": "off"`、または環境変数 `EASY_AUDIO_STREAMER_CPU=off`。

## 表示言語

画面・知らせ・ログ (このソフトが出す文) は、日本語・英語・簡体中国語・繁体中国語・韓国語に対応する (`src/i18n/`)。

- OS の表示言語 (Windows の「Windows の表示言語」。優先する言語の一覧のいちばん上) に合わせる。この 5 つ以外なら英語。
  中国語は `zh-Hant`・台湾・香港・マカオなら繁体、それ以外 (`zh-CN`・`zh-SG`・`zh-Hans`) は簡体。
- 文字のフォントも言語ごとに選ぶ (同じ漢字でも字形が違うため): 日本語 Yu Gothic UI、英語 Segoe UI、簡体 Microsoft YaHei UI、
  繁体 Microsoft JhengHei UI、韓国語 Malgun Gothic。
- 入力欄の右クリックのメニューなど gpui-component の文も合わせる (韓国語は gpui-component に無いので英語)。
- ffmpeg の出力はそのまま (英語)。設定のフォルダの名前 (`かんたん音声配信ソフト`) は言語によらず同じ。
- 試すときは環境変数 `EASY_AUDIO_STREAMER_LANG` (`ja`・`en`・`zh-Hans`・`zh-Hant`・`ko` など) で決められる。
- 文を足すときは `src/i18n/mod.rs` の `text_struct!` に名前を足し、5 つの言語のファイルに文を書く (足りないとビルドが通らない)。
  `{name}` の置き換えが 5 つの言語でそろっているかはテストで確かめる。
- README は日本語だけ (機械翻訳で読んでもらう)。

## 設定

- ログ欄は「ログを表示」「ログを隠す」で開け閉めでき、その状態を保存する (`logOpen`)。窓の高さもログ欄の分だけ変わる。
  初めて使うときは閉じた状態、前の版 (Electron 版など、`logOpen` の無い設定ファイル) から移ってきたときは開いた状態で始まる。

`%APPDATA%\かんたん音声配信ソフト\config.json` (Electron 版と同じ場所・同じ項目名なので、そのまま引き継がれる)。
配信用の動画 `video.mp4` と、プレビュー用の画像の写し `preview-image` も同じフォルダに置く。
試すときは環境変数 `EASY_AUDIO_STREAMER_DATA_DIR` で別のフォルダにできる。

## テスト

```powershell
cargo test                                                         # ffmpeg の引数が Electron 版 (264 通り) に下の仕様変更を当てたものと一致するか、CoreAudio AAC の符号化、など
cargo test --test e2e_ffmpeg -- --ignored --test-threads=1        # 本物の ffmpeg と音声デバイスで、ローカルの RTSP/RTMP サーバーに配信して確かめる
cargo test --test cpu_placement -- --test-threads=1                # CPU セット・ジョブの割り当てが本当にそう働くか (この PC で)
cargo test --test pipe                                             # 子のプロセスの標準出力が、途中の 0 バイトの書き込みで終わりにならないか
$env:EASY_AUDIO_STREAMER_DATA_DIR='<試し用の設定のフォルダ>'; cargo run --features selftest -- --scenario <フォルダ>  # 合成の入力で画面を操作し、手順ごとにスクリーンショットを撮る (試し用のフォルダを指定しないと動かない)
```

ffmpeg を使うテスト (e2e_ffmpeg・cpu_placement) は、アプリと同じ探し方で ffmpeg.exe を探す (`$env:EASY_AUDIO_STREAMER_FFMPEG` で指定できる)。
e2e_ffmpeg は音声デバイス (仮想ケーブルなど) も要る。

`tests/fixtures/ffmpeg_args.json` は、元の Electron 版のソースを隣の `sourcecode_v1` に置いたときだけ `node tools/gen_fixtures.js` で作り直せる。

## 仕様の変更 (2026-12)

- 送り出しの多重化の設定を `-rtsp_transport tcp -flush_packets 1 -buffer_size 65536 -pkt_size 1200` に統一 (RTMP でも同じものを付ける。RTSP 用の指定は flv では使われないだけ)。
  RTSP の `-rtpflags latm` (AAC 用で、PCM では効かない) もやめた。
- libfdk_aac の 544 kbps を 512 kbps に。
- CoreAudio AAC が使えるときは「AAC (高音質)」をそれにする (上)。
- `-re` はループする動画の入力にだけ付ける (音声だけの配信には付けない)。音声デバイスには `-sample_size 16` も指定する
  (どちらも仕様書どおり。失敗したときのやり直しでは形式の指定を外して 44.1 kHz に変換する)。
- YouTube は安定しないので一覧に出さない。
- 身内向けのサーバーは身内配布版だけ。接続先は `private/servers.rs` に書き、git に入れない (形は `private/servers.example.rs`)。
  公開のソース・公開版の exe には名前も接続先も入らない。

## 画像から作る動画 (x264)

配信中にループする 2 秒の動画 (720p60) は、画質をキーフレームにすべて持たせる (`src/video.rs`)。

- 続く P フレームは QP 51 に決めて (`zones=1,119,q=51`) すべてスキップにする。前の版は VBV で I フレームを抑え、P フレームが 2 秒かけて
  画質を上げていたので、ループのたびに画質が揺れていた (複雑な画像では平均 650〜700 kbps)。今は先頭から最後まで同じ画質で、
  同じ大きさなら前の版の最良の画質以上。P フレームの QP を決めないと、mbtree で P フレームが変わらない絵に量を使う (同じ画質で 1.5〜2 倍)。
- 大きさの上限は 2 秒で 92 KB。2 秒分がほぼ 1 秒の中で送られるので、TopazChat の上限 2320 kbps から PCM の 1536 kbps を引いた
  784 kbps (RTP / RTSP の分を引いて 736 kbps) を 1 秒ごとに数えても超えない。平均では約 368 kbps。
  実際の写真ではおよそ CRF 15〜18 (見た目ではほぼ分からない画質) に収まる。
- 収まるいちばん良い CRF を、大きさと CRF の関係から見積もって数回 (多くて 6 回) 作って探す。単純な画像は CRF 1 で 1 回。
- x264: placebo・tune stillimage (psy-rd 1.0:0.0)・High・レベル 4.1・B フレームなし・参照 1 枚・qpmin 1 (ロスレスにならない)。
- 絵: RGB のまま lanczos で拡縮、透明な部分は黒、BT.709 (限定範囲) に変換して色の情報も付ける (前の版は BT.601 で変換して情報なし)。

## Electron 版からの変更点

- 配信の停止は ffmpeg に `q` を送って丁寧に止める (5 秒で終わらなければ強制終了)。
- このソフトが落ちても ffmpeg が残らない (ジョブ オブジェクト)。ffmpeg の黒い窓は出ない。
- 画像の事前処理中は「キャンセル」ボタンを出し、ほかの操作を止める (仕様書どおり)。失敗・キャンセルしたら前の画像に戻す。
- 動画が消えていたら (動いている間に消された場合も)、画像を使うときに作り直す (元の画像が消えていればプレビュー用の写しから)。
  Electron 版や前の版が作った video.mp4 も、今の作り方で作り直す (設定の `videoVersion`)。
- 同じ設定のフォルダで 2 つ目を起動すると、前の窓を前に出して終わる (動画づくりの途中のファイル・設定がぶつからないように)。
- 設定ファイルがあるのに読めない (使用中など) ときは、既定の設定で始めるが、ファイルは書き換えない。
- カスタムの URL は前後の空白を無視し、`RTSP://` のような大文字も認める。
- ログで文字を選んでいる間は書き換えを待つ (選択が消えないように)。
- 画面の言葉を 5 つの言語に対応した (OS の表示言語に合わせる。上の「表示言語」)。

## ライセンスの表記

- 配布物の `licenses\THIRD-PARTY-LICENSES.txt`: exe に入っている Rust のクレート (427 個) の名前・版・ライセンス・ソースの場所と、
  それぞれのライセンスの文書。`package.ps1` が `cargo metadata` と `tools/third_party.js` で毎回作り直す。
  GPL・LGPL のクレートは入っていない (MIT・Apache-2.0・BSD などと、MPL-2.0 が 1 つ)。
- `ffmpeg\`: 同梱の ffmpeg.exe (gyan.dev の GPL ビルド) の `LICENSE` と `README.txt` (ソースの場所が書いてある)。
- このソフト自身: Unlicense (`LICENSE`。配布物の直下にも入る)。