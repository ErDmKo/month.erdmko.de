use actix_web::web;
use rusqlite;
use serde::{Deserialize, Serialize};

use super::error::{ChatError, ChatResult};
use crate::app::AppCtx;
use crate::attachments::db::{AttachmentMeta, get_attachments_for_messages};
use crate::chat::service::{
    HISTORY_LIMIT, MAX_MESSAGE_LEN, MAX_MESSAGES_BYTES_PER_USER, MAX_MESSAGES_STORAGE_BYTES,
    MAX_ROOMS_STORAGE_BYTES,
};

pub static CHAT_ROOMS_TABLE: &str = "rooms";
pub static CHAT_ROOM_MEMBERS_TABLE: &str = "room_members";
pub static CHAT_MESSAGES_TABLE: &str = "messages";
pub static CHAT_CALL_DECLINE_BANS_TABLE: &str = "call_decline_bans";
pub const CALL_DECLINE_BAN_DURATION_SECS: i64 = 3600;
pub const ROOM_VISIBILITY_PUBLIC: &str = "public";
pub const ROOM_VISIBILITY_PRIVATE: &str = "private";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivateRoom {
    pub id: i64,
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomAccess {
    Public,
    PrivateMember {
        room_id: i64,
        peer_nickname: Option<String>,
    },
    Forbidden,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: i64,
    pub room_id: i64,
    pub sender_id: String,
    pub sender_name: String,
    pub body: String,
    pub created_at: String,
    #[serde(default)]
    pub attachments: Vec<AttachmentMeta>,
}

fn ensure_foreign_keys(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute("PRAGMA foreign_keys = ON", ())?;
    Ok(())
}

pub(crate) fn table_has_column(
    conn: &rusqlite::Connection,
    table: &str,
    column: &str,
) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(format!("PRAGMA table_info({table})").as_str())?;
    let mut rows = stmt.query(())?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn init_chat_schema(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    ensure_foreign_keys(conn)?;
    let chat_rooms_query = format!(
        "\
       CREATE TABLE IF NOT EXISTS {CHAT_ROOMS_TABLE} (
       id INTEGER PRIMARY KEY AUTOINCREMENT,
       slug TEXT NOT NULL UNIQUE,
       visibility TEXT NOT NULL DEFAULT 'public',
       created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
    );"
    );
    conn.execute(&chat_rooms_query, ())?;

    if !table_has_column(conn, CHAT_ROOMS_TABLE, "visibility")? {
        conn.execute(
            format!(
                "ALTER TABLE {CHAT_ROOMS_TABLE} ADD COLUMN visibility TEXT NOT NULL DEFAULT 'public'"
            )
            .as_str(),
            (),
        )?;
    }

    let room_members_query = format!(
        "\
       CREATE TABLE IF NOT EXISTS {CHAT_ROOM_MEMBERS_TABLE} (
       room_id INTEGER NOT NULL,
       wallet_address TEXT NOT NULL,
       PRIMARY KEY (room_id, wallet_address),
       FOREIGN KEY(room_id) REFERENCES {CHAT_ROOMS_TABLE}(id) ON DELETE CASCADE
    );"
    );
    conn.execute(&room_members_query, ())?;

    conn.execute(
        format!(
            "CREATE INDEX IF NOT EXISTS idx_room_members_wallet ON {CHAT_ROOM_MEMBERS_TABLE}(wallet_address)"
        )
        .as_str(),
        (),
    )?;

    let chat_messages_query = format!(
        "\
       CREATE TABLE IF NOT EXISTS {CHAT_MESSAGES_TABLE} (
       id INTEGER PRIMARY KEY AUTOINCREMENT,
       room_id INTEGER NOT NULL,
       sender_id TEXT NOT NULL,
       sender_name TEXT NOT NULL,
       body TEXT NOT NULL CHECK(length(body) <= {MAX_MESSAGE_LEN}),
       created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
       FOREIGN KEY(room_id) REFERENCES {CHAT_ROOMS_TABLE}(id) ON DELETE CASCADE
    );"
    );
    conn.execute(&chat_messages_query, ())?;

    conn.execute(
        format!(
            "CREATE INDEX IF NOT EXISTS idx_messages_room_created_at ON {CHAT_MESSAGES_TABLE}(room_id, created_at)"
        )
        .as_str(),
        (),
    )?;

    conn.execute(
        format!(
            "CREATE INDEX IF NOT EXISTS idx_messages_sender_id ON {CHAT_MESSAGES_TABLE}(sender_id, id)"
        )
        .as_str(),
        (),
    )?;

    let call_decline_bans_query = format!(
        "\
       CREATE TABLE IF NOT EXISTS {CHAT_CALL_DECLINE_BANS_TABLE} (
       caller_wallet TEXT NOT NULL,
       callee_wallet TEXT NOT NULL,
       expires_at INTEGER NOT NULL,
       PRIMARY KEY (caller_wallet, callee_wallet)
    );"
    );
    conn.execute(&call_decline_bans_query, ())?;

    conn.execute(
        format!(
            "CREATE INDEX IF NOT EXISTS idx_call_decline_bans_expires_at ON {CHAT_CALL_DECLINE_BANS_TABLE}(expires_at)"
        )
        .as_str(),
        (),
    )?;

    Ok(())
}

fn validate_chat_message_body(body: &str) -> ChatResult<String> {
    let trimmed = body.trim();
    let body_len = trimmed.chars().count();
    if body_len == 0 || body_len > MAX_MESSAGE_LEN {
        return Err(ChatError::validation(format!(
            "message length must be between 1 and {MAX_MESSAGE_LEN}"
        )));
    }
    Ok(trimmed.to_string())
}

fn enforce_user_messages_storage_limit(
    conn: &rusqlite::Connection,
    sender_id: &str,
    max_bytes: usize,
) -> rusqlite::Result<()> {
    let max_bytes = max_bytes as i64;
    loop {
        let current_total: i64 = conn.query_row(
            format!(
                "SELECT COALESCE(SUM(LENGTH(body)), 0)
                 FROM {CHAT_MESSAGES_TABLE}
                 WHERE sender_id = ?1"
            )
            .as_str(),
            (sender_id,),
            |row| row.get(0),
        )?;
        if current_total <= max_bytes {
            return Ok(());
        }
        let deleted = conn.execute(
            format!(
                "DELETE FROM {CHAT_MESSAGES_TABLE}
                 WHERE id IN (
                     SELECT id FROM {CHAT_MESSAGES_TABLE}
                     WHERE sender_id = ?1
                     ORDER BY id ASC
                     LIMIT 1
                 )"
            )
            .as_str(),
            (sender_id,),
        )?;
        if deleted == 0 {
            return Ok(());
        }
    }
}

