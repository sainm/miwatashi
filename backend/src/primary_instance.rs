//! Single worker instance per PostgreSQL database. Use a dedicated PostgreSQL
//! session (never return it to the application pool). This is not an HA lease.
use std::{io, time::Duration};

use sqlx::{Connection, PgConnection};
use tokio::time::{self, MissedTickBehavior};

const LOCK_NAMESPACE: i32 = 0x4d495741; // "MIWA"
const LOCK_WORKER: i32 = 0x52554e31; // "RUN1"
const CHECK_INTERVAL: Duration = Duration::from_secs(1);
const DB_TIMEOUT: Duration = Duration::from_secs(3);

pub struct PrimaryInstance {
    session: PgConnection,
    backend_pid: i32,
}

impl PrimaryInstance {
    pub async fn acquire(database_url: &str) -> io::Result<Self> {
        let (session, locked, backend_pid) = time::timeout(DB_TIMEOUT, async {
            let mut session = PgConnection::connect(database_url).await?;
            let (locked, backend_pid): (bool, i32) = sqlx::query_as(
                "SELECT pg_try_advisory_lock($1, $2), pg_backend_pid()",
            ).bind(LOCK_NAMESPACE).bind(LOCK_WORKER).fetch_one(&mut session).await?;
            Ok::<_, sqlx::Error>((session, locked, backend_pid))
        }).await.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Miwatashi primary guard could not reach PostgreSQL"))?
            .map_err(|_| io::Error::other("Miwatashi primary guard could not connect to PostgreSQL"))?;
        if !locked {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Miwatashi primary already holds this database"));
        }
        Ok(Self { session, backend_pid })
    }

    pub async fn verify(&mut self) -> io::Result<()> {
        let valid = time::timeout(DB_TIMEOUT, sqlx::query_scalar::<_, bool>(
            "SELECT pg_backend_pid() = $1 AND EXISTS (
              SELECT 1 FROM pg_locks
              WHERE locktype = 'advisory' AND pid = pg_backend_pid() AND granted
              AND classid = $2::int::oid AND objid = $3::int::oid AND objsubid = 2
            )"
        ).bind(self.backend_pid).bind(LOCK_NAMESPACE).bind(LOCK_WORKER).fetch_one(&mut self.session)).await;
        if matches!(valid, Ok(Ok(true))) { Ok(()) }
        else { Err(io::Error::other("Miwatashi primary database session lost; stopping workers and HTTP")) }
    }

    /// Never reconnect transparently. A new process must acquire the lock and
    /// recover pending work after the previous process has stopped.
    pub async fn until_lost(&mut self) -> io::Result<()> {
        let mut check = time::interval(CHECK_INTERVAL);
        check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            check.tick().await;
            self.verify().await?;
        }
    }
}
