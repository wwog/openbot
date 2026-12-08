//! Bot 目录：Profile 的版本化注册表；SQLite 持久化 + 内存实现。
//! 负责同 id+version 的幂等/冲突判断、latest 读取、目录过滤；不负责 Bot turn 调度。
//! SQLite 只存 profile/发现卡/层级元数据，不存 BotThread 事件正文。

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use openbot_core::{
    BotId, BotLevel, BotProfile, BotProfileError, BotRecord, BotScope, BotVisibility,
};
use rusqlite::OptionalExtension;
use tokio::sync::RwLock;

use crate::records::RecordError;
use crate::sqlite::SqliteStore;

/// Bot 目录过滤条件；层级过滤由调用方传入 viewer 的可见范围。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BotListFilter {
    pub scope: Option<BotScope>,
    /// 空表示不过滤。
    pub visibilities: Vec<BotVisibility>,
    pub min_level: Option<BotLevel>,
    pub max_level: Option<BotLevel>,
    /// true 时返回所有版本；默认只返回每个 id 的最新版本。
    pub include_all_versions: bool,
    pub limit: Option<usize>,
}

impl BotListFilter {
    #[must_use]
    pub fn matches(&self, record: &BotRecord) -> bool {
        let profile = &record.profile;
        if let Some(scope) = &self.scope
            && &profile.scope != scope
        {
            return false;
        }
        if !self.visibilities.is_empty() && !self.visibilities.contains(&profile.visibility) {
            return false;
        }
        if let Some(min) = self.min_level
            && profile.level < min
        {
            return false;
        }
        if let Some(max) = self.max_level
            && profile.level > max
        {
            return false;
        }
        true
    }
}

/// Bot 目录错误。
#[derive(Debug, thiserror::Error)]
pub enum BotRegistryError {
    #[error("invalid bot profile: {0}")]
    Invalid(#[from] BotProfileError),
    #[error("bot {id} version {version} already exists with different content")]
    VersionConflict { id: String, version: u32 },
    #[error("bot store error: {0}")]
    Store(String),
}

impl From<RecordError> for BotRegistryError {
    fn from(error: RecordError) -> Self {
        Self::Store(error.to_string())
    }
}

/// Bot Profile 目录端口。
#[async_trait]
pub trait BotRegistry: Send + Sync {
    /// 注册一个不可变版本；同 id+version 同内容幂等，不同内容冲突。
    async fn register(&self, profile: BotProfile) -> Result<BotRecord, BotRegistryError>;
    /// 读取某个 id 的最新版本。
    async fn get(&self, id: &BotId) -> Result<Option<BotRecord>, BotRegistryError>;
    /// 读取指定版本。
    async fn get_version(
        &self,
        id: &BotId,
        version: u32,
    ) -> Result<Option<BotRecord>, BotRegistryError>;
    async fn list(&self, filter: &BotListFilter) -> Result<Vec<BotRecord>, BotRegistryError>;
    /// 删除一个 id 的所有版本；返回是否删除了记录。
    async fn delete(&self, id: &BotId) -> Result<bool, BotRegistryError>;
}

pub type SharedBotRegistry = Arc<dyn BotRegistry>;

/// 内存目录；测试与未配置 SQLite 的嵌入场景使用。
#[derive(Debug, Default)]
pub struct InMemoryBotRegistry {
    records: RwLock<HashMap<(BotId, u32), BotRecord>>,
}

impl InMemoryBotRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl BotRegistry for InMemoryBotRegistry {
    async fn register(&self, profile: BotProfile) -> Result<BotRecord, BotRegistryError> {
        profile.validate()?;
        let key = (profile.id.clone(), profile.version);
        let hash = profile.compute_content_hash();
        let mut records = self.records.write().await;
        if let Some(existing) = records.get(&key) {
            if existing.profile.compute_content_hash() == hash {
                return Ok(existing.clone());
            }
            return Err(BotRegistryError::VersionConflict {
                id: profile.id.as_str().to_owned(),
                version: profile.version,
            });
        }
        let now = now_ms();
        let record = BotRecord {
            profile,
            created_at_ms: now,
            updated_at_ms: now,
        };
        records.insert(key, record.clone());
        Ok(record)
    }

    async fn get(&self, id: &BotId) -> Result<Option<BotRecord>, BotRegistryError> {
        let records = self.records.read().await;
        Ok(records
            .values()
            .filter(|record| &record.profile.id == id)
            .max_by_key(|record| record.profile.version)
            .cloned())
    }

    async fn get_version(
        &self,
        id: &BotId,
        version: u32,
    ) -> Result<Option<BotRecord>, BotRegistryError> {
        let records = self.records.read().await;
        Ok(records.get(&(id.clone(), version)).cloned())
    }

    async fn list(&self, filter: &BotListFilter) -> Result<Vec<BotRecord>, BotRegistryError> {
        let records = self.records.read().await;
        let mut latest: HashMap<BotId, BotRecord> = HashMap::new();
        for record in records.values() {
            let entry = latest
                .entry(record.profile.id.clone())
                .or_insert_with(|| record.clone());
            if record.profile.version > entry.profile.version {
                *entry = record.clone();
            }
        }
        let mut values = if filter.include_all_versions {
            records.values().cloned().collect::<Vec<_>>()
        } else {
            latest.into_values().collect()
        };
        values.retain(|record| filter.matches(record));
        values.sort_by(|left, right| {
            left.profile
                .id
                .as_str()
                .cmp(right.profile.id.as_str())
                .then(left.profile.version.cmp(&right.profile.version))
        });
        if let Some(limit) = filter.limit {
            values.truncate(limit);
        }
        Ok(values)
    }

