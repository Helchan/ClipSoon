//! Data model shared by the clipboard store, the search index and the UI.

use serde::{Deserialize, Serialize};

/// Kind of a stored clipboard entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClipKind {
    Text,
    Image,
    Files,
}

impl ClipKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ClipKind::Text => "text",
            ClipKind::Image => "image",
            ClipKind::Files => "files",
        }
    }
}

impl std::fmt::Display for ClipKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::str::FromStr for ClipKind {
    type Err = ();
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "text" => Ok(ClipKind::Text),
            "image" => Ok(ClipKind::Image),
            "files" => Ok(ClipKind::Files),
            _ => Err(()),
        }
    }
}

/// One clipboard history row.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClipItem {
    pub id: String,
    pub kind: ClipKind,
    pub content_hash: String,
    pub created_at: f64,
    pub updated_at: f64,
    pub text: String,
    pub files: Vec<String>,
    pub image_path: String,
    pub mime_type: String,
    pub width: i64,
    pub height: i64,
    pub byte_size: i64,
    pub source_app: String,
    pub is_favorite: bool,
    pub use_count: i64,
    pub last_used_at: f64,
    /// Monotonic per-row revision used for compare-and-swap file validation.
    #[serde(skip_serializing_if = "is_zero_revision")]
    pub revision: i64,
    /// Computed one-line title shown in the list.
    pub title: String,
    /// Computed detail text shown in the preview header.
    pub detail: String,
}

fn is_zero_revision(value: &i64) -> bool {
    *value == 0
}

impl ClipItem {
    /// Title derived from the clip content, mirroring the Python model.
    pub fn compute_title(&self) -> String {
        match self.kind {
            ClipKind::Text => self
                .text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| "空白文本".to_string()),
            ClipKind::Image => {
                if self.width > 0 && self.height > 0 {
                    format!("图片 {} × {}", self.width, self.height)
                } else {
                    "图片".to_string()
                }
            }
            ClipKind::Files => match self.files.first() {
                None => "文件".to_string(),
                Some(first) => {
                    let name = file_name(first);
                    let name = if name.is_empty() { first.clone() } else { name };
                    let extra = self.files.len().saturating_sub(1);
                    if extra == 0 {
                        name
                    } else {
                        format!("{} 及另外 {} 个文件", name, extra)
                    }
                }
            },
        }
    }

    /// Detail text: text preview, image metrics or the full file list.
    pub fn compute_detail(&self) -> String {
        match self.kind {
            ClipKind::Text => {
                let compact = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
                compact.chars().take(280).collect()
            }
            ClipKind::Image => {
                let mut parts = Vec::new();
                if self.width > 0 && self.height > 0 {
                    parts.push(format!("{} × {}", self.width, self.height));
                }
                if self.byte_size > 0 {
                    parts.push(format_bytes(self.byte_size));
                }
                if parts.is_empty() {
                    "PNG 图片".to_string()
                } else {
                    parts.join(" · ")
                }
            }
            ClipKind::Files => self.files.join("\n"),
        }
    }

    /// Body used by the search index before normalization.
    pub fn searchable_body(&self) -> String {
        match self.kind {
            ClipKind::Text => self.text.clone(),
            ClipKind::Files => self.files.join(" "),
            ClipKind::Image => format!("图片 image {}x{}", self.width, self.height),
        }
    }

    /// Recompute the derived display fields after construction or mutation.
    pub fn refresh_display(&mut self) {
        self.title = self.compute_title();
        self.detail = self.compute_detail();
    }

    /// Character count shown in the information panel for text clips.
    pub fn character_count(&self) -> usize {
        self.text.chars().count()
    }

    /// Number of searchable "words" (text words, file entries or "image").
    pub fn word_count(&self) -> usize {
        match self.kind {
            ClipKind::Text => self.text.split_whitespace().count(),
            ClipKind::Files => self.files.len(),
            ClipKind::Image => 1,
        }
    }
}

