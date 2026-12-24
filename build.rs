fn main() {
    slint_build::compile("ui/app.slint").unwrap();

    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("ui/icons/roster.ico");
    resource.set("ProductName", "Roster");
    resource.set("FileDescription", "Roster");
    resource.compile().unwrap();
}
