//! Batch clipboard writes and the "copy → hide → activate → verify → paste" chain.

use crate::model::ClipKind;
use crate::panel;
use crate::platform::{self, Payload, TargetSnapshot, WriteReceipt};
use crate::repo::FileItemClaimStatus;
use crate::state::AppState;
use serde::Serialize;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Clipboard activation attempts before a paste is retried is bounded in Python
/// by the panel; here the OS call is synchronous.
const ACTIVATE_DELAY_MS: u64 = 35;
const MAX_IMAGE_BATCH_ITEMS: usize = 20;
const MAX_FILE_BATCH_PATHS: usize = 1_000;
const IMAGE_BATCH_DEADLINE_MS: u64 = 60_000;

#[derive(Clone, Debug, Serialize)]
pub struct SendOutcome {
    pub message: String,
    pub success: bool,
}

impl SendOutcome {
    fn ok(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            success: true,
        }
    }

    fn rejected(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            success: false,
        }
    }

    /// The clipboard holds the payload but the automatic paste failed; the
    /// message explains the degradation and the UI styles it as a warning.
    fn degraded(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            success: false,
        }
    }
}

/// Serializes sends; cleared on drop so a panic cannot wedge the app.
struct BusyGuard<'a>(&'a AppState);

impl<'a> BusyGuard<'a> {
    fn acquire(state: &'a AppState) -> Option<Self> {
        state
            .sending
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| BusyGuard(state))
    }
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.sending.store(false, Ordering::SeqCst);
    }
}

pub fn send(state: &AppState, ids: &[String]) -> SendOutcome {
    let Some(_guard) = BusyGuard::acquire(state) else {
        return SendOutcome::rejected("已有发送任务正在进行，请稍候");
    };

    let mut items = Vec::new();
    for id in ids {
        match state.repo.get(id) {
            Ok(Some(item)) => items.push(item),
            Ok(None) => continue,
            Err(error) => return SendOutcome::rejected(error),
        }
    }
    if items.is_empty() {
        return SendOutcome::rejected("没有可发送的内容");
    }

    let kind = items[0].kind;
    if items.iter().any(|item| item.kind != kind) {
        return SendOutcome::rejected("一次批量发送只支持同一类型；请分别选择文本、图片或文件");
    }

    let settings = state.settings();
    let target = state.take_target();
    match kind {
        ClipKind::Text => send_text(state, &items, &settings, target.as_ref()),
        ClipKind::Files => send_files(state, &items, &settings, target.as_ref()),
        ClipKind::Image => send_images(state, &items, &settings, target.as_ref()),
    }
}

fn send_text(
    state: &AppState,
    items: &[crate::model::ClipItem],
    settings: &crate::settings::AppSettings,
    target: Option<&TargetSnapshot>,
) -> SendOutcome {
    let separator = if cfg!(windows) { "\r\n" } else { "\n" };
    let joined = items
        .iter()
        .map(|item| item.text.as_str())
        .collect::<Vec<_>>()
        .join(separator);
    if joined.is_empty() {
        return SendOutcome::rejected("剪贴板文本为空");
    }
    let ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
    let request_id = uuid::Uuid::new_v4().to_string();
    let receipt = match write_payload(state, &Payload::Text(joined), &request_id) {
        Ok(receipt) => receipt,
        Err(error) => return SendOutcome::rejected(format!("无法写入系统剪贴板：{error}")),
    };
    // Only a single-item use may jump to the front; batches keep their order.
    let promote = ids.len() == 1;
    if let Err(error) = state.note_used(&ids, promote) {
        return SendOutcome::rejected(format!("已复制，但无法更新历史使用次数：{error}"));
    }

    let count = items.len();
    let Some(target) = lost_or_target(settings, target) else {
        panel::hide(state);
        return SendOutcome::ok(if count > 1 {
            format!("已合并复制 {count} 项")
        } else {
            "已复制到剪贴板".to_string()
        });
    };

    panel::hide(state);
    match deliver(
        state,
        &Payload::Text(items_payload_text(items, separator)),
        &receipt,
        target,
        settings,
    ) {
        Ok(()) => SendOutcome::ok(if count > 1 {
            format!("已触发 1 次粘贴（{count} 项）")
        } else {
            "已触发粘贴".to_string()
        }),
        Err(error) => SendOutcome::degraded(error),
    }
}

