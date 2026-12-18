//! "Start with Windows", via a Task Scheduler entry that runs at logon
//! with the current user's highest available privileges.
//!
//! A plain `Run` registry key does not work here: this application's
//! manifest requires administrator rights (see `build.rs`), and Windows
//! does not silently elevate `Run` key entries at logon, it skips them
//! instead of prompting. A scheduled task set to "run with highest
//! privileges" is the supported way to auto-elevate without a UAC prompt
//! at every login.

const TASK_NAME: &str = "LTF Samsung Companion";

/// Reads the actual Task Scheduler state, not a stored preference, so the
/// setting shown to the user cannot drift from reality.
pub fn is_enabled() -> bool {
    std::process::Command::new("schtasks")
        .args(["/Query", "/TN", TASK_NAME])
        .output()
        .is_ok_and(|output| output.status.success())
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let command = format!("\"{}\"", exe.display());
        let output = std::process::Command::new("schtasks")
            .args([
                "/Create", "/TN", TASK_NAME, "/TR", &command, "/SC", "ONLOGON", "/RL", "HIGHEST",
                "/F",
            ])
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).into_owned())
        }
    } else {
        let output = std::process::Command::new("schtasks")
            .args(["/Delete", "/TN", TASK_NAME, "/F"])
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() || !is_enabled() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).into_owned())
        }
    }
}
