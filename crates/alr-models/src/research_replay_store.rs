//! Local SQLite replay ledger. One database per verifier binding. The caller
//! must protect the file and its WAL against deletion, rollback and tampering.
use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use std::{collections::BTreeMap, path::Path, time::Duration};

pub(crate) struct ReplayStore {
    conn: Connection,
    capacity: usize,
}

impl ReplayStore {
    pub(crate) fn open(
        path: &Path,
        provision: bool,
        binding: [&str; 4],
        capacity: usize,
    ) -> Result<Self> {
        // Never recreate a missing ledger on ordinary restart. Provisioning
        // is explicit and refuses to replace an existing file.
        if provision {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
        }
        let mut conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        if provision {
            conn.pragma_update(None, "journal_mode", "WAL")?;
        }
        let mode: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        ensure!(
            mode.eq_ignore_ascii_case("wal"),
            "replay ledger requires WAL"
        );
        conn.pragma_update(None, "synchronous", "FULL")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if provision {
            tx.execute_batch("CREATE TABLE replay_meta (id INTEGER PRIMARY KEY CHECK(id=1), version INTEGER NOT NULL CHECK(version=1), tenant TEXT NOT NULL, source TEXT NOT NULL, key_id TEXT NOT NULL, schema_sha256 TEXT NOT NULL, capacity INTEGER NOT NULL, last_now INTEGER); CREATE TABLE replay_nonce (nonce TEXT PRIMARY KEY NOT NULL, expiry INTEGER NOT NULL) WITHOUT ROWID; CREATE INDEX replay_expiry ON replay_nonce(expiry);")?;
            tx.execute(
                "INSERT INTO replay_meta VALUES (1,1,?1,?2,?3,?4,?5,NULL)",
                params![
                    binding[0],
                    binding[1],
                    binding[2],
                    binding[3],
                    capacity as i64
                ],
            )?;
        }
        let stored=tx.query_row("SELECT version,tenant,source,key_id,schema_sha256,capacity FROM replay_meta WHERE id=1",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,i64>(5)?)))?;
        ensure!(
            stored.0 == 1
                && [
                    stored.1.as_str(),
                    stored.2.as_str(),
                    stored.3.as_str(),
                    stored.4.as_str()
                ] == binding
                && stored.5 == capacity as i64,
            "replay ledger binding mismatch"
        );
        // Check the nonce table exists even on open of an empty ledger.
        let _: i64 = tx.query_row("SELECT count(*) FROM replay_nonce", [], |r| r.get(0))?;
        tx.commit()?;
        Ok(Self { conn, capacity })
    }

    pub(crate) fn advance(&mut self, now: i64) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let last: Option<i64> =
            tx.query_row("SELECT last_now FROM replay_meta WHERE id=1", [], |r| {
                r.get(0)
            })?;
        ensure!(last.is_none_or(|t| now >= t), "clock rollback");
        tx.execute("UPDATE replay_meta SET last_now=?1 WHERE id=1", [now])?;
        tx.execute("DELETE FROM replay_nonce WHERE expiry<=?1", [now])?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn commit(&mut self, now: i64, staged: &BTreeMap<String, i64>) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let last: Option<i64> =
            tx.query_row("SELECT last_now FROM replay_meta WHERE id=1", [], |r| {
                r.get(0)
            })?;
        ensure!(last == Some(now), "clock advanced during evaluation");
        let count: i64 = tx.query_row("SELECT count(*) FROM replay_nonce", [], |r| r.get(0))?;
        ensure!(
            count >= 0 && count as usize + staged.len() <= self.capacity,
            "replay capacity exhausted"
        );
        for (nonce, expiry) in staged {
            ensure!(*expiry > now, "expired staged nonce");
            let inserted=tx.execute("INSERT INTO replay_nonce(nonce,expiry) VALUES (?1,?2) ON CONFLICT(nonce) DO NOTHING",params![nonce,expiry])?;
            ensure!(inserted == 1, "replayed nonce");
        }
        tx.commit()?;
        Ok(())
    }
}
