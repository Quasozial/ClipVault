//! Poison-tolerant locking. A panic while a lock is held poisons it, and a
//! plain `lock().unwrap()` would then panic in every later user, turning one
//! bug into a dead save path. The data behind these locks stays consistent
//! (plain values replaced in one assignment), so the guard is recovered
//! instead.
use std::sync::{
    Condvar, Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
};
use std::time::Duration;

pub fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn read<T: ?Sized>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    l.read().unwrap_or_else(PoisonError::into_inner)
}

pub fn write<T: ?Sized>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    l.write().unwrap_or_else(PoisonError::into_inner)
}

/// `Condvar::wait_timeout` that recovers a poisoned guard; the timeout flag is
/// dropped because every caller re-checks its own condition in a loop.
pub fn wait_timeout<'a, T>(
    cv: &Condvar,
    guard: MutexGuard<'a, T>,
    dur: Duration,
) -> MutexGuard<'a, T> {
    cv.wait_timeout(guard, dur)
        .unwrap_or_else(PoisonError::into_inner)
        .0
}

/// One lock per string key (e.g. a clip id): holders of the same key run one
/// at a time, different keys never wait on each other.
pub struct KeyedLocks {
    busy: Mutex<Vec<String>>,
    freed: Condvar,
}

/// Held key of a [`KeyedLocks`]; released on drop (also when unwinding).
pub struct KeyedGuard<'a> {
    locks: &'a KeyedLocks,
    key: String,
}

impl KeyedLocks {
    pub const fn new() -> Self {
        KeyedLocks { busy: Mutex::new(Vec::new()), freed: Condvar::new() }
    }

    /// Blocks until no one else holds `key`, then holds it.
    pub fn lock(&self, key: &str) -> KeyedGuard<'_> {
        let mut busy = lock(&self.busy);
        while busy.iter().any(|k| k == key) {
            busy = self.freed.wait(busy).unwrap_or_else(PoisonError::into_inner);
        }
        busy.push(key.to_string());
        KeyedGuard { locks: self, key: key.to_string() }
    }
}

impl Default for KeyedLocks {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for KeyedGuard<'_> {
    fn drop(&mut self) {
        let mut busy = lock(&self.locks.busy);
        if let Some(i) = busy.iter().position(|k| *k == self.key) {
            busy.swap_remove(i);
        }
        drop(busy);
        self.locks.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poisoned_locks_are_recovered() {
        let m = Mutex::new(1);
        let l = RwLock::new(2);
        std::thread::scope(|s| {
            let _ = s
                .spawn(|| {
                    let _g = m.lock().unwrap();
                    let _w = l.write().unwrap();
                    panic!("poison");
                })
                .join();
        });
        assert!(m.is_poisoned() && l.is_poisoned());
        *lock(&m) += 1;
        *write(&l) += 1;
        assert_eq!((*lock(&m), *read(&l)), (2, 3));
    }

    #[test]
    fn keyed_locks_serialize_same_key_only() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static LOCKS: KeyedLocks = KeyedLocks::new();
        let (inside, max) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let _g = LOCKS.lock("a");
                    let n = inside.fetch_add(1, Ordering::SeqCst) + 1;
                    max.fetch_max(n, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(10));
                    inside.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        assert_eq!(max.load(Ordering::SeqCst), 1, "same key never held twice");
        let _a = LOCKS.lock("a");
        let _b = LOCKS.lock("b"); // a different key does not wait
    }

    #[test]
    fn poisoned_condvar_wait_is_recovered() {
        let m = Mutex::new(0);
        let cv = Condvar::new();
        std::thread::scope(|s| {
            let _ = s
                .spawn(|| {
                    let _g = m.lock().unwrap();
                    panic!("poison");
                })
                .join();
        });
        assert!(m.is_poisoned());
        let mut g = wait_timeout(&cv, lock(&m), Duration::from_millis(1));
        *g += 1;
        drop(g);
        assert_eq!(*lock(&m), 1);
    }
}
