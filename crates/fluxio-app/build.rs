fn main() {
    // Translations are read at compile time: a change to a language file must rebuild the app.
    println!("cargo:rerun-if-changed=locales");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        describe_program();
    }
}

/// Puts in the program what Windows shows of it: its icon and its name.
fn describe_program() {
    const ICON: &str = "assets/icon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon(ICON);
    resource.set("ProductName", "Fluxio");
    resource.set("FileDescription", "Fluxio");
    let done = resource.compile_for("fluxio");
    done.expect("Windows needs a resource compiler to build Fluxio");
}
