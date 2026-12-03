pub mod connection_logs;
pub mod migrations;
pub mod repo;

use crate::config::set_file_permissions_0600;
use rusqlite::Connection;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path, detected_lan_ip: &str) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        set_file_permissions_0600(path);
        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA synchronous = NORMAL;
            ",
        )?;
        migrations::run_migrations(&conn, detected_lan_ip)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn with_conn<F, T>(&self, f: F) -> rusqlite::Result<T>
    where
        F: FnOnce(&mut Connection) -> rusqlite::Result<T>,
    {
        let mut guard = self.conn.lock().expect("db mutex poisoned");
        f(&mut guard)
    }
}
