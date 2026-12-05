//! Pure (OS independent) helpers used by the Windows platform layer.
//!
//! Everything in this module is intentionally free of `windows-sys` types so it
//! can be unit tested on any host: hotkey string parsing, `DROPFILES` layout,
//! CSV / HTML table flattening, DIB→BMP wrapping, BMP→RGBA decoding and the small
//! UTF-16 / legacy code page decoders.
//!
//! The Windows-only modules are the only callers; the functions never panic.

// ── Win32 constants mirrored for the pure parser ────────────────────────────────
// Values match `windows-sys` (`MOD_*`, `GHND` is not needed here).
pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;
pub const MOD_NOREPEAT: u32 = 0x4000;

/// Upper bound for `CF_HDROP` entries (backend-spec §1.2 / §12).
pub const MAX_FILE_COUNT: usize = 10_000;
/// Upper bound for one `CF_HDROP` path in UTF-16 code units.
pub const MAX_FILE_PATH_CHARS: usize = 32_767;
/// Upper bound for one text capture (8 MiB).
pub const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
/// Upper bound for one image capture (256 MiB).
pub const MAX_IMAGE_BYTES: usize = 256 * 1024 * 1024;

/// A parsed `combo:` hotkey: Win32 modifier bits (without `MOD_NOREPEAT`) and VK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeySpec {
    pub modifiers: u32,
    pub vk: u16,
}

impl HotkeySpec {
    /// Modifier bits exactly as passed to `RegisterHotKey`.
    pub fn register_modifiers(self) -> u32 {
        self.modifiers | MOD_NOREPEAT
    }
}

/// Parse the settings hotkey string into a Win32 registration.
///
/// Mirrors `parse_registered_hotkey` from the Python host (backend-spec §2.3):
/// only `combo:` is accepted, tokens are trimmed/case folded, exactly one main
/// key is required and at least one modifier must be present.
pub fn parse_hotkey(value: &str) -> Result<HotkeySpec, String> {
    if let Some(_rest) = value.strip_prefix("double:") {
        return Err(format!(
            "Windows 仅支持由系统注册的组合快捷键，不支持：{value}"
        ));
    }
    let Some(rest) = value.strip_prefix("combo:") else {
        return Err(format!("不是组合快捷键：{value}"));
    };

    let mut modifiers = 0u32;
    let mut keys: Vec<String> = Vec::new();
    for token in rest.split('+') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let token = token.to_ascii_lowercase();
        match token.as_str() {
            "ctrl" | "control" => modifiers |= MOD_CONTROL,
            "shift" => modifiers |= MOD_SHIFT,
            "alt" => modifiers |= MOD_ALT,
            "meta" | "win" | "windows" | "cmd" | "command" => modifiers |= MOD_WIN,
            _ => keys.push(token),
        }
    }

    if keys.len() != 1 || modifiers == 0 {
        return Err(format!("无效的组合快捷键：{value}"));
    }
    let (vk, extra_shift) =
        resolve_key(&keys[0]).ok_or_else(|| format!("不支持的组合快捷键按键：{}", keys[0]))?;
    if extra_shift {
        modifiers |= MOD_SHIFT;
    }
    Ok(HotkeySpec { modifiers, vk })
}

/// Resolve one non-modifier token to `(virtual key, needs_shift)`.
fn resolve_key(token: &str) -> Option<(u16, bool)> {
    // Single ASCII letter / digit: the virtual key is the upper-case character.
    let mut chars = token.chars();
    if let (Some(first), None) = (chars.next(), chars.next()) {
        if first.is_ascii_alphanumeric() {
            return Some((first.to_ascii_uppercase() as u16, false));
        }
    }

    // Punctuation table; some characters are the shifted variant of an OEM key.
    let punctuation: &[(&str, u16, bool)] = &[
        (";", 0xBA, false),
        (":", 0xBA, true),
        ("=", 0xBB, false),
        ("+", 0xBB, true),
        (",", 0xBC, false),
        ("<", 0xBC, true),
        ("-", 0xBD, false),
        ("_", 0xBD, true),
        (".", 0xBE, false),
        (">", 0xBE, true),
        ("/", 0xBF, false),
        ("?", 0xBF, true),
        ("`", 0xC0, false),
        ("~", 0xC0, true),
        ("[", 0xDB, false),
        ("{", 0xDB, true),
        ("\\", 0xDC, false),
        ("|", 0xDC, true),
        ("]", 0xDD, false),
        ("}", 0xDD, true),
        ("'", 0xDE, false),
        ("\"", 0xDE, true),
    ];
    if let Some((_, vk, shift)) = punctuation.iter().find(|(name, _, _)| *name == token) {
        return Some((*vk, *shift));
    }

    // F1..F24.
    if let Some(digits) = token.strip_prefix('f') {
        if let Ok(number) = digits.parse::<u16>() {
            if (1..=24).contains(&number) {
                return Some((0x70 + number - 1, false));
            }
        }
    }

    // Named keys from backend-spec §2.3.
    let named: &[(&str, u16, bool)] = &[
        ("backspace", 0x08, false),
        ("tab", 0x09, false),
        ("enter", 0x0D, false),
        ("return", 0x0D, false),
        ("escape", 0x1B, false),
        ("esc", 0x1B, false),
        ("space", 0x20, false),
        ("pageup", 0x21, false),
        ("pgup", 0x21, false),
        ("pagedown", 0x22, false),
        ("pgdown", 0x22, false),
        ("end", 0x23, false),
        ("home", 0x24, false),
        ("left", 0x25, false),
        ("up", 0x26, false),
        ("right", 0x27, false),
        ("down", 0x28, false),
        ("insert", 0x2D, false),
        ("ins", 0x2D, false),
        ("delete", 0x2E, false),
        ("del", 0x2E, false),
        ("plus", 0xBB, true),
    ];
    named
        .iter()
        .find(|(name, _, _)| *name == token)
        .map(|(_, vk, shift)| (*vk, *shift))
}