fn enforce_messages_storage_limit(
    conn: &rusqlite::Connection,
    max_bytes: usize,
) -> rusqlite::Result<()> {
    let max_bytes = max_bytes as i64;
    loop {
        let current_total: i64 = conn.query_row(
            format!("SELECT COALESCE(SUM(LENGTH(body)), 0) FROM {CHAT_MESSAGES_TABLE}").as_str(),
            (),
            |row| row.get(0),
        )?;
        if current_total <= max_bytes {
            return Ok(());
        }
        let deleted = conn.execute(
            format!(
                "DELETE FROM {CHAT_MESSAGES_TABLE}
                 WHERE id IN (SELECT id FROM {CHAT_MESSAGES_TABLE} ORDER BY id ASC LIMIT 1)"
            )
            .as_str(),
            (),
        )?;
        if deleted == 0 {
            return Ok(());
        }
    }
}

fn featured_room_slugs() -> Vec<&'static str> {
    crate::pages::chat::PUBLIC_CHAT_ROOMS
        .iter()
        .map(|r| r.slug)
        .collect()
}

fn collect_protected_room_ids(extra_room_id: i64) -> Vec<i64> {
    let mut ids = crate::pages::chat::chat_actor::CHAT_ROOMS.active_room_ids();
    ids.extend(crate::voice::active_voice_room_ids());
    ids.push(extra_room_id);
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn enforce_rooms_storage_limit(
    conn: &rusqlite::Connection,
    max_bytes: usize,
    protected_slugs: &[&str],
    protected_room_ids: &[i64],
) -> rusqlite::Result<()> {
    let max_bytes = max_bytes as i64;

    let mut conditions = Vec::new();
    let mut params: Vec<rusqlite::types::Value> = Vec::new();

    if !protected_slugs.is_empty() {
        let placeholders: Vec<String> = protected_slugs
            .iter()
            .map(|slug| {
                params.push(rusqlite::types::Value::Text((*slug).to_string()));
                format!("?{}", params.len())
            })
            .collect();
        conditions.push(format!("r.slug NOT IN ({})", placeholders.join(", ")));
    }

    if !protected_room_ids.is_empty() {
        let placeholders: Vec<String> = protected_room_ids
            .iter()
            .map(|id| {
                params.push(rusqlite::types::Value::Integer(*id));
                format!("?{}", params.len())
            })
            .collect();
        conditions.push(format!("r.id NOT IN ({})", placeholders.join(", ")));
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };

    let delete_sql = format!(
        "DELETE FROM {CHAT_ROOMS_TABLE}
         WHERE id IN (
            SELECT r.id
            FROM {CHAT_ROOMS_TABLE} r
            LEFT JOIN {CHAT_MESSAGES_TABLE} m ON m.room_id = r.id
            {where_clause}
            GROUP BY r.id
            ORDER BY COALESCE(MAX(m.id), 0) ASC, r.id ASC
            LIMIT 1
         )"
    );

    loop {
        let current_total: i64 = conn.query_row(
            format!("SELECT COALESCE(SUM(LENGTH(slug)), 0) FROM {CHAT_ROOMS_TABLE}").as_str(),
            (),
            |row| row.get(0),
        )?;
        if current_total <= max_bytes {
            return Ok(());
        }
        let deleted = conn.execute(&delete_sql, rusqlite::params_from_iter(params.iter()))?;
        if deleted == 0 {
            return Ok(());
        }
    }
}

fn generate_private_room_slug() -> String {
    let mut bytes = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut bytes);
    hex::encode(bytes)
}

pub fn get_or_create_private_pair_room(
    conn: &mut rusqlite::Connection,
    wallet_1: &str,
    wallet_2: &str,
) -> ChatResult<PrivateRoom> {
    let w1 = crate::auth::service::normalize_wallet_address(wallet_1)
        .map_err(|err| ChatError::validation(err.message()))?;
    let w2 = crate::auth::service::normalize_wallet_address(wallet_2)
        .map_err(|err| ChatError::validation(err.message()))?;
    if w1 == w2 {
        return Err(ChatError::validation(
            "Cannot create a private 1-on-1 room with yourself.",
        ));
    }
    ensure_foreign_keys(conn)
        .map_err(|err| ChatError::internal("Failed to enable foreign keys.", format!("{err:?}")))?;

    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|err| {
            ChatError::internal(
                "Failed to start private room transaction.",
                format!("{err:?}"),
            )
        })?;

    let existing: Option<(i64, String)> = rusqlite::OptionalExtension::optional(
        tx.query_row(
            format!(
                "SELECT r.id, r.slug
             FROM {CHAT_ROOMS_TABLE} r
             JOIN {CHAT_ROOM_MEMBERS_TABLE} rm ON rm.room_id = r.id
             WHERE r.visibility = ?1
             GROUP BY r.id, r.slug
             HAVING COUNT(*) = 2
                AND SUM(CASE WHEN rm.wallet_address IN (?2, ?3) THEN 1 ELSE 0 END) = 2
             ORDER BY r.id ASC
             LIMIT 1"
            )
            .as_str(),
            (ROOM_VISIBILITY_PRIVATE, &w1, &w2),
            |row| Ok((row.get(0)?, row.get(1)?)),
        ),
    )
    .map_err(|err| {
        ChatError::internal("Failed to query existing private room.", format!("{err:?}"))
    })?;

    if let Some((id, slug)) = existing {
        tx.commit().map_err(|err| {
            ChatError::internal("Failed to commit private room lookup.", format!("{err:?}"))
        })?;
        return Ok(PrivateRoom { id, slug });
    }

    let mut inserted_room: Option<PrivateRoom> = None;
    for _ in 0..4 {
        let slug = generate_private_room_slug();
        match tx.execute(
            format!("INSERT INTO {CHAT_ROOMS_TABLE} (slug, visibility) VALUES (?1, ?2)").as_str(),
            (&slug, ROOM_VISIBILITY_PRIVATE),
        ) {
            Ok(_) => {
                inserted_room = Some(PrivateRoom {
                    id: tx.last_insert_rowid(),
                    slug,
                });
                break;
            }
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                continue;
            }
            Err(err) => {
                return Err(ChatError::internal(
                    "Failed to insert private room.",
                    format!("{err:?}"),
                ));
            }
        }
    }

    let room = inserted_room.ok_or_else(|| {
        ChatError::internal(
            "Failed to generate unique private room slug.",
            "slug collision retry exhausted",
        )
    })?;

    tx.execute(
        format!("INSERT INTO {CHAT_ROOM_MEMBERS_TABLE} (room_id, wallet_address) VALUES (?1, ?2)")
            .as_str(),
        (room.id, &w1),
    )
    .map_err(|err| ChatError::internal("Failed to add first room member.", format!("{err:?}")))?;
    tx.execute(
        format!("INSERT INTO {CHAT_ROOM_MEMBERS_TABLE} (room_id, wallet_address) VALUES (?1, ?2)")
            .as_str(),
        (room.id, &w2),
    )
    .map_err(|err| ChatError::internal("Failed to add second room member.", format!("{err:?}")))?;

    let protected_slugs = featured_room_slugs();
    let protected_room_ids = collect_protected_room_ids(room.id);
    enforce_rooms_storage_limit(
        &tx,
        MAX_ROOMS_STORAGE_BYTES,
        &protected_slugs,
        &protected_room_ids,
    )
    .map_err(|err| {
        ChatError::internal("Failed to enforce room storage limit.", format!("{err:?}"))
    })?;

    tx.commit().map_err(|err| {
        ChatError::internal(
            "Failed to commit private room creation.",
            format!("{err:?}"),
        )
    })?;

    Ok(room)
}

