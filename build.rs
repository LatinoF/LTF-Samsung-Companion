fn main() {
    // Elevation is required for the video-wake-lock idle-protection check
    // (CallNtPowerInformation's GetPowerRequestList needs administrative
    // rights). See src/idle.rs.
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_manifest(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>
"#,
        )
        .set("ProductName", "LTF Samsung Companion")
        .set("FileDescription", "LTF Samsung Companion")
        .compile()
        .expect("embed the application manifest");
}
