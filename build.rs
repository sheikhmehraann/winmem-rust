fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_manifest_file("app.manifest");
        if let Err(err) = res.compile() {
            eprintln!("cargo:warning=failed to embed Windows manifest: {err}");
        }
    }
}
