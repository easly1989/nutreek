//! `include_dir!` does not tell Cargo what it read: without this a new translation would not rebuild
//! the crate.
fn main() {
    println!("cargo::rerun-if-changed=../../../internal/i18n/locales");
}