/// Build the `CF_HDROP` payload: a `DROPFILES` header plus a double-NUL
/// terminated UTF-16 path list (`fWide = 1`).
pub fn build_dropfiles(paths: &[String]) -> Result<Vec<u8>, String> {
    if paths.is_empty() {
        return Err("剪贴板文件列表为空".into());
    }
    if paths.len() > MAX_FILE_COUNT {
        return Err("剪贴板文件数量超过上限".into());
    }

    let mut out = Vec::with_capacity(20 + paths.iter().map(|p| p.len() * 2 + 2).sum::<usize>() + 2);
    // DROPFILES { pFiles: 20, pt: {0,0}, fNC: 0, fWide: 1 }
    out.extend_from_slice(&20u32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&1i32.to_le_bytes());

    for path in paths {
        if path.is_empty() || path.contains('\0') || !windows_path_is_absolute(path) {
            return Err("剪贴板文件列表不合法".into());
        }
        if path.chars().count() > MAX_FILE_PATH_CHARS {
            return Err("剪贴板文件路径过长".into());
        }
        for unit in path.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
    }
    out.extend_from_slice(&[0, 0]);
    Ok(out)
}

/// `DROPEFFECT_COPY` payload for the `Preferred DropEffect` format.
pub fn copy_drop_effect() -> [u8; 4] {
    1u32.to_le_bytes()
}

fn windows_path_is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive_root = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    drive_root || path.starts_with("\\\\") || path.starts_with("//")
}

// ── Text formats ───────────────────────────────────────────────────────────────

/// Decode `CF_UNICODETEXT` bytes: UTF-16LE, terminated by the first NUL.
pub fn decode_utf16le(bytes: &[u8]) -> String {
    let mut units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    if let Some(position) = units.iter().position(|unit| *unit == 0) {
        units.truncate(position);
    }
    String::from_utf16_lossy(&units)
}

/// Decode legacy `CF_TEXT` / `CF_OEMTEXT` bytes (single byte, NUL terminated).
///
/// Full code page support would need `MultiByteToWideChar`; the clipboard host
/// only needs a best effort fallback after `CF_UNICODETEXT` / `Csv` / HTML, so
/// Windows-1252 is used and unknown bytes degrade to their Latin-1 code point.
pub fn decode_legacy_text(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    bytes[..end]
        .iter()
        .map(|byte| windows_1252_char(*byte))
        .collect()
}

fn windows_1252_char(byte: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20AC, 0x0081, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x008D, 0x017D, 0x008F, 0x0090, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022,
        0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x009D, 0x017E, 0x0178,
    ];
    match byte {
        0x00..=0x7F => byte as char,
        0xA0..=0xFF => byte as char,
        0x80..=0x9F => char::from_u32(HIGH[(byte - 0x80) as usize] as u32).unwrap_or('\u{FFFD}'),
    }
}

/// Normalize line endings the way the Windows clipboard expects (`\r\n`).
pub fn normalize_newlines_to_crlf(text: &str) -> String {
    let unified = text.replace("\r\n", "\n").replace('\r', "\n");
    unified.replace('\n', "\r\n")
}

/// Encode a string as UTF-16LE with a trailing NUL (`CF_UNICODETEXT`).
pub fn encode_utf16le_nul(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() * 2 + 2);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out.extend_from_slice(&[0, 0]);
    out
}

/// Encode ASCII marker data with a trailing NUL (`ClipSoon.InternalWrite`).
pub fn encode_ascii_nul(text: &str) -> Vec<u8> {
    let mut out = text.as_bytes().to_vec();
    out.push(0);
    out
}

/// True when the `ClipSoon.InternalWrite` payload identifies `request_id`.
pub fn internal_marker_matches(bytes: &[u8], request_id: &str) -> bool {
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    bytes[..end] == *request_id.as_bytes()
}

// ── CSV / HTML flattening ──────────────────────────────────────────────────────

