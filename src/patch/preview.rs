use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use anyhow::Result;

pub enum Preview<'a, T> {
    Loading,
    Ready(&'a Result<T>),
}

pub struct Previews<T> {
    all: bool,
    exceptions: HashSet<usize>,
    ready: HashMap<usize, Cached<T>>,
    keep_folded: fn(&T) -> bool,
}

struct Cached<T> {
    patch: Arc<Result<T>>,
    stale: bool,
    keep_folded: bool,
}

impl<T> Clone for Previews<T> {
    fn clone(&self) -> Self {
        let ready = self
            .ready
            .iter()
            .map(|(&index, cached)| (index, Cached { patch: cached.patch.clone(), ..*cached }))
            .collect();
        Self {
            all: self.all,
            exceptions: self.exceptions.clone(),
            ready,
            keep_folded: self.keep_folded,
        }
    }
}

impl<T> Default for Previews<T> {
    fn default() -> Self {
        Self::with_fold_cache(|_| true)
    }
}

impl<T> Previews<T> {
    pub fn with_fold_cache(keep_folded: fn(&T) -> bool) -> Self {
        Self { all: false, exceptions: HashSet::new(), ready: HashMap::new(), keep_folded }
    }

    pub fn reset(&mut self) {
        *self = Self::with_fold_cache(self.keep_folded);
    }

    pub fn is_expanded(&self, index: usize) -> bool {
        self.all ^ self.exceptions.contains(&index)
    }

    pub fn get(&self, index: usize) -> Option<Preview<'_, T>> {
        self.is_expanded(index).then(|| {
            self.ready
                .get(&index)
                .map_or(Preview::Loading, |cached| Preview::Ready(cached.patch.as_ref()))
        })
    }

    pub fn needs_load(&self, index: usize) -> bool {
        self.is_expanded(index) && self.ready.get(&index).is_none_or(|cached| cached.stale)
    }

    pub fn expand(&mut self, index: usize) {
        if !self.is_expanded(index) {
            self.toggle(index);
        }
    }

    pub fn toggle(&mut self, index: usize) {
        if !self.exceptions.insert(index) {
            self.exceptions.remove(&index);
        }
        if !self.is_expanded(index)
            && self.ready.get(&index).is_some_and(|cached| !cached.keep_folded)
        {
            self.ready.remove(&index);
        }
    }

    pub fn expand_selection(&mut self, indices: impl IntoIterator<Item = usize>, additive: bool) {
        if additive {
            for index in indices {
                self.expand(index);
            }
        } else {
            self.all = false;
            self.exceptions = indices.into_iter().collect();
            self.ready
                .retain(|index, cached| cached.keep_folded || self.exceptions.contains(index));
        }
    }

    pub fn all_expanded(&self, count: usize) -> bool {
        count > 0
            && if self.all { self.exceptions.is_empty() } else { self.exceptions.len() == count }
    }

    pub fn toggle_all(&mut self, count: usize) {
        self.all = count > 0 && !self.all_expanded(count);
        self.exceptions.clear();
        if !self.all {
            self.ready.retain(|_, cached| cached.keep_folded);
        }
    }

    pub fn all_expanded_in(&self, indices: &[usize]) -> bool {
        !indices.is_empty() && indices.iter().all(|&index| self.is_expanded(index))
    }

    pub fn toggle_group(&mut self, indices: &[usize]) {
        let expanded = !self.all_expanded_in(indices);
        for &index in indices {
            if self.is_expanded(index) != expanded {
                self.toggle(index);
            }
        }
    }

    pub fn remap(&mut self, previous_rows: &[Option<usize>]) {
        let mut exceptions = std::mem::take(&mut self.exceptions);
        let mut ready = std::mem::take(&mut self.ready);
        for (index, &old) in previous_rows.iter().enumerate() {
            let Some(old) = old else { continue };
            if exceptions.remove(&old) {
                self.exceptions.insert(index);
            }
            if let Some(cached) = ready.remove(&old) {
                self.ready.insert(index, cached);
            }
        }
    }

    /// Keep the visible patch until its replacement is ready.
    pub fn invalidate(&mut self, dirty: impl Fn(usize) -> bool) -> bool {
        let mut reload = false;
        for (&index, cached) in &mut self.ready {
            if !cached.stale && dirty(index) {
                cached.stale = true;
                reload = true;
            }
        }
        reload
    }

    /// Returns whether the visible patch changed.
    pub fn finish(&mut self, index: usize, patch: Result<T>) -> bool
    where
        T: PartialEq,
    {
        let expanded = self.is_expanded(index);
        let keep_folded = patch.as_ref().is_ok_and(self.keep_folded);
        if !expanded && !keep_folded {
            return false;
        }
        let changed = expanded
            && !matches!(
                (self.ready.get(&index).map(|cached| cached.patch.as_ref()), &patch),
                (Some(Ok(old)), Ok(new)) if old == new
            );
        self.ready.insert(index, Cached { patch: Arc::new(patch), stale: false, keep_folded });
        changed
    }
}