pub fn record_call_decline_ban(
    conn: &rusqlite::Connection,
    caller_wallet: &str,
    callee_wallet: &str,
    now_unix: i64,
    duration_secs: i64,
) -> ChatResult<i64> {
    let caller = crate::auth::service::normalize_wallet_address(caller_wallet)
        .map_err(|err| ChatError::validation(err.message()))?;
    let callee = crate::auth::service::normalize_wallet_address(callee_wallet)
        .map_err(|err| ChatError::validation(err.message()))?;
    let expires_at = now_unix.saturating_add(duration_secs.max(1));

    conn.execute(
        format!(
            "DELETE FROM {CHAT_CALL_DECLINE_BANS_TABLE}
             WHERE expires_at <= ?1"
        )
        .as_str(),
        (now_unix,),
    )
    .map_err(|err| ChatError::internal("Failed to prune expired call bans.", format!("{err:?}")))?;

    conn.execute(
        format!(
            "INSERT INTO {CHAT_CALL_DECLINE_BANS_TABLE} (caller_wallet, callee_wallet, expires_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(caller_wallet, callee_wallet)
             DO UPDATE SET expires_at = excluded.expires_at"
        )
        .as_str(),
        (&caller, &callee, expires_at),
    )
    .map_err(|err| ChatError::internal("Failed to record call decline ban.", format!("{err:?}")))?;

    Ok(expires_at)
}

pub fn has_active_call_decline_ban(
    conn: &rusqlite::Connection,
    caller_wallet: &str,
    callee_wallet: &str,
    now_unix: i64,
) -> ChatResult<bool> {
    let caller = crate::auth::service::normalize_wallet_address(caller_wallet)
        .map_err(|err| ChatError::validation(err.message()))?;
    let callee = crate::auth::service::normalize_wallet_address(callee_wallet)
        .map_err(|err| ChatError::validation(err.message()))?;

    let expires_at: Option<i64> = rusqlite::OptionalExtension::optional(
        conn.query_row(
            format!(
                "SELECT expires_at
             FROM {CHAT_CALL_DECLINE_BANS_TABLE}
             WHERE caller_wallet = ?1 AND callee_wallet = ?2"
            )
            .as_str(),
            (&caller, &callee),
            |row| row.get(0),
        ),
    )
    .map_err(|err| ChatError::internal("Failed to query call decline ban.", format!("{err:?}")))?;

    match expires_at {
        Some(ts) if ts > now_unix => Ok(true),
        Some(_) => {
            let _ = conn.execute(
                format!(
                    "DELETE FROM {CHAT_CALL_DECLINE_BANS_TABLE}
                     WHERE caller_wallet = ?1 AND callee_wallet = ?2 AND expires_at <= ?3"
                )
                .as_str(),
                (&caller, &callee, now_unix),
            );
            Ok(false)
        }
        None => Ok(false),
    }
}

pub fn clear_call_decline_ban(
    conn: &rusqlite::Connection,
    caller_wallet: &str,
    callee_wallet: &str,
) -> ChatResult<()> {
    let caller = crate::auth::service::normalize_wallet_address(caller_wallet)
        .map_err(|err| ChatError::validation(err.message()))?;
    let callee = crate::auth::service::normalize_wallet_address(callee_wallet)
        .map_err(|err| ChatError::validation(err.message()))?;

    conn.execute(
        format!(
            "DELETE FROM {CHAT_CALL_DECLINE_BANS_TABLE}
             WHERE caller_wallet = ?1 AND callee_wallet = ?2"
        )
        .as_str(),
        (&caller, &callee),
    )
    .map_err(|err| ChatError::internal("Failed to clear call decline ban.", format!("{err:?}")))?;

    Ok(())
}

pub fn check_room_access(
    conn: &rusqlite::Connection,
    room_slug: &str,
    wallet_address: &str,
) -> ChatResult<RoomAccess> {
    let room = room_slug.trim();
    if room.is_empty() {
        return Err(ChatError::validation("room slug is required"));
    }
    let normalized_wallet = wallet_address.trim().to_ascii_lowercase();
    if normalized_wallet.is_empty() {
        return Err(ChatError::validation("wallet address is required"));
    }

    let found: Option<(i64, String)> = rusqlite::OptionalExtension::optional(conn.query_row(
        format!("SELECT id, visibility FROM {CHAT_ROOMS_TABLE} WHERE slug = ?1").as_str(),
        (room,),
        |row| Ok((row.get(0)?, row.get(1)?)),
    ))
    .map_err(|err| ChatError::internal("Failed to load room visibility.", format!("{err:?}")))?;

    let Some((room_id, visibility)) = found else {
        return Ok(RoomAccess::Public);
    };

    if visibility == ROOM_VISIBILITY_PUBLIC {
        return Ok(RoomAccess::Public);
    }

    let is_member: i64 = conn
        .query_row(
            format!(
                "SELECT COUNT(*)
                 FROM {CHAT_ROOM_MEMBERS_TABLE}
                 WHERE room_id = ?1 AND wallet_address = ?2"
            )
            .as_str(),
            (room_id, &normalized_wallet),
            |row| row.get(0),
        )
        .map_err(|err| {
            ChatError::internal("Failed to check room membership.", format!("{err:?}"))
        })?;

    if is_member == 0 {
        return Ok(RoomAccess::Forbidden);
    }

    let mut stmt = conn
        .prepare(
            format!(
                "SELECT wallet_address
                 FROM {CHAT_ROOM_MEMBERS_TABLE}
                 WHERE room_id = ?1
                 ORDER BY wallet_address ASC"
            )
            .as_str(),
        )
        .map_err(|err| {
            ChatError::internal("Failed to prepare room members query.", format!("{err:?}"))
        })?;
    let members: Vec<String> = stmt
        .query_map((room_id,), |row| row.get(0))
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|err| ChatError::internal("Failed to load room members.", format!("{err:?}")))?;

    let peer_nickname = if members.len() == 2 {
        if let Some(peer_wallet) = members.iter().find(|w| **w != normalized_wallet) {
            rusqlite::OptionalExtension::optional(
                conn.query_row(
                    format!(
                        "SELECT nickname FROM {} WHERE wallet_address = ?1",
                        crate::auth::db::WALLET_PROFILES_TABLE
                    )
                    .as_str(),
                    (peer_wallet,),
                    |row| row.get::<_, Option<String>>(0),
                ),
            )
            .map_err(|err| {
                ChatError::internal("Failed to load peer nickname.", format!("{err:?}"))
            })?
            .flatten()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
        } else {
            None
        }
    } else {
        None
    };

    Ok(RoomAccess::PrivateMember {
        room_id,
        peer_nickname,
    })
}

