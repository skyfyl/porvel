use crate::config::set_file_permissions_0600;
use crate::models::{ConnectionLogDto, PaginatedResponse, TopPortStat, TopSourceStat};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::{params, params_from_iter, Connection};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PRUNE_BATCH_SIZE: i64 = 5000;

#[derive(Debug, Clone)]
pub struct NewConnectionLog {
    pub conn_id: String,
    pub started_at_ms: i64,
    pub closed_at_ms: i64,
    pub duration_ms: i64,
    pub source_ip: String,
    pub source_port: u16,
    pub inbound_port: u16,
    pub inbound_kind: String,
    pub inbound_type: String,
    pub network: String,
    pub target_host: String,
    pub target_ip: String,
    pub target_port: u16,
    pub group_name: Option<String>,
    pub node_mihomo_name: String,
    pub node_display_name: String,
    pub subscription_name: Option<String>,
    pub chains: Vec<String>,
    pub upload_bytes: u64,
    pub download_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectionHistorySort {
    #[default]
    ClosedAtDesc,
    DownloadDesc,
    UploadDesc,
    DurationDesc,
}

impl ConnectionHistorySort {
    pub fn parse(raw: Option<&str>) -> Result<Self, &'static str> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("closed_at_desc") => Ok(Self::ClosedAtDesc),
            Some("download_desc") => Ok(Self::DownloadDesc),
            Some("upload_desc") => Ok(Self::UploadDesc),
            Some("duration_desc") => Ok(Self::DurationDesc),
            Some(_) => Err("INVALID_SORT"),
        }
    }

    fn order_by_sql(self) -> &'static str {
        match self {
            Self::ClosedAtDesc => "closed_at_ms DESC, id DESC",
            Self::DownloadDesc => "download_bytes DESC, closed_at_ms DESC, id DESC",
            Self::UploadDesc => "upload_bytes DESC, closed_at_ms DESC, id DESC",
            Self::DurationDesc => "duration_ms DESC, closed_at_ms DESC, id DESC",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionLogFilter {
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub inbound_port: Option<u16>,
    pub inbound_kind: Option<String>,
    pub source_ip: Option<String>,
    pub network: Option<String>,
    pub search: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConnectionHistoryQuery {
    pub filter: ConnectionLogFilter,
    pub sort: ConnectionHistorySort,
    pub page: i64,
    pub page_size: i64,
}

#[derive(Debug, Clone, Default)]
pub struct ConnectionStatsAggregation {
    pub total_connections: i64,
    pub total_upload_bytes: u64,
    pub total_download_bytes: u64,
    pub unique_source_ips: i64,
    pub db_total_rows: i64,
    pub db_file_size_bytes: u64,
    pub top_sources: Vec<TopSourceStat>,
    pub top_ports: Vec<TopPortStat>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneOutcome {
    pub deleted_expired: usize,
    pub deleted_excess: usize,
}

impl PruneOutcome {
    pub fn total_deleted(self) -> usize {
        self.deleted_expired + self.deleted_excess
    }
}

#[derive(Clone)]
pub struct ConnectionLogStore {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
}

impl ConnectionLogStore {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        set_file_permissions_0600(path);

        // `auto_vacuum = INCREMENTAL` must be configured before tables are created on a fresh DB
        conn.execute_batch(
            "
            PRAGMA auto_vacuum = INCREMENTAL;
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA temp_store = MEMORY;

            CREATE TABLE IF NOT EXISTS connection_logs (
                id                 INTEGER PRIMARY KEY AUTOINCREMENT,
                conn_id            TEXT NOT NULL,
                started_at_ms      INTEGER NOT NULL,
                closed_at_ms       INTEGER NOT NULL,
                duration_ms        INTEGER NOT NULL,
                source_ip          TEXT NOT NULL,
                source_port        INTEGER NOT NULL,
                inbound_port       INTEGER NOT NULL,
                inbound_kind       TEXT NOT NULL,
                inbound_type       TEXT NOT NULL,
                network            TEXT NOT NULL,
                target_host        TEXT NOT NULL,
                target_ip          TEXT NOT NULL,
                target_port        INTEGER NOT NULL,
                group_name         TEXT NULL,
                node_mihomo_name   TEXT NOT NULL,
                node_display_name  TEXT NOT NULL,
                subscription_name  TEXT NULL,
                chains_json        TEXT NOT NULL,
                upload_bytes       INTEGER NOT NULL DEFAULT 0,
                download_bytes     INTEGER NOT NULL DEFAULT 0
            );

            CREATE INDEX IF NOT EXISTS idx_conn_logs_closed_at
                ON connection_logs(closed_at_ms DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_conn_logs_port_time
                ON connection_logs(inbound_port, closed_at_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_conn_logs_source_time
                ON connection_logs(source_ip, closed_at_ms DESC);
            ",
        )?;

        // Also enforce 0600 on WAL/SHM sidecar files if created
        for suffix in ["-wal", "-shm"] {
            let mut os = path.as_os_str().to_os_string();
            os.push(suffix);
            let sidecar = PathBuf::from(os);
            if sidecar.exists() {
                set_file_permissions_0600(&sidecar);
            }
        }

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn with_conn<F, T>(&self, f: F) -> rusqlite::Result<T>
    where
        F: FnOnce(&mut Connection) -> rusqlite::Result<T>,
    {
        let mut guard = self.conn.lock().expect("connection_logs db mutex poisoned");
        f(&mut guard)
    }

    pub fn insert_batch(&self, records: &[NewConnectionLog]) -> rusqlite::Result<usize> {
        if records.is_empty() {
            return Ok(0);
        }
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            {
                let mut stmt = tx.prepare_cached(
                    "INSERT INTO connection_logs (
                        conn_id, started_at_ms, closed_at_ms, duration_ms,
                        source_ip, source_port, inbound_port, inbound_kind, inbound_type, network,
                        target_host, target_ip, target_port,
                        group_name, node_mihomo_name, node_display_name, subscription_name,
                        chains_json, upload_bytes, download_bytes
                     ) VALUES (
                        ?1, ?2, ?3, ?4,
                        ?5, ?6, ?7, ?8, ?9, ?10,
                        ?11, ?12, ?13,
                        ?14, ?15, ?16, ?17,
                        ?18, ?19, ?20
                     )",
                )?;
                for rec in records {
                    let chains_json =
                        serde_json::to_string(&rec.chains).unwrap_or_else(|_| "[]".to_string());
                    stmt.execute(params![
                        rec.conn_id,
                        rec.started_at_ms,
                        rec.closed_at_ms,
                        rec.duration_ms.max(0),
                        rec.source_ip,
                        rec.source_port as i64,
                        rec.inbound_port as i64,
                        rec.inbound_kind,
                        rec.inbound_type,
                        rec.network,
                        rec.target_host,
                        rec.target_ip,
                        rec.target_port as i64,
                        rec.group_name,
                        rec.node_mihomo_name,
                        rec.node_display_name,
                        rec.subscription_name,
                        chains_json,
                        rec.upload_bytes.min(i64::MAX as u64) as i64,
                        rec.download_bytes.min(i64::MAX as u64) as i64,
                    ])?;
                }
            }
            tx.commit()?;
            Ok(records.len())
        })
    }

    pub fn query_history(
        &self,
        query: &ConnectionHistoryQuery,
    ) -> rusqlite::Result<PaginatedResponse<ConnectionLogDto>> {
        let page = query.page.max(1);
        let page_size = query.page_size.clamp(1, 200);
        let offset = (page - 1) * page_size;
        let (where_sql, base_params) = build_where_clause(&query.filter);

        self.with_conn(|conn| {
            let count_sql = format!("SELECT COUNT(*) FROM connection_logs {}", where_sql);
            let total: i64 =
                conn.query_row(&count_sql, params_from_iter(base_params.iter()), |r| {
                    r.get(0)
                })?;

            let mut list_params = base_params.clone();
            list_params.push(SqlValue::Integer(page_size));
            list_params.push(SqlValue::Integer(offset));

            let list_sql = format!(
                "SELECT id, conn_id, started_at_ms, closed_at_ms, duration_ms,
                        source_ip, source_port, inbound_port, inbound_kind, inbound_type, network,
                        target_host, target_ip, target_port,
                        group_name, node_mihomo_name, node_display_name, subscription_name,
                        chains_json, upload_bytes, download_bytes
                 FROM connection_logs
                 {}
                 ORDER BY {}
                 LIMIT ? OFFSET ?",
                where_sql,
                query.sort.order_by_sql()
            );

            let mut stmt = conn.prepare(&list_sql)?;
            let rows = stmt.query_map(params_from_iter(list_params.iter()), |r| {
                let started_ms: i64 = r.get(2)?;
                let closed_ms: i64 = r.get(3)?;
                let chains_json: String = r.get(18)?;
                let chains: Vec<String> = serde_json::from_str(&chains_json).unwrap_or_default();
                let upload_raw: i64 = r.get(19)?;
                let download_raw: i64 = r.get(20)?;
                Ok(ConnectionLogDto {
                    id: r.get(0)?,
                    conn_id: r.get(1)?,
                    started_at: format_millis_rfc3339(started_ms),
                    closed_at: format_millis_rfc3339(closed_ms),
                    duration_ms: r.get(4)?,
                    source_ip: r.get(5)?,
                    source_port: r.get::<_, i64>(6)?.clamp(0, u16::MAX as i64) as u16,
                    inbound_port: r.get::<_, i64>(7)?.clamp(0, u16::MAX as i64) as u16,
                    inbound_kind: r.get(8)?,
                    inbound_type: r.get(9)?,
                    network: r.get(10)?,
                    target_host: r.get(11)?,
                    target_ip: r.get(12)?,
                    target_port: r.get::<_, i64>(13)?.clamp(0, u16::MAX as i64) as u16,
                    group_name: r.get(14)?,
                    node_mihomo_name: r.get(15)?,
                    node_display_name: r.get(16)?,
                    subscription_name: r.get(17)?,
                    chains,
                    upload_bytes: upload_raw.max(0) as u64,
                    download_bytes: download_raw.max(0) as u64,
                })
            })?;

            let mut items = Vec::new();
            for row in rows {
                items.push(row?);
            }

            Ok(PaginatedResponse {
                items,
                total,
                page,
                page_size,
            })
        })
    }

    pub fn query_stats(
        &self,
        filter: &ConnectionLogFilter,
        port_labels: &HashMap<u16, String>,
    ) -> rusqlite::Result<ConnectionStatsAggregation> {
        let (where_sql, base_params) = build_where_clause(filter);

        let mut agg = self.with_conn(|conn| {
            let summary_sql = format!(
                "SELECT COUNT(*),
                        COALESCE(SUM(upload_bytes), 0),
                        COALESCE(SUM(download_bytes), 0),
                        COUNT(DISTINCT source_ip)
                 FROM connection_logs {}",
                where_sql
            );
            let (total_connections, total_up, total_down, unique_source_ips): (i64, i64, i64, i64) =
                conn.query_row(&summary_sql, params_from_iter(base_params.iter()), |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?;

            let db_total_rows: i64 =
                conn.query_row("SELECT COUNT(*) FROM connection_logs", [], |r| r.get(0))?;

            // Top 10 sources by total traffic
            let top_sources_sql = format!(
                "SELECT source_ip,
                        COUNT(*) AS cnt,
                        COALESCE(SUM(upload_bytes), 0) AS up,
                        COALESCE(SUM(download_bytes), 0) AS down
                 FROM connection_logs
                 {}
                 GROUP BY source_ip
                 ORDER BY (up + down) DESC, cnt DESC
                 LIMIT 10",
                where_sql
            );
            let mut src_stmt = conn.prepare(&top_sources_sql)?;
            let src_rows = src_stmt.query_map(params_from_iter(base_params.iter()), |r| {
                Ok(TopSourceStat {
                    source_ip: r.get(0)?,
                    connections: r.get(1)?,
                    upload_bytes: r.get::<_, i64>(2)?.max(0) as u64,
                    download_bytes: r.get::<_, i64>(3)?.max(0) as u64,
                })
            })?;
            let mut top_sources = Vec::new();
            for row in src_rows {
                top_sources.push(row?);
            }

            // Top 10 inbound ports by total traffic
            let top_ports_sql = format!(
                "SELECT inbound_port,
                        inbound_kind,
                        MAX(COALESCE(group_name, node_display_name)) AS sample_label,
                        COUNT(*) AS cnt,
                        COALESCE(SUM(upload_bytes), 0) AS up,
                        COALESCE(SUM(download_bytes), 0) AS down
                 FROM connection_logs
                 {}
                 GROUP BY inbound_port, inbound_kind
                 ORDER BY (up + down) DESC, cnt DESC
                 LIMIT 10",
                where_sql
            );
            let mut port_stmt = conn.prepare(&top_ports_sql)?;
            let port_rows = port_stmt.query_map(params_from_iter(base_params.iter()), |r| {
                let port = r.get::<_, i64>(0)?.clamp(0, u16::MAX as i64) as u16;
                let inbound_kind: String = r.get(1)?;
                let sample_label: Option<String> = r.get(2)?;
                let label = port_labels
                    .get(&port)
                    .cloned()
                    .or_else(|| sample_label.filter(|s| !s.trim().is_empty()))
                    .unwrap_or_else(|| format!("端口 {}", port));
                Ok(TopPortStat {
                    inbound_port: port,
                    inbound_kind,
                    label,
                    connections: r.get(3)?,
                    upload_bytes: r.get::<_, i64>(4)?.max(0) as u64,
                    download_bytes: r.get::<_, i64>(5)?.max(0) as u64,
                })
            })?;
            let mut top_ports = Vec::new();
            for row in port_rows {
                top_ports.push(row?);
            }

            Ok(ConnectionStatsAggregation {
                total_connections,
                total_upload_bytes: total_up.max(0) as u64,
                total_download_bytes: total_down.max(0) as u64,
                unique_source_ips,
                db_total_rows,
                db_file_size_bytes: 0,
                top_sources,
                top_ports,
            })
        })?;

        agg.db_file_size_bytes = self.db_file_size_bytes();
        Ok(agg)
    }

    pub fn db_file_size_bytes(&self) -> u64 {
        let mut total = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        for suffix in ["-wal", "-shm"] {
            let mut os = self.path.as_os_str().to_os_string();
            os.push(suffix);
            total = total.saturating_add(
                std::fs::metadata(PathBuf::from(os))
                    .map(|m| m.len())
                    .unwrap_or(0),
            );
        }
        total
    }

    pub fn prune(&self, retention_days: i64, max_rows: i64) -> rusqlite::Result<PruneOutcome> {
        let now_ms = Utc::now().timestamp_millis();
        let cutoff_ms = now_ms.saturating_sub(retention_days.max(1).saturating_mul(86_400_000));
        self.prune_with_cutoff(cutoff_ms, max_rows.max(0))
    }

    pub fn prune_with_cutoff(
        &self,
        cutoff_ms: i64,
        max_rows: i64,
    ) -> rusqlite::Result<PruneOutcome> {
        let mut deleted_expired = 0usize;
        let mut deleted_excess = 0usize;

        // 1. Batched delete by retention cutoff
        loop {
            let deleted = self.with_conn(|conn| {
                conn.execute(
                    "DELETE FROM connection_logs
                     WHERE id IN (
                         SELECT id FROM connection_logs
                         WHERE closed_at_ms < ?1
                         LIMIT ?2
                     )",
                    params![cutoff_ms, PRUNE_BATCH_SIZE],
                )
            })?;
            deleted_expired += deleted;
            if (deleted as i64) < PRUNE_BATCH_SIZE {
                break;
            }
        }

        // 2. Batched delete by max_rows cap (oldest first)
        loop {
            let deleted = self.with_conn(|conn| {
                let count: i64 =
                    conn.query_row("SELECT COUNT(*) FROM connection_logs", [], |r| r.get(0))?;
                let excess = count.saturating_sub(max_rows);
                if excess <= 0 {
                    return Ok(0usize);
                }
                let batch = excess.min(PRUNE_BATCH_SIZE);
                conn.execute(
                    "DELETE FROM connection_logs
                     WHERE id IN (
                         SELECT id FROM connection_logs
                         ORDER BY closed_at_ms ASC, id ASC
                         LIMIT ?1
                     )",
                    params![batch],
                )
            })?;
            deleted_excess += deleted;
            if deleted == 0 || (deleted as i64) < PRUNE_BATCH_SIZE {
                break;
            }
        }

        // 3. Reclaim free pages incrementally without blocking full VACUUM
        if deleted_expired > 0 || deleted_excess > 0 {
            let _ = self.with_conn(|conn| {
                conn.execute_batch("PRAGMA incremental_vacuum(2000);")
            });
        }

        Ok(PruneOutcome {
            deleted_expired,
            deleted_excess,
        })
    }

    pub fn clear_all(&self) -> rusqlite::Result<i64> {
        self.with_conn(|conn| {
            let deleted = conn.execute("DELETE FROM connection_logs", [])? as i64;
            let _ = conn.execute_batch(
                "PRAGMA incremental_vacuum;
                 PRAGMA wal_checkpoint(TRUNCATE);",
            );
            Ok(deleted)
        })
    }
}

fn build_where_clause(filter: &ConnectionLogFilter) -> (String, Vec<SqlValue>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<SqlValue> = Vec::new();

    if let Some(from_ms) = filter.from_ms {
        clauses.push("closed_at_ms >= ?".to_string());
        params.push(SqlValue::Integer(from_ms));
    }
    if let Some(to_ms) = filter.to_ms {
        clauses.push("closed_at_ms <= ?".to_string());
        params.push(SqlValue::Integer(to_ms));
    }
    if let Some(port) = filter.inbound_port {
        clauses.push("inbound_port = ?".to_string());
        params.push(SqlValue::Integer(port as i64));
    }
    if let Some(ref kind) = filter.inbound_kind {
        let trimmed = kind.trim();
        if !trimmed.is_empty() {
            clauses.push("inbound_kind = ?".to_string());
            params.push(SqlValue::Text(trimmed.to_string()));
        }
    }
    if let Some(ref src) = filter.source_ip {
        let trimmed = src.trim();
        if !trimmed.is_empty() {
            if trimmed.parse::<IpAddr>().is_ok() {
                clauses.push("source_ip = ?".to_string());
                params.push(SqlValue::Text(trimmed.to_string()));
            } else {
                clauses.push("source_ip LIKE ? ESCAPE '\\'".to_string());
                params.push(SqlValue::Text(format!("{}%", escape_like(trimmed))));
            }
        }
    }
    if let Some(ref net) = filter.network {
        let trimmed = net.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            clauses.push("LOWER(network) = ?".to_string());
            params.push(SqlValue::Text(trimmed));
        }
    }
    if let Some(ref search) = filter.search {
        let trimmed = search.trim();
        if !trimmed.is_empty() {
            let pat = format!("%{}%", escape_like(trimmed));
            clauses.push(
                "(target_host LIKE ? ESCAPE '\\' \
                  OR target_ip LIKE ? ESCAPE '\\' \
                  OR node_display_name LIKE ? ESCAPE '\\' \
                  OR node_mihomo_name LIKE ? ESCAPE '\\' \
                  OR COALESCE(group_name, '') LIKE ? ESCAPE '\\' \
                  OR source_ip LIKE ? ESCAPE '\\' \
                  OR COALESCE(subscription_name, '') LIKE ? ESCAPE '\\')"
                    .to_string(),
            );
            for _ in 0..7 {
                params.push(SqlValue::Text(pat.clone()));
            }
        }
    }

    if clauses.is_empty() {
        (String::new(), params)
    } else {
        (format!("WHERE {}", clauses.join(" AND ")), params)
    }
}

fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

pub fn format_millis_rfc3339(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .unwrap_or_else(|| DateTime::<Utc>::from_timestamp(0, 0).unwrap())
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sample_log(
        conn_id: &str,
        closed_at_ms: i64,
        source_ip: &str,
        inbound_port: u16,
        inbound_kind: &str,
        target_host: &str,
        upload_bytes: u64,
        download_bytes: u64,
    ) -> NewConnectionLog {
        NewConnectionLog {
            conn_id: conn_id.to_string(),
            started_at_ms: closed_at_ms - 5_000,
            closed_at_ms,
            duration_ms: 5_000,
            source_ip: source_ip.to_string(),
            source_port: 54321,
            inbound_port,
            inbound_kind: inbound_kind.to_string(),
            inbound_type: "HTTP Connect".to_string(),
            network: "tcp".to_string(),
            target_host: target_host.to_string(),
            target_ip: "104.18.7.192".to_string(),
            target_port: 443,
            group_name: if inbound_kind == "group" {
                Some("香港优选".to_string())
            } else {
                None
            },
            node_mihomo_name: "A01__HK01__abcd".to_string(),
            node_display_name: "香港 BGP-01".to_string(),
            subscription_name: Some("上游源A".to_string()),
            chains: vec!["A01__HK01__abcd".to_string()],
            upload_bytes,
            download_bytes,
        }
    }

    #[test]
    fn test_open_pragmas_permissions_and_indexes() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("connection-logs.db");
        let store = ConnectionLogStore::open(&db_path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&db_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "connection-logs.db must be 0600");
        }

        store
            .with_conn(|conn| {
                let jm: String = conn.query_row("PRAGMA journal_mode;", [], |r| r.get(0))?;
                assert_eq!(jm.to_ascii_lowercase(), "wal");
                let av: i64 = conn.query_row("PRAGMA auto_vacuum;", [], |r| r.get(0))?;
                assert_eq!(av, 2, "auto_vacuum must be INCREMENTAL (2)");

                let mut stmt = conn.prepare(
                    "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'connection_logs'",
                )?;
                let indexes: Vec<String> = stmt
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                assert!(indexes.iter().any(|n| n == "idx_conn_logs_closed_at"));
                assert!(indexes.iter().any(|n| n == "idx_conn_logs_port_time"));
                assert!(indexes.iter().any(|n| n == "idx_conn_logs_source_time"));
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn test_insert_query_filters_sort_and_stats() {
        let tmp = TempDir::new().unwrap();
        let store = ConnectionLogStore::open(&tmp.path().join("connection-logs.db")).unwrap();

        let base_ms = Utc::now().timestamp_millis();
        let records = vec![
            sample_log("c1", base_ms - 30_000, "192.168.1.25", 30000, "group", "api.openai.com", 1000, 50_000),
            sample_log("c2", base_ms - 20_000, "192.168.1.25", 30000, "group", "github.com", 2000, 10_000),
            sample_log("c3", base_ms - 10_000, "127.0.0.1", 20001, "node", "google.com", 500, 90_000),
        ];
        assert_eq!(store.insert_batch(&records).unwrap(), 3);

        // Default reverse chronological order
        let res = store
            .query_history(&ConnectionHistoryQuery {
                filter: ConnectionLogFilter::default(),
                sort: ConnectionHistorySort::ClosedAtDesc,
                page: 1,
                page_size: 2,
            })
            .unwrap();
        assert_eq!(res.total, 3);
        assert_eq!(res.items.len(), 2);
        assert_eq!(res.items[0].conn_id, "c3");
        assert_eq!(res.items[1].conn_id, "c2");

        // Sort by download_desc
        let by_dl = store
            .query_history(&ConnectionHistoryQuery {
                filter: ConnectionLogFilter::default(),
                sort: ConnectionHistorySort::DownloadDesc,
                page: 1,
                page_size: 10,
            })
            .unwrap();
        assert_eq!(by_dl.items[0].conn_id, "c3");
        assert_eq!(by_dl.items[1].conn_id, "c1");
        assert_eq!(by_dl.items[2].conn_id, "c2");

        // Filter by inbound_port + search
        let filtered = store
            .query_history(&ConnectionHistoryQuery {
                filter: ConnectionLogFilter {
                    inbound_port: Some(30000),
                    search: Some("openai".to_string()),
                    ..Default::default()
                },
                sort: ConnectionHistorySort::ClosedAtDesc,
                page: 1,
                page_size: 10,
            })
            .unwrap();
        assert_eq!(filtered.total, 1);
        assert_eq!(filtered.items[0].conn_id, "c1");
        assert_eq!(filtered.items[0].group_name.as_deref(), Some("香港优选"));

        // Stats aggregation
        let mut labels = HashMap::new();
        labels.insert(30000, "香港优选".to_string());
        labels.insert(20001, "香港 BGP-01".to_string());
        let stats = store
            .query_stats(&ConnectionLogFilter::default(), &labels)
            .unwrap();
        assert_eq!(stats.total_connections, 3);
        assert_eq!(stats.total_upload_bytes, 3500);
        assert_eq!(stats.total_download_bytes, 150_000);
        assert_eq!(stats.unique_source_ips, 2);
        assert_eq!(stats.db_total_rows, 3);
        assert!(stats.db_file_size_bytes > 0);
        assert_eq!(stats.top_sources.len(), 2);
        assert_eq!(stats.top_sources[0].source_ip, "127.0.0.1"); // 90_500 > 63_000
        assert_eq!(stats.top_ports.len(), 2);
        assert_eq!(stats.top_ports[0].inbound_port, 20001);
    }

    #[test]
    fn test_prune_by_retention_and_max_rows_and_clear() {
        let tmp = TempDir::new().unwrap();
        let store = ConnectionLogStore::open(&tmp.path().join("connection-logs.db")).unwrap();

        let now_ms = Utc::now().timestamp_millis();
        let ten_days_ago = now_ms - 10 * 86_400_000;
        let records = vec![
            sample_log("old1", ten_days_ago, "127.0.0.1", 20001, "node", "a.com", 10, 20),
            sample_log("old2", ten_days_ago + 1000, "127.0.0.1", 20001, "node", "b.com", 10, 20),
            sample_log("new1", now_ms - 5000, "127.0.0.1", 20001, "node", "c.com", 10, 20),
            sample_log("new2", now_ms - 4000, "127.0.0.1", 20001, "node", "d.com", 10, 20),
            sample_log("new3", now_ms - 3000, "127.0.0.1", 20001, "node", "e.com", 10, 20),
            sample_log("new4", now_ms - 2000, "127.0.0.1", 20001, "node", "f.com", 10, 20),
        ];
        store.insert_batch(&records).unwrap();

        // Retention 7 days removes old1 & old2; max_rows=2 removes new1 & new2, leaving new3 & new4
        let outcome = store.prune(7, 2).unwrap();
        assert_eq!(outcome.deleted_expired, 2);
        assert_eq!(outcome.deleted_excess, 2);

        let left = store
            .query_history(&ConnectionHistoryQuery {
                filter: ConnectionLogFilter::default(),
                sort: ConnectionHistorySort::ClosedAtDesc,
                page: 1,
                page_size: 10,
            })
            .unwrap();
        assert_eq!(left.total, 2);
        assert_eq!(left.items[0].conn_id, "new4");
        assert_eq!(left.items[1].conn_id, "new3");

        let cleared = store.clear_all().unwrap();
        assert_eq!(cleared, 2);
        let empty = store
            .query_history(&ConnectionHistoryQuery {
                filter: ConnectionLogFilter::default(),
                sort: ConnectionHistorySort::ClosedAtDesc,
                page: 1,
                page_size: 10,
            })
            .unwrap();
        assert_eq!(empty.total, 0);
    }
}
