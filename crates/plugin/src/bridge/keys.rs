//! Paper.js's keys for the document's art: a number for each UID, which finds its art again
//! through a UID reference, also after undo (docs/bridge.md, "Keys").

use std::collections::HashMap;

use illustrator_sdk as sdk;

use crate::suites::{Suites, call, check};

pub struct Keys {
    suites: Suites,
    /// The UID and its reference by key, each a counted object this table holds.
    entries: Vec<(sdk::AIUIDRef, sdk::AIUIDREFRef)>,
    /// The keys by UID, which is the same object for the same UID.
    by_uid: HashMap<usize, usize>,
}

impl Keys {
    pub fn new(suites: Suites) -> Self {
        Self {
            suites,
            entries: Vec::new(),
            by_uid: HashMap::new(),
        }
    }

    /// The key of `art`, which gets a UID when it has none.
    pub fn key(&mut self, art: sdk::AIArtHandle) -> Result<f64, sdk::ASErr> {
        let (utils, counted) = (self.suites.uid_utils, self.suites.counted);
        let mut uid = std::ptr::null_mut();
        check(call!(utils.GetArtUID(art, 1, &mut uid)))?;
        if let Some(&key) = self.by_uid.get(&(uid as usize)) {
            call!(counted.Release(uid.cast()));
            // Illustrator can swap the UIDs of two arts (the Direct Selection tool's drag ends so),
            // and the key is the one whose reference finds the art:
            if self.art(key as f64) == Some(art) {
                return Ok(key as f64);
            }
            let found = (0..self.entries.len()).find(|&key| self.art(key as f64) == Some(art));
            return Ok(found.unwrap_or(key) as f64);
        }
        let mut reference = std::ptr::null_mut();
        if let Err(error) = check(call!(utils.NewArtUIDREF(art, &mut reference))) {
            call!(counted.Release(uid.cast()));
            return Err(error);
        }
        let key = self.entries.len();
        self.entries.push((uid, reference));
        self.by_uid.insert(uid as usize, key);
        Ok(key as f64)
    }

    /// The art of `key`, if it still exists.
    pub fn art(&self, key: f64) -> Option<sdk::AIArtHandle> {
        let utils = self.suites.uid_utils;
        let &(_, reference) = self.entries.get(usize::try_from(key as i64).ok()?)?;
        let mut art = std::ptr::null_mut();
        check(call!(utils.GetReferencedArt(reference, &mut art))).ok()?;
        (!art.is_null()).then_some(art)
    }

    /// The art of every key whose art still exists.
    pub fn arts(&self) -> Vec<sdk::AIArtHandle> {
        (0..self.entries.len())
            .filter_map(|key| self.art(key as f64))
            .collect()
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        let counted = self.suites.counted;
        for (uid, reference) in self.entries.drain(..) {
            call!(counted.Release(reference.cast()));
            call!(counted.Release(uid.cast()));
        }
    }
}