/// Cross-platform file-name helper that also understands Windows paths.
pub fn file_name(path: &str) -> String {
    let separator = if path.contains('\\') && !path.contains('/') {
        '\\'
    } else {
        '/'
    };
    path.rsplit(separator).next().unwrap_or(path).to_string()
}

/// Human readable byte size, matching `format_bytes` from the Python core.
pub fn format_bytes(size: i64) -> String {
    let mut value = size.max(0) as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if value < 1024.0 || unit == "GB" {
            return if unit == "B" {
                format!("{:.0} {}", value, unit)
            } else {
                format!("{:.1} {}", value, unit)
            };
        }
        value /= 1024.0;
    }
    format!("{:.1} GB", value)
}

/// History tab selection shared by the panel and the commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HistoryFilter {
    All,
    Favorites,
    Text,
    Image,
    Files,
}

impl HistoryFilter {
    pub fn kind(self) -> Option<ClipKind> {
        match self {
            HistoryFilter::All | HistoryFilter::Favorites => None,
            HistoryFilter::Text => Some(ClipKind::Text),
            HistoryFilter::Image => Some(ClipKind::Image),
            HistoryFilter::Files => Some(ClipKind::Files),
        }
    }

    pub fn favorites_only(self) -> bool {
        self == HistoryFilter::Favorites
    }
}

/// Identifier of the app that owned the foreground when the clip was captured.
pub fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_item(text: &str) -> ClipItem {
        ClipItem {
            id: "id".into(),
            kind: ClipKind::Text,
            content_hash: "text:0".into(),
            created_at: 1.0,
            updated_at: 2.0,
            text: text.into(),
            files: vec![],
            image_path: String::new(),
            mime_type: "text/plain".into(),
            width: 0,
            height: 0,
            byte_size: 0,
            source_app: String::new(),
            is_favorite: false,
            use_count: 0,
            last_used_at: 0.0,
            revision: 0,
            title: String::new(),
            detail: String::new(),
        }
    }

    #[test]
    fn text_title_uses_first_non_empty_line() {
        let mut item = text_item("\n\n  第一行  \n第二行");
        item.refresh_display();
        assert_eq!(item.title, "第一行");
    }

    #[test]
    fn blank_text_title_is_placeholder() {
        let mut item = text_item("   \n \t");
        item.refresh_display();
        assert_eq!(item.title, "空白文本");
    }

    #[test]
    fn detail_collapses_whitespace_and_truncates() {
        let mut item = text_item(&"x".repeat(400));
        item.refresh_display();
        assert_eq!(item.detail.chars().count(), 280);
        let mut item = text_item("a\n\n b\tc");
        item.refresh_display();
        assert_eq!(item.detail, "a b c");
    }

    #[test]
    fn file_titles_count_extra_entries() {
        let mut item = text_item("");
        item.kind = ClipKind::Files;
        item.files = vec!["/tmp/report.csv".into(), "/tmp/other.csv".into()];
        item.refresh_display();
        assert_eq!(item.title, "report.csv 及另外 1 个文件");
    }

    #[test]
    fn image_title_includes_dimensions() {
        let mut item = text_item("");
        item.kind = ClipKind::Image;
        item.width = 1200;
        item.height = 800;
        item.byte_size = 2048;
        item.refresh_display();
        assert_eq!(item.title, "图片 1200 × 800");
        assert_eq!(item.detail, "1200 × 800 · 2.0 KB");
    }

    #[test]
    fn byte_sizes_match_python_formatting() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1024 * 1024 * 3 / 2), "1.5 MB");
        assert_eq!(format_bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn filters_map_to_kinds() {
        assert_eq!(HistoryFilter::Text.kind(), Some(ClipKind::Text));
        assert_eq!(HistoryFilter::All.kind(), None);
        assert!(HistoryFilter::Favorites.favorites_only());
        assert!(!HistoryFilter::Files.favorites_only());
    }
}
