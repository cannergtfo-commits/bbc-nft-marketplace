//! Pin the wasm memory layout in the crate itself so neither a missing .cargo/config.toml
//! nor an exported RUSTFLAGS can drop the memory maximum or inflate the shadow stack.
//! * --max-memory=4194304 (4 MiB = 64 pages): VM rejects a memory without a declared max.
//! * -zstack-size=65536 (64 KiB): keeps initial linear memory at 2 pages (saving ~15k gas/call).
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        println!("cargo::rustc-link-arg-cdylib=--max-memory=4194304");
        println!("cargo::rustc-link-arg-cdylib=-zstack-size=65536");
    }
}
