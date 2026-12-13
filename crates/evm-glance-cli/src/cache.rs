//! Disposable, process-shared query results. Callers supply a digest of the
//! request identity so endpoint URLs never have to enter the database.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub enabled: bool,
    pub max_entries: u32,
    pub max_bytes: u64,
    pub ttl_secs: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_entries: 1024,
            max_bytes: 8 * 1024 * 1024,
            ttl_secs: 43_200, // 12 hours
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.max_entries == 0 {
            return Err("cache.max_entries must be positive".into());
        }
        if self.max_bytes < 16 * 1024 {
            return Err("cache.max_bytes must be at least 16384 (16 KiB)".into());
        }
        if self.ttl_secs == 0 {
            return Err("cache.ttl_secs must be positive".into());
        }
        Ok(())
    }
}

pub struct Cache {
    db: Connection,
    path: PathBuf,
    settings: Settings,
}

pub struct CachedValue {
    pub data: Vec<u8>,
    /// Age since insertion, not since last access. Cache hits never renew it.
    pub age_secs: u64,
}

impl Cache {
    pub fn open(settings: Settings) -> io::Result<Self> {
        let root = env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::home_dir().map(|p| p.join(".cache")))
            .ok_or_else(|| io::Error::other("cannot locate the cache directory"))?;
        Self::open_in(&root.join("evg"), settings)
    }

    fn open_in(dir: &Path, settings: Settings) -> io::Result<Self> {
        settings.validate().map_err(io::Error::other)?;
        fs::create_dir_all(dir)?;
        if !dir.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("expected a dedicated cache directory"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let path = dir.join("cache.sqlite3");
        let db = Connection::open_with_flags(
            &path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(io::Error::other)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        }
        db.busy_timeout(Duration::from_millis(75))
            .map_err(io::Error::other)?;
        // Keep journals and temporary tables off disk. FULL auto-vacuum releases
        // pages on commit, including after clear(), without a second database.
        db.execute_batch(
            "PRAGMA page_size = 1024;
             PRAGMA auto_vacuum = FULL;
             PRAGMA journal_mode = MEMORY;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS entries (
                 key BLOB PRIMARY KEY, written INTEGER NOT NULL, data BLOB NOT NULL
             );",
        )
        .map_err(io::Error::other)?;
        let mut cache = Self { db, path, settings };
        cache.maintain().map_err(io::Error::other)?;
        Ok(cache)
    }

    // SQLite cannot lower max_page_count below the existing file size. Drop
    // cold rows in batches until the pages still in use fit the new budget.
    // https://sqlite.org/pragma.html#pragma_max_page_count
    fn maintain(&mut self) -> rusqlite::Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        expire(&tx, self.settings.ttl_secs)?;
        keep_newest(&tx, self.settings.max_entries)?;
        let page_size: u32 = tx.query_row("PRAGMA page_size", [], |row| row.get(0))?;
        let pages =
            (self.settings.max_bytes / u64::from(page_size)).min(u64::from(u32::MAX - 1)) as u32;
        while tx.query_row(
            "SELECT page_count - freelist_count FROM pragma_page_count, pragma_freelist_count",
            [],
            |row| row.get::<_, u32>(0),
        )? > pages
        {
            let n = count(&tx)?;
            if n == 0 {
                return Err(rusqlite::Error::InvalidQuery);
            }
            keep_newest(&tx, n - n.div_ceil(8))?;
        }
        tx.commit()?;
        let applied: u32 =
            self.db
                .pragma_update_and_check(None, "max_page_count", pages, |row| row.get(0))?;
        if applied > pages {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(())
    }

    pub fn get_entry(&mut self, key: &[u8]) -> Option<CachedValue> {
        if !self.settings.enabled {
            return None;
        }
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .ok()?;
        let (cutoff, now) = window(self.settings.ttl_secs);
        tx.execute(
            "DELETE FROM entries WHERE key = ? AND (written <= ? OR written > ?)",
            params![key, cutoff, now],
        )
        .ok()?;
        let value: Option<(Vec<u8>, i64)> = tx
            .query_row(
                "SELECT data, written FROM entries WHERE key = ?",
                [key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .ok()?;
        if value.is_some() {
            // The rowid is a monotonic LRU rank. A hit never renews the TTL.
            // Even a failed promotion leaves the already-read value usable.
            let _ = tx.execute(
                "UPDATE entries SET rowid = (SELECT max(rowid) + 1 FROM entries) WHERE key = ?",
                [key],
            );
        }
        let _ = tx.commit();
        value.map(|(data, written)| CachedValue {
            data,
            age_secs: now.saturating_sub(written).max(0) as u64 / 1000,
        })
    }

    #[cfg(test)]
    fn get(&mut self, key: &[u8]) -> Option<Vec<u8>> {
        self.get_entry(key).map(|entry| entry.data)
    }

    pub fn put(&mut self, key: &[u8], data: &[u8]) {
        if !self.settings.enabled || data.len() as u64 > self.settings.max_bytes {
            return;
        }
        // A full-page error rolls back the entire attempt. Retry with a larger
        // LRU eviction batch. An item too large even alone displaces nothing.
        let mut evict = 0;
        while let Err(e) = self.store(key, data, evict) {
            if e.sqlite_error_code() != Some(ErrorCode::DiskFull)
                || evict >= count(&self.db).unwrap_or_default()
            {
                return;
            }
            evict = evict.saturating_mul(2).max(1);
        }
    }

    fn store(&mut self, key: &[u8], data: &[u8], evict: u32) -> rusqlite::Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = expire(&tx, self.settings.ttl_secs)?;
        tx.execute("DELETE FROM entries WHERE key = ?", [key])?;
        let keep = count(&tx)?
            .saturating_sub(evict)
            .min(self.settings.max_entries - 1);
        keep_newest(&tx, keep)?;
        tx.execute(
            "INSERT INTO entries VALUES (?, ?, ?)",
            params![key, now, data],
        )?;
        tx.commit()
    }

    pub fn info(&mut self) -> io::Result<Value> {
        self.maintain().map_err(io::Error::other)?;
        let s = self.settings;
        Ok(json!({
            "enabled": s.enabled, "entries": count(&self.db).map_err(io::Error::other)?,
            "max_entries": s.max_entries, "size_bytes": self.path.metadata()?.len(),
            "max_bytes": s.max_bytes, "ttl_secs": s.ttl_secs, "path": self.path.to_string_lossy(),
        }))
    }

    pub fn clear(&mut self) -> io::Result<u64> {
        self.db
            .execute("DELETE FROM entries", [])
            .map(|n| n as u64)
            .map_err(io::Error::other)
    }
}

fn window(ttl_secs: u64) -> (i64, i64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let ttl = i64::try_from(ttl_secs.saturating_mul(1000)).unwrap_or(i64::MAX);
    (now.saturating_sub(ttl), now)
}

fn expire(db: &Connection, ttl_secs: u64) -> rusqlite::Result<i64> {
    let (cutoff, now) = window(ttl_secs);
    db.execute(
        "DELETE FROM entries WHERE written <= ? OR written > ?",
        [cutoff, now],
    )?;
    Ok(now)
}

fn count(db: &Connection) -> rusqlite::Result<u32> {
    db.query_row("SELECT count(*) FROM entries", [], |row| row.get(0))
}

fn keep_newest(db: &Connection, n: u32) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM entries WHERE rowid IN
         (SELECT rowid FROM entries ORDER BY rowid DESC LIMIT -1 OFFSET ?)",
        [n],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_positive_and_leave_room_for_sqlite() {
        let defaults = Settings::default();
        assert!(defaults.validate().is_ok());
        for s in [
            Settings {
                max_entries: 0,
                ..defaults
            },
            Settings {
                max_bytes: 16383,
                ..defaults
            },
            Settings {
                ttl_secs: 0,
                ..defaults
            },
        ] {
            assert!(s.validate().is_err());
        }
    }

    #[test]
    fn hits_promote_without_extending_ttl_and_clock_skew_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            max_entries: 2,
            ..Settings::default()
        };
        let mut a = Cache::open_in(dir.path(), settings).unwrap();
        let mut b = Cache::open_in(dir.path(), settings).unwrap();
        a.put(b"a", b"1");
        a.put(b"b", b"2");
        let written = window(settings.ttl_secs).1 - 10_000;
        a.db.execute("UPDATE entries SET written = ?", [written])
            .unwrap();
        assert_eq!(b.get(b"a").unwrap(), b"1");
        b.put(b"c", b"3");
        assert_eq!(a.get(b"b"), None);
        let saved: i64 =
            a.db.query_row("SELECT written FROM entries WHERE key = ?", [b"a"], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(saved, written);
        a.db.execute("UPDATE entries SET written = 0 WHERE key = ?", [b"a"])
            .unwrap();
        a.db.execute(
            "UPDATE entries SET written = ? WHERE key = ?",
            params![i64::MAX, b"c"],
        )
        .unwrap();
        assert_eq!(b.get(b"a"), None);
        assert_eq!(b.get(b"c"), None);
        assert_eq!(count(&a.db).unwrap(), 0);
    }

    #[test]
    fn a_busy_database_is_a_miss_and_preserves_existing_results() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = Cache::open_in(dir.path(), Settings::default()).unwrap();
        let mut b = Cache::open_in(dir.path(), Settings::default()).unwrap();
        a.put(b"k", b"saved");
        b.db.busy_timeout(Duration::ZERO).unwrap();
        let lock =
            a.db.transaction_with_behavior(TransactionBehavior::Immediate)
                .unwrap();
        assert_eq!(b.get(b"k"), None);
        b.put(b"k", b"busy");
        lock.rollback().unwrap();
        assert_eq!(b.get(b"k").unwrap(), b"saved");
    }

    #[test]
    fn byte_budget_covers_the_whole_file_and_oversized_writes_are_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            max_bytes: 16_385,
            ..Settings::default()
        };
        let mut cache = Cache::open_in(dir.path(), settings).unwrap();
        let empty = cache.path.metadata().unwrap().len();
        for i in 0..20 {
            cache.put(&[i; 32], &[i; 2048]);
            assert!(cache.path.metadata().unwrap().len() <= settings.max_bytes);
            assert_eq!(cache.get(&[i; 32]).unwrap(), [i; 2048]);
        }
        let n = count(&cache.db).unwrap();
        assert!((1..20).contains(&n));
        // The payload alone fits. With the schema and index it cannot fit.
        cache.put(b"too large", &[0; 16_384]);
        assert_eq!(cache.get(b"too large"), None);
        assert_eq!(cache.get(&[19; 32]).unwrap(), [19; 2048]);
        assert_eq!(cache.clear().unwrap(), u64::from(n));
        assert_eq!(cache.path.metadata().unwrap().len(), empty);
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn reopening_with_lower_limits_reclaims_space_even_if_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = Cache::open_in(dir.path(), Settings::default()).unwrap();
        for i in 0..20 {
            cache.put(&[i], &[i; 1700]);
        }
        assert!(cache.path.metadata().unwrap().len() > 16_384);
        drop(cache);
        let settings = Settings {
            enabled: false,
            max_bytes: 16_384,
            ..Settings::default()
        };
        let mut cache = Cache::open_in(dir.path(), settings).unwrap();
        let info = cache.info().unwrap();
        assert_eq!(info["enabled"], false);
        assert!(info["size_bytes"].as_u64().unwrap() <= 16_384);
        let n = info["entries"].as_u64().unwrap();
        assert!((1..20).contains(&n));
        assert_eq!(cache.get(&[19]), None);
        cache.put(b"other", b"unused");
        assert_eq!(cache.clear().unwrap(), n);
    }
}
