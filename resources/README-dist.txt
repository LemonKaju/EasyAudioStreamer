かんたん音声配信ソフト (EasyAudioStreamer)
==========================================

VRChat・TopazChat などへ、PC の音声デバイスの音をかんたんに配信するソフトです。

■ 動く環境
  Windows 10 / 11 (64 bit)

■ 使い方
  1. このフォルダごと好きな場所に置き、EasyAudioStreamer.exe を起動します (インストールは要りません)。
     ffmpeg フォルダは exe と同じ場所に置いたままにしてください。
  2. 「サーバー選択」で配信先を選び、「ストリームキー」を入力します。
     「カスタム」を選ぶと、rtmp:// または rtsp:// で始まる配信先を入力できます。
  3. 「音声デバイス選択」で配信する音を選びます (一覧に無いときは「更新」)。
  4. 「音質」を選び、「配信開始」を押します。止めるときは「配信停止」を押します。

■ 音質
  PCM (最高音質)  … RTSP で送ります (TopazChat・Nyan Streaming など、RTSP を受け付ける配信先)。
  AAC (高音質)    … 次のどちらかがあるときだけ出ます。
                    ・この PC に iTunes (Apple の音楽管理ソフト) が入っている → CoreAudio AAC (320 kbps)
                      (Apple のファイルはこのソフトに同梱していません。Apple が提供・保証するものではありません)
                      iTunes を入れずに使う場合は、iTunes の CoreAudioToolbox.dll などを
                      このソフトの隣の QTfiles64 フォルダに置きます。Apple か Microsoft の正しい署名の
                      DLL だけのときに使います (ほかの DLL が混ざっていると使いません)。
                    ・libfdk_aac 入りの ffmpeg.exe に差し替えた
  AAC (並音質)    … ffmpeg の標準の AAC (320 kbps)。

■ 画像を使用
  チェックを入れて「参照」で画像を選ぶと、映像付きで配信します (Twitch では必須です)。
  選んだ画像から配信用の短い動画を作るので、少し時間がかかります (処理中は「キャンセル」できます)。

■ ログ
  「ログを表示」で配信の様子 (ffmpeg の出力) を見られます。うまく配信できないときに確かめてください。

■ 設定の場所
  %APPDATA%\かんたん音声配信ソフト\config.json
  元の Electron 版の設定がある場合は、そのまま引き継ぎます。

■ 表示言語
  画面は Windows の表示言語に合わせて、日本語・英語・簡体中国語・繁体中国語・韓国語で出ます。
  それ以外の言語では英語で出ます。

■ ffmpeg の差し替え
  ffmpeg\ffmpeg.exe を差し替えると、その ffmpeg で配信します。

■ CPU の使い方
  ゲームなどのじゃまにならないよう、配信の処理を E コア (Intel)・2 つ目以降の CCD (AMD) などに自動で寄せます。
  やめたいときは、config.json に "cpuPlacement": "off" を書き足してください。

■ コードは AI 製です
  このソフトのコードと文書は、AI (Anthropic の Claude Code を使用) が書きました。
  LemonKaju が手で書いたコードはありません。LemonKaju は目標を決め、判断をしました。
  同梱の ffmpeg と、使っているライブラリは、それぞれの作者によるものです。

■ 元の作者
  元の仕様書は LemonKaju が書き、LemonKaju の依頼で、FLA_fluffy さんがそれをもとに Claude を使って Electron 版を作りました。
  このソフトは、その Electron 版を作り直したものです。

■ ライセンス
  このソフト            … Unlicense (LICENSE)
  ffmpeg (同梱)         … GPL (ffmpeg\LICENSE。ソースの場所は ffmpeg\README.txt)
  使っているライブラリ  … licenses\THIRD-PARTY-LICENSES.txt