/// Parse a `Csv` clipboard payload and flatten it to tab / newline separated text.
///
/// `\r\n` and `\r` are unified to `\n` first; each row joins its cells with `\t`
/// and rows are joined with `\n` (backend-spec §1.2).
pub fn csv_to_tabular_text(input: &str) -> Result<String, String> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = normalized.chars().peekable();
    let mut in_quotes = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }
        match ch {
            '"' if field.is_empty() => in_quotes = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(ch),
        }
    }
    if in_quotes {
        return Err("invalid CSV clipboard payload".into());
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    // Ignore trailing blank lines produced by a final line break.
    while rows
        .last()
        .map(|cells| cells.len() == 1 && cells[0].is_empty())
        .unwrap_or(false)
    {
        rows.pop();
    }
    Ok(rows
        .iter()
        .map(|cells| cells.join("\t"))
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Convert `HTML Format` clipboard data into tab / newline separated table text.
///
/// Only `table` / `tr` / `td` / `th` are interpreted; `<br>` inside a cell becomes
/// a single space, while outside a table it becomes a line break. When the
/// fragment contains no table the whole fragment is normalized as plain text.
pub fn html_to_tabular_text(input: &str) -> String {
    let fragment = html_fragment(input);
    let tables = extract_tables(fragment);
    if !tables.is_empty() {
        return tables.join("\n");
    }
    html_fallback_text(fragment)
}

/// Extract the `StartFragment`..`EndFragment` (or `StartHTML`..`EndHTML`) slice.
fn html_fragment(input: &str) -> &str {
    if let (Some(start), Some(end)) = (
        html_header_offset(input, "startfragment:"),
        html_header_offset(input, "endfragment:"),
    ) {
        if start < end
            && end <= input.len()
            && input.is_char_boundary(start)
            && input.is_char_boundary(end)
        {
            return &input[start..end];
        }
    }
    if let (Some(start), Some(end)) = (
        html_header_offset(input, "starthtml:"),
        html_header_offset(input, "endhtml:"),
    ) {
        if start < end
            && end <= input.len()
            && input.is_char_boundary(start)
            && input.is_char_boundary(end)
        {
            return &input[start..end];
        }
    }
    input
}

fn html_header_offset(input: &str, key: &str) -> Option<usize> {
    let lower = input.to_ascii_lowercase();
    let index = lower.find(key)?;
    let rest = &input[index + key.len()..];
    let digits: String = rest
        .trim_start_matches(|character: char| character == ' ' || character == '\t')
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn extract_tables(input: &str) -> Vec<String> {
    let lower = input.to_ascii_lowercase();
    let mut tables = Vec::new();
    let mut search = 0usize;
    while let Some(start_rel) = lower[search..].find("<table") {
        let start = search + start_rel;
        let Some(end_rel) = lower[start..].find("</table>") else {
            break;
        };
        let end = start + end_rel + "</table>".len();
        let rows = parse_table_rows(&input[start..end]);
        if !rows.is_empty() {
            tables.push(rows.join("\n"));
        }
        search = end;
    }
    tables
}

fn parse_table_rows(table: &str) -> Vec<String> {
    let lower = table.to_ascii_lowercase();
    let mut rows = Vec::new();
    let mut position = 0usize;
    loop {
        let Some(row_rel) = lower[position..].find("<tr") else {
            break;
        };
        let row_start = position + row_rel;
        let Some(open_end) = lower[row_start..].find('>') else {
            break;
        };
        let body_start = row_start + open_end + 1;
        let body_end = match lower[body_start..].find("</tr>") {
            Some(close_rel) => {
                let end = body_start + close_rel;
                position = end + "</tr>".len();
                end
            }
            None => {
                position = table.len();
                table.len()
            }
        };
        let cells = parse_cells(&table[body_start..body_end]);
        if !cells.is_empty() {
            rows.push(cells.join("\t"));
        }
        if position >= table.len() {
            break;
        }
    }
    rows
}

fn parse_cells(row: &str) -> Vec<String> {
    let lower = row.to_ascii_lowercase();
    let mut cells = Vec::new();
    let mut position = 0usize;
    loop {
        let cell = next_cell_open(&lower, position);
        let Some((start, closing)) = cell else {
            break;
        };
        let Some(open_end) = lower[start..].find('>') else {
            break;
        };
        let body_start = start + open_end + 1;
        let body_end = match lower[body_start..].find(closing) {
            Some(close_rel) => body_start + close_rel,
            None => row.len(),
        };
        cells.push(cell_text(&row[body_start..body_end]));
        if body_end >= row.len() {
            break;
        }
        position = body_end + closing.len();
    }
    cells
}

/// Find the next `<td` / `<th`, returning its index and matching closing tag.
fn next_cell_open(lower: &str, from: usize) -> Option<(usize, &'static str)> {
    let rest = &lower[from..];
    let td = rest.find("<td").map(|index| (from + index, "</td>"));
    let th = rest.find("<th").map(|index| (from + index, "</th>"));
    match (td, th) {
        (Some(left), Some(right)) => Some(if left.0 <= right.0 { left } else { right }),
        (Some(left), None) => Some(left),
        (None, Some(right)) => Some(right),
        (None, None) => None,
    }
}

fn cell_text(input: &str) -> String {
    let with_breaks = replace_br(input, " ");
    let stripped = strip_tags(&with_breaks);
    let decoded = decode_entities(&stripped);
    collapse_whitespace(&decoded)
}

fn html_fallback_text(input: &str) -> String {
    let with_breaks = replace_br(input, "\n");
    let stripped = strip_tags(&with_breaks);
    let decoded = decode_entities(&stripped).replace('\u{a0}', " ");
    let lines: Vec<String> = decoded
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    lines.join("\n").trim_matches('\n').to_string()
}

fn replace_br(input: &str, replacement: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut position = 0usize;
    while let Some(open_rel) = lower[position..].find("<br") {
        let open = position + open_rel;
        let Some(close_rel) = lower[open..].find('>') else {
            break;
        };
        out.push_str(&input[position..open]);
        out.push_str(replacement);
        position = open + close_rel + 1;
    }
    out.push_str(&input[position..]);
    out
}

fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn collapse_whitespace(input: &str) -> String {
    let replaced = input.replace('\u{a0}', " ");
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        let after = &rest[index..];
        let Some(semicolon) = after.find(';') else {
            out.push_str(after);
            return out;
        };
        let entity = &after[1..semicolon];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            other => decode_numeric_entity(other),
        };
        match decoded {
            Some(ch) => {
                out.push(ch);
                rest = &after[semicolon + 1..];
            }
            None => {
                out.push('&');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_numeric_entity(entity: &str) -> Option<char> {
    let digits = entity.strip_prefix('#')?;
    let value = if let Some(hex) = digits
        .strip_prefix('x')
        .or_else(|| digits.strip_prefix('X'))
    {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        digits.parse::<u32>().ok()?
    };
    char::from_u32(value)
}

/// Format / privacy marker names (lower case) that must be skipped silently.
pub const PRIVATE_FORMAT_MARKERS: &[&str] = &[
    "clipsoon.internalwrite",
    "concealed",
    "transient",
    "excludeclipboardcontentfrommonitorprocessing",
];

/// The Windows "include in history" opt-in format (lower case).
pub const CAN_INCLUDE_HISTORY_FORMAT: &str = "canincludeinclipboardhistory";
/// Our own write marker format name.
pub const INTERNAL_WRITE_FORMAT: &str = "ClipSoon.InternalWrite";
/// Registered spreadsheet format names.
pub const CSV_FORMAT_NAME: &str = "Csv";
pub const HTML_FORMAT_NAME: &str = "HTML Format";

/// True for a hard privacy marker (the `CanIncludeInClipboardHistory` opt-in is
/// handled separately because a zero value is what makes content private).
pub fn is_private_marker_name(name_lower: &str) -> bool {
    PRIVATE_FORMAT_MARKERS
        .iter()
        .any(|marker| name_lower.contains(marker))
}

/// True for the `CanIncludeInClipboardHistory` format.
pub fn is_can_include_history_name(name_lower: &str) -> bool {
    name_lower.contains(CAN_INCLUDE_HISTORY_FORMAT)
}

/// `CanIncludeInClipboardHistory` payload interpretation: all zero bytes = no.
pub fn can_include_history_value(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().any(|byte| *byte != 0)
}

/// True when a registered format name marks spreadsheet data (backend-spec §1.2).
pub fn is_spreadsheet_format_name(name_lower: &str) -> bool {
    name_lower.contains("biff")
        || name_lower.contains("excel")
        || name_lower.contains("spreadsheet")
        || name_lower == "csv"
        || name_lower == "comma separated values"
        || name_lower == "comma-separated values"
}

/// True when the name is the `Csv` clipboard format.
pub fn is_csv_format_name(name_lower: &str) -> bool {
    name_lower == "csv"
        || name_lower == "comma separated values"
        || name_lower == "comma-separated values"
}

/// True when the name is the `HTML Format` clipboard format.
pub fn is_html_format_name(name_lower: &str) -> bool {
    name_lower == "html format"
}

// ── Images ─────────────────────────────────────────────────────────────────────

/// PNG signature check.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
}

/// Read width / height from the PNG IHDR chunk without decoding the pixels.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if !is_png(bytes) || bytes.len() < 24 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 {
        None
    } else {
        Some((width, height))
    }
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let slice = data.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let slice = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32(data: &[u8], offset: usize) -> Option<i32> {
    read_u32(data, offset).map(|value| value as i32)
}

/// One decoded DIB header, shared by the BMP wrapper and the RGBA decoder.
struct DibHeader {
    header_size: usize,
    width: i64,
    height: i64,
    bit_count: u16,
    compression: u32,
    color_used: u32,
}

fn parse_dib_header(dib: &[u8]) -> Result<DibHeader, String> {
    let header_size = read_u32(dib, 0).ok_or_else(|| "DIB 头部不完整".to_string())? as usize;
    if header_size < 12 || header_size > dib.len() {
        return Err("不支持的 DIB 头部".into());
    }
    if header_size == 12 {
        let width = read_u16(dib, 4).ok_or_else(|| "DIB 头部不完整".to_string())? as i64;
        let height = read_u16(dib, 6).ok_or_else(|| "DIB 头部不完整".to_string())? as i64;
        let bit_count = read_u16(dib, 10).ok_or_else(|| "DIB 头部不完整".to_string())?;
        Ok(DibHeader {
            header_size,
            width,
            height,
            bit_count,
            compression: 0,
            color_used: 0,
        })
    } else {
        let width = read_i32(dib, 4).ok_or_else(|| "DIB 头部不完整".to_string())? as i64;
        let height = read_i32(dib, 8).ok_or_else(|| "DIB 头部不完整".to_string())? as i64;
        let bit_count = read_u16(dib, 14).ok_or_else(|| "DIB 头部不完整".to_string())?;
        let compression = read_u32(dib, 16).unwrap_or(0);
        let color_used = read_u32(dib, 32).unwrap_or(0);
        Ok(DibHeader {
            header_size,
            width,
            height,
            bit_count,
            compression,
            color_used,
        })
    }
}

/// Palette entry size in bytes (BITMAPCOREHEADER uses 3, everything newer 4).
fn dib_palette_entry_size(header_size: usize) -> usize {
    if header_size == 12 {
        3
    } else {
        4
    }
}

/// Number of palette entries a DIB carries.
fn dib_palette_len(header: &DibHeader) -> usize {
    if header.bit_count <= 8 {
        let declared = header.color_used as usize;
        if declared > 0 {
            declared
        } else {
            1usize << header.bit_count
        }
    } else {
        0
    }
}

/// Byte offset (inside the DIB) where the pixel array starts.
fn dib_pixel_offset(header: &DibHeader, dib: &[u8]) -> usize {
    let mut offset =
        header.header_size + dib_palette_entry_size(header.header_size) * dib_palette_len(header);
    if header.header_size == 40 && (header.compression == 3 || header.compression == 6) {
        offset += if header.compression == 6 { 16 } else { 12 };
    }
    if header.header_size >= 124 {
        let profile_offset = read_u32(dib, 112).unwrap_or(0) as usize;
        let profile_size = read_u32(dib, 116).unwrap_or(0) as usize;
        if profile_offset > 0 && profile_size > 0 {
            offset = offset.max(profile_offset + profile_size);
        }
    }
    offset
}

/// Wrap a `CF_DIB` / `CF_DIBV5` payload in a `BITMAPFILEHEADER` so the bytes form
/// a standalone BMP (backend-spec §1.2).
pub fn bmp_from_dib(dib: &[u8]) -> Result<Vec<u8>, String> {
    let header = parse_dib_header(dib)?;
    let pixel_offset = dib_pixel_offset(&header, dib);
    if pixel_offset > dib.len() {
        return Err("DIB 像素偏移不合法".into());
    }
    let file_size = 14usize
        .checked_add(dib.len())
        .ok_or_else(|| "DIB 过大".to_string())? as u32;
    let off_bits = (14usize + pixel_offset) as u32;

    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&[0, 0, 0, 0]);
    bmp.extend_from_slice(&off_bits.to_le_bytes());
    bmp.extend_from_slice(dib);
    Ok(bmp)
}

/// Decode a BMP (produced by [`bmp_from_dib`] or read from a PNG source) to RGBA8.
pub fn bmp_to_rgba(bmp: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    if bmp.len() < 14 + 12 || &bmp[0..2] != b"BM" {
        return Err("不是有效的 BMP 数据".into());
    }
    let pixel_offset = read_u32(bmp, 10).ok_or_else(|| "BMP 头部不完整".to_string())? as usize;
    let dib = &bmp[14..];
    let header = parse_dib_header(dib)?;

    let top_down = header.height < 0;
    let height = header.height.unsigned_abs();
    let width = header.width.unsigned_abs();
    if width == 0 || height == 0 {
        return Err("位图尺寸不合法".into());
    }
    let width_u32 = u32::try_from(width).map_err(|_| "位图尺寸不合法".to_string())?;
    let height_u32 = u32::try_from(height).map_err(|_| "位图尺寸不合法".to_string())?;
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "位图尺寸不合法".to_string())?;
    let pixel_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "位图尺寸不合法".to_string())?;
    if pixel_bytes > MAX_IMAGE_BYTES {
        return Err("位图尺寸超出限制".into());
    }

    let (red_mask, green_mask, blue_mask, alpha_mask) = dib_masks(&header, dib);
    let palette = dib_palette(&header, dib);
    let stride = ((width as usize)
        .checked_mul(header.bit_count as usize)
        .and_then(|bits| bits.checked_add(31))
        .map(|bits| bits / 32 * 4)
        .ok_or_else(|| "位图尺寸不合法".to_string()))?;
    let required = stride
        .checked_mul(height as usize)
        .and_then(|bytes| bytes.checked_add(pixel_offset))
        .ok_or_else(|| "位图尺寸不合法".to_string())?;
    if required > bmp.len() {
        return Err("位图数据不完整".into());
    }

    let mut out = vec![0u8; pixel_bytes];
    for row in 0..height as usize {
        let source_row = if top_down {
            row
        } else {
            height as usize - 1 - row
        };
        let row_start = pixel_offset + source_row * stride;
        for column in 0..width as usize {
            let target = (row * width as usize + column) * 4;
            let color = match header.bit_count {
                32 => {
                    let value = read_u32(bmp, row_start + column * 4).unwrap_or(0);
                    let red = extract_channel(value, red_mask);
                    let green = extract_channel(value, green_mask);
                    let blue = extract_channel(value, blue_mask);
                    let alpha = alpha_mask
                        .map(|mask| extract_channel(value, mask))
                        .unwrap_or(0xFF);
                    (red, green, blue, alpha)
                }
                24 => {
                    let base = row_start + column * 3;
                    let blue = bmp.get(base).copied().unwrap_or(0);
                    let green = bmp.get(base + 1).copied().unwrap_or(0);
                    let red = bmp.get(base + 2).copied().unwrap_or(0);
                    (red, green, blue, 0xFF)
                }
                16 => {
                    let value = read_u16(bmp, row_start + column * 2).unwrap_or(0) as u32;
                    let red = extract_channel(value, red_mask);
                    let green = extract_channel(value, green_mask);
                    let blue = extract_channel(value, blue_mask);
                    (red, green, blue, 0xFF)
                }
                8 => {
                    let index = bmp.get(row_start + column).copied().unwrap_or(0) as usize;
                    palette_color(&palette, index)
                }
                4 => {
                    let byte = bmp.get(row_start + column / 2).copied().unwrap_or(0);
                    let index = if column % 2 == 0 {
                        byte >> 4
                    } else {
                        byte & 0x0F
                    } as usize;
                    palette_color(&palette, index)
                }
                1 => {
                    let byte = bmp.get(row_start + column / 8).copied().unwrap_or(0);
                    let index = ((byte >> (7 - (column % 8))) & 1) as usize;
                    palette_color(&palette, index)
                }
                _ => return Err("不支持的位图色深".into()),
            };
            out[target] = color.0;
            out[target + 1] = color.1;
            out[target + 2] = color.2;
            out[target + 3] = color.3;
        }
    }

    // 32-bit BI_RGB DIBs often carry a zeroed alpha channel; treat them as opaque
    // unless at least one pixel declares transparency.
    if header.bit_count == 32 && alpha_mask.is_none() {
        let has_alpha = out.chunks_exact(4).any(|pixel| pixel[3] != 0);
        if !has_alpha {
            for pixel in out.chunks_exact_mut(4) {
                pixel[3] = 0xFF;
            }
        }
    }

    Ok((out, width_u32, height_u32))
}

