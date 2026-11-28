// sherpa-onnx is linked as a shared library; its build copies the .so files into target/<profile>/ and
// target/<profile>/examples/. Examples sit next to them; test binaries are one level down (deps/).
fn main() {
    println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN:$ORIGIN/..");
    println!("cargo:rerun-if-changed=build.rs");
}