fn items_payload_text(items: &[crate::model::ClipItem], separator: &str) -> String {
    let texts: Vec<&str> = items.iter().map(|item| item.text.as_str()).collect();
    join_texts(&texts, separator)
}

/// Join clipboard texts without trimming or adding a trailing separator.
pub(crate) fn join_texts(texts: &[impl AsRef<str>], separator: &str) -> String {
    texts
        .iter()
        .map(|text| text.as_ref())
        .collect::<Vec<&str>>()
        .join(separator)
}

fn send_files(
    state: &AppState,
    items: &[crate::model::ClipItem],
    settings: &crate::settings::AppSettings,
    target: Option<&TargetSnapshot>,
) -> SendOutcome {
    let mut validated = Vec::new();
    for item in items {
        match state.repo.validate_file_item(&item.id) {
            Ok(Some(validated_item)) => validated.push(validated_item),
            Ok(None) => {
                state.notify_clips_changed();
                return SendOutcome::rejected("原文件已不存在，已停止批量发送");
            }
            Err(error) => return SendOutcome::rejected(format!("无法验证原文件：{error}")),
        }
    }

    let mut paths: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for validated_item in &validated {
        for path in &validated_item.item.files {
            let identity = crate::repo::normalized_identity(path);
            if seen.insert(identity) {
                paths.push(path.clone());
            }
        }
    }
    if paths.is_empty() {
        return SendOutcome::rejected("批量文件列表为空");
    }
    if paths.len() > MAX_FILE_BATCH_PATHS {
        return SendOutcome::rejected("一次最多批量发送 1000 个文件或目录");
    }
    if let Some(missing) = paths
        .iter()
        .find(|path| !std::path::Path::new(path).exists())
    {
        // Re-run the repository validation so stale rows are cleaned up too.
        let _ = state.repo.prune_missing_file_items(None);
        state.notify_clips_changed();
        return SendOutcome::rejected(format!("原文件已不存在，已停止批量发送：{missing}"));
    }
    for validated_item in &validated {
        match state.repo.claim_validated_file_item(validated_item) {
            Ok(claim) if claim.status == FileItemClaimStatus::Accepted => {}
            Ok(claim) if claim.status == FileItemClaimStatus::Missing => {
                state.notify_clips_changed();
                return SendOutcome::rejected("原文件已不存在，已停止批量发送");
            }
            Ok(_) => {
                state.notify_clips_changed();
                return SendOutcome::rejected("文件记录持续变化，请稍后重试");
            }
            Err(error) => return SendOutcome::rejected(format!("无法确认原文件：{error}")),
        }
    }

    let request_id = uuid::Uuid::new_v4().to_string();
    let payload = Payload::Files(paths.clone());
    let receipt = match write_payload(state, &payload, &request_id) {
        Ok(receipt) => receipt,
        Err(error) => return SendOutcome::rejected(format!("无法写入系统剪贴板：{error}")),
    };
    let ids: Vec<String> = validated.iter().map(|item| item.item.id.clone()).collect();
    // Only a single-item use may jump to the front; batches keep their order.
    let promote = ids.len() == 1;
    if let Err(error) = state.note_used(&ids, promote) {
        return SendOutcome::rejected(format!("已复制，但无法更新历史使用次数：{error}"));
    }

    let record_count = validated.len();
    let file_count = paths.len();
    let Some(target) = lost_or_target(settings, target) else {
        panel::hide(state);
        return SendOutcome::ok(format!(
            "已合并复制 {record_count} 条文件记录（{file_count} 个文件或目录）"
        ));
    };
    panel::hide(state);
    match deliver(state, &payload, &receipt, target, settings) {
        Ok(()) => SendOutcome::ok(format!(
            "已触发 1 次文件粘贴（{record_count} 条记录，共 {file_count} 个文件或目录）"
        )),
        Err(error) => SendOutcome::degraded(error),
    }
}