fn dib_masks(header: &DibHeader, dib: &[u8]) -> (u32, u32, u32, Option<u32>) {
    if header.bit_count == 24 || header.bit_count <= 8 {
        return (0x00FF_0000, 0x0000_FF00, 0x0000_00FF, None);
    }
    if header.compression == 3 || header.compression == 6 {
        if header.header_size >= 56 {
            // BITMAPV4HEADER / BITMAPV5HEADER carry the masks inside the header.
            let alpha = read_u32(dib, 52).filter(|mask| *mask != 0);
            return (
                read_u32(dib, 40).unwrap_or(0x00FF_0000),
                read_u32(dib, 44).unwrap_or(0x0000_FF00),
                read_u32(dib, 48).unwrap_or(0x0000_00FF),
                alpha,
            );
        }
        if header.header_size == 40 {
            return (
                read_u32(dib, 40).unwrap_or(0x00FF_0000),
                read_u32(dib, 44).unwrap_or(0x0000_FF00),
                read_u32(dib, 48).unwrap_or(0x0000_00FF),
                if header.compression == 6 {
                    read_u32(dib, 52)
                } else {
                    None
                },
            );
        }
    }
    if header.bit_count == 16 {
        (0x7C00, 0x03E0, 0x001F, None)
    } else {
        (0x00FF_0000, 0x0000_FF00, 0x0000_00FF, None)
    }
}

