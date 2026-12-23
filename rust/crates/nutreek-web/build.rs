//! `include_dir!` does not tell Cargo what it read: without this a new CSS bundle would not rebuild
//! the crate.
fn main() {
    println!("cargo::rerun-if-changed=../../../internal/web/static");
}
