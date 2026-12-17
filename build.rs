fn main() {
    // gpui の Windows 版は実行ファイルのアイコン資源 ID 1 を窓のアイコンにする
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("resources/app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/icon.ico");
    // 身内配布版は private/servers.rs が要る (git に入れないので、無ければ例から作るよう案内する)
    if std::env::var_os("CARGO_FEATURE_PRIVATE").is_some() {
        println!("cargo:rerun-if-changed=private/servers.rs");
        if !std::path::Path::new("private/servers.rs").is_file() {
            panic!("身内配布版には private/servers.rs が要ります。private/servers.example.rs を写して書き換えてください");
        }
    }
}
