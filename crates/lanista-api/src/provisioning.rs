//! Adding users and ranges, one after the other.

use parking_lot::{Mutex, MutexGuard};

/// Only one user, range or tailnet is made at a time: they take the next free number, and change
/// `/etc/network/interfaces`. A panic releases the lock.
pub fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_panic_releases_the_lock() {
        let thread = std::thread::spawn(|| {
            let _guard = super::lock();
            panic!("oops");
        });
        assert!(thread.join().is_err());
        drop(super::lock());
    }

    #[test]
    fn one_at_a_time() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        let (inside, calls) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..20 {
                s.spawn(|| {
                    let _guard = super::lock();
                    assert_eq!(inside.fetch_add(1, SeqCst), 0);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    inside.fetch_sub(1, SeqCst);
                    calls.fetch_add(1, SeqCst);
                });
            }
        });
        assert_eq!(calls.into_inner(), 20);
    }
}
