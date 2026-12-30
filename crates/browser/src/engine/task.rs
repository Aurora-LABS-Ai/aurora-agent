//! Run a closure on Chromium's UI thread.
use cef::*;
use std::sync::{Arc, Mutex};

type Job = Box<dyn FnOnce() + Send>;

wrap_task! {
    struct Run {
        job: Arc<Mutex<Option<Job>>>,
    }

    impl Task {
        fn execute(&self) {
            let job = self.job.lock().ok().and_then(|mut job| job.take());
            if let Some(job) = job {
                job();
            }
        }
    }
}

pub fn on_ui(job: impl FnOnce() + Send + 'static) {
    let mut task = Run::new(Arc::new(Mutex::new(Some(Box::new(job)))));
    post_task(ThreadId::UI, Some(&mut task));
}

/// The same, after `ms` milliseconds.
pub fn on_ui_after(ms: i64, job: impl FnOnce() + Send + 'static) {
    let mut task = Run::new(Arc::new(Mutex::new(Some(Box::new(job)))));
    post_delayed_task(ThreadId::UI, Some(&mut task), ms);
}
