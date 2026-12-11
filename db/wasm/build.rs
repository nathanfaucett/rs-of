fn main() {
    const KV_STACK_BYTES: usize = 4 * 1024 * 1024;
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
        && std::env::var_os("CARGO_FEATURE_CHAIN_WEBRTC").is_some()
    {
        // Canonical KV imports exceed the default Wasm stack in debug builds.
        println!("cargo::rustc-link-arg=-zstack-size={KV_STACK_BYTES}");
    }
}
