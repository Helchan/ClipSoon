//! SQLite history repository, schema-compatible with existing ClipSoon data.

use crate::model::{now_seconds, ClipItem, ClipKind};
use rusqlite::{params, Connection, OptionalExtension, Row};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Leading rows that count as "already near the top" after a single use.
///
/// A used item outside this window joins the front instead, so the common
/// follow-up visit does not require scrolling.
pub const USE_PROMOTION_WINDOW: usize = 10;

pub struct HistoryRepository {
    data_dir: PathBuf,
    image_dir: PathBuf,
    connection: Mutex<Connection>,
}

/// A file row re-read from the database, carrying the revision it was probed at.
#[derive(Clone, Debug)]
pub struct ValidatedFileItem {
    pub item: ClipItem,
    pub revision: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileItemClaimStatus {
    Missing,
    Refreshed,
    Accepted,
}

#[derive(Clone, Debug)]
pub struct FileItemClaim {
    pub status: FileItemClaimStatus,
    pub item: Option<ClipItem>,
}

impl HistoryRepository {
    pub fn new(data_dir: PathBuf) -> Result<Self, String> {
        let image_dir = data_dir.join("images");
        std::fs::create_dir_all(&data_dir).map_err(|error| format!("无法创建数据目录：{error}"))?;
        std::fs::create_dir_all(&image_dir)
            .map_err(|error| format!("无法创建图片目录：{error}"))?;
        let connection = Connection::open(data_dir.join("history.sqlite3"))
            .map_err(|error| format!("无法打开历史数据库：{error}"))?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(|error| format!("无法启用 WAL：{error}"))?;
        connection
            .pragma_update(None, "synchronous", "NORMAL")
            .map_err(|error| format!("无法配置同步模式：{error}"))?;
        connection
            .busy_timeout(std::time::Duration::from_secs(10))
            .map_err(|error| format!("无法配置数据库超时：{error}"))?;
        let repository = Self {
            data_dir,
            image_dir,
            connection: Mutex::new(connection),
        };
        repository.create_schema()?;
        repository.remove_orphan_images();
        Ok(repository)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn image_dir(&self) -> &Path {
        &self.image_dir
    }

    fn create_schema(&self) -> Result<(), String> {
        let connection = self.connection.lock().map_err(lock_error)?;
        connection
            .execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS clips (
                    id TEXT PRIMARY KEY,
                    kind TEXT NOT NULL,
                    content_hash TEXT NOT NULL UNIQUE,
                    text_content TEXT NOT NULL DEFAULT '',
                    file_paths TEXT NOT NULL DEFAULT '[]',
                    image_name TEXT NOT NULL DEFAULT '',
                    mime_type TEXT NOT NULL DEFAULT '',
                    width INTEGER NOT NULL DEFAULT 0,
                    height INTEGER NOT NULL DEFAULT 0,
                    byte_size INTEGER NOT NULL DEFAULT 0,
                    source_app TEXT NOT NULL DEFAULT '',
                    created_at REAL NOT NULL,
                    updated_at REAL NOT NULL,
                    favorite INTEGER NOT NULL DEFAULT 0,
                    use_count INTEGER NOT NULL DEFAULT 0,
                    last_used_at REAL NOT NULL DEFAULT 0,
                    revision INTEGER NOT NULL DEFAULT 0
                );
                "#,
            )
            .map_err(|error| format!("无法创建数据表：{error}"))?;
        let mut columns: HashSet<String> = HashSet::new();
        {
            let mut statement = connection
                .prepare("PRAGMA table_info(clips)")
                .map_err(|error| format!("无法读取表结构：{error}"))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(1))
                .map_err(|error| format!("无法读取表结构：{error}"))?;
            for row in rows {
                columns.insert(row.map_err(|error| format!("无法读取列名：{error}"))?);
            }
        }
        if !columns.contains("favorite") {
            connection
                .execute(
                    "ALTER TABLE clips ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|error| format!("无法迁移 favorite 列：{error}"))?;
        }
        if !columns.contains("revision") {
            connection
                .execute(
                    "ALTER TABLE clips ADD COLUMN revision INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|error| format!("无法迁移 revision 列：{error}"))?;
        }
        connection
            .execute_batch(
                r#"
                CREATE INDEX IF NOT EXISTS idx_clips_recent
                    ON clips(updated_at DESC, created_at DESC);
                CREATE INDEX IF NOT EXISTS idx_clips_kind ON clips(kind);
                DROP INDEX IF EXISTS idx_clips_favorites_recent;
                CREATE INDEX IF NOT EXISTS idx_clips_favorites_recent
                    ON clips(favorite DESC, updated_at DESC, created_at DESC);
                "#,
            )
            .map_err(|error| format!("无法创建索引：{error}"))?;
        Ok(())
    }

    pub fn list_items(&self, limit: Option<usize>) -> Result<Vec<ClipItem>, String> {
        let connection = self.connection.lock().map_err(lock_error)?;
        // One order feeds every tab; `id DESC` makes rank checks deterministic
        // when two rows share the same second.
        let mut sql =
            String::from("SELECT * FROM clips ORDER BY updated_at DESC, created_at DESC, id DESC");
        if limit.is_some() {
            sql.push_str(" LIMIT ?1");
        }
        let mut statement = connection
            .prepare(&sql)
            .map_err(|error| format!("无法查询历史：{error}"))?;
        let map = |row: &Row<'_>| self.row_to_item(row);
        let items = match limit {
            Some(limit) => statement
                .query_map(params![limit as i64], map)
                .map_err(|error| format!("无法查询历史：{error}"))?
                .collect::<Result<Vec<_>, _>>(),
            None => statement
                .query_map([], map)
                .map_err(|error| format!("无法查询历史：{error}"))?
                .collect::<Result<Vec<_>, _>>(),
        };
        items.map_err(|error| format!("无法读取历史：{error}"))
    }

    pub fn get(&self, item_id: &str) -> Result<Option<ClipItem>, String> {
        let connection = self.connection.lock().map_err(lock_error)?;
        let item = connection
            .query_row(
                "SELECT * FROM clips WHERE id = ?1",
                params![item_id],
                |row| self.row_to_item(row),
            )
            .optional()
            .map_err(|error| format!("无法读取历史项：{error}"))?;
        Ok(item)
    }

    pub fn add_text(&self, text: &str, source_app: &str) -> Result<ClipItem, String> {
        if text.is_empty() {
            return Err("空文本不会写入历史".into());
        }
        let payload = text.as_bytes();
        let digest = digest(ClipKind::Text, payload);
        self.upsert(UpsertRequest {
            kind: ClipKind::Text,
            content_hash: digest,
            text,
            files: &[],
            image_name: "",
            mime_type: "text/plain",
            width: 0,
            height: 0,
            byte_size: payload.len() as i64,
            source_app,
        })
    }

    pub fn add_files(&self, paths: &[String], source_app: &str) -> Result<ClipItem, String> {
        let normalized: Vec<String> = paths
            .iter()
            .filter(|path| !path.is_empty())
            .map(|path| absolute_path(path))
            .collect();
        if normalized.is_empty() {
            return Err("至少需要一个文件路径".into());
        }
        let identity: Vec<String> = normalized
            .iter()
            .map(|path| normalized_identity(path))
            .collect();
        let payload =
            serde_json::to_vec(&identity).map_err(|error| format!("无法序列化路径：{error}"))?;
        let byte_size: i64 = normalized
            .iter()
            .map(|path| {
                std::fs::metadata(path)
                    .map(|metadata| {
                        if metadata.is_file() {
                            metadata.len() as i64
                        } else {
                            0
                        }
                    })
                    .unwrap_or(0)
            })
            .sum();
        let digest = digest(ClipKind::Files, &payload);
        self.upsert(UpsertRequest {
            kind: ClipKind::Files,
            content_hash: digest,
            text: "",
            files: &normalized,
            image_name: "",
            mime_type: "text/uri-list",
            width: 0,
            height: 0,
            byte_size,
            source_app,
        })
    }

    pub fn add_image(
        &self,
        png: &[u8],
        width: i64,
        height: i64,
        source_app: &str,
    ) -> Result<ClipItem, String> {
        if png.is_empty() {
            return Err("空图片不会写入历史".into());
        }
        let digest = digest(ClipKind::Image, png);
        let image_name = format!("{}.png", digest.trim_start_matches("image:"));
        let destination = self.image_dir.join(&image_name);
        let temporary =
            self.image_dir
                .join(format!(".{}.{}.tmp", image_name, uuid::Uuid::new_v4()));
        let created = !destination.exists();
        if created {
            std::fs::write(&temporary, png).map_err(|error| format!("无法写入图片：{error}"))?;
        }
        let result = self.upsert(UpsertRequest {
            kind: ClipKind::Image,
            content_hash: digest,
            text: "",
            files: &[],
            image_name: &image_name,
            mime_type: "image/png",
            width: width.max(0),
            height: height.max(0),
            byte_size: png.len() as i64,
            source_app,
        });
        match &result {
            Ok(_) => {
                if created {
                    std::fs::rename(&temporary, &destination)
                        .map_err(|error| format!("无法保存图片：{error}"))?;
                }
            }
            Err(_) => {
                if created {
                    let _ = std::fs::remove_file(&temporary);
                }
            }
        }
        let _ = std::fs::remove_file(&temporary);
        result
    }

    fn upsert(&self, request: UpsertRequest<'_>) -> Result<ClipItem, String> {
        let now = now_seconds();
        let fresh_id = uuid::Uuid::new_v4().to_string();
        let file_paths = serde_json::to_string(request.files)
            .map_err(|error| format!("无法序列化文件列表：{error}"))?;
        let item_id = {
            let connection = self.connection.lock().map_err(lock_error)?;
            let existing: Option<String> = connection
                .query_row(
                    "SELECT id FROM clips WHERE content_hash = ?1",
                    params![request.content_hash.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|error| format!("无法查询重复项：{error}"))?;
            match existing {
                Some(item_id) => {
                    connection
                        .execute(
                            r#"
                            UPDATE clips
                            SET updated_at = ?1, source_app = ?2, text_content = ?3, file_paths = ?4,
                                image_name = ?5, mime_type = ?6, width = ?7, height = ?8,
                                byte_size = ?9, revision = revision + 1
                            WHERE id = ?10
                            "#,
                            params![
                                now,
                                request.source_app,
                                request.text,
                                file_paths,
                                request.image_name,
                                request.mime_type,
                                request.width,
                                request.height,
                                request.byte_size,
                                item_id
                            ],
                        )
                        .map_err(|error| format!("无法更新历史项：{error}"))?;
                    item_id
                }
                None => {
                    connection
                        .execute(
                            r#"
                            INSERT INTO clips (
                                id, kind, content_hash, text_content, file_paths, image_name,
                                mime_type, width, height, byte_size, source_app, created_at, updated_at
                            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                            "#,
                            params![
                                fresh_id,
                                request.kind.as_str(),
                                request.content_hash.as_str(),
                                request.text,
                                file_paths,
                                request.image_name,
                                request.mime_type,
                                request.width,
                                request.height,
                                request.byte_size,
                                request.source_app,
                                now,
                                now
                            ],
                        )
                        .map_err(|error| format!("无法写入历史项：{error}"))?;
                    fresh_id
                }
            }
        };
        self.get(&item_id)?
            .ok_or_else(|| "写入的历史项无法读取".to_string())
    }

    pub fn mark_used(&self, item_id: &str) -> Result<(), String> {
        self.mark_used_many(&[item_id.to_string()])
    }

    pub fn mark_used_many(&self, item_ids: &[String]) -> Result<(), String> {
        let unique: Vec<&String> = dedupe(item_ids).collect();
        if unique.is_empty() {
            return Ok(());
        }
        let now = now_seconds();
        let mut connection = self.connection.lock().map_err(lock_error)?;
        let transaction = connection
            .transaction()
            .map_err(|error| format!("无法开始事务：{error}"))?;
        {
            let mut statement = transaction
                .prepare(
                    "UPDATE clips SET use_count = use_count + 1, last_used_at = ?1, revision = revision + 1 WHERE id = ?2",
                )
                .map_err(|error| format!("无法准备更新：{error}"))?;
            for item_id in unique {
                statement
                    .execute(params![now, item_id])
                    .map_err(|error| format!("无法更新使用次数：{error}"))?;
            }
        }
        transaction
            .commit()
            .map_err(|error| format!("无法提交更新：{error}"))
    }

    /// Lifts a single used item to the front unless it already sits inside the
    /// first `window` rows.
    ///
    /// Every tab shares one order (`updated_at DESC, created_at DESC, id DESC`),
    /// so refreshing `updated_at` puts the item first in "全部", "收藏" and its
    /// own kind tab at once. Later captures push it down again, which keeps this
    /// a recency bump instead of a permanent pin.
    pub fn promote_if_outside_window(&self, item_id: &str, window: usize) -> Result<bool, String> {
        if window == 0 {
            return Ok(false);
        }
        let connection = self.connection.lock().map_err(lock_error)?;
        let top: Vec<String> = {
            let mut statement = connection
                .prepare(
                    "SELECT id FROM clips ORDER BY updated_at DESC, created_at DESC, id DESC LIMIT ?1",
                )
                .map_err(|error| format!("无法查询历史顺序：{error}"))?;
            let rows = statement
                .query_map(params![window as i64], |row| row.get::<_, String>(0))
                .map_err(|error| format!("无法查询历史顺序：{error}"))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("无法读取历史顺序：{error}"))?;
            rows
        };
        if top.iter().any(|id| id == item_id) {
            return Ok(false);
        }
        let newest: f64 = connection
            .query_row(
                "SELECT COALESCE(MAX(updated_at), 0) FROM clips",
                [],
                |row| row.get(0),
            )
            .map_err(|error| format!("无法读取最近更新时间：{error}"))?;
        let now = now_seconds();
        // A use inside the same instant as the newest row must still sort first.
        let bumped = if now > newest { now } else { newest + 0.001 };
        let updated = connection
            .execute(
                "UPDATE clips SET updated_at = ?1, revision = revision + 1 WHERE id = ?2",
                params![bumped, item_id],
            )
            .map_err(|error| format!("无法更新置顶时间：{error}"))?;
        Ok(updated > 0)
    }

    pub fn set_favorite(&self, item_id: &str, favorite: bool) -> Result<(), String> {
        let connection = self.connection.lock().map_err(lock_error)?;
        connection
            .execute(
                "UPDATE clips SET favorite = ?1, revision = revision + 1 WHERE id = ?2",
                params![i64::from(favorite), item_id],
            )
            .map_err(|error| format!("无法更新收藏状态：{error}"))?;
        Ok(())
    }

    pub fn set_favorite_many(&self, item_ids: &[String], favorite: bool) -> Result<(), String> {
        let unique: Vec<&String> = dedupe(item_ids).collect();
        let mut connection = self.connection.lock().map_err(lock_error)?;
        let transaction = connection
            .transaction()
            .map_err(|error| format!("无法开始事务：{error}"))?;
        {
            let mut statement = transaction
                .prepare("UPDATE clips SET favorite = ?1, revision = revision + 1 WHERE id = ?2")
                .map_err(|error| format!("无法准备更新：{error}"))?;
            for item_id in unique {
                statement
                    .execute(params![i64::from(favorite), item_id])
                    .map_err(|error| format!("无法更新收藏状态：{error}"))?;
            }
        }
        transaction
            .commit()
            .map_err(|error| format!("无法提交更新：{error}"))
    }

    pub fn delete(&self, item_id: &str) -> Result<bool, String> {
        Ok(self.delete_many(&[item_id.to_string()])? == 1)
    }

    pub fn delete_many(&self, item_ids: &[String]) -> Result<usize, String> {
        let unique: Vec<&String> = dedupe(item_ids).collect();
        if unique.is_empty() {
            return Ok(0);
        }
        let placeholders = vec!["?"; unique.len()].join(",");
        let image_names: Vec<String> = {
            let connection = self.connection.lock().map_err(lock_error)?;
            let mut statement = connection
                .prepare(&format!(
                    "SELECT image_name FROM clips WHERE id IN ({placeholders})"
                ))
                .map_err(|error| format!("无法查询图片：{error}"))?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(unique.iter()), |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|error| format!("无法查询图片：{error}"))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("无法读取图片名：{error}"))?
                .into_iter()
                .filter(|name| !name.is_empty())
                .collect()
        };
        let deleted = {
            let connection = self.connection.lock().map_err(lock_error)?;
            connection
                .execute(
                    &format!("DELETE FROM clips WHERE id IN ({placeholders})"),
                    rusqlite::params_from_iter(unique.iter()),
                )
                .map_err(|error| format!("无法删除历史：{error}"))?
        };
        for image_name in image_names {
            self.delete_image_if_orphan(&image_name);
        }
        Ok(deleted)
    }