pub async fn create_room_if_not_exists(
    app_ctx: &web::Data<AppCtx>,
    room_slug: &str,
) -> ChatResult<i64> {
    let room = room_slug.trim();
    if room.is_empty() {
        return Err(ChatError::validation("room slug is required"));
    }
    let pool = app_ctx.pool.clone();
    let room_slug = room.to_string();
    let conn = web::block(move || pool.get())
        .await
        .map_err(|err| ChatError::internal("DB worker failure.", format!("{err:?}")))?
        .map_err(|err| {
            ChatError::internal("Failed to acquire DB connection.", format!("{err:?}"))
        })?;
    ensure_foreign_keys(&conn)
        .map_err(|err| ChatError::internal("Failed to enable foreign keys.", format!("{err:?}")))?;
    conn.execute(
        format!("INSERT OR IGNORE INTO {CHAT_ROOMS_TABLE} (slug) VALUES (?1)").as_str(),
        (&room_slug,),
    )
    .map_err(|err| ChatError::internal("Failed to create room.", format!("{err:?}")))?;
    let room_id: i64 = conn
        .query_row(
            format!("SELECT id FROM {CHAT_ROOMS_TABLE} WHERE slug = ?1").as_str(),
            (&room_slug,),
            |row| row.get(0),
        )
        .map_err(|err| ChatError::internal("Failed to resolve room id.", format!("{err:?}")))?;
    let protected_slugs = featured_room_slugs();
    let protected_room_ids = collect_protected_room_ids(room_id);
    enforce_rooms_storage_limit(
        &conn,
        MAX_ROOMS_STORAGE_BYTES,
        &protected_slugs,
        &protected_room_ids,
    )
    .map_err(|err| {
        ChatError::internal("Failed to enforce room storage limit.", format!("{err:?}"))
    })?;
    Ok(room_id)
}

pub async fn insert_message_by_room_id(
    app_ctx: &web::Data<AppCtx>,
    room_id: i64,
    sender_id: &str,
    sender_name: &str,
    body: &str,
) -> ChatResult<ChatMessage> {
    if room_id <= 0 {
        return Err(ChatError::validation("room id must be positive"));
    }
    let sender = sender_id.trim();
    if sender.is_empty() {
        return Err(ChatError::validation("sender id is required"));
    }
    let sender_name = sender_name.trim();
    if sender_name.is_empty() {
        return Err(ChatError::validation("sender name is required"));
    }
    let body = validate_chat_message_body(body)?;
    let pool = app_ctx.pool.clone();
    let sender_id = sender.to_string();
    let sender_name = sender_name.to_string();
    let conn = web::block(move || pool.get())
        .await
        .map_err(|err| ChatError::internal("DB worker failure.", format!("{err:?}")))?
        .map_err(|err| {
            ChatError::internal("Failed to acquire DB connection.", format!("{err:?}"))
        })?;
    ensure_foreign_keys(&conn)
        .map_err(|err| ChatError::internal("Failed to enable foreign keys.", format!("{err:?}")))?;
    conn.execute(
        format!(
            "INSERT INTO {CHAT_MESSAGES_TABLE} (room_id, sender_id, sender_name, body) VALUES (?1, ?2, ?3, ?4)"
        )
        .as_str(),
        (room_id, &sender_id, &sender_name, &body),
    )
    .map_err(|err| ChatError::internal("Failed to persist message.", format!("{err:?}")))?;
    let id = conn.last_insert_rowid();
    let mut stmt = conn
        .prepare(
            format!(
                "SELECT id, room_id, sender_id, sender_name, body, datetime(created_at) as created_at
                FROM {CHAT_MESSAGES_TABLE}
                WHERE id = ?1"
            )
            .as_str(),
        )
        .map_err(|err| {
            ChatError::internal("Failed to prepare inserted message query.", format!("{err:?}"))
        })?;
    let inserted = stmt
        .query_row((id,), |row| {
            Ok(ChatMessage {
                id: row.get("id")?,
                room_id: row.get("room_id")?,
                sender_id: row.get("sender_id")?,
                sender_name: row.get("sender_name")?,
                body: row.get("body")?,
                created_at: row.get("created_at")?,
                attachments: vec![],
            })
        })
        .map_err(|err| {
            ChatError::internal("Failed to load inserted message.", format!("{err:?}"))
        })?;
    enforce_user_messages_storage_limit(&conn, &sender_id, MAX_MESSAGES_BYTES_PER_USER).map_err(
        |err| {
            ChatError::internal(
                "Failed to enforce per-user message storage limit.",
                format!("{err:?}"),
            )
        },
    )?;
    enforce_messages_storage_limit(&conn, MAX_MESSAGES_STORAGE_BYTES).map_err(|err| {
        ChatError::internal(
            "Failed to enforce message storage limit.",
            format!("{err:?}"),
        )
    })?;

    Ok(inserted)
}

pub async fn insert_message(
    app_ctx: &web::Data<AppCtx>,
    room_slug: &str,
    sender_id: &str,
    sender_name: &str,
    body: &str,
) -> ChatResult<ChatMessage> {
    let room = room_slug.trim();
    if room.is_empty() {
        return Err(ChatError::validation("room slug is required"));
    }
    let pool = app_ctx.pool.clone();
    let room_slug = room.to_string();
    let conn = web::block(move || pool.get())
        .await
        .map_err(|err| ChatError::internal("DB worker failure.", format!("{err:?}")))?
        .map_err(|err| {
            ChatError::internal("Failed to acquire DB connection.", format!("{err:?}"))
        })?;
    let room_db_id: i64 = conn
        .query_row(
            format!("SELECT id FROM {CHAT_ROOMS_TABLE} WHERE slug = ?1").as_str(),
            (&room_slug,),
            |row| row.get(0),
        )
        .map_err(|_| ChatError::validation("room slug is required"))?;
    drop(conn);
    insert_message_by_room_id(app_ctx, room_db_id, sender_id, sender_name, body).await
}

