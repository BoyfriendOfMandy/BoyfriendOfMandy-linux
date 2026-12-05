//! Host objects kept by the bytes they were made from, one object per device and bytes: for host root signatures,
//! interned by their serialized blob (`VICTORY_ROOT_INTERN`, [`super::host`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Objects by the device they were made on and the bytes they were made from.
pub(crate) struct ByBlob<T> {
    /// Device (its address), then the bytes: the object made first from them.
    made: Mutex<Option<HashMap<usize, HashMap<Box<[u8]>, T>>>>,
    /// Objects asked for, and of them those handed back from the table, for the log.
    asked: AtomicU64,
    shared: AtomicU64,
}

impl<T: Clone> ByBlob<T> {
    pub(crate) const fn new() -> Self {
        ByBlob { made: Mutex::new(None), asked: AtomicU64::new(0), shared: AtomicU64::new(0) }
    }

    /// The object made from `blob` on device `device`: the one made before from the same bytes on the same device
    /// if there is one; else the one `make` makes, kept for the next asking.
    ///
    /// `make` runs without the table held, so that making one object never waits for another being made: two
    /// threads asking for new bytes at once both make one, and the second to finish takes the first's and lets
    /// its own go. Either way every asking for the same bytes gets the same object.
    pub(crate) fn get_or_make<E>(
        &self,
        device: usize,
        blob: &[u8],
        make: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        if let Some(made) = self.lock().as_ref().and_then(|t| t.get(&device)).and_then(|t| t.get(blob)) {
            self.shared.fetch_add(1, Ordering::Relaxed);
            return Ok(made.clone());
        }
        let mine = make()?;
        let mut table = self.lock();
        let by_device = table.get_or_insert_with(HashMap::new).entry(device).or_default();
        if let Some(theirs) = by_device.get(blob) {
            self.shared.fetch_add(1, Ordering::Relaxed);
            return Ok(theirs.clone());
        }
        by_device.insert(blob.into(), mine.clone());
        Ok(mine)
    }

    /// The objects kept, the askings, and the askings answered with an object made before.
    pub(crate) fn counts(&self) -> [u64; 3] {
        let kept = self.lock().as_ref().map_or(0, |t| t.values().map(HashMap::len).sum::<usize>());
        [kept as u64, self.asked.load(Ordering::Relaxed), self.shared.load(Ordering::Relaxed)]
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<HashMap<usize, HashMap<Box<[u8]>, T>>>> {
        self.made.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// An object that knows which making it came from.
    #[derive(Clone, Debug, PartialEq)]
    struct Made(Arc<u32>);

    /// Equal bytes give one object, made once; other bytes, or the same bytes on another device, another.
    #[test]
    fn equal_bytes_give_one_object_and_unequal_bytes_two() {
        let table = ByBlob::<Made>::new();
        let mut makings = 0u32;
        let mut make = || -> Result<Made, ()> {
            makings += 1;
            Ok(Made(Arc::new(makings)))
        };
        let a = table.get_or_make(1, b"layout a", &mut make).unwrap();
        let a_again = table.get_or_make(1, b"layout a", &mut make).unwrap();
        let b = table.get_or_make(1, b"layout b", &mut make).unwrap();
        let a_elsewhere = table.get_or_make(2, b"layout a", &mut make).unwrap();
        assert!(Arc::ptr_eq(&a.0, &a_again.0), "equal bytes: one object");
        assert!(!Arc::ptr_eq(&a.0, &b.0), "unequal bytes: two objects");
        assert!(!Arc::ptr_eq(&a.0, &a_elsewhere.0), "another device: another object");
        assert_eq!(makings, 3, "made once for each bytes and device");
        assert_eq!(table.counts(), [3, 4, 1]);
    }

    /// A making that fails keeps nothing, and the next asking makes again.
    #[test]
    fn a_failed_making_keeps_nothing() {
        let table = ByBlob::<Made>::new();
        assert_eq!(table.get_or_make(1, b"refused", || Err::<Made, _>("refused")), Err("refused"));
        let made = table.get_or_make(1, b"refused", || Ok::<_, &str>(Made(Arc::new(7)))).unwrap();
        assert_eq!(*made.0, 7);
        assert_eq!(table.counts()[0], 1);
    }

    /// Threads asking for the same bytes at once all get the one object kept, though more than one may make one.
    #[test]
    fn threads_at_once_get_one_object() {
        let table = ByBlob::<Made>::new();
        let got: Vec<Made> = std::thread::scope(|s| {
            let asking: Vec<_> = (0..16u32)
                .map(|n| {
                    let table = &table;
                    s.spawn(move || {
                        table
                            .get_or_make(1, b"layout", || {
                                std::thread::yield_now();
                                Ok::<_, ()>(Made(Arc::new(n)))
                            })
                            .unwrap()
                    })
                })
                .collect();
            asking.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(got.iter().all(|m| Arc::ptr_eq(&m.0, &got[0].0)), "one object for all");
        assert_eq!(table.counts()[0], 1);
    }
}
