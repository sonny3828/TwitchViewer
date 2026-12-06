use std::path::Path;

use crate::error::{AppError, AppResult};

pub const APP_AUMID: &str = "com.twitchviewer.app";

/// Registers a per-user AppUserModelID in HKCU so native Windows Toast notifications
/// display "TwitchViewer" and its icon even in dev mode or portable runs (no admin needed).
#[cfg(windows)]
pub fn register_windows_aumid(icon_path: Option<&Path>) -> AppResult<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let subkey = format!(r"Software\Classes\AppUserModelId\{APP_AUMID}");
    let subkey_w = to_wide_null(&subkey);
    let mut hkey = HKEY::default();

    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if status.is_err() {
        return Err(AppError::Notification(format!(
            "Failed to register AUMID key: {:?}",
            status
        )));
    }

    let set_sz = |name: &str, value: &str| {
        let name_w = to_wide_null(name);
        let value_w = to_wide_null(value);
        let byte_slice: &[u8] = unsafe {
            std::slice::from_raw_parts(
                value_w.as_ptr().cast::<u8>(),
                value_w.len() * std::mem::size_of::<u16>(),
            )
        };
        unsafe {
            let _ = RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(byte_slice));
        }
    };

    set_sz("DisplayName", "TwitchViewer");
    if let Some(path) = icon_path {
        if let Some(path_str) = path.to_str() {
            set_sz("IconUri", path_str);
        }
    }

    unsafe {
        let _ = RegCloseKey(hkey);
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn register_windows_aumid(_icon_path: Option<&Path>) -> AppResult<()> {
    Ok(())
}

pub fn send_giveaway_toast(
    channel_login: &str,
    command: &str,
    unique_users: usize,
    auto_sent: bool,
) -> AppResult<()> {
    let title = format!("Giveaway sur {channel_login} — {command}");
    let subtitle = if auto_sent {
        format!(
            "{unique_users} utilisateurs uniques • Commande envoyée auto — Cliquez pour suivre/claim"
        )
    } else {
        format!(
            "{unique_users} utilisateurs uniques • Giveaway détecté — Cliquez pour participer"
        )
    };
    let url = format!("https://twitch.tv/{channel_login}");
    send_clickable_url_toast(&title, &subtitle, Some(&url), Some("Ouvrir le stream"))
}

pub fn send_clickable_url_toast(
    title: &str,
    body: &str,
    launch_url: Option<&str>,
    action_label: Option<&str>,
) -> AppResult<()> {
    #[cfg(windows)]
    {
        send_winrt_toast_xml(title, body, launch_url, action_label)
    }
    #[cfg(not(windows))]
    {
        let _ = (title, body, launch_url, action_label);
        Ok(())
    }
}

#[cfg(windows)]
fn send_winrt_toast_xml(
    title: &str,
    body: &str,
    launch_url: Option<&str>,
    action_label: Option<&str>,
) -> AppResult<()> {
    use windows::core::HSTRING;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    let title_esc = escape_xml(title);
    let body_esc = escape_xml(body);

    let (toast_attrs, actions_xml) = match launch_url {
        Some(url) => {
            let url_esc = escape_xml(url);
            let attrs = format!(r#"launch="{url_esc}" activationType="protocol""#);
            let actions = match action_label {
                Some(label) => {
                    let label_esc = escape_xml(label);
                    format!(
                        r#"<actions><action content="{label_esc}" arguments="{url_esc}" activationType="protocol" /></actions>"#
                    )
                }
                None => String::new(),
            };
            (attrs, actions)
        }
        None => (String::new(), String::new()),
    };

    let xml_payload = format!(
        r#"<toast {toast_attrs}>
  <visual>
    <binding template="ToastGeneric">
      <text>{title_esc}</text>
      <text>{body_esc}</text>
    </binding>
  </visual>
  {actions_xml}
</toast>"#
    );

    let doc = XmlDocument::new().map_err(|e| AppError::Notification(e.to_string()))?;
    doc.LoadXml(&HSTRING::from(&xml_payload))
        .map_err(|e| AppError::Notification(e.to_string()))?;

    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|e| AppError::Notification(e.to_string()))?;

    let notifier =
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_AUMID))
            .map_err(|e| AppError::Notification(e.to_string()))?;

    notifier
        .Show(&toast)
        .map_err(|e| AppError::Notification(e.to_string()))?;

    Ok(())
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::escape_xml;

    #[test]
    fn escapes_xml_special_chars() {
        assert_eq!(
            escape_xml(r#"!giveaway <a&b> "test" 'ok'"#),
            "!giveaway &lt;a&amp;b&gt; &quot;test&quot; &apos;ok&apos;"
        );
    }
}
