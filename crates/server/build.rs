fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        const ICON_PATH: &str = "../client-gui/icons/icon.ico";
        println!("cargo:rerun-if-changed={ICON_PATH}");

        let mut res = winresource::WindowsResource::new();
        if std::path::Path::new(ICON_PATH).exists() {
            res.set_icon(ICON_PATH);
        } else {
            println!("cargo:warning=Brak pliku ikony: {ICON_PATH}");
        }
        res.set("ProductName", "SquadTalk Server");
        res.set("FileDescription", "SquadTalk Voice Server");
        res.set("InternalName", "squadtalk-server");
        res.set("OriginalFilename", "squadtalk-server.exe");
        res.set("LegalCopyright", "SquadTalk (AGPL-3.0-only)");

        if let Err(err) = res.compile() {
            panic!("Nie udalo sie skompilowac zasobow Windows (winresource): {err}");
        }
    }
}
