use chrono::Local;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const MAX_LOG_LINES: usize = 300;

#[derive(Debug, Clone)]
pub struct LogRing {
    lines: Arc<Mutex<VecDeque<String>>>,
}

impl Default for LogRing {
    fn default() -> Self {
        Self::new()
    }
}

impl LogRing {
    pub fn new() -> Self {
        Self {
            lines: Arc::new(Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES))),
        }
    }

    pub fn push(&self, level: &str, msg: &str) {
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
        let formatted = format!("[{ts}] [{level}] {msg}");
        if let Ok(mut guard) = self.lines.lock() {
            if guard.len() >= MAX_LOG_LINES {
                guard.pop_front();
            }
            guard.push_back(formatted);
        }
    }

    pub fn info(&self, msg: impl AsRef<str>) {
        let s = msg.as_ref();
        tracing::info!("{s}");
        self.push("INFO", s);
    }

    pub fn warn(&self, msg: impl AsRef<str>) {
        let s = msg.as_ref();
        tracing::warn!("{s}");
        self.push("WARN", s);
    }

    pub fn error(&self, msg: impl AsRef<str>) {
        let s = msg.as_ref();
        tracing::error!("{s}");
        self.push("ERROR", s);
    }

    pub fn recent(&self, limit: usize) -> Vec<String> {
        let Ok(guard) = self.lines.lock() else {
            return Vec::new();
        };
        let n = limit.min(guard.len());
        guard.iter().skip(guard.len() - n).cloned().collect()
    }
}
