// Embeds the icon, version info and application manifest into rtm.exe.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico");
    res.set("ProductName", "Rust Task Manager");
    res.set("FileDescription", "Rust Task Manager");
    res.set("InternalName", "rtm.exe");
    res.set("OriginalFilename", "rtm.exe");
    // Complete version information: security tools and the Windows "Details" tab show these,
    // and a program that says nothing about itself looks like it has something to hide.
    res.set("CompanyName", "Rust Task Manager contributors");
    res.set(
        "LegalCopyright",
        "Copyright (c) Rust Task Manager contributors. MIT License.",
    );
    res.set(
        "Comments",
        "Open-source replacement for Windows Task Manager. Source: see the project page.",
    );
    // asInvoker: start without a UAC prompt; the app offers "Restart as administrator".
    let version = format!(
        "{}.{}.{}.0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <assemblyIdentity type="win32" name="RustTaskManager" version="@VERSION@" processorArchitecture="*"/>
  <description>Rust Task Manager</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
                        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>"#
        .replace("@VERSION@", &version);
    res.set_manifest(&manifest);
    if let Err(e) = res.compile() {
        // Don't fail the build if no resource compiler is installed; the app still works,
        // it just has no embedded icon/manifest.
        println!("cargo:warning=could not embed Windows resources: {e}");
    }
}
