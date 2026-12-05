use std::collections::{HashMap, HashSet};

use anyhow::Result;

pub enum Preview<'a> {
    Loading,
    Ready(&'a Result<String>),
}

#[derive(Default)]
pub struct Previews {
    all: bool,
    exceptions: HashSet<usize>,
    ready: HashMap<usize, Result<String>>,
}

impl Previews {
    pub fn is_expanded(&self, index: usize) -> bool {
        self.all ^ self.exceptions.contains(&index)
    }

    pub fn get(&self, index: usize) -> Option<Preview<'_>> {
        self.is_expanded(index).then(|| {
            self.ready
                .get(&index)
                .map_or(Preview::Loading, Preview::Ready)
        })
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
        if !self.is_expanded(index) {
            self.ready.remove(&index);
        }
    }

    pub fn all_expanded(&self, count: usize) -> bool {
        count > 0
            && if self.all {
                self.exceptions.is_empty()
            } else {
                self.exceptions.len() == count
            }
    }

    pub fn toggle_all(&mut self, count: usize) {
        self.all = count > 0 && !self.all_expanded(count);
        self.exceptions.clear();
        if !self.all {
            self.ready.clear();
        }
    }

    pub fn finish(&mut self, index: usize, patch: Result<String>) -> bool {
        if !self.is_expanded(index) {
            return false;
        }
        self.ready.insert(index, patch);
        true
    }
}