    pub fn prune_missing_file_items(
        &self,
        item_ids: Option<&[String]>,
    ) -> Result<Vec<String>, String> {
        let selected: Option<Vec<String>> = item_ids.map(|ids| dedupe(ids).cloned().collect());
        if selected.as_deref() == Some(&[]) {
            return Ok(Vec::new());
        }
        let rows: Vec<(String, String, i64)> = {
            let connection = self.connection.lock().map_err(lock_error)?;
            let mut sql =
                String::from("SELECT id, file_paths, revision FROM clips WHERE kind = ?1");
            if selected.is_some() {
                sql.push_str(" AND id IN (");
                sql.push_str(&vec!["?"; selected.as_ref().map(Vec::len).unwrap_or(0)].join(","));
                sql.push(')');
            }
            sql.push_str(" ORDER BY favorite DESC, updated_at DESC, created_at DESC");
            let mut statement = connection
                .prepare(&sql)
                .map_err(|error| format!("无法查询文件项：{error}"))?;
            let kind_value = ClipKind::Files.as_str();
            let mut values: Vec<&dyn rusqlite::ToSql> = vec![&kind_value];
            if let Some(selected) = &selected {
                for id in selected {
                    values.push(id);
                }
            }
            let mapped = statement
                .query_map(rusqlite::params_from_iter(values), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .map_err(|error| format!("无法查询文件项：{error}"))?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| format!("无法读取文件项：{error}"))?
        };

        let mut missing: Vec<(String, i64)> = Vec::new();
        for (id, file_paths, revision) in rows {
            let Some(paths) = stored_file_paths(&file_paths) else {
                continue;
            };
            if paths
                .iter()
                .any(|path| file_path_is_definitively_missing(path))
            {
                missing.push((id, revision));
            }
        }
        if missing.is_empty() {
            return Ok(Vec::new());
        }

        let mut deleted = Vec::new();
        {
            let connection = self.connection.lock().map_err(lock_error)?;
            for (id, revision) in missing {
                let count = connection
                    .execute(
                        "DELETE FROM clips WHERE id = ?1 AND kind = ?2 AND revision = ?3",
                        params![id, ClipKind::Files.as_str(), revision],
                    )
                    .map_err(|error| format!("无法删除失效文件项：{error}"))?;
                if count > 0 {
                    deleted.push(id);
                }
            }
        }
        Ok(deleted)
    }

