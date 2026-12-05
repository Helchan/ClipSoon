//! "Launch at login" via a per-user LaunchAgent (spec §9.1 / §9.3).

use std::io::Write;
use std::path::{Path, PathBuf};

/// `LaunchAtLoginManager._MACOS_LABEL`.
const LABEL: &str = "com.clipsoon.app";
/// File name inside `~/Library/LaunchAgents`.
const PLIST_NAME: &str = "com.clipsoon.app.plist";

/// Enable or disable the LaunchAgent. Enabling always rewrites the plist so the
/// recorded executable path stays current (the app may have been moved).
pub fn set_launch_at_login(enabled: bool, app_path: &Path) -> Result<(), String> {
    let directory = launch_agents_dir()?;
    let target = directory.join(PLIST_NAME);

    if !enabled {
        return match std::fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("无法删除开机自启动配置：{error}")),
        };
    }

    let program = app_path.to_string_lossy().to_string();
    if program.trim().is_empty() {
        return Err("无法确定应用可执行文件路径".into());
    }
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("无法创建 LaunchAgents 目录：{error}"))?;

    let content = plist_content(&program);
    // Atomic replace: write a sibling temp file, flush it, then rename over the
    // target. A crash therefore never leaves a half-written plist behind.
    let temp = directory.join(format!(
        ".{PLIST_NAME}.{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("无法写入开机自启动配置：{error}"));
    }
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("无法写入开机自启动配置：{error}"));
    }
    Ok(())
}

fn launch_agents_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| "无法定位用户主目录".to_string())?;
    Ok(home.join("Library").join("LaunchAgents"))
}

/// Minimal, well-formed property list with sorted keys (`sort_keys=True`).
fn plist_content(program: &str) -> String {
    let program = escape_xml(program);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{program}</string>
	</array>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
"#
    )
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_matches_the_documented_shape() {
        let content = plist_content("/Applications/ClipSoon.app/Contents/MacOS/clipsoon");
        assert!(content.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(content.contains("<key>Label</key>"));
        assert!(content.contains("<string>com.clipsoon.app</string>"));
        assert!(content.contains("<key>RunAtLoad</key>\n\t<true/>"));
        assert!(content.contains("<key>ProcessType</key>"));
        assert!(
            content.contains("<string>/Applications/ClipSoon.app/Contents/MacOS/clipsoon</string>")
        );
    }

    #[test]
    fn xml_special_characters_are_escaped() {
        let content = plist_content("/Users/me/A & B/ClipSoon");
        assert!(content.contains("/Users/me/A &amp; B/ClipSoon"));
    }

    #[test]
    fn home_directory_is_used_for_the_launch_agent() {
        let directory = launch_agents_dir().expect("HOME should be set in tests");
        assert!(directory.ends_with("Library/LaunchAgents"));
    }
}