    async fn delete(&self, id: &BotId) -> Result<bool, BotRegistryError> {
        let mut records = self.records.write().await;
        let before = records.len();
        records.retain(|(record_id, _), _| record_id != id);
        Ok(records.len() != before)
    }
}

#[async_trait]
impl BotRegistry for SqliteStore {
    async fn register(&self, profile: BotProfile) -> Result<BotRecord, BotRegistryError> {
        profile.validate()?;
        let hash = profile.compute_content_hash();
        let profile_for_return = profile.clone();
        let id = profile.id.as_str().to_owned();
        let id_for_error = id.clone();
        let version = profile.version;
        let spec_json = serde_json::to_string(&profile)
            .map_err(|error| BotRegistryError::Store(error.to_string()))?;
        let record = self
            .call(move |conn| {
                let now = now_ms();
                conn.execute(
                    "INSERT INTO bots (id, version, name, content_hash, spec_json, created_at_ms, updated_at_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
                     ON CONFLICT(id, version) DO NOTHING",
                    rusqlite::params![
                        id,
                        i64::from(version),
                        profile_for_return.name.clone(),
                        hash,
                        spec_json,
                        i64::try_from(now).unwrap_or(i64::MAX),
                    ],
                )?;
                let row: Option<(String, i64, i64)> = conn
                    .query_row(
                        "SELECT content_hash, created_at_ms, updated_at_ms
                         FROM bots WHERE id = ?1 AND version = ?2",
                        rusqlite::params![id, i64::from(version)],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?;
                let Some((stored_hash, created_at_ms, updated_at_ms)) = row else {
                    return Err(RecordError::Db(format!(
                        "bot {id} version {version} vanished after insert"
                    )));
                };
                if stored_hash != hash {
                    return Err(RecordError::Invalid(format!(
                        "version_conflict:{id}:{version}"
                    )));
                }
                Ok(BotRecord {
                    profile: profile_for_return,
                    created_at_ms: u64::try_from(created_at_ms).unwrap_or(0),
                    updated_at_ms: u64::try_from(updated_at_ms).unwrap_or(0),
                })
            })
            .await
            .map_err(|error| match error {
                RecordError::Invalid(message)
                    if message == format!("version_conflict:{id_for_error}:{version}") =>
                {
                    BotRegistryError::VersionConflict {
                        id: id_for_error.clone(),
                        version,
                    }
                }
                other => BotRegistryError::Store(other.to_string()),
            })?;
        Ok(record)
    }

    async fn get(&self, id: &BotId) -> Result<Option<BotRecord>, BotRegistryError> {
        let id = id.as_str().to_owned();
        self.call(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT spec_json, created_at_ms, updated_at_ms FROM bots
                     WHERE id = ?1 ORDER BY version DESC LIMIT 1",
                    rusqlite::params![id],
                    row_to_record,
                )
                .optional()?)
        })
        .await
        .map_err(BotRegistryError::from)
    }

    async fn get_version(
        &self,
        id: &BotId,
        version: u32,
    ) -> Result<Option<BotRecord>, BotRegistryError> {
        let id = id.as_str().to_owned();
        self.call(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT spec_json, created_at_ms, updated_at_ms FROM bots
                     WHERE id = ?1 AND version = ?2",
                    rusqlite::params![id, i64::from(version)],
                    row_to_record,
                )
                .optional()?)
        })
        .await
        .map_err(BotRegistryError::from)
    }

    async fn list(&self, filter: &BotListFilter) -> Result<Vec<BotRecord>, BotRegistryError> {
        let all = self
            .call(|conn| {
                let mut statement = conn.prepare(
                    "SELECT spec_json, created_at_ms, updated_at_ms FROM bots
                     ORDER BY id, version",
                )?;
                let rows = statement.query_map([], row_to_record)?;
                let mut records = Vec::new();
                for row in rows {
                    records.push(row?);
                }
                Ok(records)
            })
            .await
            .map_err(BotRegistryError::from)?;
        let mut latest: HashMap<BotId, BotRecord> = HashMap::new();
        for record in &all {
            let entry = latest
                .entry(record.profile.id.clone())
                .or_insert_with(|| record.clone());
            if record.profile.version > entry.profile.version {
                *entry = record.clone();
            }
        }
        let mut values = if filter.include_all_versions {
            all
        } else {
            latest.into_values().collect()
        };
        values.retain(|record| filter.matches(record));
        values.sort_by(|left, right| {
            left.profile
                .id
                .as_str()
                .cmp(right.profile.id.as_str())
                .then(left.profile.version.cmp(&right.profile.version))
        });
        if let Some(limit) = filter.limit {
            values.truncate(limit);
        }
        Ok(values)
    }

    async fn delete(&self, id: &BotId) -> Result<bool, BotRegistryError> {
        let id = id.as_str().to_owned();
        self.call(move |conn| {
            let rows = conn.execute("DELETE FROM bots WHERE id = ?1", rusqlite::params![id])?;
            Ok(rows > 0)
        })
        .await
        .map_err(BotRegistryError::from)
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotRecord> {
    let spec_json: String = row.get(0)?;
    let profile: BotProfile = serde_json::from_str(&spec_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let created_at_ms: i64 = row.get(1)?;
    let updated_at_ms: i64 = row.get(2)?;
    Ok(BotRecord {
        profile,
        created_at_ms: u64::try_from(created_at_ms).unwrap_or(0),
        updated_at_ms: u64::try_from(updated_at_ms).unwrap_or(0),
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
#[path = "bot_registry_test.rs"]
mod tests;