    pub fn validate_file_item(&self, item_id: &str) -> Result<Option<ValidatedFileItem>, String> {
        // A revision compare-and-swap prevents an old filesystem probe from
        // deleting a row refreshed by a concurrent clipboard capture.
        for _attempt in 0..8 {
            let row: Option<(String, i64)> = {
                let connection = self.connection.lock().map_err(lock_error)?;
                connection
                    .query_row(
                        "SELECT file_paths, revision FROM clips WHERE id = ?1 AND kind = ?2",
                        params![item_id, ClipKind::Files.as_str()],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
                    )
                    .optional()
                    .map_err(|error| format!("无法读取文件项：{error}"))?
            };
            let Some((file_paths, revision)) = row else {
                return Ok(None);
            };
            let Some(paths) = stored_file_paths(&file_paths) else {
                return Ok(None);
            };
            let missing = paths
                .iter()
                .any(|path| file_path_is_definitively_missing(path));

            let connection = self.connection.lock().map_err(lock_error)?;
            let current: Option<(i64, ClipItem)> = connection
                .query_row(
                    "SELECT * FROM clips WHERE id = ?1 AND kind = ?2",
                    params![item_id, ClipKind::Files.as_str()],
                    |row| Ok((row.get::<_, i64>("revision")?, self.row_to_item(row)?)),
                )
                .optional()
                .map_err(|error| format!("无法读取文件项：{error}"))?;
            let Some((current_revision, item)) = current else {
                return Ok(None);
            };
            if current_revision != revision {
                continue;
            }
            if missing {
                let count = connection
                    .execute(
                        "DELETE FROM clips WHERE id = ?1 AND kind = ?2 AND revision = ?3",
                        params![item_id, ClipKind::Files.as_str(), revision],
                    )
                    .map_err(|error| format!("无法删除失效文件项：{error}"))?;
                if count > 0 {
                    return Ok(None);
                }
                continue;
            }
            return Ok(Some(ValidatedFileItem { item, revision }));
        }
        // Continuous mutation is not a safe basis for emitting a file payload.
        Ok(None)
    }

