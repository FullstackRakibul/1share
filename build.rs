// 1share — share one keyboard and mouse between computers
// Copyright (C) 2026 Rakibul Hasan
// SPDX-License-Identifier: GPL-3.0-or-later

//! Windows: embed the icon, version info and manifest into 1share.exe with
//! `embed-resource` (rc.exe with MSVC, windres from MSYS2 with the GNU toolchain).
//! Other systems: nothing to do.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="com.rabbitic.oneshare" version="1.0.0.0"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = env::var("OUT_DIR").unwrap();
    let out = Path::new(&out);
    // Forward slashes: both rc.exe and windres accept them, and they need no escaping.
    let slashes = |p: &Path| p.to_string_lossy().replace('\\', "/");

    let manifest = out.join("1share.exe.manifest");
    fs::write(&manifest, MANIFEST).unwrap();

    let num = |k: &str| env::var(k).unwrap().parse::<u16>().unwrap_or(0);
    let (major, minor, patch) = (num("CARGO_PKG_VERSION_MAJOR"), num("CARGO_PKG_VERSION_MINOR"), num("CARGO_PKG_VERSION_PATCH"));
    let version = env::var("CARGO_PKG_VERSION").unwrap();

    // CI renders assets/icon.ico from assets/icon.svg before building.
    let icon = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/icon.ico");
    let icon_line = if icon.exists() { format!("1 ICON \"{}\"\n", slashes(&icon)) } else { String::new() };

    // Numbers instead of winver.h names, so no SDK headers are needed:
    // 24 = RT_MANIFEST, 0x40004 = VOS_NT_WINDOWS32, 1 = VFT_APP.
    let rc = format!(
        r#"{icon_line}1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Rakibul Hasan"
      VALUE "FileDescription", "1share - one keyboard and mouse for all your computers"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "1share"
      VALUE "LegalCopyright", "Copyright (C) 2026 Rakibul Hasan. License: GPL-3.0-or-later"
      VALUE "OriginalFilename", "1share.exe"
      VALUE "ProductName", "1share"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        manifest = slashes(&manifest),
    );
    let rc_path = out.join("1share.rc");
    fs::write(&rc_path, rc).unwrap();

    // GNU toolchain: windres runs gcc's preprocessor (cc1.exe), which finds its DLLs
    // through PATH. If another MinGW comes first (Git Bash puts Git's /mingw64/bin
    // there), cc1 loads the wrong DLLs and fails silently. Put windres' folder first,
    // for this build script only.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        if let Some(path) = env::var_os("PATH") {
            let mut dirs: Vec<PathBuf> = env::split_paths(&path).collect();
            if let Some(i) = dirs.iter().position(|d| d.join("windres.exe").is_file()) {
                let dir = dirs.remove(i);
                dirs.insert(0, dir);
                if let Ok(joined) = env::join_paths(dirs) {
                    env::set_var("PATH", joined);
                }
            }
        }
    }

    match embed_resource::compile(&rc_path, embed_resource::NONE) {
        embed_resource::CompilationResult::Ok => {}
        // A missing resource compiler must not stop a local build.
        other => println!("cargo:warning=no Windows resources (icon, version, manifest) embedded: {other}"),
    }
}