pub async fn delete_message_by_id(
    app_ctx: &web::Data<AppCtx>,
    room_id: i64,
    message_id: i64,
    sender_id: &str,
) -> ChatResult<bool> {
    if room_id <= 0 {
        return Err(ChatError::validation("room id must be positive"));
    }
    if message_id <= 0 {
        return Err(ChatError::validation("message id must be positive"));
    }
    let sender = sender_id.trim();
    if sender.is_empty() {
        return Err(ChatError::validation("sender id is required"));
    }
    let pool = app_ctx.pool.clone();
    let sender_id = sender.to_string();
    let conn = web::block(move || pool.get())
        .await
        .map_err(|err| ChatError::internal("DB worker failure.", format!("{err:?}")))?
        .map_err(|err| {
            ChatError::internal("Failed to acquire DB connection.", format!("{err:?}"))
        })?;
    ensure_foreign_keys(&conn)
        .map_err(|err| ChatError::internal("Failed to enable foreign keys.", format!("{err:?}")))?;
    let affected = conn
        .execute(
            format!(
                "DELETE FROM {CHAT_MESSAGES_TABLE}
                 WHERE id = ?1
                   AND room_id = ?2
                   AND sender_id = ?3"
            )
            .as_str(),
            (message_id, room_id, sender_id),
        )
        .map_err(|err| ChatError::internal("Failed to delete message.", format!("{err:?}")))?;
    Ok(affected > 0)
}

pub async fn get_recent_messages_by_room_id(
    app_ctx: &web::Data<AppCtx>,
    room_id: i64,
    limit: Option<usize>,
) -> ChatResult<Vec<ChatMessage>> {
    if room_id <= 0 {
        return Err(ChatError::validation("room id must be positive"));
    }
    let query_limit = limit.unwrap_or(HISTORY_LIMIT).max(1).min(HISTORY_LIMIT) as i64;
    let pool = app_ctx.pool.clone();
    let conn = web::block(move || pool.get())
        .await
        .map_err(|err| ChatError::internal("DB worker failure.", format!("{err:?}")))?
        .map_err(|err| {
            ChatError::internal("Failed to acquire DB connection.", format!("{err:?}"))
        })?;
    ensure_foreign_keys(&conn)
        .map_err(|err| ChatError::internal("Failed to enable foreign keys.", format!("{err:?}")))?;
    let mut stmt = conn
        .prepare(
            format!(
                "SELECT id, room_id, sender_id, sender_name, body, datetime(created_at) as created_at
                FROM {CHAT_MESSAGES_TABLE}
                WHERE room_id = ?1
                ORDER BY id DESC
                LIMIT ?2"
            )
            .as_str(),
        )
        .map_err(|err| ChatError::internal("Failed to prepare history query.", format!("{err:?}")))?;

    let mut rows: Vec<ChatMessage> = stmt
        .query_map((room_id, query_limit), |row| {
            Ok(ChatMessage {
                id: row.get("id")?,
                room_id: row.get("room_id")?,
                sender_id: row.get("sender_id")?,
                sender_name: row.get("sender_name")?,
                body: row.get("body")?,
                created_at: row.get("created_at")?,
                attachments: vec![],
            })
        })
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|err| ChatError::internal("Failed to load history.", format!("{err:?}")))?;

    if !rows.is_empty() {
        let ids: Vec<i64> = rows.iter().map(|m| m.id).collect();
        let mut att_map = get_attachments_for_messages(&conn, &ids).map_err(|err| {
            ChatError::internal("Failed to load attachments.", format!("{err:?}"))
        })?;
        for msg in &mut rows {
            if let Some(atts) = att_map.remove(&msg.id) {
                msg.attachments = atts;
            }
        }
    }

    rows.reverse();
    Ok(rows)
}

