//! Tells Cargo to build again when a migration, a view or a file of a screen is added, changed or removed.

fn main() {
    println!("cargo::rerun-if-changed=database/migrations");
    println!("cargo::rerun-if-changed=database/search");
    println!("cargo::rerun-if-changed=resources");
}
