//! Build-time hook for `curvebook-cli` executable metadata (`CURVEBOOK_BUILD_SHA`, Windows
//! `VERSIONINFO` and `longPathAware` application manifest).
//!
//! On non-Windows targets this emits only rerun directives. On Windows targets, `winresource`
//! embeds `VERSIONINFO` and the `longPathAware` manifest into `curvebook-cli.exe`; a missing
//! resource compiler is a warning unless `CURVEBOOK_REQUIRE_WINRES=1` promotes it to an error.
#![forbid(unsafe_code)]

const WINDOWS_MANIFEST: &str = r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>"#;

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CURVEBOOK_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=CURVEBOOK_REQUIRE_WINRES");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let mut res = winresource::WindowsResource::new();
    res.set("ProductName", "CurveBook")
        .set("ProductVersion", env!("CARGO_PKG_VERSION"))
        .set("FileVersion", env!("CARGO_PKG_VERSION"))
        .set("FileDescription", "CurveBook command line: MCP server, headless statistical runs and figure export")
        .set("CompanyName", "CurveBook contributors")
        .set("LegalCopyright", "Copyright (c) the CurveBook contributors. MIT OR Apache-2.0.")
        .set("OriginalFilename", "curvebook-cli.exe")
        .set("InternalName", "curvebook-cli")
        .set_manifest(WINDOWS_MANIFEST);
    if let Err(err) = res.compile() {
        if std::env::var("CURVEBOOK_REQUIRE_WINRES").as_deref() == Ok("1") {
            return Err(format!("embedding Windows resources failed: {err}"));
        }
        println!("cargo:warning=curvebook-cli.exe built without version/manifest resources: {err}");
    }
    Ok(())
}
