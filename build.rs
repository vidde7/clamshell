fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Clamshell");
        res.set("FileDescription", "Clamshell - Windows 11 Home Laptop Server");
        if let Err(e) = res.compile() {
            panic!("failed to compile Windows icon resource: {e}");
        }
    }
}
