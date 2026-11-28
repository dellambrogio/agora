//! Generates the Kotlin bindings: `cargo run -p agora-android --bin uniffi-bindgen -- generate --library ...`.
fn main() {
    uniffi::uniffi_bindgen_main()
}