#[allow(dead_code)]
pub async fn get_recent_messages(
    app_ctx: &web::Data<AppCtx>,
    room_slug: &str,
    limit: Option<usize>,
) -> ChatResult<Vec<ChatMessage>> {
    let room = room_slug.trim();
    if room.is_empty() {
        return Err(ChatError::validation("room slug is required"));
    }
    let pool = app_ctx.pool.clone();
    let room_slug = room.to_string();
    let conn = web::block(move || pool.get())
        .await
        .map_err(|err| ChatError::internal("DB worker failure.", format!("{err:?}")))?
        .map_err(|err| {
            ChatError::internal("Failed to acquire DB connection.", format!("{err:?}"))
        })?;
    let room_db_id: Option<i64> = rusqlite::OptionalExtension::optional(conn.query_row(
        format!("SELECT id FROM {CHAT_ROOMS_TABLE} WHERE slug = ?1").as_str(),
        (&room_slug,),
        |row| row.get(0),
    ))
    .map_err(|err| ChatError::internal("Failed to resolve room id.", format!("{err:?}")))?;
    drop(conn);
    let Some(room_id) = room_db_id else {
        return Ok(vec![]);
    };
    get_recent_messages_by_room_id(app_ctx, room_id, limit).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pool;
    use r2d2_sqlite::SqliteConnectionManager;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_DB_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn setup_ctx() -> web::Data<AppCtx> {
        let count = TEST_DB_COUNTER.fetch_add(1, Ordering::Relaxed);
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time should be valid")
            .as_nanos();
        let mut db_path = std::env::temp_dir();
        db_path.push(format!("month_chat_db_{unique_suffix}_{count}.sqlite"));

        let manager = SqliteConnectionManager::file(db_path);
        let pool = Pool::new(manager).expect("pool should be created");
        let ctx = web::Data::new(AppCtx {
            static_path: PathBuf::new(),
            pool,
            css: serde_json::Value::Object(serde_json::Map::new()),
        });
        let conn = ctx.pool.get().expect("pool connection should be available");
        crate::auth::db::init_auth_schema(&conn).expect("auth schema should be initialized");
        init_chat_schema(&conn).expect("chat schema should be initialized");
        crate::attachments::db::init_attachments_schema(&conn)
            .expect("attachments schema should be initialized");
        ctx
    }

    #[actix_web::test]
    async fn create_room_is_idempotent() {
        let ctx = setup_ctx();
        create_room_if_not_exists(&ctx, "general")
            .await
            .expect("first room create should succeed");
        create_room_if_not_exists(&ctx, "general")
            .await
            .expect("second room create should succeed");

        let conn = ctx.pool.get().expect("pool connection should be available");
        let count: i64 = conn
            .query_row(
                format!("SELECT COUNT(*) FROM {} WHERE slug = ?1", CHAT_ROOMS_TABLE).as_str(),
                ("general",),
                |row| row.get(0),
            )
            .expect("count query should succeed");
        assert_eq!(count, 1);
    }

    #[actix_web::test]
    async fn deletes_empty_and_least_recently_messaged_rooms_first_when_storage_limit_exceeded() {
        let ctx = setup_ctx();
        create_room_if_not_exists(&ctx, "aaaaa")
            .await
            .expect("first room create should succeed");
        create_room_if_not_exists(&ctx, "bbbbb")
            .await
            .expect("second room create should succeed");
        create_room_if_not_exists(&ctx, "ccccc")
            .await
            .expect("third room create should succeed");
        insert_message(&ctx, "bbbbb", "u1", "alice", "one")
            .await
            .expect("insert message one should succeed");
        insert_message(&ctx, "bbbbb", "u2", "bob", "two")
            .await
            .expect("insert message two should succeed");
        insert_message(&ctx, "ccccc", "u3", "carol", "three")
            .await
            .expect("insert message three should succeed");

        let conn = ctx.pool.get().expect("pool connection should be available");
        // Limit to 5 bytes: empty room `aaaaa` evicted first, then `bbbbb` (last msg id=2),
        // leaving most-recently-messaged `ccccc` (last msg id=3).
        enforce_rooms_storage_limit(&conn, 5, &[], &[]).expect("limit should be enforced");
        let mut stmt = conn
            .prepare(
                format!("SELECT slug FROM {CHAT_ROOMS_TABLE} ORDER BY created_at ASC, id ASC")
                    .as_str(),
            )
            .expect("prepare should succeed");
        let rows: Vec<String> = stmt
            .query_map((), |row| row.get(0))
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .expect("query should succeed");
        assert_eq!(rows, vec!["ccccc".to_string()]);
    }

    #[actix_web::test]
    async fn room_eviction_skips_protected_slugs_and_active_room_ids() {
        let ctx = setup_ctx();
        create_room_if_not_exists(&ctx, "general")
            .await
            .expect("featured room create should succeed");
        let active_id = create_room_if_not_exists(&ctx, "active1")
            .await
            .expect("active room create should succeed");
        create_room_if_not_exists(&ctx, "stale01")
            .await
            .expect("stale room create should succeed");
        create_room_if_not_exists(&ctx, "recent1")
            .await
            .expect("recent room create should succeed");

        // `recent1` has a message while `general` (featured) and `active1` (active id) are empty.
        insert_message(&ctx, "recent1", "u1", "alice", "hello")
            .await
            .expect("insert should succeed");

        let conn = ctx.pool.get().expect("pool connection should be available");
        // Max bytes = 21 (3 * 7 chars): `stale01` (empty & unprotected) must be evicted;
        // `general` (featured), `active1` (active room_id), and `recent1` survive.
        enforce_rooms_storage_limit(&conn, 21, &["general"], &[active_id])
            .expect("limit should be enforced");

        let mut stmt = conn
            .prepare(format!("SELECT slug FROM {CHAT_ROOMS_TABLE} ORDER BY id ASC").as_str())
            .expect("prepare should succeed");
        let rows: Vec<String> = stmt
            .query_map((), |row| row.get(0))
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .expect("query should succeed");
        assert_eq!(
            rows,
            vec![
                "general".to_string(),
                "active1".to_string(),
                "recent1".to_string()
            ]
        );

        // Even with max_bytes = 0, protected rooms are never evicted and loop terminates cleanly.
        enforce_rooms_storage_limit(&conn, 0, &["general"], &[active_id])
            .expect("limit should terminate cleanly when only protected rooms remain");
        let remaining: Vec<String> = stmt
            .query_map((), |row| row.get(0))
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .expect("query should succeed");
        assert_eq!(
            remaining,
            vec!["general".to_string(), "active1".to_string()]
        );
    }

    #[actix_web::test]
    async fn per_user_message_quota_only_evicts_that_users_oldest_messages() {
        let ctx = setup_ctx();
        let room_id = create_room_if_not_exists(&ctx, "general")
            .await
            .expect("room create should succeed");
        insert_message_by_room_id(&ctx, room_id, "user-a", "alice", "aaaaa")
            .await
            .expect("a1");
        insert_message_by_room_id(&ctx, room_id, "user-b", "bob", "bbbbb")
            .await
            .expect("b1");
        insert_message_by_room_id(&ctx, room_id, "user-a", "alice", "ccccc")
            .await
            .expect("a2");
        insert_message_by_room_id(&ctx, room_id, "user-a", "alice", "ddddd")
            .await
            .expect("a3");
        insert_message_by_room_id(&ctx, room_id, "user-b", "bob", "eeeee")
            .await
            .expect("b2");

        let conn = ctx.pool.get().expect("pool connection should be available");
        // User A has 15 bytes; limit to 10 bytes → only `aaaaa` is evicted.
        // User B's messages remain completely untouched.
        enforce_user_messages_storage_limit(&conn, "user-a", 10)
            .expect("per-user limit should be enforced");

        let messages = get_recent_messages_by_room_id(&ctx, room_id, Some(20))
            .await
            .expect("query should succeed");
        let pairs: Vec<(String, String)> = messages
            .into_iter()
            .map(|m| (m.sender_id, m.body))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("user-b".to_string(), "bbbbb".to_string()),
                ("user-a".to_string(), "ccccc".to_string()),
                ("user-a".to_string(), "ddddd".to_string()),
                ("user-b".to_string(), "eeeee".to_string()),
            ]
        );
    }

    #[test]
    fn legacy_chat_schema_migration_is_idempotent_and_adds_visibility_and_members() {
        let count = TEST_DB_COUNTER.fetch_add(1, Ordering::Relaxed);
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time should be valid")
            .as_nanos();
        let mut db_path = std::env::temp_dir();
        db_path.push(format!("month_chat_legacy_{unique_suffix}_{count}.sqlite"));
        let conn = rusqlite::Connection::open(db_path).expect("open db");

        // Legacy schema without `rooms.visibility`, `room_members`, or `idx_messages_sender_id`.
        conn.execute("PRAGMA foreign_keys = ON", ()).unwrap();
        conn.execute(
            "CREATE TABLE rooms (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                slug TEXT NOT NULL UNIQUE,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            )",
            (),
        )
        .unwrap();
        conn.execute(
            "CREATE TABLE messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                room_id INTEGER NOT NULL,
                sender_id TEXT NOT NULL,
                sender_name TEXT NOT NULL,
                body TEXT NOT NULL,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY(room_id) REFERENCES rooms(id) ON DELETE CASCADE
            )",
            (),
        )
        .unwrap();
        conn.execute("INSERT INTO rooms (slug) VALUES ('legacy-room')", ())
            .unwrap();

        // Run migration twice to confirm idempotency.
        init_chat_schema(&conn).expect("first migration should succeed");
        init_chat_schema(&conn).expect("second migration should be idempotent");

        let visibility: String = conn
            .query_row(
                "SELECT visibility FROM rooms WHERE slug = 'legacy-room'",
                (),
                |row| row.get(0),
            )
            .expect("visibility column should exist with default");
        assert_eq!(visibility, "public");

        let members_table: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='room_members'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(members_table, 1);

        let sender_idx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_messages_sender_id'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(sender_idx, 1);

        let wallet_idx: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_room_members_wallet'",
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(wallet_idx, 1);
    }

    #[actix_web::test]
    async fn deleting_room_cascades_room_members() {
        let ctx = setup_ctx();
        let room_id = create_room_if_not_exists(&ctx, "priv-test")
            .await
            .expect("room create should succeed");
        let conn = ctx.pool.get().expect("pool connection should be available");
        ensure_foreign_keys(&conn).expect("foreign keys should be enabled");

        conn.execute(
            format!(
                "INSERT INTO {CHAT_ROOM_MEMBERS_TABLE} (room_id, wallet_address) VALUES (?1, ?2)"
            )
            .as_str(),
            (room_id, "0xalice"),
        )
        .expect("insert member 1");
        conn.execute(
            format!(
                "INSERT INTO {CHAT_ROOM_MEMBERS_TABLE} (room_id, wallet_address) VALUES (?1, ?2)"
            )
            .as_str(),
            (room_id, "0xbob"),
        )
        .expect("insert member 2");

        conn.execute(
            format!("DELETE FROM {CHAT_ROOMS_TABLE} WHERE id = ?1").as_str(),
            (room_id,),
        )
        .expect("delete room");

        let remaining_members: i64 = conn
            .query_row(
                format!("SELECT COUNT(*) FROM {CHAT_ROOM_MEMBERS_TABLE} WHERE room_id = ?1")
                    .as_str(),
                (room_id,),
                |row| row.get(0),
            )
            .expect("count members");
        assert_eq!(
            remaining_members, 0,
            "room_members should cascade on room delete"
        );
    }

    #[actix_web::test]
    async fn insert_and_fetch_recent_messages() {
        let ctx = setup_ctx();
        create_room_if_not_exists(&ctx, "general")
            .await
            .expect("room create should succeed");
        insert_message(&ctx, "general", "u1", "alice", "first")
            .await
            .expect("insert first message should succeed");
        insert_message(&ctx, "general", "u2", "bob", "second")
            .await
            .expect("insert second message should succeed");

        let messages = get_recent_messages(&ctx, "general", Some(50))
            .await
            .expect("recent messages query should succeed");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].body, "first");
        assert_eq!(messages[1].body, "second");
    }

    #[actix_web::test]
    async fn rejects_invalid_message_body() {
        let ctx = setup_ctx();
        create_room_if_not_exists(&ctx, "general")
            .await
            .expect("room create should succeed");

        let empty_result = insert_message(&ctx, "general", "u1", "alice", "   ").await;
        assert!(empty_result.is_err());

        let too_long = "x".repeat(MAX_MESSAGE_LEN + 1);
        let long_result = insert_message(&ctx, "general", "u1", "alice", too_long.as_str()).await;
        assert!(long_result.is_err());
    }

    #[actix_web::test]
    async fn deletes_oldest_messages_when_storage_limit_exceeded() {
        let ctx = setup_ctx();
        create_room_if_not_exists(&ctx, "general")
            .await
            .expect("room create should succeed");
        insert_message(&ctx, "general", "u1", "alice", "aaaaa")
            .await
            .expect("insert first should succeed");
        insert_message(&ctx, "general", "u2", "bob", "bbbbb")
            .await
            .expect("insert second should succeed");
        insert_message(&ctx, "general", "u3", "carol", "ccccc")
            .await
            .expect("insert third should succeed");

        let conn = ctx.pool.get().expect("pool connection should be available");
        enforce_messages_storage_limit(&conn, 10).expect("limit should be enforced");
        let mut stmt = conn
            .prepare(
                format!(
                    "SELECT m.body
                     FROM {CHAT_MESSAGES_TABLE} m
                     JOIN {CHAT_ROOMS_TABLE} r ON r.id = m.room_id
                     WHERE r.slug = ?1
                     ORDER BY m.id ASC"
                )
                .as_str(),
            )
            .expect("prepare should succeed");
        let rows: Vec<String> = stmt
            .query_map(("general",), |row| row.get(0))
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .expect("query should succeed");
        assert_eq!(rows, vec!["bbbbb".to_string(), "ccccc".to_string()]);
    }

    #[actix_web::test]
    async fn delete_message_by_id_removes_target_message() {
        let ctx = setup_ctx();
        let room_id = create_room_if_not_exists(&ctx, "general")
            .await
            .expect("room create should succeed");
        let inserted = insert_message_by_room_id(&ctx, room_id, "u1", "alice", "to delete")
            .await
            .expect("insert should succeed");

        let deleted = delete_message_by_id(&ctx, room_id, inserted.id, "u1")
            .await
            .expect("delete should succeed");
        assert!(deleted);

        let messages = get_recent_messages_by_room_id(&ctx, room_id, Some(10))
            .await
            .expect("query should succeed");
        assert!(messages.is_empty());
    }

    #[actix_web::test]
    async fn delete_message_by_id_does_not_delete_message_from_other_room() {
        let ctx = setup_ctx();
        let room_a_id = create_room_if_not_exists(&ctx, "room-a")
            .await
            .expect("room-a create should succeed");
        let room_b_id = create_room_if_not_exists(&ctx, "room-b")
            .await
            .expect("room-b create should succeed");
        let inserted = insert_message_by_room_id(&ctx, room_a_id, "u1", "alice", "protected")
            .await
            .expect("insert should succeed");

        let deleted = delete_message_by_id(&ctx, room_b_id, inserted.id, "u1")
            .await
            .expect("delete should succeed");
        assert!(!deleted);

        let room_a_messages = get_recent_messages_by_room_id(&ctx, room_a_id, Some(10))
            .await
            .expect("query should succeed");
        assert_eq!(room_a_messages.len(), 1);
        assert_eq!(room_a_messages[0].body, "protected");
    }

    #[actix_web::test]
    async fn delete_message_by_id_does_not_delete_message_from_other_sender() {
        let ctx = setup_ctx();
        let room_id = create_room_if_not_exists(&ctx, "general")
            .await
            .expect("room create should succeed");
        let inserted = insert_message_by_room_id(&ctx, room_id, "u1", "alice", "alice message")
            .await
            .expect("insert should succeed");

        let deleted = delete_message_by_id(&ctx, room_id, inserted.id, "u2")
            .await
            .expect("delete should succeed");
        assert!(!deleted);

        let messages = get_recent_messages_by_room_id(&ctx, room_id, Some(10))
            .await
            .expect("query should succeed");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].body, "alice message");
    }

    #[actix_web::test]
    async fn deleting_room_cascades_messages() {
        let ctx = setup_ctx();
        create_room_if_not_exists(&ctx, "aaaaa")
            .await
            .expect("room a create should succeed");
        create_room_if_not_exists(&ctx, "bbbbb")
            .await
            .expect("room b create should succeed");
        insert_message(&ctx, "aaaaa", "u1", "alice", "gone")
            .await
            .expect("insert for room a should succeed");
        insert_message(&ctx, "bbbbb", "u2", "bob", "stay")
            .await
            .expect("insert for room b should succeed");

        let conn = ctx.pool.get().expect("pool connection should be available");
        ensure_foreign_keys(&conn).expect("foreign keys should be enabled");
        enforce_rooms_storage_limit(&conn, 5, &[], &[]).expect("limit should be enforced");

        let room_a = get_recent_messages(&ctx, "aaaaa", Some(10))
            .await
            .expect("query should succeed");
        let room_b = get_recent_messages(&ctx, "bbbbb", Some(10))
            .await
            .expect("query should succeed");
        assert!(
            room_a.is_empty(),
            "messages for deleted room should be removed"
        );
        assert_eq!(room_b.len(), 1);
        assert_eq!(room_b[0].body, "stay");
    }

    #[test]
    fn private_pair_room_creation_is_idempotent_and_order_independent() {
        let ctx = setup_ctx();
        let alice = "0x1111111111111111111111111111111111111111";
        let bob = "0x2222222222222222222222222222222222222222";
        let bob_upper = "0x2222222222222222222222222222222222222222".to_uppercase();

        let mut conn = ctx.pool.get().expect("pool connection should be available");
        let first = get_or_create_private_pair_room(&mut conn, alice, bob)
            .expect("first private pair room create should succeed");
        assert!(first.id > 0);
        assert_eq!(first.slug.len(), 32);
        assert!(
            first
                .slug
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "slug should be lowercase 32-char hex without prefix"
        );

        let second = get_or_create_private_pair_room(&mut conn, &bob_upper, alice)
            .expect("reverse-order lookup should return the exact same room");
        assert_eq!(second, first);

        let visibility: String = conn
            .query_row(
                format!("SELECT visibility FROM {CHAT_ROOMS_TABLE} WHERE id = ?1").as_str(),
                (first.id,),
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(visibility, ROOM_VISIBILITY_PRIVATE);

        let member_count: i64 = conn
            .query_row(
                format!("SELECT COUNT(*) FROM {CHAT_ROOM_MEMBERS_TABLE} WHERE room_id = ?1")
                    .as_str(),
                (first.id,),
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(member_count, 2);
    }

    #[test]
    fn private_pair_room_rejects_self_room_and_invalid_wallets() {
        let ctx = setup_ctx();
        let alice = "0x1111111111111111111111111111111111111111";
        let mut conn = ctx.pool.get().expect("pool connection should be available");

        let self_err = get_or_create_private_pair_room(&mut conn, alice, alice)
            .expect_err("self-room must be rejected");
        assert_eq!(self_err.code(), "VALIDATION_ERROR");

        let bad_err = get_or_create_private_pair_room(&mut conn, "not-a-wallet", alice)
            .expect_err("invalid wallet must be rejected");
        assert_eq!(bad_err.code(), "VALIDATION_ERROR");
    }

    #[test]
    fn check_room_access_enforces_private_membership_and_resolves_peer_nickname() {
        let ctx = setup_ctx();
        let alice = "0x1111111111111111111111111111111111111111";
        let bob = "0x2222222222222222222222222222222222222222";
        let charlie = "0x3333333333333333333333333333333333333333";
        let now_unix = chrono::Utc::now().timestamp();

        let mut conn = ctx.pool.get().expect("pool connection should be available");
        crate::auth::db::set_wallet_nickname(
            &conn,
            alice,
            "alice",
            now_unix,
            crate::auth::DEFAULT_ACCESS_DURATION_SECS,
        )
        .unwrap();
        crate::auth::db::set_wallet_nickname(
            &conn,
            bob,
            "bob",
            now_unix,
            crate::auth::DEFAULT_ACCESS_DURATION_SECS,
        )
        .unwrap();

        assert_eq!(
            check_room_access(&conn, "general", charlie).unwrap(),
            RoomAccess::Public
        );

        let room = get_or_create_private_pair_room(&mut conn, alice, bob).unwrap();
        assert_eq!(
            check_room_access(&conn, &room.slug, alice).unwrap(),
            RoomAccess::PrivateMember {
                room_id: room.id,
                peer_nickname: Some("bob".to_string()),
            }
        );
        assert_eq!(
            check_room_access(&conn, &room.slug, bob).unwrap(),
            RoomAccess::PrivateMember {
                room_id: room.id,
                peer_nickname: Some("alice".to_string()),
            }
        );
        assert_eq!(
            check_room_access(&conn, &room.slug, charlie).unwrap(),
            RoomAccess::Forbidden
        );
    }

    #[test]
    fn call_decline_bans_enforce_direction_expiry_pruning_and_clear() {
        let ctx = setup_ctx();
        let alice = "0x1111111111111111111111111111111111111111";
        let bob = "0x2222222222222222222222222222222222222222";
        let charlie = "0x3333333333333333333333333333333333333333";
        let conn = ctx.pool.get().expect("pool connection should be available");
        let t0 = 1_700_000_000_i64;

        assert!(!has_active_call_decline_ban(&conn, alice, bob, t0).unwrap());

        let expires_at =
            record_call_decline_ban(&conn, alice, bob, t0, CALL_DECLINE_BAN_DURATION_SECS).unwrap();
        assert_eq!(expires_at, t0 + 3600);

        // Directed: (alice -> bob) is banned, (bob -> alice) is NOT banned.
        assert!(has_active_call_decline_ban(&conn, alice, bob, t0 + 3599).unwrap());
        assert!(!has_active_call_decline_ban(&conn, bob, alice, t0 + 1).unwrap());

        // Expired at exactly expires_at and lazily deleted.
        assert!(!has_active_call_decline_ban(&conn, alice, bob, t0 + 3600).unwrap());
        let remaining_after_expiry: i64 = conn
            .query_row(
                format!("SELECT COUNT(*) FROM {CHAT_CALL_DECLINE_BANS_TABLE}").as_str(),
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(remaining_after_expiry, 0);

        // Recording a new ban prunes stale rows from other pairs too.
        record_call_decline_ban(&conn, alice, bob, t0, 10).unwrap();
        record_call_decline_ban(&conn, charlie, bob, t0 + 20, CALL_DECLINE_BAN_DURATION_SECS)
            .unwrap();
        let total_rows: i64 = conn
            .query_row(
                format!("SELECT COUNT(*) FROM {CHAT_CALL_DECLINE_BANS_TABLE}").as_str(),
                (),
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(total_rows, 1);

        // Explicit clear (e.g. reverse call-back) removes active ban immediately.
        assert!(has_active_call_decline_ban(&conn, charlie, bob, t0 + 21).unwrap());
        clear_call_decline_ban(&conn, charlie, bob).unwrap();
        assert!(!has_active_call_decline_ban(&conn, charlie, bob, t0 + 21).unwrap());
    }
}
