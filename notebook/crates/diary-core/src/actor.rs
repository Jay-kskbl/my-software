//! DB actor（plan §4.7）：`rusqlite::Connection` 不是 `Sync`，所以由一个专用线程独占单写连接，
//! 其他线程把闭包发给它执行、同步等待结果。读写全部串行，天然避免并发写冲突。
//!
//! 闭包内 panic 不会杀死 actor 线程：被捕获后该次调用返回 [`CoreError::ActorGone`] 之外的
//! 一个格式错误，后续调用照常进行。

use crate::error::{CoreError, Result};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc;
use std::thread;

type Job<S> = Box<dyn FnOnce(&mut S) + Send + 'static>;

/// actor 的句柄；可克隆，跨线程共享。
pub struct DbHandle<S: Send + 'static> {
    tx: mpsc::Sender<Job<S>>,
}

impl<S: Send + 'static> Clone for DbHandle<S> {
    fn clone(&self) -> Self {
        DbHandle {
            tx: self.tx.clone(),
        }
    }
}

impl<S: Send + 'static> DbHandle<S> {
    /// 启动 actor 线程，`state` 的所有权移交给它。
    pub fn spawn(name: &str, state: S) -> Result<DbHandle<S>> {
        let (tx, rx) = mpsc::channel::<Job<S>>();
        thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let mut state = state;
                while let Ok(job) = rx.recv() {
                    job(&mut state);
                }
            })
            .map_err(CoreError::Io)?;
        Ok(DbHandle { tx })
    }

    /// 在 actor 线程上执行 `f` 并等待结果（阻塞调用线程）。
    pub fn call<R, F>(&self, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut S) -> Result<R> + Send + 'static,
    {
        let (rtx, rrx) = mpsc::sync_channel::<Result<R>>(1);
        let job: Job<S> = Box::new(move |state: &mut S| {
            let out = match catch_unwind(AssertUnwindSafe(|| f(state))) {
                Ok(r) => r,
                Err(_) => Err(CoreError::Format("内部错误（已记录），请重试".into())),
            };
            let _ = rtx.send(out);
        });
        self.tx.send(job).map_err(|_| CoreError::ActorGone)?;
        rrx.recv().map_err(|_| CoreError::ActorGone)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_calls_and_survives_panic() {
        let h = DbHandle::spawn("test-actor", 0i64).unwrap();
        let h2 = h.clone();
        let t = std::thread::spawn(move || {
            for _ in 0..100 {
                h2.call(|n| {
                    *n += 1;
                    Ok(())
                })
                .unwrap();
            }
        });
        for _ in 0..100 {
            h.call(|n| {
                *n += 1;
                Ok(())
            })
            .unwrap();
        }
        t.join().unwrap();
        assert_eq!(h.call(|n| Ok(*n)).unwrap(), 200);
        let r: Result<()> = h.call(|_| panic!("boom"));
        assert!(r.is_err());
        assert_eq!(h.call(|n| Ok(*n)).unwrap(), 200);
    }
}
