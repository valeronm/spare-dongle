fn main() {
    #[cfg(windows)]
    {
        windows_reactor_setup::as_self_contained();
        winresource::WindowsResource::new()
            .set_icon("data/SpareDongle.ico")
            .set("ProductName", "SpareDongle")
            .set("FileDescription", "SpareDongle")
            .compile()
            .expect("the resource compiler takes the icon and the version");
    }
}
