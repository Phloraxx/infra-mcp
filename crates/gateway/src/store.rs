use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use infra_protocol::{DeviceHello, ReconcileSnapshot};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("storage error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("random source unavailable")]
    Random,
    #[error("enrollment code is invalid")]
    EnrollmentInvalid,
    #[error("enrollment code has expired")]
    EnrollmentExpired,
    #[error("enrollment code was already consumed")]
    EnrollmentConsumed,
    #[error("pairing request does not exist")]
    PairInvalid,
    #[error("pairing approval code does not match")]
    PairMismatch,
    #[error("pairing request has expired")]
    PairExpired,
    #[error("pairing request conflicts with a different identity")]
    PairConflict,
    #[error("too many pending pairing requests")]
    PairCapacity,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub device_id: String,
    pub device_name: String,
    pub display_name: Option<String>,
    pub public_key: Option<Vec<u8>>,
    pub platform: String,
    pub arch: String,
    pub agent_version: String,
    pub boot_id: String,
    pub capabilities: Vec<String>,
    pub metadata: serde_json::Value,
    pub paired_at_unix_ms: u64,
    pub last_seen_unix_ms: u64,
    pub revoked: bool,
    pub reconcile: Option<ReconcileSnapshot>,
    pub last_disconnect_reason: Option<String>,
    pub last_disconnect_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnrollmentCreated {
    pub enrollment_id: String,
    pub code: String,
    pub expires_at_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnrollmentResult {
    pub device_id: String,
    pub device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthClientRecord {
    pub client_id: String,
    pub client_name: Option<String>,
    pub redirect_uris: Vec<String>,
    pub kind: String,
    pub issued_at_unix_ms: u64,
    pub expires_at_unix_ms: u64,
    pub revoked_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditRecord {
    pub id: i64,
    pub at_unix_ms: u64,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub action: String,
    pub outcome: String,
    pub request_id: Option<String>,
    pub target_path: Option<String>,
    pub recursive: Option<bool>,
}

#[derive(Clone)]
pub struct Store {
    path: PathBuf,
}

// The array index is the preceding schema version.
const MIGRATIONS: &[&str] = &[
    // Schema 1
    r#"
    CREATE TABLE IF NOT EXISTS devices (
        device_id TEXT PRIMARY KEY,
        device_name TEXT NOT NULL,
        public_key BLOB,
        platform TEXT NOT NULL DEFAULT '',
        arch TEXT NOT NULL DEFAULT '',
        agent_version TEXT NOT NULL DEFAULT '',
        boot_id TEXT NOT NULL DEFAULT '',
        capabilities_json TEXT NOT NULL DEFAULT '[]',
        metadata_json TEXT NOT NULL DEFAULT '{}',
        paired_at_ms INTEGER NOT NULL,
        last_seen_ms INTEGER NOT NULL,
        revoked INTEGER NOT NULL DEFAULT 0,
        reconcile_json TEXT
    );
    CREATE TABLE IF NOT EXISTS enrollments (
        enrollment_id TEXT PRIMARY KEY,
        code_hash BLOB NOT NULL UNIQUE,
        created_at_ms INTEGER NOT NULL,
        expires_at_ms INTEGER NOT NULL,
        consumed_at_ms INTEGER,
        request_id TEXT,
        device_id TEXT,
        public_key BLOB,
        FOREIGN KEY(device_id) REFERENCES devices(device_id)
    );
    CREATE INDEX IF NOT EXISTS enrollments_expires_idx
        ON enrollments(expires_at_ms);
    "#,
    // Schema 2
    r#"
    CREATE TABLE IF NOT EXISTS audit_events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        at_ms INTEGER NOT NULL,
        device_id TEXT,
        action TEXT NOT NULL,
        outcome TEXT NOT NULL,
        request_id TEXT,
        FOREIGN KEY(device_id) REFERENCES devices(device_id)
    );
    CREATE INDEX IF NOT EXISTS audit_events_at_idx ON audit_events(at_ms DESC);
    CREATE INDEX IF NOT EXISTS audit_events_device_idx ON audit_events(device_id, at_ms DESC);
    "#,
    // Schema 3
    "ALTER TABLE devices ADD COLUMN last_disconnect_reason TEXT;
     ALTER TABLE devices ADD COLUMN last_disconnect_at_ms INTEGER;",
    // Schema 4
    "CREATE TABLE IF NOT EXISTS pair_requests (
        request_id TEXT PRIMARY KEY,
        code TEXT NOT NULL,
        public_key BLOB NOT NULL,
        device_name TEXT NOT NULL,
        platform TEXT NOT NULL,
        arch TEXT NOT NULL,
        agent_version TEXT NOT NULL,
        created_at_ms INTEGER NOT NULL,
        expires_at_ms INTEGER NOT NULL,
        approved_at_ms INTEGER,
        device_id TEXT,
        FOREIGN KEY(device_id) REFERENCES devices(device_id)
     );
     CREATE INDEX IF NOT EXISTS pair_requests_expires_idx ON pair_requests(expires_at_ms);",
    // Schema 5
    "ALTER TABLE devices ADD COLUMN display_name TEXT;",
    // Schema 6
    r#"
    CREATE TABLE IF NOT EXISTS gateway_meta (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS oauth_clients (
        client_id TEXT PRIMARY KEY,
        client_name TEXT,
        redirect_uris_json TEXT NOT NULL,
        kind TEXT NOT NULL,
        issued_at_ms INTEGER NOT NULL,
        expires_at_ms INTEGER NOT NULL,
        revoked_at_ms INTEGER
    );
    CREATE TABLE IF NOT EXISTS oauth_tokens (
        token_id TEXT PRIMARY KEY,
        client_id TEXT NOT NULL,
        scope TEXT NOT NULL,
        issued_at_ms INTEGER NOT NULL,
        expires_at_ms INTEGER NOT NULL,
        revoked_at_ms INTEGER,
        FOREIGN KEY(client_id) REFERENCES oauth_clients(client_id) ON DELETE CASCADE
    );
    CREATE INDEX IF NOT EXISTS oauth_tokens_client_idx ON oauth_tokens(client_id);
    "#,
    // Schema 7
    "ALTER TABLE audit_events ADD COLUMN target_path TEXT;
     ALTER TABLE audit_events ADD COLUMN recursive INTEGER;",
];

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
            #[cfg(unix)]
            if parent.canonicalize()?.parent().is_none() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "INFRA_DB_PATH must use a dedicated data directory",
                )
                .into());
            }
            #[cfg(unix)]
            set_private_mode(parent, 0o700)?;
        } else {
            #[cfg(unix)]
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "INFRA_DB_PATH must use a dedicated data directory",
            )
            .into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true).mode(0o600);
            match options.open(&path) {
                Ok(_) => (),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    set_private_mode(&path, 0o600)?;
                }
                Err(error) => return Err(error.into()),
            }
            for suffix in ["-wal", "-shm", "-journal"] {
                let mut sidecar = path.as_os_str().to_os_string();
                sidecar.push(suffix);
                match set_private_mode(Path::new(&sidecar), 0o600) {
                    Ok(()) => (),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error.into()),
                }
            }
        }
        let store = Self { path };
        store.migrate()?;
        Ok(store)
    }

    pub(super) fn connection(&self) -> Result<Connection, StoreError> {
        let conn = Connection::open(&self.path)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(3))?;
        Ok(conn)
    }

    fn migrate(&self) -> Result<(), StoreError> {
        let mut conn = self.connection()?;
        // Read the version under the writer lock so concurrent startups apply
        // each migration only once. Dropping the transaction rolls back DDL.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version as usize > MIGRATIONS.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "database schema is newer than this gateway",
            )
            .into());
        }
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (index + 1) as u32)?;
        }
        tx.commit()?;
        // SQLite cannot change journal mode inside a transaction. If WAL setup
        // is interrupted, the next startup retries with the completed schema.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Ok(())
    }

    pub fn create_enrollment(&self, ttl_ms: u64) -> Result<EnrollmentCreated, StoreError> {
        let mut random = [0_u8; 24];
        getrandom::fill(&mut random).map_err(|_| StoreError::Random)?;
        let code = URL_SAFE_NO_PAD.encode(random);
        let code_hash = code_hash(&code);
        let enrollment_id = Uuid::new_v4().to_string();
        let created = now_ms();
        let expires = created.saturating_add(ttl_ms);
        let conn = self.connection()?;
        conn.execute(
            "DELETE FROM enrollments WHERE expires_at_ms < ?1 AND consumed_at_ms IS NULL",
            params![created as i64],
        )?;
        conn.execute(
            "INSERT INTO enrollments(enrollment_id, code_hash, created_at_ms, expires_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![enrollment_id, code_hash.as_slice(), created as i64, expires as i64],
        )?;
        Ok(EnrollmentCreated {
            enrollment_id,
            code,
            expires_at_unix_ms: expires,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn consume_enrollment(
        &self,
        code: &str,
        request_id: &str,
        device_name: &str,
        public_key: &[u8],
        platform: &str,
        arch: &str,
        agent_version: &str,
    ) -> Result<EnrollmentResult, StoreError> {
        let hash = code_hash(code);
        let mut conn = self.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = tx
            .query_row(
                "SELECT expires_at_ms, consumed_at_ms, request_id, device_id, public_key FROM enrollments WHERE code_hash=?1",
                params![hash.as_slice()],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<Vec<u8>>>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((expires_at, consumed_at, stored_request, stored_device, stored_key)) = row else {
            return Err(StoreError::EnrollmentInvalid);
        };

        if consumed_at.is_some() {
            if stored_request.as_deref() == Some(request_id)
                && stored_key.as_deref() == Some(public_key)
                && let Some(device_id) = stored_device
            {
                let name = tx.query_row(
                    "SELECT device_name FROM devices WHERE device_id=?1",
                    params![device_id],
                    |row| row.get::<_, String>(0),
                )?;
                tx.commit()?;
                return Ok(EnrollmentResult {
                    device_id,
                    device_name: name,
                });
            }
            return Err(StoreError::EnrollmentConsumed);
        }
        if expires_at < now_ms() as i64 {
            return Err(StoreError::EnrollmentExpired);
        }

        let device_id = Uuid::new_v4().to_string();
        let now = now_ms();
        tx.execute(
            r#"INSERT INTO devices(
                device_id, device_name, public_key, platform, arch, agent_version,
                boot_id, capabilities_json, metadata_json, paired_at_ms, last_seen_ms, revoked
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', '[]', '{}', ?7, ?7, 0)"#,
            params![
                device_id,
                device_name,
                public_key,
                platform,
                arch,
                agent_version,
                now as i64
            ],
        )?;
        tx.execute(
            "UPDATE enrollments SET consumed_at_ms=?1, request_id=?2, device_id=?3, public_key=?4 WHERE code_hash=?5",
            params![now as i64, request_id, device_id, public_key, hash.as_slice()],
        )?;
        tx.commit()?;
        Ok(EnrollmentResult {
            device_id,
            device_name: device_name.to_string(),
        })
    }

    pub fn get_device(&self, device_id: &str) -> Result<Option<DeviceRecord>, StoreError> {
        let conn = self.connection()?;
        conn.query_row(
            r#"SELECT device_id, device_name, public_key, platform, arch, agent_version,
               boot_id, capabilities_json, metadata_json, paired_at_ms, last_seen_ms,
               revoked, reconcile_json, last_disconnect_reason, last_disconnect_at_ms, display_name FROM devices WHERE device_id=?1"#,
            params![device_id],
            decode_device,
        )
        .optional()
        .map_err(StoreError::from)
    }

    pub fn list_devices(&self) -> Result<Vec<DeviceRecord>, StoreError> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            r#"SELECT device_id, device_name, public_key, platform, arch, agent_version,
               boot_id, capabilities_json, metadata_json, paired_at_ms, last_seen_ms,
               revoked, reconcile_json, last_disconnect_reason, last_disconnect_at_ms, display_name FROM devices ORDER BY COALESCE(display_name, device_name) COLLATE NOCASE"#,
        )?;
        let rows = stmt.query_map([], decode_device)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub fn set_device_alias(
        &self,
        device_id: &str,
        name: Option<&str>,
    ) -> Result<bool, StoreError> {
        let name = name.map(str::trim).filter(|value| !value.is_empty());
        if name.is_some_and(|value| value.len() > 120 || value.contains(['\n', '\r', '\0'])) {
            return Err(StoreError::PairInvalid);
        }
        let conn = self.connection()?;
        Ok(conn.execute(
            "UPDATE devices SET display_name=?2 WHERE device_id=?1 AND revoked=0",
            params![device_id, name],
        )? > 0)
    }

    pub fn record_connect(
        &self,
        hello: &DeviceHello,
        public_key: Option<&[u8]>,
    ) -> Result<(), StoreError> {
        let conn = self.connection()?;
        let now = now_ms();
        let capabilities = serde_json::to_string(&hello.capabilities)?;
        let metadata = serde_json::to_string(&hello.metadata)?;
        conn.execute(
            r#"INSERT INTO devices(
                device_id, device_name, public_key, platform, arch, agent_version, boot_id,
                capabilities_json, metadata_json, paired_at_ms, last_seen_ms, revoked
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, 0)
            ON CONFLICT(device_id) DO UPDATE SET
                device_name=excluded.device_name,
                public_key=COALESCE(devices.public_key, excluded.public_key),
                platform=excluded.platform,
                arch=excluded.arch,
                agent_version=excluded.agent_version,
                boot_id=excluded.boot_id,
                capabilities_json=excluded.capabilities_json,
                metadata_json=excluded.metadata_json,
                last_seen_ms=excluded.last_seen_ms"#,
            params![
                hello.device_id,
                hello.device_name,
                public_key,
                hello.platform,
                hello.arch,
                hello.agent_version,
                hello.boot_id,
                capabilities,
                metadata,
                now as i64,
            ],
        )?;
        Ok(())
    }

    pub fn record_disconnect(&self, device_id: &str, reason: &str) -> Result<(), StoreError> {
        let conn = self.connection()?;
        // Reason is a fixed backend classification, not raw OS/network error content.
        conn.execute(
            "UPDATE devices SET last_seen_ms=?1, last_disconnect_at_ms=?1, last_disconnect_reason=?3 WHERE device_id=?2",
            params![now_ms() as i64, device_id, reason],
        )?;
        Ok(())
    }

    pub fn record_reconcile(
        &self,
        device_id: &str,
        snapshot: &ReconcileSnapshot,
    ) -> Result<(), StoreError> {
        let conn = self.connection()?;
        conn.execute(
            "UPDATE devices SET reconcile_json=?1, last_seen_ms=?2 WHERE device_id=?3",
            params![serde_json::to_string(snapshot)?, now_ms() as i64, device_id],
        )?;
        Ok(())
    }

    pub fn revoke(&self, device_id: &str) -> Result<bool, StoreError> {
        let conn = self.connection()?;
        let changed = conn.execute(
            "UPDATE devices SET revoked=1 WHERE device_id=?1",
            params![device_id],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_device(&self, device_id: &str) -> Result<bool, StoreError> {
        let mut conn = self.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM pair_requests WHERE device_id=?1",
            params![device_id],
        )?;
        tx.execute(
            "DELETE FROM enrollments WHERE device_id=?1",
            params![device_id],
        )?;
        tx.execute(
            "DELETE FROM audit_events WHERE device_id=?1",
            params![device_id],
        )?;
        let deleted = tx.execute("DELETE FROM devices WHERE device_id=?1", params![device_id])?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    pub fn get_or_init_oauth_secret(&self) -> Result<String, StoreError> {
        let mut key_path = self.path.as_os_str().to_os_string();
        key_path.push(".oauth-key");
        let path = PathBuf::from(key_path);
        let mut conn = self.connection()?;
        conn.pragma_update(None, "secure_delete", "ON")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let secret = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                #[cfg(unix)]
                set_private_mode(&path, 0o600)?;
                fs::read_to_string(&path)?
            }
            Ok(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "OAuth key must be a regular file",
                )
                .into());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                use std::io::Write;
                let mut raw = [0_u8; 32];
                getrandom::fill(&mut raw).map_err(|_| StoreError::Random)?;
                let secret = URL_SAFE_NO_PAD.encode(raw);
                let parent = path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                let mut temp = tempfile::NamedTempFile::new_in(parent)?;
                temp.write_all(secret.as_bytes())?;
                temp.as_file().sync_all()?;
                temp.persist_noclobber(&path).map_err(|error| error.error)?;
                #[cfg(unix)]
                fs::File::open(parent)?.sync_all()?;
                secret
            }
            Err(error) => return Err(error.into()),
        };
        if !URL_SAFE_NO_PAD
            .decode(&secret)
            .is_ok_and(|key| key.len() == 32)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid OAuth signing key",
            )
            .into());
        }
        let removed = tx.execute(
            "DELETE FROM gateway_meta WHERE key='oauth_signing_secret'",
            [],
        )?;
        if removed > 0 {
            revoke_oauth_sessions(&tx)?;
        }
        tx.commit()?;
        Ok(secret)
    }

    pub fn revoke_oauth_sessions(&self) -> Result<(), StoreError> {
        revoke_oauth_sessions(&self.connection()?)?;
        Ok(())
    }

    pub fn upsert_oauth_client(
        &self,
        client_id: &str,
        client_name: Option<&str>,
        redirect_uris: &[String],
        kind: &str,
        issued_at_ms: u64,
        expires_at_ms: u64,
    ) -> Result<(), StoreError> {
        let conn = self.connection()?;
        let uris_json = serde_json::to_string(redirect_uris)?;
        conn.execute(
            r#"INSERT INTO oauth_clients(
                client_id, client_name, redirect_uris_json, kind, issued_at_ms, expires_at_ms, revoked_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)
            ON CONFLICT(client_id) DO UPDATE SET
                client_name=COALESCE(excluded.client_name, oauth_clients.client_name),
                redirect_uris_json=excluded.redirect_uris_json,
                expires_at_ms=excluded.expires_at_ms"#,
            params![
                client_id,
                client_name,
                uris_json,
                kind,
                issued_at_ms as i64,
                expires_at_ms as i64,
            ],
        )?;
        Ok(())
    }

    pub fn get_oauth_client(
        &self,
        client_id: &str,
    ) -> Result<Option<OAuthClientRecord>, StoreError> {
        let conn = self.connection()?;
        let row = conn
            .query_row(
                "SELECT client_id, client_name, redirect_uris_json, kind, issued_at_ms, expires_at_ms, revoked_at_ms FROM oauth_clients WHERE client_id=?1",
                params![client_id],
                |row| {
                    let uris_raw: String = row.get(2)?;
                    let redirect_uris: Vec<String> = serde_json::from_str(&uris_raw).unwrap_or_default();
                    Ok(OAuthClientRecord {
                        client_id: row.get(0)?,
                        client_name: row.get(1)?,
                        redirect_uris,
                        kind: row.get(3)?,
                        issued_at_unix_ms: row.get::<_, i64>(4)?.max(0) as u64,
                        expires_at_unix_ms: row.get::<_, i64>(5)?.max(0) as u64,
                        revoked_at_unix_ms: row.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u64),
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_oauth_clients(&self) -> Result<Vec<OAuthClientRecord>, StoreError> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT client_id, client_name, redirect_uris_json, kind, issued_at_ms, expires_at_ms, revoked_at_ms FROM oauth_clients ORDER BY issued_at_ms DESC LIMIT 100",
        )?;
        let rows = stmt.query_map([], |row| {
            let uris_raw: String = row.get(2)?;
            let redirect_uris: Vec<String> = serde_json::from_str(&uris_raw).unwrap_or_default();
            Ok(OAuthClientRecord {
                client_id: row.get(0)?,
                client_name: row.get(1)?,
                redirect_uris,
                kind: row.get(3)?,
                issued_at_unix_ms: row.get::<_, i64>(4)?.max(0) as u64,
                expires_at_unix_ms: row.get::<_, i64>(5)?.max(0) as u64,
                revoked_at_unix_ms: row.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u64),
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn revoke_oauth_client(&self, client_id: &str) -> Result<bool, StoreError> {
        let now = now_ms() as i64;
        let mut conn = self.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE oauth_clients SET revoked_at_ms=COALESCE(revoked_at_ms, ?2) WHERE client_id=?1",
            params![client_id, now],
        )?;
        tx.execute(
            "UPDATE oauth_tokens SET revoked_at_ms=COALESCE(revoked_at_ms, ?2) WHERE client_id=?1",
            params![client_id, now],
        )?;
        tx.commit()?;
        Ok(changed > 0)
    }

    pub fn record_oauth_session(
        &self,
        token_id: &str,
        client_id: &str,
        scope: &str,
        expires_at_ms: u64,
    ) -> Result<(), StoreError> {
        let now = now_ms() as i64;
        let conn = self.connection()?;
        conn.execute(
            "INSERT INTO oauth_tokens(token_id, client_id, scope, issued_at_ms, expires_at_ms, revoked_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![token_id, client_id, scope, now, expires_at_ms as i64],
        )?;
        Ok(())
    }

    pub fn is_oauth_session_active(&self, token_id: &str) -> Result<bool, StoreError> {
        let now = now_ms() as i64;
        let conn = self.connection()?;
        let active: Option<i64> = conn
            .query_row(
                r#"SELECT 1 FROM oauth_tokens t
                   JOIN oauth_clients c ON c.client_id = t.client_id
                   WHERE t.token_id=?1 AND t.revoked_at_ms IS NULL AND c.revoked_at_ms IS NULL AND t.expires_at_ms > ?2
                   LIMIT 1"#,
                params![token_id, now],
                |row| row.get(0),
            )
            .optional()?;
        Ok(active.is_some())
    }

    pub fn rotate_oauth_session(
        &self,
        old_token_id: &str,
        new_token_id: &str,
        client_id: &str,
        scope: &str,
        expires_at_ms: u64,
    ) -> Result<bool, StoreError> {
        let now = now_ms() as i64;
        let mut conn = self.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let active: Option<i64> = tx
            .query_row(
                r#"SELECT 1 FROM oauth_tokens t
                   JOIN oauth_clients c ON c.client_id = t.client_id
                   WHERE t.token_id=?1 AND t.client_id=?2 AND t.revoked_at_ms IS NULL AND c.revoked_at_ms IS NULL AND t.expires_at_ms > ?3
                   LIMIT 1"#,
                params![old_token_id, client_id, now],
                |row| row.get(0),
            )
            .optional()?;
        if active.is_none() {
            return Ok(false);
        }
        tx.execute(
            "UPDATE oauth_tokens SET revoked_at_ms=?2 WHERE token_id=?1",
            params![old_token_id, now],
        )?;
        tx.execute(
            "INSERT INTO oauth_tokens(token_id, client_id, scope, issued_at_ms, expires_at_ms, revoked_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![new_token_id, client_id, scope, now, expires_at_ms as i64],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn record_activity(
        &self,
        device_id: Option<&str>,
        action: &str,
        outcome: &str,
        request_id: Option<&str>,
    ) -> Result<(), StoreError> {
        self.record_activity_with_target(device_id, action, outcome, request_id, None)
    }

    pub fn record_activity_with_target(
        &self,
        device_id: Option<&str>,
        action: &str,
        outcome: &str,
        request_id: Option<&str>,
        target: Option<(&str, bool)>,
    ) -> Result<(), StoreError> {
        let conn = self.connection()?;
        let (path, recursive) = target.unzip();
        conn.execute(
            "INSERT INTO audit_events(at_ms, device_id, action, outcome, request_id, target_path, recursive) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![now_ms() as i64, device_id, action, outcome, request_id, path, recursive],
        )?;
        Ok(())
    }

    pub fn list_activity(&self, limit: usize) -> Result<Vec<AuditRecord>, StoreError> {
        let conn = self.connection()?;
        let limit = limit.clamp(1, 200) as i64;
        let mut stmt = conn.prepare(
            r#"SELECT a.id, a.at_ms, a.device_id, d.device_name, a.action, a.outcome, a.request_id, a.target_path, a.recursive
               FROM audit_events a
               LEFT JOIN devices d ON d.device_id=a.device_id
               ORDER BY a.at_ms DESC, a.id DESC
               LIMIT ?1"#,
        )?;
        let rows = stmt.query_map(params![limit], |row| {
            Ok(AuditRecord {
                id: row.get(0)?,
                at_unix_ms: row.get::<_, i64>(1)?.max(0) as u64,
                device_id: row.get(2)?,
                device_name: row.get(3)?,
                action: row.get(4)?,
                outcome: row.get(5)?,
                request_id: row.get(6)?,
                target_path: row.get(7)?,
                recursive: row.get(8)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }
}

fn revoke_oauth_sessions(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE oauth_tokens SET revoked_at_ms=?1 WHERE revoked_at_ms IS NULL",
        params![now_ms() as i64],
    )
}

#[cfg(unix)]
fn set_private_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "gateway storage must be a regular file or a dedicated directory",
        ));
    }
    let existing = metadata.permissions().mode() & 0o7777;
    if metadata.is_dir() && existing & 0o7000 != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "gateway storage must use a dedicated directory without special mode bits",
        ));
    }
    if existing != mode {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    Ok(())
}

fn decode_device(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeviceRecord> {
    let capabilities_json: String = row.get(7)?;
    let metadata_json: String = row.get(8)?;
    let reconcile_json: Option<String> = row.get(12)?;
    Ok(DeviceRecord {
        device_id: row.get(0)?,
        device_name: row.get(1)?,
        display_name: row.get(15)?,
        public_key: row.get(2)?,
        platform: row.get(3)?,
        arch: row.get(4)?,
        agent_version: row.get(5)?,
        boot_id: row.get(6)?,
        capabilities: serde_json::from_str(&capabilities_json).unwrap_or_default(),
        metadata: serde_json::from_str(&metadata_json).unwrap_or(serde_json::Value::Null),
        paired_at_unix_ms: row.get::<_, i64>(9)?.max(0) as u64,
        last_seen_unix_ms: row.get::<_, i64>(10)?.max(0) as u64,
        revoked: row.get::<_, i64>(11)? != 0,
        reconcile: reconcile_json.and_then(|json| serde_json::from_str(&json).ok()),
        last_disconnect_reason: row.get(13)?,
        last_disconnect_at_unix_ms: row
            .get::<_, Option<i64>>(14)?
            .map(|value| value.max(0) as u64),
    })
}

fn code_hash(code: &str) -> [u8; 32] {
    Sha256::digest(code.as_bytes()).into()
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn display_alias_survives_database_reopen_and_does_not_change_signed_name() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("db");
        let store = Store::open(&db).unwrap();
        let enroll = store.create_enrollment(60_000).unwrap();
        let device = store
            .consume_enrollment(
                &enroll.code,
                "one",
                "DESKTOP-123",
                &[22u8; 32],
                "windows",
                "x86_64",
                "test",
            )
            .unwrap();
        assert!(
            store
                .set_device_alias(&device.device_id, Some("Work PC"))
                .unwrap()
        );
        drop(store);
        let reopened = Store::open(&db).unwrap();
        let record = reopened.get_device(&device.device_id).unwrap().unwrap();
        assert_eq!(record.device_name, "DESKTOP-123");
        assert_eq!(record.display_name.as_deref(), Some("Work PC"));
        assert!(reopened.set_device_alias(&device.device_id, None).unwrap());
        assert_eq!(
            reopened
                .get_device(&device.device_id)
                .unwrap()
                .unwrap()
                .display_name,
            None
        );
    }

    #[test]
    fn enrollment_is_single_use_but_idempotent_for_same_request() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path().join("infra.db")).unwrap();
        let enrollment = store.create_enrollment(60_000).unwrap();
        let key = [7_u8; 32];
        let first = store
            .consume_enrollment(
                &enrollment.code,
                "request-a",
                "Laptop",
                &key,
                "darwin",
                "aarch64",
                "test",
            )
            .unwrap();
        let retry = store
            .consume_enrollment(
                &enrollment.code,
                "request-a",
                "Laptop",
                &key,
                "darwin",
                "aarch64",
                "test",
            )
            .unwrap();
        assert_eq!(first.device_id, retry.device_id);
        let err = store
            .consume_enrollment(
                &enrollment.code,
                "request-b",
                "Other",
                &[8_u8; 32],
                "linux",
                "x86_64",
                "test",
            )
            .unwrap_err();
        assert!(matches!(err, StoreError::EnrollmentConsumed));
    }

    #[test]
    fn audit_events_are_bounded_and_join_device_name() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path().join("infra.db")).unwrap();
        let enrollment = store.create_enrollment(60_000).unwrap();
        let enrolled = store
            .consume_enrollment(
                &enrollment.code,
                "audit-request",
                "Audit Laptop",
                &[9_u8; 32],
                "linux",
                "x86_64",
                "test",
            )
            .unwrap();
        store
            .record_activity(Some(&enrolled.device_id), "exec", "ok", Some("req-1"))
            .unwrap();
        let activity = store.list_activity(10).unwrap();
        assert_eq!(activity.len(), 1);
        assert_eq!(activity[0].device_name.as_deref(), Some("Audit Laptop"));
        assert_eq!(activity[0].action, "exec");
    }

    #[test]
    fn persisted_device_survives_store_reopen() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("infra.db");
        let store = Store::open(&path).unwrap();
        let enrollment = store.create_enrollment(60_000).unwrap();
        let result = store
            .consume_enrollment(
                &enrollment.code,
                "req",
                "Oracle",
                &[1_u8; 32],
                "linux",
                "aarch64",
                "test",
            )
            .unwrap();
        store
            .record_disconnect(&result.device_id, "heartbeat_timeout")
            .unwrap();
        drop(store);
        let reopened = Store::open(&path).unwrap();
        let device = reopened.get_device(&result.device_id).unwrap().unwrap();
        assert_eq!(device.device_name, "Oracle");
        assert!(!device.revoked);
        assert_eq!(
            device.last_disconnect_reason.as_deref(),
            Some("heartbeat_timeout")
        );
        assert!(device.last_disconnect_at_unix_ms.is_some());
    }

    #[test]
    fn delete_device_removes_device_and_references() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path().join("infra.db")).unwrap();
        let enrollment = store.create_enrollment(60_000).unwrap();
        let enrolled = store
            .consume_enrollment(
                &enrollment.code,
                "del-req",
                "OldLaptop",
                &[7_u8; 32],
                "windows",
                "x86_64",
                "test",
            )
            .unwrap();
        store
            .record_activity(Some(&enrolled.device_id), "exec", "ok", None)
            .unwrap();
        assert!(store.delete_device(&enrolled.device_id).unwrap());
        assert!(store.get_device(&enrolled.device_id).unwrap().is_none());
        assert!(!store.delete_device(&enrolled.device_id).unwrap());
    }

    #[test]
    fn failed_migration_rolls_back_schema_and_preserves_existing_rows() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("infra.db");
        {
            let conn = Connection::open(&path).unwrap();
            for sql in &MIGRATIONS[..2] {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", 2).unwrap();
            conn.execute_batch(
                "INSERT INTO devices(device_id, device_name, paired_at_ms, last_seen_ms)
                     VALUES ('fixture', 'Legacy device', 1, 1);
                 ALTER TABLE devices ADD COLUMN last_disconnect_at_ms INTEGER;",
            )
            .unwrap();
        }
        assert!(Store::open(&path).is_err());
        {
            let conn = Connection::open(&path).unwrap();
            let version: u32 = conn
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(version, 2);
            assert!(
                conn.prepare("SELECT last_disconnect_reason FROM devices")
                    .is_err()
            );
            conn.execute_batch("ALTER TABLE devices DROP COLUMN last_disconnect_at_ms;")
                .unwrap();
        }
        let store = Store::open(path).unwrap();
        assert_eq!(
            store.get_device("fixture").unwrap().unwrap().device_name,
            "Legacy device"
        );
        let conn = store.connection().unwrap();
        let version: u32 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
    }

    #[cfg(unix)]
    #[test]
    fn unix_storage_permissions_are_tightened_on_open() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let path = dir.path().join("infra.db");
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(&path, b"").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let store = Store::open(&path).unwrap();
        store.get_or_init_oauth_secret().unwrap();
        assert_eq!(
            fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777,
            0o700
        );
        for file in [path, dir.path().join("infra.db.oauth-key")] {
            assert_eq!(
                fs::metadata(file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn database_oauth_key_is_retired_and_existing_sessions_revoked() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path().join("infra.db")).unwrap();
        let conn = store.connection().unwrap();
        let old_key = URL_SAFE_NO_PAD.encode([7u8; 32]);
        conn.execute(
            "INSERT INTO gateway_meta(key,value) VALUES ('oauth_signing_secret', ?1)",
            [&old_key],
        )
        .unwrap();
        let now = now_ms();
        store
            .upsert_oauth_client("test", None, &[], "dcr", now, now + 60000)
            .unwrap();
        store
            .record_oauth_session("old-session", "test", "infra:control", now + 60000)
            .unwrap();
        assert_ne!(store.get_or_init_oauth_secret().unwrap(), old_key);
        assert!(!store.is_oauth_session_active("old-session").unwrap());
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM gateway_meta", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        store
            .record_oauth_session("new-session", "test", "infra:control", now + 60000)
            .unwrap();
        store.get_or_init_oauth_secret().unwrap();
        assert!(store.is_oauth_session_active("new-session").unwrap());
        store.revoke_oauth_sessions().unwrap();
        assert!(!store.is_oauth_session_active("new-session").unwrap());
    }

    #[test]
    fn oauth_session_rotation_and_client_revocation() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path().join("infra.db")).unwrap();
        let s1 = store.get_or_init_oauth_secret().unwrap();
        let s2 = store.get_or_init_oauth_secret().unwrap();
        assert_eq!(s1, s2);
        let now = now_ms();
        store
            .upsert_oauth_client(
                "client-1",
                Some("Test Client"),
                &["https://example.com/cb".into()],
                "dcr",
                now,
                now + 60_000,
            )
            .unwrap();
        store
            .record_oauth_session("sid-1", "client-1", "infra:control", now + 60_000)
            .unwrap();
        assert!(store.is_oauth_session_active("sid-1").unwrap());
        assert!(
            store
                .rotate_oauth_session("sid-1", "sid-2", "client-1", "infra:control", now + 60_000)
                .unwrap()
        );
        assert!(!store.is_oauth_session_active("sid-1").unwrap());
        assert!(store.is_oauth_session_active("sid-2").unwrap());
        assert!(store.revoke_oauth_client("client-1").unwrap());
        assert!(!store.is_oauth_session_active("sid-2").unwrap());
    }

    #[test]
    fn expired_enrollment_is_rejected() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path().join("infra.db")).unwrap();
        let enrollment = store.create_enrollment(0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let err = store
            .consume_enrollment(
                &enrollment.code,
                "req",
                "Test",
                &[1_u8; 32],
                "linux",
                "x86_64",
                "test",
            )
            .unwrap_err();
        assert!(matches!(err, StoreError::EnrollmentExpired));
    }
}
