// 身内配布版 (`cargo build --features private` / `package.ps1 -Private`) だけに入れるサーバーの一覧。
// このファイルを servers.rs という名前で写して中身を書き換える。servers.rs は git に入れない (.gitignore)。
//
// - key: 設定ファイル (config.json の lastServer) に書く名前
// - label: サーバー選択の一覧に出す名前 (「カスタム」の前に並ぶ)
// - rtmp / rtsp: 末尾にストリームキーを付ける URL。無い方は None
&[
    PrivateServer {
        key: "Example",
        label: "Example",
        rtmp: Some("rtmp://example.com:1935/"),
        rtsp: Some("rtsp://example.com:8554/"),
    },
]