fn extract_channel(value: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let bits = mask.count_ones();
    let raw = (value & mask) >> shift;
    if bits >= 8 {
        (raw >> (bits - 8)) as u8
    } else {
        ((raw * 255) / ((1u32 << bits) - 1)) as u8
    }
}

fn dib_palette(header: &DibHeader, dib: &[u8]) -> Vec<(u8, u8, u8)> {
    let entry_size = dib_palette_entry_size(header.header_size);
    let count = dib_palette_len(header);
    let start = header.header_size;
    let mut palette = Vec::with_capacity(count);
    for index in 0..count {
        let base = start + index * entry_size;
        let Some(slice) = dib.get(base..base + 3) else {
            break;
        };
        palette.push((slice[2], slice[1], slice[0]));
    }
    palette
}

fn palette_color(palette: &[(u8, u8, u8)], index: usize) -> (u8, u8, u8, u8) {
    match palette.get(index) {
        Some((red, green, blue)) => (*red, *green, *blue, 0xFF),
        None => (0, 0, 0, 0xFF),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_hotkey() {
        let spec = parse_hotkey("combo:ctrl+shift+space").unwrap();
        assert_eq!(spec.modifiers, MOD_CONTROL | MOD_SHIFT);
        assert_eq!(spec.vk, 0x20);
        assert_eq!(
            spec.register_modifiers(),
            MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT
        );
    }

    #[test]
    fn parses_aliases_and_function_keys() {
        assert_eq!(parse_hotkey("combo:control+alt+f12").unwrap().vk, 0x70 + 11);
        assert_eq!(parse_hotkey("combo:win+a").unwrap().modifiers, MOD_WIN);
        assert_eq!(parse_hotkey("combo:cmd+Z").unwrap().vk, 'Z' as u16);
        assert_eq!(parse_hotkey("combo:meta+1").unwrap().vk, '1' as u16);
        assert_eq!(parse_hotkey("combo:ctrl+shift+plus").unwrap().vk, 0xBB);
        assert_eq!(
            parse_hotkey("combo:ctrl+shift+plus").unwrap().modifiers,
            MOD_CONTROL | MOD_SHIFT
        );
    }

    #[test]
    fn shifted_punctuation_adds_shift() {
        let colon = parse_hotkey("combo:ctrl+:").unwrap();
        assert_eq!(colon.vk, 0xBA);
        assert!(colon.modifiers & MOD_SHIFT != 0);
        let semicolon = parse_hotkey("combo:ctrl+;").unwrap();
        assert_eq!(semicolon.vk, 0xBA);
        assert!(semicolon.modifiers & MOD_SHIFT == 0);
        let backslash = parse_hotkey("combo:ctrl+\\").unwrap();
        assert_eq!(backslash.vk, 0xDC);
    }

    #[test]
    fn named_keys_and_arrows() {
        for (value, vk) in [
            ("combo:ctrl+enter", 0x0D),
            ("combo:ctrl+esc", 0x1B),
            ("combo:ctrl+pageup", 0x21),
            ("combo:ctrl+down", 0x28),
            ("combo:ctrl+del", 0x2E),
        ] {
            assert_eq!(parse_hotkey(value).unwrap().vk, vk, "{value}");
        }
    }

    #[test]
    fn rejects_unsupported_hotkeys() {
        assert!(parse_hotkey("double:ctrl")
            .unwrap_err()
            .contains("Windows 仅支持由系统注册的组合快捷键"));
        assert!(parse_hotkey("ctrl+shift+space")
            .unwrap_err()
            .contains("不是组合快捷键"));
        assert!(parse_hotkey("combo:ctrl")
            .unwrap_err()
            .contains("无效的组合快捷键"));
        assert!(parse_hotkey("combo:ctrl+a+b")
            .unwrap_err()
            .contains("无效的组合快捷键"));
        assert!(parse_hotkey("combo:ctrl+unknown")
            .unwrap_err()
            .contains("不支持的组合快捷键按键"));
        assert!(parse_hotkey("double:meta").is_err());
        assert!(parse_hotkey("combo:ctrl+shift+space").is_ok());
    }

    #[test]
    fn builds_dropfiles_header_and_terminators() {
        let payload =
            build_dropfiles(&["C:\\Temp\\a.txt".into(), "C:\\Temp\\b.txt".into()]).unwrap();
        assert_eq!(&payload[0..4], &20u32.to_le_bytes());
        assert_eq!(&payload[16..20], &1i32.to_le_bytes());
        let units: Vec<u16> = payload[20..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        assert_eq!(&units[units.len() - 2..], &[0, 0]);
        let text: String = units
            .split(|unit| *unit == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf16_lossy(part))
            .collect::<Vec<_>>()
            .join("|");
        assert_eq!(text, "C:\\Temp\\a.txt|C:\\Temp\\b.txt");
    }

    #[test]
    fn rejects_bad_file_lists() {
        assert_eq!(build_dropfiles(&[]).unwrap_err(), "剪贴板文件列表为空");
        assert_eq!(
            build_dropfiles(&["relative.txt".into()]).unwrap_err(),
            "剪贴板文件列表不合法"
        );
        assert_eq!(
            build_dropfiles(&["C:\\bad\0name.txt".into()]).unwrap_err(),
            "剪贴板文件列表不合法"
        );
        assert_eq!(
            build_dropfiles(&[format!("C:\\{}", "a".repeat(32_768))]).unwrap_err(),
            "剪贴板文件路径过长"
        );
    }

    #[test]
    fn csv_rows_become_tabs_and_newlines() {
        let text = "a,b,c\r\n1,2,3\r\n";
        assert_eq!(csv_to_tabular_text(text).unwrap(), "a\tb\tc\n1\t2\t3");
        let quoted = "\"a,b\",c\n\"line1\nline2\",\"q\"\"uote\"\n";
        assert_eq!(
            csv_to_tabular_text(quoted).unwrap(),
            "a,b\tc\nline1\nline2\tq\"uote"
        );
        assert!(csv_to_tabular_text("\"unterminated").is_err());
    }

    #[test]
    fn html_tables_become_tab_separated_rows() {
        let html = "<table><tr><td> a &amp; b </td><td>c<br>d</td></tr>\
                    <tr><th>1</th><th>2</th></tr></table>";
        assert_eq!(html_to_tabular_text(html), "a & b\tc d\n1\t2");
        let fragment = {
            let body = "<table><tr><td>x</td><td>y</td></tr></table>";
            let html = format!("<html><body>{body}</body></html>");
            let header = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\n\
                 StartFragment:0000000000\r\nEndFragment:0000000000\r\n";
            let start_html = header.len();
            let end_html = start_html + html.len();
            let start_fragment = start_html + "<html><body>".len();
            let end_fragment = start_fragment + body.len();
            let header = header
                .replace(
                    "StartHTML:0000000000",
                    &format!("StartHTML:{start_html:010}"),
                )
                .replace("EndHTML:0000000000", &format!("EndHTML:{end_html:010}"))
                .replace(
                    "StartFragment:0000000000",
                    &format!("StartFragment:{start_fragment:010}"),
                )
                .replace(
                    "EndFragment:0000000000",
                    &format!("EndFragment:{end_fragment:010}"),
                );
            format!("{header}{html}")
        };
        assert_eq!(html_to_tabular_text(&fragment), "x\ty");
        let plain = "hello<br>world <b>bold</b>";
        assert_eq!(html_to_tabular_text(plain), "hello\nworld bold");
        assert_eq!(html_to_tabular_text("<p>a&nbsp;b</p>"), "a b");
    }

    #[test]
    fn newline_normalization_is_crlf() {
        assert_eq!(
            normalize_newlines_to_crlf("a\r\nb\rc\nd"),
            "a\r\nb\r\nc\r\nd"
        );
    }

    #[test]
    fn utf16_encoding_round_trips() {
        let bytes = encode_utf16le_nul("Hi 🚀");
        assert_eq!(bytes.len() % 2, 0);
        assert_eq!(decode_utf16le(&bytes), "Hi 🚀");
        assert_eq!(decode_utf16le(b"H\0i\0"), "Hi");
        assert!(internal_marker_matches(b"abc\0\0\0", "abc"));
        assert!(!internal_marker_matches(b"abc\0", "abd"));
        assert_eq!(decode_legacy_text(b"caf\xe9\0garbage"), "café");
    }

    #[test]
    fn png_dimensions_are_read_from_ihdr() {
        let mut data = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        data.extend_from_slice(&13u32.to_be_bytes());
        data.extend_from_slice(b"IHDR");
        data.extend_from_slice(&640u32.to_be_bytes());
        data.extend_from_slice(&480u32.to_be_bytes());
        data.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(png_dimensions(&data), Some((640, 480)));
        assert!(is_png(&data));
        assert_eq!(png_dimensions(&data[..10]), None);
        assert_eq!(png_dimensions(b"not a png"), None);
    }

    /// Minimal BITMAPINFOHEADER + 24bpp bottom-up pixels for a 2x2 image.
    fn sample_dib_24() -> Vec<u8> {
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&2i32.to_le_bytes());
        dib.extend_from_slice(&2i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&16u32.to_le_bytes()); // 2 rows * 4 byte padding * 2
        dib.extend_from_slice(&2835i32.to_le_bytes());
        dib.extend_from_slice(&2835i32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        // bottom row: blue, green ; top row: red, white (BGR + row padding)
        dib.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00]);
        dib.extend_from_slice(&[0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00]);
        dib
    }

    #[test]
    fn dib_wraps_into_bmp_and_decodes() {
        let bmp = bmp_from_dib(&sample_dib_24()).unwrap();
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(read_u32(&bmp, 10), Some(14 + 40));
        let (rgba, width, height) = bmp_to_rgba(&bmp).unwrap();
        assert_eq!((width, height), (2, 2));
        // top-left is red, top-right white, bottom-left blue, bottom-right green.
        assert_eq!(&rgba[0..4], &[0xFF, 0x00, 0x00, 0xFF]);
        assert_eq!(&rgba[4..8], &[0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(&rgba[8..12], &[0x00, 0x00, 0xFF, 0xFF]);
        assert_eq!(&rgba[12..16], &[0x00, 0xFF, 0x00, 0xFF]);
    }

    #[test]
    fn top_down_dib_keeps_row_order() {
        let mut dib = sample_dib_24();
        let height = -2i32;
        dib[8..12].copy_from_slice(&height.to_le_bytes());
        // top row first in a top-down DIB
        dib.truncate(40);
        dib.extend_from_slice(&[0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00]);
        dib.extend_from_slice(&[0xFF, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x00, 0x00]);
        let bmp = bmp_from_dib(&dib).unwrap();
        let (rgba, _, _) = bmp_to_rgba(&bmp).unwrap();
        assert_eq!(&rgba[0..4], &[0xFF, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn eight_bit_palette_dib_decodes() {
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&2i32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&8u16.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&4u32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&2u32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        // palette: index 0 = green (BGR 00 FF 00 00), index 1 = red
        dib.extend_from_slice(&[0x00, 0xFF, 0x00, 0x00]);
        dib.extend_from_slice(&[0x00, 0x00, 0xFF, 0x00]);
        // one row, two pixels, padded to 4 bytes: 0, 1, 0, 0
        dib.extend_from_slice(&[0, 1, 0, 0]);
        let bmp = bmp_from_dib(&dib).unwrap();
        let (rgba, _, _) = bmp_to_rgba(&bmp).unwrap();
        assert_eq!(&rgba[0..4], &[0x00, 0xFF, 0x00, 0xFF]);
        assert_eq!(&rgba[4..8], &[0xFF, 0x00, 0x00, 0xFF]);
    }

    #[test]
    fn thirty_two_bit_bitfields_uses_masks() {
        let mut dib = Vec::new();
        dib.extend_from_slice(&124u32.to_le_bytes()); // BITMAPV5HEADER
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
        dib.extend_from_slice(&4u32.to_le_bytes());
        dib.extend_from_slice(&[0; 16]); // clamp fields up to offset 40
        dib.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // red mask (offset 40)
        dib.extend_from_slice(&0x0000_FF00u32.to_le_bytes());
        dib.extend_from_slice(&0x0000_00FFu32.to_le_bytes());
        dib.extend_from_slice(&0xFF00_0000u32.to_le_bytes());
        dib.resize(124, 0);
        dib.extend_from_slice(&0x8040_4040u32.to_le_bytes()); // A=0x80, R=0x40, G=0x40, B=0x40
        let bmp = bmp_from_dib(&dib).unwrap();
        let (rgba, _, _) = bmp_to_rgba(&bmp).unwrap();
        assert_eq!(&rgba[0..4], &[0x40, 0x40, 0x40, 0x80]);
    }

    #[test]
    fn forty_byte_alphabitfields_offsets_masks() {
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&6u32.to_le_bytes()); // BI_ALPHABITFIELDS
        dib.extend_from_slice(&4u32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        // Masks follow the 40 byte header for old-style bitfield DIBs.
        dib.extend_from_slice(&0x00FF_0000u32.to_le_bytes());
        dib.extend_from_slice(&0x0000_FF00u32.to_le_bytes());
        dib.extend_from_slice(&0x0000_00FFu32.to_le_bytes());
        dib.extend_from_slice(&0xFF00_0000u32.to_le_bytes());
        dib.extend_from_slice(&0x8040_4040u32.to_le_bytes());
        let bmp = bmp_from_dib(&dib).unwrap();
        assert_eq!(read_u32(&bmp, 10), Some(14 + 40 + 16));
        let (rgba, _, _) = bmp_to_rgba(&bmp).unwrap();
        assert_eq!(&rgba[0..4], &[0x40, 0x40, 0x40, 0x80]);
    }

    #[test]
    fn csv_keeps_empty_cells() {
        assert_eq!(csv_to_tabular_text("a,,c\n,,\n").unwrap(), "a\t\tc\n\t\t");
    }

    #[test]
    fn privacy_markers_are_recognized() {
        assert!(is_private_marker_name(
            "excludeclipboardcontentfrommonitorprocessing"
        ));
        assert!(is_private_marker_name("clipsoon.internalwrite"));
        assert!(is_private_marker_name("org.nspasteboard.concealed"));
        assert!(!is_private_marker_name("canincludeinclipboardhistory"));
        assert!(is_can_include_history_name("canincludeinclipboardhistory"));
        assert!(!can_include_history_value(&[0, 0, 0, 0]));
        assert!(can_include_history_value(&[0, 1, 0, 0]));
        assert!(is_spreadsheet_format_name("biff8"));
        assert!(is_spreadsheet_format_name("csv"));
        assert!(!is_spreadsheet_format_name("html format"));
        assert!(is_csv_format_name(
            "Comma Separated Values".to_ascii_lowercase().as_str()
        ));
        assert!(is_html_format_name("html format"));
    }
}