    pub fn claim_validated_file_item(
        &self,
        validated: &ValidatedFileItem,
    ) -> Result<FileItemClaim, String> {
        let connection = self.connection.lock().map_err(lock_error)?;
        let current: Option<(i64, ClipItem)> = connection
            .query_row(
                "SELECT * FROM clips WHERE id = ?1 AND kind = ?2",
                params![validated.item.id, ClipKind::Files.as_str()],
                |row| Ok((row.get::<_, i64>("revision")?, self.row_to_item(row)?)),
            )
            .optional()
            .map_err(|error| format!("无法读取文件项：{error}"))?;
        let Some((revision, item)) = current else {
            return Ok(FileItemClaim {
                status: FileItemClaimStatus::Missing,
                item: None,
            });
        };
        Ok(FileItemClaim {
            status: if revision != validated.revision {
                FileItemClaimStatus::Refreshed
            } else {
                FileItemClaimStatus::Accepted
            },
            item: Some(item),
        })
    }

    /// Capacity and retention cleanup; favorites are always preserved.
    pub fn cleanup(&self, max_items: i64, retention_days: i64) -> Result<usize, String> {
        let max_items = max_items.max(1);
        let retention_days = retention_days.max(0);
        let mut remove_ids: Vec<String> = Vec::new();
        {
            let connection = self.connection.lock().map_err(lock_error)?;
            if retention_days > 0 {
                let cutoff = now_seconds() - retention_days as f64 * 86_400.0;
                let mut statement = connection
                    .prepare("SELECT id FROM clips WHERE favorite = 0 AND updated_at < ?1")
                    .map_err(|error| format!("无法查询过期历史：{error}"))?;
                let rows = statement
                    .query_map(params![cutoff], |row| row.get::<_, String>(0))
                    .map_err(|error| format!("无法查询过期历史：{error}"))?;
                for row in rows {
                    remove_ids.push(row.map_err(|error| format!("无法读取过期项：{error}"))?);
                }
            }
            let favorite_count: i64 = connection
                .query_row("SELECT COUNT(*) FROM clips WHERE favorite = 1", [], |row| {
                    row.get(0)
                })
                .map_err(|error| format!("无法统计收藏：{error}"))?;
            let allowed_non_favorites = (max_items - favorite_count).max(0);
            let mut statement = connection
                .prepare("SELECT id FROM clips WHERE favorite = 0 ORDER BY updated_at DESC")
                .map_err(|error| format!("无法查询历史：{error}"))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| format!("无法查询历史：{error}"))?;
            let excluded: HashSet<String> = remove_ids.iter().cloned().collect();
            let mut kept = 0;
            for row in rows {
                let id = row.map_err(|error| format!("无法读取历史项：{error}"))?;
                if excluded.contains(&id) {
                    continue;
                }
                if kept < allowed_non_favorites {
                    kept += 1;
                } else {
                    remove_ids.push(id);
                }
            }
        }
        let mut deleted = 0;
        for id in dedupe(&remove_ids) {
            deleted += usize::from(self.delete(id)?);
        }
        Ok(deleted)
    }

