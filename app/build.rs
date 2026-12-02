//! Встраивает значок и описание в Lumi.exe. Если нужных средств нет,
//! браузер всё равно собирается, только без значка у файла.

fn main() {
    println!("cargo:rerun-if-changed=lumi.ico");
    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut resource = winresource::WindowsResource::new();
            resource.set_icon("lumi.ico");
            resource.set("ProductName", "Lumi");
            resource.set("FileDescription", "Lumi");
            if let Err(error) = resource.compile() {
                println!("cargo:warning=значок не встроен в Lumi.exe: {error}");
            }
        }
    }
}
