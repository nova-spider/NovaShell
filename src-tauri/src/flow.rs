//! Bound the data waiting for xterm to parse, including in hidden tabs.
//! Each session has a single producer (a ConPTY reader OR a russh task).
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

const LIMIT: usize = 1024 * 1024;
const FRAME_COST: usize = 1024; // also accounts for tiny messages, see src/api/ssh.ts
const STALL: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Pending {
    cost: usize,
    closed: bool,
}
impl Pending {
    fn reserve(&mut self, len: usize) -> Option<bool> {
        if self.closed {
            return Some(false);
        }
        if self.cost >= LIMIT {
            return None;
        }
        self.cost += len + FRAME_COST;
        Some(true)
    }
}

#[derive(Default)]
struct Window {
    pending: Mutex<Pending>,
    conpty: Condvar,
    ssh: Notify,
}
impl Window {
    fn release(&self, credit: Option<usize>) {
        let mut pending = self.pending.lock().unwrap();
        match credit {
            Some(n) => pending.cost = pending.cost.saturating_sub(n),
            None => pending.closed = true,
        }
        drop(pending);
        self.conpty.notify_one();
        self.ssh.notify_one();
    }
}

#[derive(Clone, Default)]
pub struct Outputs(Arc<Mutex<HashMap<String, Arc<Window>>>>);
pub struct Budget {
    id: String,
    pool: Outputs,
    window: Arc<Window>,
}
impl Outputs {
    pub fn register(&self, id: &str) -> Result<Budget, String> {
        let mut map = self.0.lock().unwrap();
        if id.is_empty() || id.len() > 128 || map.contains_key(id) {
            return Err("无效或重复的输出标识".into());
        }
        let window = Arc::new(Window::default());
        map.insert(id.to_owned(), window.clone());
        Ok(Budget {
            id: id.to_owned(),
            pool: self.clone(),
            window,
        })
    }
    pub fn stop(&self, id: &str) {
        if let Some(w) = self.0.lock().unwrap().get(id) {
            w.release(None);
        }
    }
    pub fn shutdown(&self) {
        for w in self.0.lock().unwrap().values() {
            w.release(None);
        }
    }
}
impl Drop for Budget {
    fn drop(&mut self) {
        self.pool.0.lock().unwrap().remove(&self.id);
    }
}
impl Budget {
    // Only the dedicated PTY reader thread waits here. No pool lock is held.
    pub fn blocking(&self, len: usize) -> bool {
        let mut pending = self.window.pending.lock().unwrap();
        loop {
            if let Some(ok) = pending.reserve(len) {
                return ok;
            }
            let (next, timeout) = self.window.conpty.wait_timeout(pending, STALL).unwrap();
            if timeout.timed_out() {
                return false;
            }
            pending = next;
        }
    }

    pub async fn reserve(&self, len: usize) -> bool {
        loop {
            if let Some(ok) = self.window.pending.lock().unwrap().reserve(len) {
                return ok;
            }
            if tokio::time::timeout(STALL, self.window.ssh.notified())
                .await
                .is_err()
            {
                return false;
            }
        }
    }
}

#[tauri::command]
pub fn parsed(outputs: tauri::State<'_, Outputs>, id: String, credit: usize) {
    if let Some(window) = outputs.0.lock().unwrap().get(&id) {
        window.release(Some(credit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn slow_tab_does_not_block_other_tabs_and_can_be_cancelled() {
        let outputs = Outputs::default();
        let stalled = outputs.register("slow").unwrap();
        let other = outputs.register("other").unwrap();
        assert!(stalled.reserve(LIMIT).await);
        assert!(
            tokio::time::timeout(Duration::from_millis(5), stalled.reserve(1))
                .await
                .is_err()
        );
        assert!(other.reserve(1).await);
        stalled.window.release(Some(LIMIT));
        assert!(stalled.reserve(LIMIT).await);
        outputs.stop("slow");
        assert!(!stalled.reserve(1).await);
        assert!(outputs.register("slow").is_err());
        drop(stalled);
        assert!(outputs.register("slow").is_ok());
    }
    #[test]
    fn shutdown_wakes_pty_reader() {
        let outputs = Outputs::default();
        let budget = outputs.register("test").unwrap();
        assert!(budget.blocking(LIMIT));
        let thread = std::thread::spawn(move || budget.blocking(1));
        outputs.shutdown();
        assert!(!thread.join().unwrap());
    }
}
