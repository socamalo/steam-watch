use anyhow::Result;

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;

pub fn send(title: &str, body: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        windows::toast(title, body)
    }
    #[cfg(target_os = "macos")]
    {
        macos::notify(title, body)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (title, body);
        anyhow::bail!("no notification backend for this platform")
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn flatten(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}
