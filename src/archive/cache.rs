use std::collections::HashMap;
use std::sync::Arc;

struct CachedPage {
    data: Arc<Vec<u8>>,
    last_used: u64,
}

/// Decompressed page bytes kept under a total size budget, least recently used first out.
/// Used by archives that can only be decompressed in order, where passing a page on the way
/// to another one would otherwise throw its data away.
pub(super) struct PageCache {
    pages: HashMap<usize, CachedPage>,
    bytes: usize,
    budget: usize,
    tick: u64,
}

impl PageCache {
    pub(super) fn new(budget: usize) -> Self {
        Self {
            pages: HashMap::new(),
            bytes: 0,
            budget,
            tick: 0,
        }
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.pages.contains_key(&index)
    }

    /// Whether `size` more bytes fit without evicting anything.
    pub(super) fn has_room(&self, size: u64) -> bool {
        u64::try_from(self.bytes)
            .ok()
            .and_then(|bytes| bytes.checked_add(size))
            .is_some_and(|total| total <= self.budget as u64)
    }

    pub(super) fn get(&mut self, index: usize) -> Option<Arc<Vec<u8>>> {
        self.tick += 1;

        let page = self.pages.get_mut(&index)?;
        page.last_used = self.tick;

        Some(Arc::clone(&page.data))
    }

    /// A wanted page (requested, or likely to be soon) counts as the most recently used one.
    /// A page decompressed only because it came along with another is the first to be evicted.
    pub(super) fn insert(&mut self, index: usize, data: Arc<Vec<u8>>, wanted: bool) {
        let last_used = if wanted {
            self.tick += 1;

            self.tick
        } else {
            0
        };

        self.bytes += data.len();

        if let Some(replaced) = self.pages.insert(index, CachedPage { data, last_used }) {
            self.bytes -= replaced.data.len();
        }

        self.evict();
    }

    /// Drops the least recently used pages until the cache is back within its budget.
    /// Does nothing while the cache is within budget.
    fn evict(&mut self) {
        // A single page over the budget is kept, since it is the one being asked for.
        while self.bytes > self.budget && self.pages.len() > 1 {
            let Some(oldest) = self
                .pages
                .iter()
                .min_by_key(|(_, page)| page.last_used)
                .map(|(&index, _)| index)
            else {
                break;
            };

            if let Some(evicted) = self.pages.remove(&oldest) {
                self.bytes -= evicted.data.len();
            }
        }
    }
}
