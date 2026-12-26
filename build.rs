fn main() {
    // The macro that embeds the migrations only notices changes to the files that it knows.
    println!("cargo:rerun-if-changed=database/migrations");
    println!("cargo:rerun-if-changed=database/checks");
}