    pub fn clear_non_favorites(&self) -> Result<usize, String> {
        let ids: Vec<String> = self
            .list_items(None)?
            .into_iter()
            .filter(|item| !item.is_favorite)
            .map(|item| item.id)
            .collect();
        self.delete_many(&ids)
    }

    pub fn clear_favorites(&self) -> Result<usize, String> {
        let ids: Vec<String> = self
            .list_items(None)?
            .into_iter()
            .filter(|item| item.is_favorite)
            .map(|item| item.id)
            .collect();
        self.delete_many(&ids)
    }

    pub fn clear_all(&self) -> Result<usize, String> {
        let ids: Vec<String> = self
            .list_items(None)?
            .into_iter()
            .map(|item| item.id)
            .collect();
        self.delete_many(&ids)
    }

    pub fn clear_kind(&self, kind: ClipKind) -> Result<usize, String> {
        let ids: Vec<String> = self
            .list_items(None)?
            .into_iter()
            .filter(|item| item.kind == kind)
            .map(|item| item.id)
            .collect();
        self.delete_many(&ids)
    }

    /// Image file for a stored item, if it still exists.
    pub fn image_file(&self, item: &ClipItem) -> Option<PathBuf> {
        let path = PathBuf::from(&item.image_path);
        path.is_file().then_some(path)
    }

    fn delete_image_if_orphan(&self, image_name: &str) {
        let in_use = {
            let Ok(connection) = self.connection.lock() else {
                return;
            };
            connection
                .query_row(
                    "SELECT 1 FROM clips WHERE image_name = ?1 LIMIT 1",
                    params![image_name],
                    |_| Ok(()),
                )
                .optional()
                .ok()
                .flatten()
                .is_some()
        };
        if !in_use {
            let _ = std::fs::remove_file(self.image_dir.join(image_name));
        }
    }

