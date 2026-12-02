//! Tracks which files have already been counted, so that extra hard links to
//! the same data are not added to folder totals a second time.

use std::collections::HashSet;

/// Marks an entry that has no usable link identity.
pub(crate) const NO_LINK: u64 = u64::MAX;

/// NTFS cannot hold more than 2^32 - 1 files, so larger record numbers are
/// not real. Ignoring them also caps the bitmap at 512 MiB in the worst case.
const MAX_BITMAP_ID: u64 = u32::MAX as u64;

pub(crate) enum LinkSet {
    /// Hard links are not tracked.
    Off,
    /// One bit per file record number. NTFS record numbers are small and
    /// dense, so this costs about 125 KiB per million files on the volume.
    #[cfg_attr(not(windows), allow(dead_code))]
    Bitmap(Vec<u64>),
    /// Exact set, for platforms that report a link count and so only need to
    /// remember the few files that have more than one link.
    #[cfg_attr(windows, allow(dead_code))]
    Hash(HashSet<u64>),
}

impl LinkSet {
    /// Records `id` and returns `true` if this is the first time it is seen.
    pub(crate) fn insert(&mut self, id: u64) -> bool {
        match self {
            LinkSet::Off => true,
            LinkSet::Hash(set) => set.insert(id),
            LinkSet::Bitmap(bits) => {
                if id > MAX_BITMAP_ID {
                    return true;
                }
                let word = (id / 64) as usize;
                let mask = 1u64 << (id % 64);
                if word >= bits.len() {
                    bits.resize((word + 1).next_power_of_two().max(1024), 0);
                }
                let first = bits[word] & mask == 0;
                bits[word] |= mask;
                first
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_reports_first_sighting_only() {
        let mut set = LinkSet::Bitmap(Vec::new());
        for id in [0, 1, 63, 64, 65, 1_000_000, 5] {
            assert!(set.insert(id), "{id} first");
            assert!(!set.insert(id), "{id} second");
        }
        assert!(set.insert(2));
    }

    #[test]
    fn bitmap_ignores_impossible_ids() {
        let mut set = LinkSet::Bitmap(Vec::new());
        assert!(set.insert(u64::MAX - 1));
        assert!(set.insert(u64::MAX - 1));
        let LinkSet::Bitmap(bits) = set else {
            unreachable!()
        };
        assert!(bits.is_empty());
    }

    #[test]
    fn hash_and_off() {
        let mut hash = LinkSet::Hash(HashSet::new());
        assert!(hash.insert(7));
        assert!(!hash.insert(7));
        let mut off = LinkSet::Off;
        assert!(off.insert(7));
        assert!(off.insert(7));
    }
}