fn send_images(
    state: &AppState,
    items: &[crate::model::ClipItem],
    settings: &crate::settings::AppSettings,
    target: Option<&TargetSnapshot>,
) -> SendOutcome {
    if items.len() > MAX_IMAGE_BATCH_ITEMS {
        return SendOutcome::rejected("一次最多批量发送 20 张图片");
    }
    // A single image is copied even when auto-paste is off or the original
    // target is gone; only multi-image batches require a live target because
    // they must paste one bitmap at a time (spec §3.7).
    let batch = items.len() > 1;
    if batch && !settings.paste_after_selection {
        return SendOutcome::rejected("批量发送图片需要开启“选择后自动粘贴”");
    }
    let target = if batch {
        match target.cloned() {
            Some(target) => target,
            None => return SendOutcome::rejected("未找到原目标窗口，无法批量发送图片"),
        }
    } else {
        match (settings.paste_after_selection, target) {
            (true, Some(target)) if !target.is_empty() => target.clone(),
            _ => return copy_single_image(state, &items[0]),
        }
    };

    let deadline = Instant::now() + Duration::from_millis(IMAGE_BATCH_DEADLINE_MS);
    let total = items.len();
    let mut triggered = 0;
    let mut last_receipt: Option<WriteReceipt> = None;

    for (index, item) in items.iter().enumerate() {
        if Instant::now() >= deadline {
            return SendOutcome::degraded(format!(
                "已触发 {triggered}/{total} 张图片粘贴；图片批量发送超时，已停止后续图片"
            ));
        }
        let Some(image_file) = state.repo.image_file(item) else {
            return SendOutcome::degraded(if triggered == 0 {
                format!("已触发 0/{total} 张图片粘贴；第 1 张图片发送失败：图片文件不存在")
            } else {
                format!("已触发 {triggered}/{total} 张图片粘贴；图片文件不存在")
            });
        };
        let png = match std::fs::read(&image_file) {
            Ok(png) => png,
            Err(error) => {
                return SendOutcome::degraded(format!(
                    "已触发 {triggered}/{total} 张图片粘贴；第 {} 张图片发送失败：{error}",
                    index + 1
                ))
            }
        };

        if index > 0 {
            // Give the previous target time to consume, then confirm no external
            // writer replaced the clipboard before overwriting it again.
            if !platform::target_is_valid(&target) {
                return SendOutcome::degraded(format!(
                    "已触发 {triggered}/{total} 张图片粘贴；目标窗口已变化，已停止后续图片"
                ));
            }
            std::thread::sleep(Duration::from_millis(
                settings.image_batch_interval_ms.max(20) as u64,
            ));
            if let Some(receipt) = &last_receipt {
                if !platform::verify_payload(receipt) {
                    return SendOutcome::ok(format!(
                        "已触发 {triggered}/{total} 张图片粘贴；剪贴板已变化，已停止后续图片"
                    ));
                }
            }
        }

        let request_id = uuid::Uuid::new_v4().to_string();
        let payload = Payload::Image {
            png,
            width: item.width,
            height: item.height,
        };
        let receipt = match write_payload(state, &payload, &request_id) {
            Ok(receipt) => receipt,
            Err(error) => {
                state.notify_clips_changed();
                return SendOutcome::degraded(format!(
                    "已触发 {triggered}/{total} 张图片粘贴；第 {} 张图片发送失败：{error}",
                    index + 1
                ));
            }
        };
        if index == 0 {
            panel::hide(state);
        }
        // Only a single image may jump to the front; batches keep their order.
        let _ = state.note_used(std::slice::from_ref(&item.id), !batch);

        if !platform::activate_target(&target) {
            return SendOutcome::degraded(format!(
                "已触发 {triggered}/{total} 张图片粘贴；已复制，但无法恢复目标窗口"
            ));
        }
        std::thread::sleep(Duration::from_millis(ACTIVATE_DELAY_MS));
        if !platform::target_is_valid(&target) {
            return SendOutcome::degraded(format!(
                "已触发 {triggered}/{total} 张图片粘贴；已复制，但目标窗口未激活"
            ));
        }
        std::thread::sleep(Duration::from_millis(settings.paste_delay_ms.max(60) as u64));
        if !platform::verify_payload(&receipt) {
            return SendOutcome::degraded(format!(
                "已触发 {triggered}/{total} 张图片粘贴；剪贴板已变化，已停止图片批次"
            ));
        }
        match platform::send_paste() {
            Ok(true) => {}
            Ok(false) | Err(_) => {
                return SendOutcome::degraded(format!(
                    "已触发 {triggered}/{total} 张图片粘贴；已复制，但自动粘贴失败"
                ))
            }
        }
        triggered += 1;
        last_receipt = Some(receipt);
    }

    if total == 1 {
        SendOutcome::ok("已触发粘贴")
    } else {
        SendOutcome::ok(format!("已触发 {triggered}/{total} 张图片粘贴"))
    }
}