    fn remove_orphan_images(&self) {
        let names: HashSet<String> = {
            let Ok(connection) = self.connection.lock() else {
                return;
            };
            let mapped = connection.prepare("SELECT image_name FROM clips WHERE image_name != ''");
            let Ok(mut statement) = mapped else {
                return;
            };
            let rows = statement.query_map([], |row| row.get::<_, String>(0));
            let Ok(rows) = rows else {
                return;
            };
            rows.filter_map(Result::ok).collect()
        };
        let Ok(entries) = std::fs::read_dir(&self.image_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let temporary = name.starts_with('.') && name.ends_with(".tmp");
            let orphan_png = name.ends_with(".png") && !names.contains(&name);
            if temporary || orphan_png {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    fn row_to_item(&self, row: &Row<'_>) -> rusqlite::Result<ClipItem> {
        let image_name: String = row.get("image_name")?;
        let kind: String = row.get("kind")?;
        let file_paths: String = row.get("file_paths")?;
        let mut item = ClipItem {
            id: row.get("id")?,
            kind: kind.parse().unwrap_or(ClipKind::Text),
            content_hash: row.get("content_hash")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            text: row.get("text_content")?,
            files: stored_file_paths(&file_paths).unwrap_or_default(),
            image_path: if image_name.is_empty() {
                String::new()
            } else {
                self.image_dir
                    .join(&image_name)
                    .to_string_lossy()
                    .to_string()
            },
            mime_type: row.get("mime_type")?,
            width: row.get("width")?,
            height: row.get("height")?,
            byte_size: row.get("byte_size")?,
            source_app: row.get("source_app")?,
            is_favorite: row.get::<_, i64>("favorite")? != 0,
            use_count: row.get("use_count")?,
            last_used_at: row.get("last_used_at")?,
            revision: row.get("revision")?,
            title: String::new(),
            detail: String::new(),
        };
        item.refresh_display();
        Ok(item)
    }
}

struct UpsertRequest<'a> {
    kind: ClipKind,
    content_hash: String,
    text: &'a str,
    files: &'a [String],
    image_name: &'a str,
    mime_type: &'a str,
    width: i64,
    height: i64,
    byte_size: i64,
    source_app: &'a str,
}

fn lock_error<T>(_error: T) -> String {
    "历史数据库正忙".to_string()
}

fn digest(kind: ClipKind, payload: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(payload);
    format!("{}:{}", kind.as_str(), hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn dedupe(ids: &[String]) -> impl Iterator<Item = &String> {
    let mut seen = HashSet::new();
    ids.iter().filter(move |id| seen.insert(id.as_str()))
}

fn stored_file_paths(payload: &str) -> Option<Vec<String>> {
    let paths: Vec<String> = serde_json::from_str(payload).ok()?;
    if paths.is_empty() {
        return None;
    }
    Some(paths)
}

/// Expand `~` and make the path absolute, keeping symlinks untouched.
pub fn absolute_path(path: &str) -> String {
    let expanded = if let Some(rest) = path.strip_prefix("~/") {
        match home_dir() {
            Some(home) => format!("{}/{}", home, rest),
            None => path.to_string(),
        }
    } else if path == "~" {
        home_dir().unwrap_or_else(|| path.to_string())
    } else {
        path.to_string()
    };
    match std::path::absolute(Path::new(&expanded)) {
        Ok(absolute) => absolute.to_string_lossy().to_string(),
        Err(_) => expanded,
    }
}

fn home_dir() -> Option<String> {
    std::env::var_os("HOME")
        .map(|value| value.to_string_lossy().to_string())
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|value| value.to_string_lossy().to_string())
        })
}

/// Path identity used for file-list hashing (case-insensitive on Windows).
pub fn normalized_identity(path: &str) -> String {
    let mut value = path.to_string();
    if cfg!(windows) {
        value = value.replace('/', "\\").to_lowercase();
    }
    let mut parts: Vec<&str> = Vec::new();
    let mut prefix = String::new();
    let mut rest = value.as_str();
    if cfg!(windows) {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' {
            prefix = rest[..2].to_string();
            rest = &rest[2..];
        }
    }
    let mut leading_slash = false;
    for part in rest.split(['/', '\\']) {
        match part {
            "" => {
                if parts.is_empty() && !prefix.is_empty() {
                    leading_slash = true;
                }
            }
            "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let separator = if cfg!(windows) { "\\" } else { "/" };
    let body = parts.join(separator);
    if cfg!(windows) {
        format!(
            "{}{}{}",
            prefix,
            if leading_slash { "\\" } else { "" },
            body
        )
    } else {
        format!("/{}", body.trim_start_matches('/'))
    }
}

/// Storage root of a path: drive root, mount point or `/`.
fn storage_root(path: &str) -> Option<String> {
    if cfg!(windows) {
        let bytes = path.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' {
            return Some(format!("{}\\", &path[..2]));
        }
    }
    if path.starts_with('/') {
        let normalized = normalized_identity(path);
        let parts: Vec<&str> = normalized.split('/').collect();
        if parts.len() >= 4 && parts[1] == "Volumes" && !parts[2].is_empty() {
            return Some(format!("/Volumes/{}", parts[2]));
        }
        return Some("/".to_string());
    }
    if cfg!(windows) {
        return Some(String::new());
    }
    None
}

fn same_storage_path(path: &str, root: &str) -> bool {
    normalized_identity(path) == normalized_identity(root)
}

fn storage_root_reachable(root: &str) -> bool {
    if root.is_empty() {
        return false;
    }
    std::fs::metadata(root).is_ok()
}

/// A path counts as permanently missing only when its storage root is reachable.
pub fn file_path_is_definitively_missing(path: &str) -> bool {
    match std::fs::metadata(path) {
        Ok(_) => false,
        Err(error) if is_missing_kind(&error) => {
            let Some(root) = storage_root(path) else {
                return false;
            };
            if same_storage_path(path, &root) {
                return false;
            }
            if !storage_root_reachable(&root) {
                // Disconnected share, unmapped drive or ejected volume: keep.
                return false;
            }
            match std::fs::metadata(path) {
                Ok(_) => false,
                Err(error) if is_missing_kind(&error) => storage_root_reachable(&root),
                Err(_) => false,
            }
        }
        // Permission denial or an indeterminate I/O failure never erases history.
        Err(_) => false,
    }
}

fn is_missing_kind(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repository() -> (tempfile::TempDir, HistoryRepository) {
        let directory = tempfile::tempdir().unwrap();
        let repository = HistoryRepository::new(directory.path().to_path_buf()).unwrap();
        (directory, repository)
    }

    #[test]
    fn text_dedupe_updates_timestamp_and_revision() {
        let (_directory, repository) = repository();
        let first = repository.add_text("hello", "Notes").unwrap();
        let second = repository.add_text("hello", "Editor").unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(repository.list_items(None).unwrap().len(), 1);
        assert_eq!(second.source_app, "Editor");
        assert_eq!(second.revision, first.revision + 1);
        assert!(second.updated_at >= first.updated_at);
    }

    #[test]
    fn empty_text_is_rejected() {
        let (_directory, repository) = repository();
        assert!(repository.add_text("", "").is_err());
    }

    #[test]
    fn favorites_survive_listing_order() {
        let (_directory, repository) = repository();
        let older = repository.add_text("older", "").unwrap();
        repository.add_text("newer", "").unwrap();
        repository.set_favorite(&older.id, true).unwrap();
        let items = repository.list_items(None).unwrap();
        assert_eq!(items[0].text, "newer");
        assert!(items
            .iter()
            .any(|item| item.id == older.id && item.is_favorite));
    }

    #[test]
    fn mark_used_many_updates_each_row_once() {
        let (_directory, repository) = repository();
        let first = repository.add_text("one", "").unwrap();
        let second = repository.add_text("two", "").unwrap();
        repository
            .mark_used_many(&[first.id.clone(), second.id.clone(), first.id.clone()])
            .unwrap();
        let items = repository.list_items(None).unwrap();
        for item in items {
            assert_eq!(item.use_count, 1);
            assert!(item.last_used_at > 0.0);
        }
    }

    /// Seeds `count` text rows whose timestamps are deterministic: `ids[0]` is
    /// the oldest (last row), `ids[count - 1]` is the newest (first row).
    fn seed_ordered_items(repository: &HistoryRepository, count: usize) -> Vec<String> {
        let ids: Vec<String> = (0..count)
            .map(|index| {
                repository
                    .add_text(&format!("item {index}"), "")
                    .unwrap()
                    .id
            })
            .collect();
        let connection = repository.connection.lock().unwrap();
        for (index, id) in ids.iter().enumerate() {
            connection
                .execute(
                    "UPDATE clips SET updated_at = ?1, created_at = ?1 WHERE id = ?2",
                    rusqlite::params![1_000.0 + index as f64, id],
                )
                .unwrap();
        }
        ids
    }

    fn listed_ids(repository: &HistoryRepository) -> Vec<String> {
        repository
            .list_items(None)
            .unwrap()
            .into_iter()
            .map(|item| item.id)
            .collect()
    }

    #[test]
    fn promotion_moves_a_buried_item_to_the_front() {
        let (_directory, repository) = repository();
        let ids = seed_ordered_items(&repository, 12);
        let buried = ids[0].clone();
        assert_eq!(listed_ids(&repository)[11], buried);

        assert!(repository
            .promote_if_outside_window(&buried, USE_PROMOTION_WINDOW)
            .unwrap());

        let after = repository.list_items(None).unwrap();
        assert_eq!(after.len(), 12);
        assert_eq!(after[0].id, buried);
        assert!(after[0].updated_at > after[1].updated_at);
    }

    #[test]
    fn promotion_leaves_items_inside_the_window_untouched() {
        let (_directory, repository) = repository();
        let ids = seed_ordered_items(&repository, 12);
        let visible = ids[2].clone();
        let before = listed_ids(&repository);
        assert_eq!(before[9], visible);

        assert!(!repository
            .promote_if_outside_window(&visible, USE_PROMOTION_WINDOW)
            .unwrap());
        assert_eq!(listed_ids(&repository), before);

        // Position 11 is the first row outside the window.
        let outside = ids[1].clone();
        assert!(repository
            .promote_if_outside_window(&outside, USE_PROMOTION_WINDOW)
            .unwrap());
        assert_eq!(listed_ids(&repository)[0], outside);
    }

    #[test]
    fn promotion_decays_as_newer_captures_arrive() {
        let (_directory, repository) = repository();
        let ids = seed_ordered_items(&repository, 12);
        let buried = ids[0].clone();
        repository
            .promote_if_outside_window(&buried, USE_PROMOTION_WINDOW)
            .unwrap();
        let promoted_at = repository.list_items(None).unwrap()[0].updated_at;

        let fresh = repository.add_text("fresh", "").unwrap();
        repository
            .connection
            .lock()
            .unwrap()
            .execute(
                "UPDATE clips SET updated_at = ?1 WHERE id = ?2",
                rusqlite::params![promoted_at + 1.0, fresh.id],
            )
            .unwrap();

        let items = repository.list_items(None).unwrap();
        assert_eq!(items[0].text, "fresh");
        assert_eq!(items[1].id, buried);
    }

    #[test]
    fn promotion_is_first_in_every_applicable_tab() {
        let (_directory, repository) = repository();
        let ids = seed_ordered_items(&repository, 12);
        let buried = ids[0].clone();
        repository.set_favorite(&buried, true).unwrap();
        repository
            .promote_if_outside_window(&buried, USE_PROMOTION_WINDOW)
            .unwrap();
        let items = repository.list_items(None).unwrap();

        // "全部", "收藏" and the row's own kind tab share the one order.
        for filter in [
            crate::model::HistoryFilter::All,
            crate::model::HistoryFilter::Favorites,
            crate::model::HistoryFilter::Text,
        ] {
            let ranked = crate::search::rank_items(&items, "", filter);
            assert_eq!(
                ranked.first().map(|result| result.item.id.as_str()),
                Some(buried.as_str()),
                "unexpected head for {filter:?}"
            );
        }
        // Other kinds never contain a text row, promoted or not.
        assert!(
            crate::search::rank_items(&items, "", crate::model::HistoryFilter::Image).is_empty()
        );
        assert!(
            crate::search::rank_items(&items, "", crate::model::HistoryFilter::Files).is_empty()
        );
    }

    #[test]
    fn promotion_sorts_above_every_stored_timestamp() {
        let (_directory, repository) = repository();
        let ids = seed_ordered_items(&repository, 12);
        let base = 4_000_000_000.0;
        {
            let connection = repository.connection.lock().unwrap();
            for (index, id) in ids.iter().enumerate() {
                connection
                    .execute(
                        "UPDATE clips SET updated_at = ?1 WHERE id = ?2",
                        rusqlite::params![base + index as f64, id],
                    )
                    .unwrap();
            }
        }
        let buried = ids[0].clone();
        assert!(repository
            .promote_if_outside_window(&buried, USE_PROMOTION_WINDOW)
            .unwrap());

        let items = repository.list_items(None).unwrap();
        assert_eq!(items[0].id, buried);
        assert!(items[0].updated_at > base + 11.0);
    }

    #[test]
    fn images_are_stored_as_png_files_and_cleaned_up() {
        let (_directory, repository) = repository();
        let png = minimal_png();
        let item = repository.add_image(&png, 1, 1, "").unwrap();
        assert!(Path::new(&item.image_path).is_file());
        assert_eq!(item.kind, ClipKind::Image);
        assert_eq!(item.mime_type, "image/png");
        repository.delete(&item.id).unwrap();
        assert!(!Path::new(&item.image_path).is_file());
    }

    #[test]
    fn duplicate_images_share_one_file() {
        let (_directory, repository) = repository();
        let png = minimal_png();
        let first = repository.add_image(&png, 1, 1, "").unwrap();
        let second = repository.add_image(&png, 1, 1, "").unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.image_path, second.image_path);
    }

