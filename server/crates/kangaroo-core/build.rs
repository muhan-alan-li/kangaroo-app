fn main() {
    // SQLx tracks embedded files. Watch the directory for newly added migrations.
    println!("cargo:rerun-if-changed=../../migrations");
}