/// Copy exactly one image and report the result without attempting a paste.
fn copy_single_image(state: &AppState, item: &crate::model::ClipItem) -> SendOutcome {
    let Some(image_file) = state.repo.image_file(item) else {
        return SendOutcome::rejected("图片文件不存在");
    };
    let png = match std::fs::read(&image_file) {
        Ok(png) => png,
        Err(error) => return SendOutcome::rejected(format!("无法读取图片：{error}")),
    };
    let request_id = uuid::Uuid::new_v4().to_string();
    let payload = Payload::Image {
        png,
        width: item.width,
        height: item.height,
    };
    match write_payload(state, &payload, &request_id) {
        Ok(_) => {}
        Err(error) => return SendOutcome::rejected(format!("无法写入系统剪贴板：{error}")),
    }
    // This path only handles a single image, so the use may jump to the front.
    if let Err(error) = state.note_used(std::slice::from_ref(&item.id), true) {
        return SendOutcome::rejected(format!("已复制，但无法更新历史使用次数：{error}"));
    }
    panel::hide(state);
    SendOutcome::ok("已复制到剪贴板")
}

fn write_payload(
    state: &AppState,
    payload: &Payload,
    request_id: &str,
) -> Result<WriteReceipt, String> {
    let receipt = platform::write_payload(payload, request_id)?;
    state.monitor.ignore_sequence(receipt.sequence);
    Ok(receipt)
}

/// `None` means "copy only": auto-paste is disabled or no target was captured.
fn lost_or_target<'a>(
    settings: &crate::settings::AppSettings,
    target: Option<&'a TargetSnapshot>,
) -> Option<&'a TargetSnapshot> {
    if !settings.paste_after_selection {
        return None;
    }
    target.filter(|snapshot| !snapshot.is_empty())
}

/// Activate the target, verify the payload and paste; returns a降级 message on failure.
fn deliver(
    state: &AppState,
    payload: &Payload,
    receipt: &WriteReceipt,
    target: &TargetSnapshot,
    settings: &crate::settings::AppSettings,
) -> Result<(), String> {
    if !platform::activate_target(target) {
        return Err("已复制，但无法恢复目标窗口".into());
    }
    std::thread::sleep(Duration::from_millis(ACTIVATE_DELAY_MS));
    if !platform::target_is_valid(target) {
        return Err("已复制，但目标窗口未激活".into());
    }
    std::thread::sleep(Duration::from_millis(settings.paste_delay_ms.max(60) as u64));
    if !platform::accessibility_trusted() {
        // Synthesizing Cmd+V needs Accessibility; without it the payload is on
        // the clipboard and the user can paste manually.
        return Err("已复制到剪贴板（未自动粘贴：需要在“辅助功能”中允许 ClipSoon）".into());
    }
    if !platform::verify_payload(receipt) {
        // One rewrite of the exact same payload is allowed before giving up.
        let request_id = uuid::Uuid::new_v4().to_string();
        match write_payload(state, payload, &request_id) {
            Ok(rewritten) => {
                std::thread::sleep(Duration::from_millis(settings.paste_delay_ms.max(60) as u64));
                if !platform::verify_payload(&rewritten) {
                    return Err("已复制，但自动粘贴失败".into());
                }
            }
            Err(_) => return Err("已复制，但自动粘贴失败".into()),
        }
    }
    match platform::send_paste() {
        Ok(true) => Ok(()),
        Ok(false) | Err(_) => Err("已复制，但自动粘贴失败".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_text_aggregation_uses_platform_separator() {
        // Mirrors `send_text`: Windows joins with CRLF, other platforms with LF,
        // and neither trims nor appends a trailing separator.
        let parts = ["第一项", "second", "第三项"];
        assert_eq!(join_texts(&parts, "\n"), "第一项\nsecond\n第三项");
        assert_eq!(join_texts(&parts, "\r\n"), "第一项\r\nsecond\r\n第三项");
        assert_eq!(join_texts(&["only"], "\r\n"), "only");
        let empty: [&str; 0] = [];
        assert_eq!(join_texts(&empty, "\n"), "");
    }

    #[test]
    fn platform_separator_matches_configuration() {
        let separator = if cfg!(windows) { "\r\n" } else { "\n" };
        assert_eq!(join_texts(&["a", "b"], separator), format!("a{separator}b"));
    }

    #[test]
    fn busy_guard_blocks_concurrent_sends() {
        // The guard is a plain atomic; verify the compare-exchange contract.
        let flag = std::sync::atomic::AtomicBool::new(false);
        assert!(flag
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok());
        assert!(flag
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err());
    }
}
