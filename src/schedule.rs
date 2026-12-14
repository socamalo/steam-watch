use anyhow::{Context, Result};
use std::path::PathBuf;

#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
pub const TASK_NAME: &str = "SteamWatch";

#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
pub fn exe_path() -> Result<PathBuf> {
    std::env::current_exe().context("cannot locate the running executable")
}

#[cfg_attr(not(any(target_os = "windows", target_os = "macos")), allow(dead_code))]
fn parse_time(t: &str) -> Result<(u32, u32)> {
    let mut it = t.split(':');
    let h: u32 = it
        .next()
        .unwrap_or("")
        .parse()
        .context("time must be HH:MM")?;
    let m: u32 = it
        .next()
        .unwrap_or("")
        .parse()
        .context("time must be HH:MM")?;
    if h > 23 || m > 59 {
        anyhow::bail!("time out of range: {t}");
    }
    Ok((h, m))
}

#[cfg(target_os = "windows")]
pub mod imp {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn install(time: &str) -> Result<String> {
        let exe = exe_path()?;
        let dir = exe.parent().unwrap().to_path_buf();
        let vbs = dir.join("run.vbs");
        std::fs::write(
            &vbs,
            format!(
                "Set sh = CreateObject(\"WScript.Shell\")\r\nsh.Run \"\"\"{}\"\" check --auto\", 0, False\r\n",
                exe.display()
            ),
        )?;

        let (h, m) = parse_time(time)?;
        let script = format!(
            r#"$ErrorActionPreference = 'Stop'
$action = New-ScheduledTaskAction -Execute 'wscript.exe' -Argument '"{}"'
$trigger = New-ScheduledTaskTrigger -Daily -At '{h:02}:{m:02}'
$settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Hours 1)
Register-ScheduledTask -TaskName '{TASK_NAME}' -Action $action -Trigger $trigger -Settings $settings -Force | Out-Null
"#,
            vbs.display()
        );
        run_ps(&script)?;
        Ok(format!(
            "Registered Windows task '{TASK_NAME}' to run daily at {h:02}:{m:02}."
        ))
    }

    pub fn uninstall() -> Result<String> {
        run_ps(&format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
Unregister-ScheduledTask -TaskName '{TASK_NAME}' -Confirm:$false
"#
        ))?;
        Ok(format!("Removed task '{TASK_NAME}'."))
    }

    pub fn status() -> Result<String> {
        let script = format!(
            r#"$t = Get-ScheduledTask -TaskName '{TASK_NAME}' -ErrorAction SilentlyContinue
if ($null -eq $t) {{ 'not installed' }}
else {{
  $i = Get-ScheduledTaskInfo -TaskName '{TASK_NAME}'
  "installed|$($t.State)|next=$($i.NextRunTime)|last=$($i.LastRunTime)|result=$($i.LastTaskResult)"
}}
"#
        );
        Ok(run_ps(&script)?.trim().to_string())
    }

    fn run_ps(script: &str) -> Result<String> {
        let bytes: Vec<u8> = script
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-EncodedCommand",
                &STANDARD.encode(bytes),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .context("failed to launch powershell")?;
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        if !out.status.success() {
            anyhow::bail!(
                "powershell failed: {}\n{}",
                stdout.trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(stdout)
    }
}

#[cfg(target_os = "macos")]
pub mod imp {
    use super::*;
    use std::process::Command;

    const LABEL: &str = "com.steamwatch.daily";

    pub fn plist_path() -> PathBuf {
        dirs::home_dir()
            .unwrap()
            .join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist"))
    }

    pub fn install(time: &str) -> Result<String> {
        let exe = exe_path()?;
        let (h, m) = parse_time(time)?;
        let home = dirs::home_dir().unwrap();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>check</string>
    <string>--auto</string>
  </array>
  <key>StartCalendarInterval</key>
  <dict><key>Hour</key><integer>{h}</integer><key>Minute</key><integer>{m}</integer></dict>
  <key>RunAtLoad</key><false/>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
            exe.display(),
            home.join("Library/Logs/steam-watch.out.log").display(),
            home.join("Library/Logs/steam-watch.err.log").display(),
        );
        let p = plist_path();
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(&p, plist)?;

        let uid = uid();
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("gui/{uid}/{LABEL}")])
            .output();
        let out = Command::new("launchctl")
            .args(["bootstrap", &format!("gui/{uid}"), p.to_str().unwrap()])
            .output()?;
        if !out.status.success() {
            anyhow::bail!(
                "launchctl bootstrap failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(format!(
            "Registered launchd job '{LABEL}' to run daily at {h:02}:{m:02}.\nplist: {}",
            p.display()
        ))
    }

    pub fn uninstall() -> Result<String> {
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("gui/{}/{LABEL}", uid())])
            .output();
        let p = plist_path();
        if p.exists() {
            std::fs::remove_file(&p)?;
        }
        Ok(format!("Removed launchd job '{LABEL}'."))
    }

    pub fn status() -> Result<String> {
        let out = Command::new("launchctl")
            .args(["print", &format!("gui/{}/{LABEL}", uid())])
            .output()?;
        Ok(if out.status.success() {
            "installed".to_string()
        } else {
            "not installed".to_string()
        })
    }

    fn uid() -> u32 {
        unsafe { libc_getuid() }
    }

    extern "C" {
        #[link_name = "getuid"]
        fn libc_getuid() -> u32;
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub mod imp {
    use anyhow::Result;
    pub fn install(_t: &str) -> Result<String> {
        anyhow::bail!("automatic scheduling is not supported on this platform")
    }
    pub fn uninstall() -> Result<String> {
        anyhow::bail!("automatic scheduling is not supported on this platform")
    }
    pub fn status() -> Result<String> {
        Ok("unsupported".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_times() {
        assert!(parse_time("25:00").is_err());
        assert!(parse_time("12:61").is_err());
        assert!(parse_time("").is_err());
        assert!(parse_time("21:00").is_ok());
    }
}
