// sherpa-onnx is linked as a shared library, copied next to the binary: look for it there.
fn main() {
    println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
}
