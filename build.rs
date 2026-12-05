fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/logo.ico");
    res.set("ProductName", "Alive");
    res.set("FileDescription", "Alive - Gravador de tela");
    res.set("CompanyName", "Alive");
    res.set("LegalCopyright", "MIT");
    res.set("OriginalFilename", "alive.exe");
    res.set("FileVersion", "1.0.0.0");
    res.set("ProductVersion", "1.0.0.0");

    if let Err(error) = res.compile() {
        println!("cargo:warning=nao foi possivel embutir o icone: {error}");
    }
}
