// 职责：单写者骨架——专用线程独占唯一写连接，经有界队列串行执行写任务。
// 输入：已完成迁移的写连接；调用方提交的幂等写闭包。
// 输出：闭包结果或 QueueFull/WriterClosed；BUSY 时按 100/300/900ms 重试，不做文件 IO。
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusqlite::Connection;

use super::DbError;

/// 限长队列初值（docs/ARCHITECTURE.md）。
pub const WRITER_QUEUE_CAPACITY: usize = 256;
const BUSY_BACKOFF_MS: [u64; 3] = [100, 300, 900];

type Job = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

/// 写者句柄。只有本结构持有写连接；订阅者与 UI 只能提交闭包。
pub struct DbWriter {
    tx: Option<SyncSender<Job>>,
    join: Option<JoinHandle<()>>,
}

impl DbWriter {
    pub fn spawn(conn: Connection, capacity: usize) -> Result<Self, DbError> {
        let (tx, rx) = mpsc::sync_channel::<Job>(capacity.max(1));
        let join = thread::Builder::new()
            .name("clipex-db-writer".into())
            .spawn(move || {
                let mut conn = conn;
                for job in rx {
                    job(&mut conn);
                }
            })?;
        Ok(Self { tx: Some(tx), join: Some(join) })
    }

    /// 阻塞提交（队列满时等待）。用于备注等必须持久化的写入。
    pub fn execute<F, R>(&self, f: F) -> Result<R, DbError>
    where
        F: FnMut(&mut Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let (job, reply) = Self::wrap(f);
        self.sender()?.send(job).map_err(|_| DbError::WriterClosed)?;
        reply.recv().map_err(|_| DbError::WriterClosed)?
    }

    /// 非阻塞提交：队列满返回 QueueFull，供扫描端停产（背压）。
    pub fn try_execute<F, R>(&self, f: F) -> Result<R, DbError>
    where
        F: FnMut(&mut Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let (job, reply) = Self::wrap(f);
        match self.sender()?.try_send(job) {
            Ok(()) => reply.recv().map_err(|_| DbError::WriterClosed)?,
            Err(TrySendError::Full(_)) => Err(DbError::QueueFull),
            Err(TrySendError::Disconnected(_)) => Err(DbError::WriterClosed),
        }
    }

    fn sender(&self) -> Result<&SyncSender<Job>, DbError> {
        self.tx.as_ref().ok_or(DbError::WriterClosed)
    }

    fn wrap<F, R>(mut f: F) -> (Job, mpsc::Receiver<Result<R, DbError>>)
    where
        F: FnMut(&mut Connection) -> rusqlite::Result<R> + Send + 'static,
        R: Send + 'static,
    {
        let (rtx, rrx) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |conn| {
            let _ = rtx.send(run_with_busy_retry(conn, &mut f));
        });
        (job, rrx)
    }
}

impl Drop for DbWriter {
    fn drop(&mut self) {
        self.tx.take(); // 关闭队列，线程处理完积压后退出并释放写连接
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// 闭包应自行开启 `BEGIN IMMEDIATE` 并保持幂等；BUSY 回滚后整体重试。
fn run_with_busy_retry<F, R>(conn: &mut Connection, f: &mut F) -> Result<R, DbError>
where
    F: FnMut(&mut Connection) -> rusqlite::Result<R>,
{
    let mut attempt = 0;
    loop {
        match f(conn) {
            Ok(v) => return Ok(v),
            Err(e) if DbError::is_busy(&e) && attempt < BUSY_BACKOFF_MS.len() => {
                thread::sleep(Duration::from_millis(BUSY_BACKOFF_MS[attempt]));
                attempt += 1;
            }
            Err(e) => return Err(e.into()),
        }
    }
}
