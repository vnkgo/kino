use crate::core::emby::{redact_urls_and_sensitive, sanitize_catalog_json, LibraryQuery};
use rusqlite::{
    params, params_from_iter, types::Value as SqlValue, Connection, OptionalExtension,
    TransactionBehavior,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedHomePayload {
    pub bundle: Value,
    pub updated_at_ms: i64,
    pub from_cache: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedItemsResponse {
    #[serde(rename = "Items")]
    pub items: Vec<Value>,
    #[serde(rename = "TotalRecordCount")]
    pub total_record_count: i64,
    pub from_cache: bool,
    pub synced_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PosterCacheStats {
    pub used_bytes: u64,
    pub file_count: u64,
    pub max_mb: u32,
    pub cache_dir: String,
    pub catalog_db_bytes: u64,
    pub cached_items_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncCheckpoint {
    pub server_id: String,
    pub scope_key: String,
    pub total_record_count: i64,
    pub synced_count: i64,
    pub next_start_index: u32,
    pub last_sync_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSyncStatus {
    pub server_id: String,
    pub scope_key: String,
    pub running: bool,
    pub synced_count: i64,
    pub total_count: i64,
    pub throttled_ms: u64,
    pub rate_limited: bool,
    pub last_sync_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownItemVersion {
    pub date_created: Option<String>,
    pub is_favorite: bool,
    pub is_played: bool,
}

pub struct CatalogDb {
    conn: Mutex<Connection>,
    db_path: PathBuf,
    poster_cache_dir: PathBuf,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '%' => out.push_str("\\%"),
            '_' => out.push_str("\\_"),
            _ => out.push(ch),
        }
    }
    out
}

fn split_csv_values(raw: Option<&str>) -> Vec<String> {
    let Some(s) = raw else {
        return Vec::new();
    };
    s.split([',', '|'])
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

fn update_user_data_on_value(val: &mut Value, is_favorite: Option<bool>, is_played: Option<bool>) {
    let Some(obj) = val.as_object_mut() else {
        return;
    };
    let user_data = obj
        .entry("UserData".to_string())
        .or_insert_with(|| json!({}));
    if !user_data.is_object() {
        *user_data = json!({});
    }
    if let Some(ud) = user_data.as_object_mut() {
        if let Some(fav) = is_favorite {
            ud.insert("IsFavorite".to_string(), Value::Bool(fav));
        }
        if let Some(played) = is_played {
            ud.insert("Played".to_string(), Value::Bool(played));
        }
    }
}

impl CatalogDb {
    pub fn open(config_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(config_dir)
            .map_err(|e| format!("创建缓存目录失败: {e}"))?;
        let poster_cache_dir = config_dir.join("poster_cache");
        fs::create_dir_all(&poster_cache_dir)
            .map_err(|e| format!("创建海报缓存目录失败: {e}"))?;
        let db_path = config_dir.join("catalog.db");

        let conn = Connection::open(&db_path)
            .map_err(|e| format!("打开 SQLite 缓存数据库失败: {e}"))?;

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA mmap_size = 67108864;
            PRAGMA cache_size = -16384;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS schema_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            INSERT OR IGNORE INTO schema_meta (key, value) VALUES ('schema_version', '1');

            CREATE TABLE IF NOT EXISTS views_cache (
                server_id TEXT PRIMARY KEY,
                views_json TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS home_snapshots (
                server_id TEXT PRIMARY KEY,
                bundle_json TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS media_items (
                server_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                library_id TEXT NOT NULL DEFAULT '',
                parent_id TEXT NOT NULL DEFAULT '',
                item_type TEXT NOT NULL DEFAULT '',
                name TEXT NOT NULL,
                sort_name TEXT NOT NULL DEFAULT '',
                original_title TEXT NOT NULL DEFAULT '',
                production_year INTEGER,
                premiere_date TEXT,
                community_rating REAL,
                date_created TEXT,
                genres_json TEXT NOT NULL DEFAULT '[]',
                is_favorite INTEGER NOT NULL DEFAULT 0,
                is_played INTEGER NOT NULL DEFAULT 0,
                item_json TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                PRIMARY KEY (server_id, item_id)
            );

            CREATE INDEX IF NOT EXISTS idx_media_lib_created
                ON media_items (server_id, library_id, date_created DESC, sort_name ASC);
            CREATE INDEX IF NOT EXISTS idx_media_lib_rating
                ON media_items (server_id, library_id, community_rating DESC, sort_name ASC);
            CREATE INDEX IF NOT EXISTS idx_media_lib_premiere
                ON media_items (server_id, library_id, premiere_date DESC, sort_name ASC);
            CREATE INDEX IF NOT EXISTS idx_media_lib_name
                ON media_items (server_id, library_id, sort_name ASC);
            CREATE INDEX IF NOT EXISTS idx_media_fav
                ON media_items (server_id, is_favorite, date_created DESC);
            CREATE INDEX IF NOT EXISTS idx_media_unplayed
                ON media_items (server_id, is_played, date_created DESC);
            CREATE INDEX IF NOT EXISTS idx_media_type
                ON media_items (server_id, item_type);

            CREATE TABLE IF NOT EXISTS library_items (
                server_id TEXT NOT NULL,
                library_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                PRIMARY KEY (server_id, library_id, item_id)
            );
            CREATE INDEX IF NOT EXISTS idx_library_items_lookup
                ON library_items (server_id, library_id, item_id);

            CREATE TABLE IF NOT EXISTS item_details (
                server_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                detail_json TEXT NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                PRIMARY KEY (server_id, item_id)
            );

            CREATE TABLE IF NOT EXISTS sync_checkpoints (
                server_id TEXT NOT NULL,
                scope_key TEXT NOT NULL,
                total_record_count INTEGER NOT NULL DEFAULT 0,
                synced_count INTEGER NOT NULL DEFAULT 0,
                next_start_index INTEGER NOT NULL DEFAULT 0,
                last_sync_ms INTEGER NOT NULL DEFAULT 0,
                last_error TEXT,
                PRIMARY KEY (server_id, scope_key)
            );

            CREATE TABLE IF NOT EXISTS poster_lru (
                cache_key TEXT PRIMARY KEY,
                server_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                image_type TEXT NOT NULL,
                file_name TEXT NOT NULL,
                content_type TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                last_accessed_ms INTEGER NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_poster_lru_access
                ON poster_lru (last_accessed_ms ASC);
            ",
        )
        .map_err(|e| format!("初始化 SQLite 表结构失败: {e}"))?;

        Ok(Self {
            conn: Mutex::new(conn),
            db_path,
            poster_cache_dir,
        })
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn poster_cache_dir(&self) -> &Path {
        &self.poster_cache_dir
    }

    pub fn journal_mode(&self) -> Result<String, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .map_err(|e| format!("查询 journal_mode 失败: {e}"))?;
        Ok(mode)
    }

    pub fn upsert_views(&self, server_id: &str, views: &Value) -> Result<(), String> {
        let mut sanitized = views.clone();
        sanitize_catalog_json(&mut sanitized, &[]);
        let json_str = serde_json::to_string(&sanitized)
            .map_err(|e| format!("序列化视图缓存失败: {e}"))?;
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.execute(
            "INSERT INTO views_cache (server_id, views_json, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(server_id) DO UPDATE SET
                views_json = excluded.views_json,
                updated_at_ms = excluded.updated_at_ms",
            params![server_id, json_str, now_ms()],
        )
        .map_err(|e| format!("写入视图缓存失败: {e}"))?;
        Ok(())
    }

    pub fn get_views_cached(&self, server_id: &str) -> Result<Option<Value>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let row: Option<String> = conn
            .query_row(
                "SELECT views_json FROM views_cache WHERE server_id = ?1",
                params![server_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("读取视图缓存失败: {e}"))?;
        match row {
            Some(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("解析视图缓存失败: {e}")),
            None => Ok(None),
        }
    }

    pub fn upsert_home_snapshot(&self, server_id: &str, bundle: &Value) -> Result<(), String> {
        let mut sanitized = bundle.clone();
        sanitize_catalog_json(&mut sanitized, &[]);
        let json_str = serde_json::to_string(&sanitized)
            .map_err(|e| format!("序列化首页快照失败: {e}"))?;
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.execute(
            "INSERT INTO home_snapshots (server_id, bundle_json, updated_at_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(server_id) DO UPDATE SET
                bundle_json = excluded.bundle_json,
                updated_at_ms = excluded.updated_at_ms",
            params![server_id, json_str, now_ms()],
        )
        .map_err(|e| format!("写入首页快照失败: {e}"))?;
        Ok(())
    }

    pub fn get_home_cached(&self, server_id: &str) -> Result<Option<CachedHomePayload>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT bundle_json, updated_at_ms FROM home_snapshots WHERE server_id = ?1",
                params![server_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("读取首页快照失败: {e}"))?;
        match row {
            Some((bundle_json, updated_at_ms)) => {
                let bundle: Value = serde_json::from_str(&bundle_json)
                    .map_err(|e| format!("解析首页快照失败: {e}"))?;
                Ok(Some(CachedHomePayload {
                    bundle,
                    updated_at_ms,
                    from_cache: true,
                }))
            }
            None => Ok(None),
        }
    }

    pub fn upsert_media_items(
        &self,
        server_id: &str,
        library_id: &str,
        items: &[Value],
    ) -> Result<usize, String> {
        if items.is_empty() {
            return Ok(0);
        }
        let lib_id = library_id.trim();
        let ts = now_ms();
        let mut conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("开启 SQLite 事务失败: {e}"))?;

        let mut written = 0usize;
        {
            let mut upsert_stmt = tx
                .prepare_cached(
                    "INSERT INTO media_items (
                        server_id, item_id, library_id, parent_id, item_type,
                        name, sort_name, original_title, production_year,
                        premiere_date, community_rating, date_created,
                        genres_json, is_favorite, is_played, item_json, updated_at_ms
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5,
                        ?6, ?7, ?8, ?9,
                        ?10, ?11, ?12,
                        ?13, ?14, ?15, ?16, ?17
                    )
                    ON CONFLICT(server_id, item_id) DO UPDATE SET
                        library_id = COALESCE(NULLIF(excluded.library_id, ''), media_items.library_id),
                        parent_id = COALESCE(NULLIF(excluded.parent_id, ''), media_items.parent_id),
                        item_type = COALESCE(NULLIF(excluded.item_type, ''), media_items.item_type),
                        name = excluded.name,
                        sort_name = excluded.sort_name,
                        original_title = excluded.original_title,
                        production_year = COALESCE(excluded.production_year, media_items.production_year),
                        premiere_date = COALESCE(excluded.premiere_date, media_items.premiere_date),
                        community_rating = COALESCE(excluded.community_rating, media_items.community_rating),
                        date_created = COALESCE(excluded.date_created, media_items.date_created),
                        genres_json = CASE
                            WHEN excluded.genres_json != '[]' THEN excluded.genres_json
                            ELSE media_items.genres_json
                        END,
                        is_favorite = excluded.is_favorite,
                        is_played = excluded.is_played,
                        item_json = excluded.item_json,
                        updated_at_ms = excluded.updated_at_ms",
                )
                .map_err(|e| format!("准备媒体写入语句失败: {e}"))?;

            let mut lib_stmt = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO library_items (server_id, library_id, item_id)
                     VALUES (?1, ?2, ?3)",
                )
                .map_err(|e| format!("准备媒体库关联语句失败: {e}"))?;

            for raw_item in items {
                let mut item = raw_item.clone();
                sanitize_catalog_json(&mut item, &[]);

                let item_id = item
                    .get("Id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .unwrap_or("");
                if item_id.is_empty() {
                    continue;
                }
                let parent_id = item
                    .get("ParentId")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .unwrap_or("");
                let item_type = item
                    .get("Type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .unwrap_or("");
                let name = item
                    .get("Name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .unwrap_or("");
                let sort_name = item
                    .get("SortName")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(name)
                    .to_lowercase();
                let original_title = item
                    .get("OriginalTitle")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .unwrap_or("");
                let production_year = item.get("ProductionYear").and_then(|v| v.as_i64());
                let premiere_date = item
                    .get("PremiereDate")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty());
                let community_rating = item.get("CommunityRating").and_then(|v| v.as_f64());
                let date_created = item
                    .get("DateCreated")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty());

                let genres_vec: Vec<String> = item
                    .get("Genres")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|g| g.as_str().map(|s| s.trim().to_string()))
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                let genres_json = serde_json::to_string(&genres_vec).unwrap_or_else(|_| "[]".into());

                let is_favorite: i64 = if item
                    .pointer("/UserData/IsFavorite")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    1
                } else {
                    0
                };
                let is_played: i64 = if item
                    .pointer("/UserData/Played")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    1
                } else {
                    0
                };
                let item_json = serde_json::to_string(&item)
                    .map_err(|e| format!("序列化媒体条目失败: {e}"))?;

                upsert_stmt
                    .execute(params![
                        server_id,
                        item_id,
                        lib_id,
                        parent_id,
                        item_type,
                        name,
                        sort_name,
                        original_title,
                        production_year,
                        premiere_date,
                        community_rating,
                        date_created,
                        genres_json,
                        is_favorite,
                        is_played,
                        item_json,
                        ts,
                    ])
                    .map_err(|e| format!("写入媒体缓存失败: {e}"))?;

                if !lib_id.is_empty() {
                    lib_stmt
                        .execute(params![server_id, lib_id, item_id])
                        .map_err(|e| format!("写入媒体库映射失败: {e}"))?;
                }
                written += 1;
            }
        }

        tx.commit()
            .map_err(|e| format!("提交媒体缓存事务失败: {e}"))?;
        Ok(written)
    }

    pub fn query_items_cached(
        &self,
        server_id: &str,
        q: &LibraryQuery,
    ) -> Result<CachedItemsResponse, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;

        let mut conditions = vec!["m.server_id = ?".to_string()];
        let mut bind_params: Vec<SqlValue> = vec![SqlValue::from(server_id.to_string())];

        if let Some(ref pid) = q.parent_id {
            let trimmed = pid.trim();
            if !trimmed.is_empty() {
                conditions.push(
                    "(m.library_id = ? OR EXISTS (SELECT 1 FROM library_items li WHERE li.server_id = m.server_id AND li.library_id = ? AND li.item_id = m.item_id))".to_string(),
                );
                bind_params.push(SqlValue::from(trimmed.to_string()));
                bind_params.push(SqlValue::from(trimmed.to_string()));
            }
        }

        if let Some(ref term) = q.search_term {
            let trimmed = term.trim();
            if !trimmed.is_empty() {
                let pat = format!("%{}%", escape_like(trimmed));
                conditions.push(
                    "(LOWER(m.name) LIKE LOWER(?) ESCAPE '\\' OR LOWER(m.original_title) LIKE LOWER(?) ESCAPE '\\' OR LOWER(m.sort_name) LIKE LOWER(?) ESCAPE '\\')".to_string(),
                );
                bind_params.push(SqlValue::from(pat.clone()));
                bind_params.push(SqlValue::from(pat.clone()));
                bind_params.push(SqlValue::from(pat));
            }
        }

        let types = split_csv_values(q.include_item_types.as_deref());
        if !types.is_empty() {
            let placeholders = vec!["?"; types.len()].join(", ");
            conditions.push(format!("m.item_type IN ({placeholders})"));
            for t in types {
                bind_params.push(SqlValue::from(t));
            }
        }

        let genres = split_csv_values(q.genres.as_deref());
        if !genres.is_empty() {
            let placeholders = vec!["?"; genres.len()].join(", ");
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM json_each(m.genres_json) WHERE value IN ({placeholders}))"
            ));
            for g in genres {
                bind_params.push(SqlValue::from(g));
            }
        }

        let years: Vec<i64> = split_csv_values(q.years.as_deref())
            .into_iter()
            .filter_map(|s| s.parse::<i64>().ok())
            .collect();
        if !years.is_empty() {
            let placeholders = vec!["?"; years.len()].join(", ");
            conditions.push(format!("m.production_year IN ({placeholders})"));
            for y in years {
                bind_params.push(SqlValue::from(y));
            }
        }

        for f in split_csv_values(q.filters.as_deref()) {
            if f.eq_ignore_ascii_case("IsFavorite") {
                conditions.push("m.is_favorite = 1".to_string());
            } else if f.eq_ignore_ascii_case("IsUnplayed") {
                conditions.push("m.is_played = 0".to_string());
            }
        }

        let where_clause = conditions.join(" AND ");
        let count_sql = format!("SELECT COUNT(*) FROM media_items m WHERE {where_clause}");
        let total_record_count: i64 = conn
            .query_row(&count_sql, params_from_iter(bind_params.iter()), |r| r.get(0))
            .map_err(|e| format!("统计缓存片库数量失败: {e}"))?;

        let sort_by = q.sort_by.as_deref().unwrap_or("DateCreated,SortName").trim();
        let is_asc = match q.sort_order.as_deref().map(|s| s.trim()) {
            Some(o) if o.eq_ignore_ascii_case("Ascending") => true,
            Some(o) if o.eq_ignore_ascii_case("Descending") => false,
            _ => sort_by.starts_with("SortName"),
        };
        let dir = if is_asc { "ASC" } else { "DESC" };

        let order_by = if sort_by.starts_with("CommunityRating") {
            format!("m.community_rating {dir} NULLS LAST, m.sort_name ASC")
        } else if sort_by.starts_with("PremiereDate") {
            format!("m.premiere_date {dir} NULLS LAST, m.sort_name ASC")
        } else if sort_by.starts_with("SortName") || sort_by.eq_ignore_ascii_case("Name") {
            format!("m.sort_name {dir}, m.date_created DESC NULLS LAST")
        } else {
            format!("m.date_created {dir} NULLS LAST, m.sort_name ASC")
        };

        let start_index = q.start_index.unwrap_or(0) as i64;
        let limit = q.limit.unwrap_or(60).clamp(1, 500) as i64;

        let mut query_params = bind_params;
        query_params.push(SqlValue::from(limit));
        query_params.push(SqlValue::from(start_index));

        let data_sql = format!(
            "SELECT m.item_json FROM media_items m WHERE {where_clause} ORDER BY {order_by} LIMIT ? OFFSET ?"
        );
        let mut stmt = conn
            .prepare(&data_sql)
            .map_err(|e| format!("准备缓存查询失败: {e}"))?;
        let rows = stmt
            .query_map(params_from_iter(query_params.iter()), |r| r.get::<_, String>(0))
            .map_err(|e| format!("执行缓存查询失败: {e}"))?;

        let mut items = Vec::new();
        for row in rows {
            let json_str = row.map_err(|e| format!("读取缓存行失败: {e}"))?;
            if let Ok(val) = serde_json::from_str::<Value>(&json_str) {
                items.push(val);
            }
        }

        let synced_count: i64 = if let Some(ref pid) = q.parent_id {
            let trimmed = pid.trim();
            if !trimmed.is_empty() {
                conn.query_row(
                    "SELECT COUNT(*) FROM media_items m WHERE m.server_id = ?1 AND (m.library_id = ?2 OR EXISTS (SELECT 1 FROM library_items li WHERE li.server_id = m.server_id AND li.library_id = ?2 AND li.item_id = m.item_id))",
                    params![server_id, trimmed],
                    |r| r.get(0),
                )
                .unwrap_or(total_record_count)
            } else {
                conn.query_row(
                    "SELECT COUNT(*) FROM media_items WHERE server_id = ?1",
                    params![server_id],
                    |r| r.get(0),
                )
                .unwrap_or(total_record_count)
            }
        } else {
            conn.query_row(
                "SELECT COUNT(*) FROM media_items WHERE server_id = ?1",
                params![server_id],
                |r| r.get(0),
            )
            .unwrap_or(total_record_count)
        };

        Ok(CachedItemsResponse {
            items,
            total_record_count,
            from_cache: true,
            synced_count,
        })
    }

    pub fn get_genres_cached(
        &self,
        server_id: &str,
        parent_id: Option<&str>,
    ) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let mut genres = Vec::new();
        let pid = parent_id.map(|s| s.trim()).filter(|s| !s.is_empty());
        if let Some(lib_id) = pid {
            let mut stmt = conn
                .prepare(
                    "SELECT DISTINCT j.value FROM media_items m, json_each(m.genres_json) j
                     WHERE m.server_id = ?1
                       AND (m.library_id = ?2 OR EXISTS (
                           SELECT 1 FROM library_items li
                           WHERE li.server_id = m.server_id AND li.library_id = ?2 AND li.item_id = m.item_id
                       ))
                     ORDER BY j.value ASC",
                )
                .map_err(|e| format!("查询缓存类型失败: {e}"))?;
            let rows = stmt
                .query_map(params![server_id, lib_id], |r| r.get::<_, String>(0))
                .map_err(|e| format!("读取缓存类型失败: {e}"))?;
            for r in rows {
                if let Ok(v) = r {
                    if !v.trim().is_empty() {
                        genres.push(v);
                    }
                }
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT DISTINCT j.value FROM media_items m, json_each(m.genres_json) j
                     WHERE m.server_id = ?1
                     ORDER BY j.value ASC",
                )
                .map_err(|e| format!("查询缓存类型失败: {e}"))?;
            let rows = stmt
                .query_map(params![server_id], |r| r.get::<_, String>(0))
                .map_err(|e| format!("读取缓存类型失败: {e}"))?;
            for r in rows {
                if let Ok(v) = r {
                    if !v.trim().is_empty() {
                        genres.push(v);
                    }
                }
            }
        }
        Ok(genres)
    }

    pub fn upsert_item_detail(
        &self,
        server_id: &str,
        item_id: &str,
        detail: &Value,
    ) -> Result<(), String> {
        let mut sanitized = detail.clone();
        sanitize_catalog_json(&mut sanitized, &[]);
        let json_str = serde_json::to_string(&sanitized)
            .map_err(|e| format!("序列化详情缓存失败: {e}"))?;
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.execute(
            "INSERT INTO item_details (server_id, item_id, detail_json, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(server_id, item_id) DO UPDATE SET
                detail_json = excluded.detail_json,
                updated_at_ms = excluded.updated_at_ms",
            params![server_id, item_id, json_str, now_ms()],
        )
        .map_err(|e| format!("写入详情缓存失败: {e}"))?;
        Ok(())
    }

    pub fn get_item_detail(&self, server_id: &str, item_id: &str) -> Result<Option<Value>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let row: Option<String> = conn
            .query_row(
                "SELECT detail_json FROM item_details WHERE server_id = ?1 AND item_id = ?2",
                params![server_id, item_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("读取详情缓存失败: {e}"))?;
        match row {
            Some(s) => serde_json::from_str(&s)
                .map(Some)
                .map_err(|e| format!("解析详情缓存失败: {e}")),
            None => Ok(None),
        }
    }

    pub fn update_item_user_data(
        &self,
        server_id: &str,
        item_id: &str,
        is_favorite: Option<bool>,
        is_played: Option<bool>,
    ) -> Result<(), String> {
        let ts = now_ms();
        let mut conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("开启状态更新事务失败: {e}"))?;

        if let Some((item_json_str, cur_fav, cur_played)) = tx
            .query_row(
                "SELECT item_json, is_favorite, is_played FROM media_items WHERE server_id = ?1 AND item_id = ?2",
                params![server_id, item_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)),
            )
            .optional()
            .map_err(|e| format!("查询媒体条目失败: {e}"))?
        {
            if let Ok(mut val) = serde_json::from_str::<Value>(&item_json_str) {
                update_user_data_on_value(&mut val, is_favorite, is_played);
                let new_fav = is_favorite.map(|b| if b { 1 } else { 0 }).unwrap_or(cur_fav);
                let new_played = is_played.map(|b| if b { 1 } else { 0 }).unwrap_or(cur_played);
                if let Ok(new_json) = serde_json::to_string(&val) {
                    tx.execute(
                        "UPDATE media_items SET is_favorite = ?1, is_played = ?2, item_json = ?3, updated_at_ms = ?4 WHERE server_id = ?5 AND item_id = ?6",
                        params![new_fav, new_played, new_json, ts, server_id, item_id],
                    )
                    .map_err(|e| format!("更新媒体条目状态失败: {e}"))?;
                }
            }
        }

        if let Some(detail_json_str) = tx
            .query_row(
                "SELECT detail_json FROM item_details WHERE server_id = ?1 AND item_id = ?2",
                params![server_id, item_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| format!("查询详情缓存失败: {e}"))?
        {
            if let Ok(mut detail_val) = serde_json::from_str::<Value>(&detail_json_str) {
                if let Some(item_mut) = detail_val.get_mut("item") {
                    update_user_data_on_value(item_mut, is_favorite, is_played);
                }
                if let Ok(new_detail) = serde_json::to_string(&detail_val) {
                    tx.execute(
                        "UPDATE item_details SET detail_json = ?1, updated_at_ms = ?2 WHERE server_id = ?3 AND item_id = ?4",
                        params![new_detail, ts, server_id, item_id],
                    )
                    .map_err(|e| format!("更新详情缓存状态失败: {e}"))?;
                }
            }
        }

        if let Some(bundle_json_str) = tx
            .query_row(
                "SELECT bundle_json FROM home_snapshots WHERE server_id = ?1",
                params![server_id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| format!("查询首页快照失败: {e}"))?
        {
            if let Ok(mut bundle) = serde_json::from_str::<Value>(&bundle_json_str) {
                let mut changed = false;
                for key in ["resume", "nextUp", "featured"] {
                    if let Some(arr) = bundle.get_mut(key).and_then(|v| v.as_array_mut()) {
                        for it in arr {
                            if it.get("Id").and_then(|v| v.as_str()) == Some(item_id) {
                                update_user_data_on_value(it, is_favorite, is_played);
                                changed = true;
                            }
                        }
                    }
                }
                if let Some(libs) = bundle
                    .get_mut("latestByLibrary")
                    .and_then(|v| v.as_array_mut())
                {
                    for lib in libs {
                        if let Some(arr) = lib.get_mut("items").and_then(|v| v.as_array_mut()) {
                            for it in arr {
                                if it.get("Id").and_then(|v| v.as_str()) == Some(item_id) {
                                    update_user_data_on_value(it, is_favorite, is_played);
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                if changed {
                    if let Ok(new_bundle) = serde_json::to_string(&bundle) {
                        tx.execute(
                            "UPDATE home_snapshots SET bundle_json = ?1, updated_at_ms = ?2 WHERE server_id = ?3",
                            params![new_bundle, ts, server_id],
                        )
                        .map_err(|e| format!("更新首页快照状态失败: {e}"))?;
                    }
                }
            }
        }

        tx.commit()
            .map_err(|e| format!("提交状态更新事务失败: {e}"))?;
        Ok(())
    }

    pub fn get_known_item_versions(
        &self,
        server_id: &str,
        item_ids: &[String],
    ) -> Result<HashMap<String, KnownItemVersion>, String> {
        let mut out = HashMap::new();
        if item_ids.is_empty() {
            return Ok(out);
        }
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let placeholders = vec!["?"; item_ids.len()].join(", ");
        let sql = format!(
            "SELECT item_id, date_created, is_favorite, is_played FROM media_items WHERE server_id = ? AND item_id IN ({placeholders})"
        );
        let mut bind: Vec<SqlValue> = Vec::with_capacity(item_ids.len() + 1);
        bind.push(SqlValue::from(server_id.to_string()));
        for id in item_ids {
            bind.push(SqlValue::from(id.clone()));
        }
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("查询已知条目版本失败: {e}"))?;
        let rows = stmt
            .query_map(params_from_iter(bind.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, i64>(3)? != 0,
                ))
            })
            .map_err(|e| format!("读取已知条目版本失败: {e}"))?;
        for row in rows {
            if let Ok((id, date_created, is_favorite, is_played)) = row {
                out.insert(
                    id,
                    KnownItemVersion {
                        date_created,
                        is_favorite,
                        is_played,
                    },
                );
            }
        }
        Ok(out)
    }

    pub fn count_media_items(
        &self,
        server_id: &str,
        library_id: Option<&str>,
    ) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let pid = library_id.map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "__all__");
        if let Some(lib) = pid {
            conn.query_row(
                "SELECT COUNT(*) FROM media_items m WHERE m.server_id = ?1 AND (m.library_id = ?2 OR EXISTS (SELECT 1 FROM library_items li WHERE li.server_id = m.server_id AND li.library_id = ?2 AND li.item_id = m.item_id))",
                params![server_id, lib],
                |r| r.get(0),
            )
            .map_err(|e| format!("统计媒体库条目失败: {e}"))
        } else {
            conn.query_row(
                "SELECT COUNT(*) FROM media_items WHERE server_id = ?1",
                params![server_id],
                |r| r.get(0),
            )
            .map_err(|e| format!("统计全库条目失败: {e}"))
        }
    }

    pub fn get_sync_checkpoint(
        &self,
        server_id: &str,
        scope_key: &str,
    ) -> Result<Option<SyncCheckpoint>, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.query_row(
            "SELECT server_id, scope_key, total_record_count, synced_count, next_start_index, last_sync_ms, last_error
             FROM sync_checkpoints WHERE server_id = ?1 AND scope_key = ?2",
            params![server_id, scope_key],
            |r| {
                Ok(SyncCheckpoint {
                    server_id: r.get(0)?,
                    scope_key: r.get(1)?,
                    total_record_count: r.get(2)?,
                    synced_count: r.get(3)?,
                    next_start_index: r.get::<_, i64>(4)?.max(0) as u32,
                    last_sync_ms: r.get(5)?,
                    last_error: r.get(6)?,
                })
            },
        )
        .optional()
        .map_err(|e| format!("读取同步检查点失败: {e}"))
    }

    pub fn upsert_sync_checkpoint(&self, cp: &SyncCheckpoint) -> Result<(), String> {
        let redacted_err = cp
            .last_error
            .as_deref()
            .map(|e| redact_urls_and_sensitive(e, &[]));
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.execute(
            "INSERT INTO sync_checkpoints (
                server_id, scope_key, total_record_count, synced_count, next_start_index, last_sync_ms, last_error
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(server_id, scope_key) DO UPDATE SET
                total_record_count = excluded.total_record_count,
                synced_count = excluded.synced_count,
                next_start_index = excluded.next_start_index,
                last_sync_ms = excluded.last_sync_ms,
                last_error = excluded.last_error",
            params![
                cp.server_id,
                cp.scope_key,
                cp.total_record_count,
                cp.synced_count,
                cp.next_start_index as i64,
                cp.last_sync_ms,
                redacted_err,
            ],
        )
        .map_err(|e| format!("写入同步检查点失败: {e}"))?;
        Ok(())
    }

    pub fn update_checkpoint_total(
        &self,
        server_id: &str,
        scope_key: &str,
        total_record_count: i64,
    ) -> Result<(), String> {
        let synced_count = self.count_media_items(server_id, Some(scope_key))?;
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.execute(
            "INSERT INTO sync_checkpoints (
                server_id, scope_key, total_record_count, synced_count, next_start_index, last_sync_ms, last_error
            ) VALUES (?1, ?2, ?3, ?4, 0, ?5, NULL)
            ON CONFLICT(server_id, scope_key) DO UPDATE SET
                total_record_count = excluded.total_record_count,
                synced_count = excluded.synced_count",
            params![server_id, scope_key, total_record_count, synced_count, now_ms()],
        )
        .map_err(|e| format!("更新同步总数失败: {e}"))?;
        Ok(())
    }

    pub fn poster_cache_filename(cache_key: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(cache_key.as_bytes());
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64 + 4);
        for b in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex.push_str(".img");
        hex
    }

    pub fn get_poster_disk(&self, cache_key: &str) -> Result<Option<(String, Vec<u8>)>, String> {
        let row: Option<(String, String)> = {
            let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
            conn.query_row(
                "SELECT file_name, content_type FROM poster_lru WHERE cache_key = ?1",
                params![cache_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("查询海报磁盘缓存失败: {e}"))?
        };

        let Some((file_name, content_type)) = row else {
            return Ok(None);
        };
        let file_path = self.poster_cache_dir.join(&file_name);
        match fs::read(&file_path) {
            Ok(bytes) => {
                if let Ok(conn) = self.conn.lock() {
                    let _ = conn.execute(
                        "UPDATE poster_lru SET last_accessed_ms = ?1 WHERE cache_key = ?2",
                        params![now_ms(), cache_key],
                    );
                }
                Ok(Some((content_type, bytes)))
            }
            Err(_) => {
                if let Ok(conn) = self.conn.lock() {
                    let _ = conn.execute(
                        "DELETE FROM poster_lru WHERE cache_key = ?1",
                        params![cache_key],
                    );
                }
                Ok(None)
            }
        }
    }

    pub fn put_poster_disk(
        &self,
        cache_key: &str,
        server_id: &str,
        item_id: &str,
        image_type: &str,
        content_type: &str,
        bytes: &[u8],
        quota_bytes: u64,
    ) -> Result<(), String> {
        if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
            return Ok(());
        }
        if quota_bytes > 0 && (bytes.len() as u64) > quota_bytes {
            return Ok(());
        }
        fs::create_dir_all(&self.poster_cache_dir)
            .map_err(|e| format!("创建海报缓存目录失败: {e}"))?;

        let file_name = Self::poster_cache_filename(cache_key);
        let final_path = self.poster_cache_dir.join(&file_name);
        let tmp_name = format!("{file_name}.{}.tmp", uuid::Uuid::new_v4().simple());
        let tmp_path = self.poster_cache_dir.join(tmp_name);

        fs::write(&tmp_path, bytes).map_err(|e| format!("写入临时海报缓存失败: {e}"))?;

        let conn = self.conn.lock().map_err(|_| {
            let _ = fs::remove_file(&tmp_path);
            "数据库锁异常".to_string()
        })?;
        if let Err(e) = fs::rename(&tmp_path, &final_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("提交海报缓存失败: {e}"));
        }

        let ts = now_ms();
        conn.execute(
            "INSERT INTO poster_lru (
                cache_key, server_id, item_id, image_type, file_name,
                content_type, size_bytes, last_accessed_ms, created_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(cache_key) DO UPDATE SET
                content_type = excluded.content_type,
                size_bytes = excluded.size_bytes,
                last_accessed_ms = excluded.last_accessed_ms",
            params![
                cache_key,
                server_id,
                item_id,
                image_type,
                file_name,
                content_type,
                bytes.len() as i64,
                ts,
                ts,
            ],
        )
        .map_err(|e| format!("记录海报 LRU 元数据失败: {e}"))?;

        Self::prune_poster_disk_cache_locked(&conn, &self.poster_cache_dir, quota_bytes)?;
        Ok(())
    }

    pub fn prune_poster_disk_cache(&self, quota_bytes: u64) -> Result<u64, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        Self::prune_poster_disk_cache_locked(&conn, &self.poster_cache_dir, quota_bytes)
    }

    fn prune_poster_disk_cache_locked(
        conn: &Connection,
        poster_dir: &Path,
        quota_bytes: u64,
    ) -> Result<u64, String> {
        let mut total_bytes: i64 = conn
            .query_row("SELECT COALESCE(SUM(size_bytes), 0) FROM poster_lru", [], |r| {
                r.get(0)
            })
            .unwrap_or(0);

        let quota = quota_bytes as i64;
        let mut evicted = 0u64;
        if total_bytes <= quota {
            return Ok(0);
        }

        let mut victims: Vec<(String, String, i64)> = Vec::new();
        {
            let mut stmt = conn
                .prepare("SELECT cache_key, file_name, size_bytes FROM poster_lru ORDER BY last_accessed_ms ASC, rowid ASC")
                .map_err(|e| format!("查询海报淘汰列表失败: {e}"))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| format!("读取海报淘汰列表失败: {e}"))?;
            for r in rows.flatten() {
                victims.push(r);
            }
        }

        for (key, fname, sz) in victims {
            if total_bytes <= quota {
                break;
            }
            let _ = fs::remove_file(poster_dir.join(&fname));
            let _ = conn.execute("DELETE FROM poster_lru WHERE cache_key = ?1", params![key]);
            total_bytes = (total_bytes - sz).max(0);
            evicted += 1;
        }
        Ok(evicted)
    }

    pub fn get_poster_cache_stats(&self, max_mb: u32) -> Result<PosterCacheStats, String> {
        let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let (used_bytes, file_count): (i64, i64) = conn
            .query_row(
                "SELECT COALESCE(SUM(size_bytes), 0), COUNT(*) FROM poster_lru",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0, 0));
        let cached_items_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_items", [], |r| r.get(0))
            .unwrap_or(0);
        drop(conn);

        let mut catalog_db_bytes = fs::metadata(&self.db_path).map(|m| m.len()).unwrap_or(0);
        let wal_path = PathBuf::from(format!("{}-wal", self.db_path.display()));
        if let Ok(m) = fs::metadata(&wal_path) {
            catalog_db_bytes = catalog_db_bytes.saturating_add(m.len());
        }

        Ok(PosterCacheStats {
            used_bytes: used_bytes.max(0) as u64,
            file_count: file_count.max(0) as u64,
            max_mb: max_mb.clamp(64, 8192),
            cache_dir: self.poster_cache_dir.to_string_lossy().to_string(),
            catalog_db_bytes,
            cached_items_count: cached_items_count.max(0) as u64,
        })
    }

    pub fn clear_poster_cache(&self, max_mb: u32) -> Result<PosterCacheStats, String> {
        {
            let conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
            let mut stmt = conn
                .prepare("SELECT file_name FROM poster_lru")
                .map_err(|e| format!("读取海报列表失败: {e}"))?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| format!("遍历海报列表失败: {e}"))?;
            for fname in rows.flatten() {
                let _ = fs::remove_file(self.poster_cache_dir.join(fname));
            }
            conn.execute("DELETE FROM poster_lru", [])
                .map_err(|e| format!("清空海报 LRU 表失败: {e}"))?;
        }
        if let Ok(entries) = fs::read_dir(&self.poster_cache_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let _ = fs::remove_file(p);
                }
            }
        }
        self.get_poster_cache_stats(max_mb)
    }

    pub fn clear_catalog_cache(&self, server_id: Option<&str>) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("开启清理事务失败: {e}"))?;
        if let Some(sid) = server_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            for tbl in [
                "views_cache",
                "home_snapshots",
                "media_items",
                "library_items",
                "item_details",
                "sync_checkpoints",
            ] {
                let sql = format!("DELETE FROM {tbl} WHERE server_id = ?1");
                tx.execute(&sql, params![sid])
                    .map_err(|e| format!("清理 {tbl} 失败: {e}"))?;
            }
        } else {
            for tbl in [
                "views_cache",
                "home_snapshots",
                "media_items",
                "library_items",
                "item_details",
                "sync_checkpoints",
            ] {
                let sql = format!("DELETE FROM {tbl}");
                tx.execute(&sql, [])
                    .map_err(|e| format!("清理 {tbl} 失败: {e}"))?;
            }
        }
        tx.commit().map_err(|e| format!("提交清理事务失败: {e}"))?;
        Ok(())
    }

    pub fn delete_server_cascade(&self, server_id: &str) -> Result<(), String> {
        let poster_files: Vec<String> = {
            let mut conn = self.conn.lock().map_err(|_| "数据库锁异常".to_string())?;
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|e| format!("开启级联删除事务失败: {e}"))?;

            let mut files = Vec::new();
            {
                let mut stmt = tx
                    .prepare("SELECT file_name FROM poster_lru WHERE server_id = ?1")
                    .map_err(|e| format!("查询服务器海报缓存失败: {e}"))?;
                let rows = stmt
                    .query_map(params![server_id], |r| r.get::<_, String>(0))
                    .map_err(|e| format!("读取服务器海报缓存失败: {e}"))?;
                for f in rows.flatten() {
                    files.push(f);
                }
            }

            for tbl in [
                "views_cache",
                "home_snapshots",
                "media_items",
                "library_items",
                "item_details",
                "sync_checkpoints",
                "poster_lru",
            ] {
                let sql = format!("DELETE FROM {tbl} WHERE server_id = ?1");
                tx.execute(&sql, params![server_id])
                    .map_err(|e| format!("级联删除 {tbl} 失败: {e}"))?;
            }
            tx.commit()
                .map_err(|e| format!("提交级联删除事务失败: {e}"))?;
            files
        };

        for fname in poster_files {
            let _ = fs::remove_file(self.poster_cache_dir.join(fname));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_dir(prefix: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("{prefix}_{}", Uuid::new_v4().simple()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn make_movie(id: &str, idx: usize, genres: &[&str], year: Option<i64>, rating: Option<f64>, premiere: Option<&str>, fav: bool, played: bool) -> Value {
        let mut obj = json!({
            "Id": id,
            "Name": format!("Movie {idx:04}"),
            "SortName": format!("Movie {idx:04}"),
            "OriginalTitle": format!("Orig {idx:04}"),
            "Type": "Movie",
            "DateCreated": format!("2026-01-{:02}T{:02}:00:00Z", (idx % 28) + 1, idx % 24),
            "Genres": genres,
            "UserData": {
                "IsFavorite": fav,
                "Played": played
            }
        });
        if let Some(y) = year {
            obj["ProductionYear"] = json!(y);
        }
        if let Some(r) = rating {
            obj["CommunityRating"] = json!(r);
        }
        if let Some(p) = premiere {
            obj["PremiereDate"] = json!(p);
        }
        obj
    }

    #[test]
    fn opens_in_wal_mode_and_creates_all_tables_and_indexes() {
        let dir = temp_dir("nerv_db_wal");
        let db = CatalogDb::open(&dir).unwrap();
        assert_eq!(db.journal_mode().unwrap().to_ascii_lowercase(), "wal");

        let conn = db.conn.lock().unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        for expected in [
            "schema_meta",
            "views_cache",
            "home_snapshots",
            "media_items",
            "library_items",
            "item_details",
            "sync_checkpoints",
            "poster_lru",
        ] {
            assert!(tables.iter().any(|t| t == expected), "missing table {expected}");
        }
        drop(conn);
        drop(db);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn media_items_upsert_preserves_library_id_and_multi_library_membership() {
        let dir = temp_dir("nerv_db_coalesce");
        let db = CatalogDb::open(&dir).unwrap();

        let item = make_movie("m1", 1, &["Sci-Fi", "Action"], Some(2024), Some(8.7), Some("2024-05-01T00:00:00Z"), false, false);
        db.upsert_media_items("srv1", "lib-movies", std::slice::from_ref(&item)).unwrap();
        db.upsert_media_items("srv1", "lib-4k", std::slice::from_ref(&item)).unwrap();

        let mut updated = item.clone();
        updated["Name"] = json!("Movie 0001 Updated");
        db.upsert_media_items("srv1", "", &[updated]).unwrap();

        let res_a = db.query_items_cached("srv1", &LibraryQuery { parent_id: Some("lib-movies".into()), ..Default::default() }).unwrap();
        assert_eq!(res_a.total_record_count, 1);
        assert_eq!(res_a.items[0]["Name"], "Movie 0001 Updated");

        let res_b = db.query_items_cached("srv1", &LibraryQuery { parent_id: Some("lib-4k".into()), ..Default::default() }).unwrap();
        assert_eq!(res_b.total_record_count, 1);
        assert_eq!(res_b.items[0]["Name"], "Movie 0001 Updated");

        drop(db);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn query_supports_1200_items_pagination_json_each_genres_and_nulls_last() {
        let dir = temp_dir("nerv_db_query_1200");
        let db = CatalogDb::open(&dir).unwrap();

        let mut batch = Vec::with_capacity(1200);
        for i in 0..1200 {
            let genres = match i % 3 {
                0 => vec!["Sci-Fi", "Drama"],
                1 => vec!["Sci-Fi Fiction"],
                _ => vec!["Action"],
            };
            let rating = if i % 10 == 0 { None } else { Some(((i % 100) as f64) / 10.0) };
            let premiere = if i % 15 == 0 { None } else { Some("2025-02-10T00:00:00Z") };
            batch.push(make_movie(
                &format!("item-{i:04}"),
                i,
                &genres,
                Some(2020 + (i % 5) as i64),
                rating,
                premiere,
                i % 7 == 0,
                i % 2 == 0,
            ));
        }
        let inserted = db.upsert_media_items("srv1", "lib1", &batch).unwrap();
        assert_eq!(inserted, 1200);

        let page0 = db.query_items_cached("srv1", &LibraryQuery {
            parent_id: Some("lib1".into()),
            sort_by: Some("SortName".into()),
            sort_order: Some("Ascending".into()),
            start_index: Some(0),
            limit: Some(100),
            ..Default::default()
        }).unwrap();
        assert_eq!(page0.total_record_count, 1200);
        assert_eq!(page0.items.len(), 100);
        assert_eq!(page0.items[0]["Id"], "item-0000");

        let page11 = db.query_items_cached("srv1", &LibraryQuery {
            parent_id: Some("lib1".into()),
            sort_by: Some("SortName".into()),
            sort_order: Some("Ascending".into()),
            start_index: Some(1100),
            limit: Some(100),
            ..Default::default()
        }).unwrap();
        assert_eq!(page11.items.len(), 100);
        assert_eq!(page11.items[99]["Id"], "item-1199");

        let sci_fi = db.query_items_cached("srv1", &LibraryQuery {
            parent_id: Some("lib1".into()),
            genres: Some("Sci-Fi".into()),
            ..Default::default()
        }).unwrap();
        assert_eq!(sci_fi.total_record_count, 400);

        let rated_desc = db.query_items_cached("srv1", &LibraryQuery {
            parent_id: Some("lib1".into()),
            sort_by: Some("CommunityRating,SortName".into()),
            sort_order: Some("Descending".into()),
            limit: Some(10),
            ..Default::default()
        }).unwrap();
        assert!(rated_desc.items[0]["CommunityRating"].as_f64().is_some());

        let rated_last = db.query_items_cached("srv1", &LibraryQuery {
            parent_id: Some("lib1".into()),
            sort_by: Some("CommunityRating,SortName".into()),
            sort_order: Some("Descending".into()),
            start_index: Some(1190),
            limit: Some(10),
            ..Default::default()
        }).unwrap();
        assert!(rated_last.items.last().unwrap().get("CommunityRating").is_none());

        db.update_item_user_data("srv1", "item-0001", Some(true), Some(true)).unwrap();
        let favs = db.query_items_cached("srv1", &LibraryQuery {
            filters: Some("IsFavorite".into()),
            search_term: Some("Movie 0001".into()),
            ..Default::default()
        }).unwrap();
        assert_eq!(favs.total_record_count, 1);
        assert_eq!(favs.items[0]["UserData"]["IsFavorite"], true);
        assert_eq!(favs.items[0]["UserData"]["Played"], true);

        drop(db);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn poster_disk_lru_evicts_oldest_and_cascade_delete_cleans_everything() {
        let dir = temp_dir("nerv_db_poster_lru");
        let db = CatalogDb::open(&dir).unwrap();

        db.put_poster_disk("srv1:i1:Primary:q", "srv1", "i1", "Primary", "image/jpeg", &vec![1u8; 250], 500).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        db.put_poster_disk("srv1:i2:Primary:q", "srv1", "i2", "Primary", "image/jpeg", &vec![2u8; 250], 500).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert!(db.get_poster_disk("srv1:i1:Primary:q").unwrap().is_some());
        std::thread::sleep(std::time::Duration::from_millis(5));
        db.put_poster_disk("srv1:i3:Primary:q", "srv1", "i3", "Primary", "image/jpeg", &vec![3u8; 250], 500).unwrap();

        assert!(db.get_poster_disk("srv1:i2:Primary:q").unwrap().is_none(), "i2 should be LRU-evicted");
        assert!(db.get_poster_disk("srv1:i1:Primary:q").unwrap().is_some(), "i1 should remain");
        assert!(db.get_poster_disk("srv1:i3:Primary:q").unwrap().is_some(), "i3 should remain");

        let stats = db.get_poster_cache_stats(512).unwrap();
        assert_eq!(stats.file_count, 2);
        assert_eq!(stats.used_bytes, 500);

        db.upsert_media_items("srv1", "lib1", &[make_movie("m1", 1, &[], None, None, None, false, false)]).unwrap();
        db.upsert_home_snapshot("srv1", &json!({"views":[]})).unwrap();
        db.delete_server_cascade("srv1").unwrap();

        assert_eq!(db.count_media_items("srv1", None).unwrap(), 0);
        assert!(db.get_home_cached("srv1").unwrap().is_none());
        assert_eq!(db.get_poster_cache_stats(512).unwrap().file_count, 0);

        drop(db);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn catalog_sanitizes_urls_and_secrets_before_persisting() {
        let dir = temp_dir("nerv_db_sanitize");
        let db = CatalogDb::open(&dir).unwrap();

        let dirty = json!({
            "Id": "mov-secret-1",
            "Name": "Secret Movie",
            "Type": "Movie",
            "ExternalUrls": [{"Name": "IMDb", "Url": "https://private.emby.example.com:8443/secret"}],
            "MediaSources": [{
                "Id": "ms1",
                "DirectStreamUrl": "https://private.emby.example.com:8443/emby/Videos/1/stream.mkv?api_key=tok_leak_999",
                "Path": "https://private.emby.example.com:8443/media/BladeRunner.mkv?X-Emby-Token=tok_leak_888"
            }]
        });

        db.upsert_media_items("srv1", "lib1", &[dirty.clone()]).unwrap();
        db.upsert_item_detail("srv1", "mov-secret-1", &json!({"item": dirty, "seasons": [], "similar": []})).unwrap();

        let queried = db.query_items_cached("srv1", &LibraryQuery::default()).unwrap();
        let dumped = serde_json::to_string(&queried).unwrap();
        assert!(!dumped.contains("private.emby.example.com"), "leaked domain: {dumped}");
        assert!(!dumped.contains("tok_leak_999"), "leaked token: {dumped}");
        assert!(!dumped.contains("tok_leak_888"), "leaked token: {dumped}");
        assert!(!dumped.contains("DirectStreamUrl"), "DirectStreamUrl not stripped: {dumped}");
        assert!(!dumped.contains("ExternalUrls"), "ExternalUrls not stripped: {dumped}");
        assert_eq!(queried.items[0]["MediaSources"][0]["Path"], "BladeRunner.mkv");

        drop(db);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn concurrent_put_poster_disk_keeps_metadata_and_files_consistent() {
        use std::sync::Arc;
        let dir = temp_dir("nerv_db_poster_concurrent");
        let db = Arc::new(CatalogDb::open(&dir).unwrap());
        let mut handles = Vec::new();

        for t in 0..4 {
            let db_c = db.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..20 {
                    let key = format!("srv1:item-{}:Primary:q", (t * 20 + i) % 10);
                    db_c.put_poster_disk(
                        &key,
                        "srv1",
                        &format!("item-{}", (t * 20 + i) % 10),
                        "Primary",
                        "image/jpeg",
                        &vec![(t as u8) + 1; 200],
                        1000,
                    )
                    .unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        let stats = db.get_poster_cache_stats(512).unwrap();
        assert!(stats.used_bytes <= 1000, "used_bytes={} exceeded quota", stats.used_bytes);

        let conn = db.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT cache_key, file_name FROM poster_lru").unwrap();
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        for (_, fname) in rows {
            assert!(
                db.poster_cache_dir().join(&fname).is_file(),
                "missing disk file for {fname}"
            );
        }
        drop(stmt);
        drop(conn);
        drop(db);
        let _ = fs::remove_dir_all(dir);
    }
}
