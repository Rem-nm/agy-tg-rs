use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ConversationSummary {
    pub conversation_id: String,
    pub title: String,
    pub preview: String,
    pub step_count: i64,
    #[allow(dead_code)]
    pub last_modified_time: String,
}

fn open_ro(db_path: &Path) -> Result<Connection> {
    Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("failed to open agy SQLite DB {}", db_path.display()))
}

pub fn list_recent_conversations(db_path: &Path, limit: usize) -> Result<Vec<ConversationSummary>> {
    let conn = open_ro(db_path)?;
    let mut stmt = conn.prepare(
        "SELECT conversation_id, title, preview, step_count, CAST(last_modified_time AS TEXT)
         FROM conversation_summaries
         WHERE (parent_conversation_id = '' OR parent_conversation_id IS NULL)
         ORDER BY last_modified_time DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit as i64], |r| {
        Ok(ConversationSummary {
            conversation_id: r.get(0)?,
            title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            preview: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            step_count: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            last_modified_time: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
        })
    })?;

    let mut out = Vec::new();
    for r in rows.flatten() {
        out.push(r);
    }
    Ok(out)
}

pub fn find_conversation(db_path: &Path, query: &str) -> Result<Option<ConversationSummary>> {
    let conn = open_ro(db_path)?;
    let q = query.trim();
    if q.is_empty() {
        return Ok(None);
    }
    let like_prefix = format!("{q}%");
    let like_contains = format!("%{q}%");
    let mut stmt = conn.prepare(
        "SELECT conversation_id, title, preview, step_count, CAST(last_modified_time AS TEXT)
         FROM conversation_summaries
         WHERE conversation_id = ?1
            OR conversation_id LIKE ?2
            OR title LIKE ?3
         ORDER BY CASE WHEN conversation_id = ?1 THEN 0 WHEN conversation_id LIKE ?2 THEN 1 ELSE 2 END,
                  last_modified_time DESC
         LIMIT 1",
    )?;
    let mut rows = stmt.query_map([q, &like_prefix, &like_contains], |r| {
        Ok(ConversationSummary {
            conversation_id: r.get(0)?,
            title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            preview: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            step_count: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
            last_modified_time: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
        })
    })?;
    Ok(rows.next().transpose()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_filters_conversation_summaries_ro() {
        let path = std::env::temp_dir().join(format!(
            "agy-tg-rs-db-test-{}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE conversation_summaries (
                    conversation_id TEXT PRIMARY KEY,
                    title TEXT,
                    preview TEXT,
                    step_count INTEGER,
                    last_modified_time INTEGER,
                    parent_conversation_id TEXT
                );
                INSERT INTO conversation_summaries VALUES
                    ('00000000-0000-0000-0000-000000000001', '聊天', 'hi', 42, 2000, ''),
                    ('aaaa1111-2222-3333-4444-555566667777', '部署测试', 'ok', 10, 1000, NULL),
                    ('sub-9999', '子任务', 'sub', 3, 3000, '00000000-0000-0000-0000-000000000001');",
            )
            .unwrap();
        }

        let list = list_recent_conversations(&path, 5).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].title, "聊天");
        assert_eq!(list[1].title, "部署测试");

        let found = find_conversation(&path, "00000000").unwrap().unwrap();
        assert_eq!(found.title, "聊天");
        assert_eq!(found.step_count, 42);

        let _ = std::fs::remove_file(&path);
    }
}