    #[test]
    fn files_dedupe_by_normalized_paths() {
        let (_directory, repository) = repository();
        let first = repository.add_files(&["/tmp/a.txt".into()], "").unwrap();
        let second = repository.add_files(&["/tmp/./a.txt".into()], "").unwrap();
        assert_eq!(first.id, second.id);
        let third = repository.add_files(&["/tmp/b.txt".into()], "").unwrap();
        assert_ne!(first.id, third.id);
    }

    #[test]
    fn missing_files_are_pruned_but_unknown_roots_are_kept() {
        let (_directory, repository) = repository();
        let missing = repository
            .add_files(&["/tmp/clipsoon-definitely-missing-file.txt".into()], "")
            .unwrap();
        let pruned = repository.prune_missing_file_items(None).unwrap();
        assert_eq!(pruned, vec![missing.id.clone()]);
        assert!(repository.get(&missing.id).unwrap().is_none());
    }

    #[test]
    fn existing_files_are_kept() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("present.txt");
        std::fs::write(&file, b"content").unwrap();
        let (_data, repository) = repository();
        let item = repository
            .add_files(&[file.to_string_lossy().to_string()], "")
            .unwrap();
        let pruned = repository.prune_missing_file_items(None).unwrap();
        assert!(pruned.is_empty());
        assert!(repository.get(&item.id).unwrap().is_some());
    }

    #[test]
    fn validate_file_item_returns_revision_for_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("present.txt");
        std::fs::write(&file, b"content").unwrap();
        let (_data, repository) = repository();
        let item = repository
            .add_files(&[file.to_string_lossy().to_string()], "")
            .unwrap();
        let validated = repository.validate_file_item(&item.id).unwrap().unwrap();
        assert_eq!(validated.revision, item.revision);
        let claim = repository.claim_validated_file_item(&validated).unwrap();
        assert_eq!(claim.status, FileItemClaimStatus::Accepted);
    }

    #[test]
    fn validate_file_item_removes_missing_rows() {
        let (_data, repository) = repository();
        let item = repository
            .add_files(&["/tmp/clipsoon-missing-validation.txt".into()], "")
            .unwrap();
        assert!(repository.validate_file_item(&item.id).unwrap().is_none());
        assert!(repository.get(&item.id).unwrap().is_none());
    }

    #[test]
    fn claim_detects_refreshed_rows() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("present.txt");
        std::fs::write(&file, b"content").unwrap();
        let (_data, repository) = repository();
        let item = repository
            .add_files(&[file.to_string_lossy().to_string()], "")
            .unwrap();
        let validated = repository.validate_file_item(&item.id).unwrap().unwrap();
        repository
            .add_files(&[file.to_string_lossy().to_string()], "Editor")
            .unwrap();
        let claim = repository.claim_validated_file_item(&validated).unwrap();
        assert_eq!(claim.status, FileItemClaimStatus::Refreshed);
    }

    #[test]
    fn cleanup_honours_capacity_and_keeps_favorites() {
        let (_directory, repository) = repository();
        let favorite = repository.add_text("favorite", "").unwrap();
        repository.set_favorite(&favorite.id, true).unwrap();
        for index in 0..5 {
            repository.add_text(&format!("item {index}"), "").unwrap();
        }
        repository.cleanup(3, 90).unwrap();
        let items = repository.list_items(None).unwrap();
        assert_eq!(items.len(), 3);
        assert!(items.iter().any(|item| item.id == favorite.id));
    }

    #[test]
    fn retention_never_deletes_favorites() {
        let (_directory, repository) = repository();
        let favorite = repository.add_text("favorite", "").unwrap();
        repository.set_favorite(&favorite.id, true).unwrap();
        repository.add_text("fresh", "").unwrap();
        {
            let connection = repository.connection.lock().unwrap();
            connection
                .execute("UPDATE clips SET updated_at = 0 WHERE favorite = 0", [])
                .unwrap();
        }
        repository.cleanup(500, 1).unwrap();
        let items = repository.list_items(None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, favorite.id);
    }

    #[test]
    fn clear_non_favorites_and_kind_work() {
        let (_directory, repository) = repository();
        let favorite = repository.add_text("keep me", "").unwrap();
        repository.set_favorite(&favorite.id, true).unwrap();
        repository.add_text("drop me", "").unwrap();
        assert_eq!(repository.clear_non_favorites().unwrap(), 1);
        repository.add_image(&minimal_png(), 1, 1, "").unwrap();
        assert_eq!(repository.clear_kind(ClipKind::Image).unwrap(), 1);
        assert_eq!(repository.list_items(None).unwrap().len(), 1);
    }

    #[test]
    fn schema_survives_reopen() {
        let directory = tempfile::tempdir().unwrap();
        {
            let repository = HistoryRepository::new(directory.path().to_path_buf()).unwrap();
            repository.add_text("persisted", "").unwrap();
        }
        let repository = HistoryRepository::new(directory.path().to_path_buf()).unwrap();
        let items = repository.list_items(None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].text, "persisted");
    }

    #[test]
    fn orphan_images_are_removed_on_open() {
        let directory = tempfile::tempdir().unwrap();
        let images = directory.path().join("images");
        std::fs::create_dir_all(&images).unwrap();
        let orphan = images.join("orphan.png");
        std::fs::write(&orphan, minimal_png()).unwrap();
        let _repository = HistoryRepository::new(directory.path().to_path_buf()).unwrap();
        assert!(!orphan.exists());
    }

    #[test]
    fn normalized_identity_collapses_dots() {
        assert_eq!(normalized_identity("/tmp/./a/../b.txt"), "/tmp/b.txt");
    }

    fn minimal_png() -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[255, 0, 0, 255]).unwrap();
        }
        bytes
    }
}
