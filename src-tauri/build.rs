fn main() {
    let windows = tauri_build::WindowsAttributes::new().window_icon_path("icons/icon.ico");
    let attributes = tauri_build::Attributes::new().windows_attributes(windows);

    tauri_build::try_build(attributes).expect("failed to run tauri-build");

    // `tauri-build` v2 overwrites `FileDescription` in its generated `resource.rc` with
    // `productName` even when `[package.metadata.tauri-winres]` specifies a richer description.
    // Patch the generated `resource.rc` on Windows and recompile `resource.lib` in-place so the
    // final PE `VS_VERSION_INFO` carries every complete, consistent field.
    #[cfg(windows)]
    patch_windows_version_info();
}

#[cfg(windows)]
fn patch_windows_version_info() {
    use std::path::PathBuf;

    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let rc_path = PathBuf::from(out_dir).join("resource.rc");
    let Ok(mut rc) = std::fs::read_to_string(&rc_path) else {
        return;
    };

    const FILE_DESCRIPTION: &str = "TwitchViewer - Twitch Drops, Channel Points & Chat Monitor";
    const PRODUCT_NAME: &str = "TwitchViewer";
    const ORIGINAL_FILENAME: &str = "TwitchViewer.exe";
    const COMPANY_NAME: &str = "NKMSonny";
    const LEGAL_COPYRIGHT: &str = "Copyright (c) 2026 NKMSonny";

    let replacements = [
        ("FileDescription", FILE_DESCRIPTION),
        ("ProductName", PRODUCT_NAME),
        ("OriginalFilename", ORIGINAL_FILENAME),
        ("CompanyName", COMPANY_NAME),
        ("LegalCopyright", LEGAL_COPYRIGHT),
    ];

    let mut changed = false;
    let mut lines: Vec<String> = rc.lines().map(|l| l.to_string()).collect();

    for (key, value) in replacements {
        let prefix = format!("VALUE \"{key}\",");
        let target_line = format!("VALUE \"{key}\", \"{value}\"");
        if let Some(existing) = lines.iter_mut().find(|l| l.trim_start().starts_with(&prefix)) {
            if existing.trim() != target_line {
                *existing = target_line;
                changed = true;
            }
        } else if let Some(pos) = lines
            .iter()
            .position(|l| l.trim_start().starts_with("VALUE \"ProductVersion\","))
        {
            lines.insert(pos + 1, target_line);
            changed = true;
        }
    }

    if changed {
        rc = lines.join("\n") + "\n";
        std::fs::write(&rc_path, rc).expect("failed to write patched resource.rc");

        // Recompile `resource.lib` in-place via `rc.exe` without emitting a duplicate
        // `cargo:rustc-link-arg` directive (tauri-build already emitted it once).
        let out_dir_path = rc_path.parent().expect("OUT_DIR parent");
        let lib_path = out_dir_path.join("resource.lib");
        let rc_exe = embed_resource::find_windows_sdk_tool("rc.exe")
            .unwrap_or_else(|| PathBuf::from("rc.exe"));
        let status = std::process::Command::new(&rc_exe)
            .arg("/fo")
            .arg(&lib_path)
            .arg("/I")
            .arg(out_dir_path)
            .arg(&rc_path)
            .status()
            .expect("failed to execute rc.exe to update Windows PE VersionInfo");
        assert!(
            status.success(),
            "rc.exe failed while compiling patched Windows PE VersionInfo resource"
        );
    }
}
