//! Work that may keep Windows busy for a while, done beside the main thread, which answers the user. Of
//! several jobs of one name that wait, only the latest is done: a slider sends many.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send>;

struct Desk {
    jobs: Vec<(String, Job)>,
    staffed: bool,
}

static DESK: Mutex<Desk> = Mutex::new(Desk { jobs: Vec::new(), staffed: false });
static BELL: Condvar = Condvar::new();

pub fn give(name: &str, job: impl FnOnce() + Send + 'static) {
    let mut d = DESK.lock().unwrap();
    d.jobs.retain(|j| j.0 != name);
    d.jobs.push((name.into(), Box::new(job)));
    if d.staffed {
        BELL.notify_one();
    } else {
        d.staffed = std::thread::Builder::new().stack_size(256 << 10).spawn(work).is_ok();
    }
}

/// Leaves when there has been nothing to do for a few seconds.
fn work() {
    let mut d = DESK.lock().unwrap();
    loop {
        while !d.jobs.is_empty() {
            let (_, job) = d.jobs.remove(0);
            drop(d);
            // One that fails takes nothing with it.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            d = DESK.lock().unwrap();
        }
        let (next, late) = BELL.wait_timeout(d, Duration::from_secs(5)).unwrap();
        d = next;
        if late.timed_out() && d.jobs.is_empty() {
            d.staffed = false;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn only_the_latest_of_a_name_is_done() {
        let (tx, rx) = channel();
        let (go, wait) = channel::<()>();
        give("busy", move || wait.recv().unwrap());
        std::thread::sleep(Duration::from_millis(50));
        for n in 0..50 {
            let tx = tx.clone();
            give("volume", move || tx.send(n).unwrap());
        }
        give("other", move || tx.send(99).unwrap());
        go.send(()).unwrap();
        assert_eq!(rx.iter().take(2).collect::<Vec<_>>(), [49, 99]);
    }
}
