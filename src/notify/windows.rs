use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const APP_ID: &str = "steam-watch";

pub fn toast(title: &str, body: &str) -> Result<()> {
    let title = xml_escape(&super::flatten(title));
    let body = xml_escape(&super::flatten(body));

    let xml = format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text></binding></visual><audio src="ms-winsoundevent:Notification.Default"/></toast>"#
    );

    let script = format!(
        r#"$ErrorActionPreference = 'Stop'
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = @'
{xml}
'@
$doc = New-Object Windows.Data.Xml.Dom.XmlDocument
$doc.LoadXml($xml)
$notifier = [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{APP_ID}')
$toast = New-Object Windows.UI.Notifications.ToastNotification $doc
$notifier.Show($toast)
"#
    );

    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encode_powershell(&script),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("failed to launch powershell")?;

    if out.status.success() {
        Ok(())
    } else {
        anyhow::bail!(
            "toast failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
    }
}

fn encode_powershell(script: &str) -> String {
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    STANDARD.encode(bytes)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_xml() {
        assert_eq!(
            xml_escape("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&apos;f"
        );
    }

    #[test]
    fn powershell_encoding_is_utf16le() {
        assert_eq!(encode_powershell("a"), "YQA=");
    }
}
