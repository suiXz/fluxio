// Translations are read at compile time: a change to a language file must rebuild the app.
fn main() {
    println!("cargo:rerun-if-changed=locales");
}
