fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/icon-light.ico");
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icons/icon-light.ico");
        res.set("ProductName", "Rdrive");
        res.set("FileDescription", "Rdrive - Cloud Mount Manager");
        res.set("CompanyName", "Rdrive");
        res.set("LegalCopyright", "Rdrive");
        res.set("OriginalFilename", "Rdrive.exe");
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        res.set("FileVersion", env!("CARGO_PKG_VERSION"));
        if let Err(err) = res.compile() {
            println!("cargo:warning=falha ao gerar recursos Windows: {err}");
        }
    }
}
