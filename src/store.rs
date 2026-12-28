//! The data objects of one card, in memory.

use std::ops::Range;

use piv_applet::{MAX_OBJECT_VALUE_LEN, ObjectStore, StoreError};
use piv_model::DataObject;

/// Room for the largest value the applet accepts plus its tag list and `53` header.
const STAGING: usize = MAX_OBJECT_VALUE_LEN + 16;

/// Objects written by PUT DATA, or preloaded with [`MemoryStore::insert`]. Nothing is kept after the process.
pub struct MemoryStore {
    held: Vec<(DataObject, Vec<u8>)>,
    staging: Vec<u8>,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self {
            held: Vec::new(),
            staging: vec![0; STAGING],
        }
    }
}

impl MemoryStore {
    /// Sets the value of `object`, without the `53` around it.
    pub fn insert(&mut self, object: DataObject, value: Vec<u8>) {
        self.held.retain(|(o, _)| *o != object);
        self.held.push((object, value));
    }
}

impl ObjectStore for MemoryStore {
    fn get(&self, object: DataObject) -> Option<&[u8]> {
        self.held
            .iter()
            .find(|(o, _)| *o == object)
            .map(|(_, v)| v.as_slice())
    }

    fn staging(&mut self) -> &mut [u8] {
        &mut self.staging
    }

    fn commit(&mut self, object: DataObject, value: Range<usize>) -> Result<(), StoreError> {
        let value = self.staging.get(value).ok_or(StoreError::Failed)?.to_vec();
        self.insert(object, value);
        Ok(())
    }
}
