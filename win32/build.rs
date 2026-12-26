// 嵌入应用清单：启用 Common Controls v6（EM_SETCUEBANNER 占位提示需要它）
// 与 PerMonitorV2 DPI 感知。MSVC 链接器参数由 build.rs 传入。
fn main() {
    println!("cargo:rerun-if-changed=whalefloat.manifest");
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("whalefloat.manifest");
    println!("cargo:rustc-link-arg-bin=WhaleFloatWin=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg-bin=WhaleFloatWin=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
