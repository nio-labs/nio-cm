fn main() {
    println!("cargo:rerun-if-changed=../src-tauri/icons/icon.ico");

    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let icon_path = std::path::Path::new("../src-tauri/icons/icon.ico");
        if icon_path.is_file() {
            let mut res = winresource::WindowsResource::new();
            res.set_icon(icon_path.to_str().unwrap_or("../src-tauri/icons/icon.ico"));
            res.set("ProductName", "NioCM");
            res.set("CompanyName", "Nio Labs");
            res.set("FileDescription", "NioCM — The Agentic Terminal Daemon");
            if let Err(err) = res.compile() {
                println!("cargo:warning=winresource skipped: {err}");
            }
        }
    }
}
