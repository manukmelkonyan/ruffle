use crate::avm2::object::Object;
use crate::string::AvmString;
use fnv::FnvBuildHasher;
use gc_arena::Collect;
use hashbrown::HashTable;
use hashbrown::hash_table::Entry;
use std::cell::Cell;
use std::hash::{BuildHasher, Hash};

#[derive(Debug, Collect, Copy, Clone)]
#[collect(no_drop)]
pub struct DynamicProperty<V> {
    pub value: V,
    pub enumerable: bool,
}

#[derive(Eq, PartialEq, Hash, Copy, Clone, Collect)]
#[collect(no_drop)]
pub enum DynamicKey<'gc> {
    String(AvmString<'gc>),
    // When the name parses as a non-negative integer, we use that integer as the key
    // See `ScriptObject::get_property_local` and `ScriptObject::set_property_local`.
    // This is observable when iterating over the object keys, as the key
    // can be `number`
    Uint(u32),
    Object(Object<'gc>),
}

pub trait DynamicMapKey: Eq + Hash {
    /// The key's value if avmplus would store it as an integer atom.
    fn as_int(&self) -> Option<u32>;
}

impl DynamicMapKey for DynamicKey<'_> {
    #[inline]
    fn as_int(&self) -> Option<u32> {
        match self {
            DynamicKey::Uint(index) => Some(*index),
            DynamicKey::String(_) | DynamicKey::Object(_) => None,
        }
    }
}

#[derive(Debug, Clone, Collect)]
#[collect(no_drop)]
struct IntEntry<K, V> {
    int: u32,
    key: K,
    prop: DynamicProperty<V>,
}

#[derive(Debug, Clone, Collect)]
#[collect(no_drop)]
enum IntSlot<K, V> {
    Empty,
    Deleted,
    Full(IntEntry<K, V>),
}

/// The position of the last enumerant handed out by `DynamicMap::next`,
/// like avmplus's `iterIndices`.
#[derive(Debug, Default, Copy, Clone)]
struct IterCursor {
    public_index: usize,
    /// A slot of `ints` in the integer pass, a bucket of `others` afterwards.
    index: usize,
    in_int_pass: bool,
}

/// A hash map for the dynamic properties of an object.
///
/// avmplus keeps all dynamic properties in a single open-addressed table,
/// whose layout is observable through enumeration order: all integer keys are
/// enumerated first, in slot order, and then all other keys, in slot order.
/// Integer keys are placed at `key % capacity` (probing quadratically on
/// collisions), so we mirror that table for them: its capacity (which depends
/// on the total number of keys), growth, deletion tombstones, rehashing and
/// enumeration indices all follow avmplus, so that mutating an object while
/// enumerating it behaves the same.
///
/// Other keys are placed by address in avmplus, so their order can't be
/// reproduced; they are kept in a regular hash table and enumerated in its
/// bucket order. They never collide with integer keys here, which in avmplus
/// can (unpredictably) push integer keys to other slots.
///
/// See https://github.com/adobe/avmplus/blob/858d034a3bd3a54d9b70909386435cf4aec81d21/core/avmplusHashtable.cpp
#[derive(Debug, Clone, Collect)]
#[collect(no_drop)]
pub struct DynamicMap<K, V> {
    /// Integer keys, laid out like in avmplus's table. Either empty (no
    /// integer key was added yet) or `capacity` slots long.
    ints: Box<[IntSlot<K, V>]>,

    ints_len: usize,

    others: HashTable<(K, DynamicProperty<V>)>,

    #[collect(require_static)]
    hasher: FnvBuildHasher,

    /// The number of slots of avmplus's table, a power of two, or 0 if it
    /// isn't allocated yet.
    capacity: usize,

    /// The number of keys, counting the ones deleted since the last rehash
    /// (avmplus's `m_size`), used to decide when to grow.
    used: usize,

    has_deleted: bool,

    #[collect(require_static)]
    cursor: Cell<IterCursor>,
}

impl<K: DynamicMapKey, V> Default for DynamicMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: DynamicMapKey, V> DynamicMap<K, V> {
    const DEFAULT_CAPACITY: usize = 2;

    pub fn new() -> Self {
        Self {
            ints: Box::new([]),
            ints_len: 0,
            others: HashTable::new(),
            hasher: FnvBuildHasher::default(),
            capacity: 0,
            used: 0,
            has_deleted: false,
            cursor: Cell::new(IterCursor::default()),
        }
    }

    /// Sizes a not yet allocated map for `capacity` entries, like avmplus does
    /// for object literals. Does nothing if `capacity` is 0 or the map is in use.
    pub fn init_capacity(&mut self, capacity: usize) {
        if capacity > 0 && self.capacity == 0 {
            self.capacity = capacity.next_power_of_two().max(Self::DEFAULT_CAPACITY);
        }
    }

    fn hash_key(&self, key: &K) -> u64 {
        self.hasher.hash_one(key)
    }

    fn empty_int_slots(capacity: usize) -> Box<[IntSlot<K, V>]> {
        (0..capacity).map(|_| IntSlot::Empty).collect()
    }

    /// Probes `ints` for `int`, returning `Ok` with its slot if present, or
    /// `Err` with the empty slot where it would be inserted.
    ///
    /// `ints` must be allocated. It always has an empty slot, and this probe
    /// sequence visits every slot of a power-of-two table, so this terminates.
    fn find_int(&self, int: u32) -> Result<usize, usize> {
        let mask = self.ints.len() - 1;
        let mut index = int as usize & mask;
        let mut step = 8;

        loop {
            match &self.ints[index] {
                IntSlot::Empty => return Err(index),
                IntSlot::Full(entry) if entry.int == int => return Ok(index),
                _ => {}
            }

            index = (index + step) & mask;
            step += 1;
        }
    }

    fn int_slot(&self, int: u32) -> Option<usize> {
        if self.ints.is_empty() {
            return None;
        }

        self.find_int(int).ok()
    }

    fn int_entry_mut(&mut self, int: u32) -> Option<&mut IntEntry<K, V>> {
        let index = self.int_slot(int)?;
        match &mut self.ints[index] {
            IntSlot::Full(entry) => Some(entry),
            _ => None,
        }
    }

    pub fn get(&self, key: &K) -> Option<&DynamicProperty<V>> {
        if let Some(int) = key.as_int() {
            match &self.ints[self.int_slot(int)?] {
                IntSlot::Full(entry) => Some(&entry.prop),
                _ => None,
            }
        } else {
            let hash = self.hash_key(key);
            self.others.find(hash, |(k, _)| k == key).map(|(_, p)| p)
        }
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    fn int_entries(&self) -> impl Iterator<Item = &IntEntry<K, V>> {
        self.ints.iter().filter_map(|slot| match slot {
            IntSlot::Full(entry) => Some(entry),
            _ => None,
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &DynamicProperty<V>)> {
        self.int_entries()
            .map(|entry| (&entry.key, &entry.prop))
            .chain(self.others.iter().map(|(k, p)| (k, p)))
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    pub fn len(&self) -> usize {
        self.ints_len + self.others.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn insert(&mut self, key: K, value: V) {
        if self.capacity == 0 {
            self.capacity = Self::DEFAULT_CAPACITY;
        }

        let prop = DynamicProperty {
            value,
            enumerable: true,
        };

        if let Some(int) = key.as_int() {
            if self.ints.is_empty() {
                self.ints = Self::empty_int_slots(self.capacity);
            }

            match self.find_int(int) {
                Ok(index) => {
                    // NOTE: When inserting a new value into an already-occupied entry,
                    // the value of the `enumerable` field isn't reset to `true`
                    if let IntSlot::Full(entry) = &mut self.ints[index] {
                        entry.prop.value = prop.value;
                    }
                    return;
                }
                Err(index) => {
                    self.ints[index] = IntSlot::Full(IntEntry { int, key, prop });
                    self.ints_len += 1;
                }
            }
        } else {
            let hash = self.hash_key(&key);
            match self
                .others
                .entry(hash, |(k, _)| *k == key, |(k, _)| self.hasher.hash_one(k))
            {
                Entry::Occupied(mut occupied) => {
                    occupied.get_mut().1.value = prop.value;
                    return;
                }
                Entry::Vacant(vacant) => {
                    vacant.insert((key, prop));
                }
            }
        }

        self.used += 1;
        // A load factor of 0.8, counting deleted keys.
        if 5 * (self.used + 1) >= 4 * self.capacity {
            self.grow();
        }
    }

    /// Doubles the capacity, or if keys were deleted, only clears out their
    /// tombstones. Integer keys are reinserted in slot order.
    ///
    /// The enumeration cursor is deliberately kept as-is, like in avmplus.
    fn grow(&mut self) {
        if !self.has_deleted {
            self.capacity *= 2;
        }
        self.has_deleted = false;
        self.used = self.len();

        if !self.ints.is_empty() {
            let old_ints = std::mem::replace(&mut self.ints, Self::empty_int_slots(self.capacity));
            for slot in old_ints.into_vec() {
                if let IntSlot::Full(entry) = slot {
                    let Err(index) = self.find_int(entry.int) else {
                        unreachable!("integer keys are unique");
                    };
                    self.ints[index] = IntSlot::Full(entry);
                }
            }
        }
    }

    pub fn remove(&mut self, key: &K) -> Option<DynamicProperty<V>> {
        let prop = if let Some(int) = key.as_int() {
            let index = self.int_slot(int)?;
            let IntSlot::Full(entry) = std::mem::replace(&mut self.ints[index], IntSlot::Deleted)
            else {
                unreachable!("`find_int` only returns full slots");
            };
            self.ints_len -= 1;
            entry.prop
        } else {
            let hash = self.hash_key(key);
            let occupied = self.others.find_entry(hash, |(k, _)| k == key).ok()?;
            occupied.remove().0.1
        };

        self.has_deleted = true;
        Some(prop)
    }

    pub fn set_enumerable(&mut self, key: &K, enumerable: bool) {
        let prop = if let Some(int) = key.as_int() {
            self.int_entry_mut(int).map(|entry| &mut entry.prop)
        } else {
            let hash = self.hash_key(key);
            self.others
                .find_mut(hash, |(k, _)| k == key)
                .map(|(_, p)| p)
        };

        if let Some(prop) = prop {
            prop.enumerable = enumerable;
        }
    }

    // NOTE: Per the docs on `HashTable::find_bucket_index`, bucket indices are
    // "only meaningful as long as the table is not resized and no entries are
    // added or removed". The current implementation uses tombstones and never
    // moves elements, so indices of other entries are preserved on removal in
    // practice, but this is not a guaranteed API contract and should not be
    // relied on long-term.
    // https://docs.rs/hashbrown/0.16.1/hashbrown/struct.HashTable.html#method.find_bucket_index
    fn entry_at_index(&self, in_int_pass: bool, index: usize) -> Option<(&K, &DynamicProperty<V>)> {
        if in_int_pass {
            match self.ints.get(index)? {
                IntSlot::Full(entry) => Some((&entry.key, &entry.prop)),
                _ => None,
            }
        } else {
            self.others.get_bucket(index).map(|(k, p)| (k, p))
        }
    }

    fn pass_len(&self, in_int_pass: bool) -> usize {
        if in_int_pass {
            self.ints.len()
        } else {
            self.others.num_buckets()
        }
    }

    fn next_enumerable(&self, in_int_pass: bool, start: usize) -> Option<usize> {
        (start..self.pass_len(in_int_pass)).find(|&index| {
            self.entry_at_index(in_int_pass, index)
                .is_some_and(|(_, prop)| prop.enumerable)
        })
    }

    /// Finds the `public_index`th (1-based) enumerable entry: integer keys
    /// come first, then all other keys.
    fn public_to_real_index(&self, public_index: usize) -> Option<IterCursor> {
        let mut remaining = public_index.checked_sub(1)?;

        for in_int_pass in [true, false] {
            let mut index = 0;
            while let Some(found) = self.next_enumerable(in_int_pass, index) {
                if remaining == 0 {
                    return Some(IterCursor {
                        public_index,
                        index: found,
                        in_int_pass,
                    });
                }
                remaining -= 1;
                index = found + 1;
            }
        }

        None
    }

    fn advance(&self, index: usize) -> Option<IterCursor> {
        if index == 0 {
            return self.public_to_real_index(1);
        }

        let mut cursor = self.cursor.get();
        if cursor.public_index != index {
            // Not continuing the last enumeration (e.g. after a nested
            // enumeration of the same object), so look the index up again.
            cursor = self.public_to_real_index(index)?;
        }

        // The cursor's entry may have been deleted or made non-enumerable
        // since, or (after a rehash) be a different one; we just move on from it.
        let public_index = cursor.public_index + 1;
        let mut start = cursor.index + 1;
        if cursor.in_int_pass {
            if let Some(index) = self.next_enumerable(true, start) {
                return Some(IterCursor {
                    public_index,
                    index,
                    in_int_pass: true,
                });
            }
            start = 0;
        }

        self.next_enumerable(false, start).map(|index| IterCursor {
            public_index,
            index,
            in_int_pass: false,
        })
    }

    /// Returns the enumeration index following `index`, starting from 0.
    pub fn next(&self, index: usize) -> Option<usize> {
        let cursor = self.advance(index);
        self.cursor.set(cursor.unwrap_or_default());
        cursor.map(|cursor| cursor.public_index)
    }

    fn pair_at(&self, index: usize) -> Option<(&K, &DynamicProperty<V>)> {
        let cursor = self.cursor.get();
        let cursor = if index != 0 && cursor.public_index == index {
            cursor
        } else {
            self.public_to_real_index(index)?
        };

        self.entry_at_index(cursor.in_int_pass, cursor.index)
    }

    pub fn key_at(&self, index: usize) -> Option<&K> {
        self.pair_at(index).map(|(k, _)| k)
    }

    pub fn value_at(&self, index: usize) -> Option<&V> {
        self.pair_at(index).map(|(_, p)| &p.value)
    }
}

#[cfg(test)]
mod tests {
    use super::{DynamicMap, DynamicMapKey};

    #[derive(PartialEq, Eq, Hash, Debug, Clone, Copy)]
    enum Key {
        Int(u32),
        Str(&'static str),
    }

    impl DynamicMapKey for Key {
        fn as_int(&self) -> Option<u32> {
            match self {
                Key::Int(i) => Some(*i),
                Key::Str(_) => None,
            }
        }
    }

    fn enumerate(map: &DynamicMap<Key, u32>) -> Vec<Key> {
        let mut keys = Vec::new();
        let mut index = 0;
        while let Some(next) = map.next(index) {
            keys.push(*map.key_at(next).unwrap());
            index = next;
        }
        keys
    }

    fn ints(keys: &[u32]) -> Vec<Key> {
        keys.iter().map(|&i| Key::Int(i)).collect()
    }

    #[test]
    fn int_keys_enumerate_by_slot() {
        let mut map = DynamicMap::new();
        for i in (1..=162).rev() {
            map.insert(Key::Int(i), i);
        }
        assert_eq!(enumerate(&map), ints(&(1..=162).collect::<Vec<_>>()));
        assert_eq!(map.len(), 162);
        assert_eq!(map.get(&Key::Int(42)).map(|p| p.value), Some(42));
    }

    #[test]
    fn int_keys_before_other_keys() {
        let mut map = DynamicMap::new();
        map.insert(Key::Str("a"), 0);
        map.insert(Key::Int(3), 0);
        map.insert(Key::Str("b"), 0);
        map.insert(Key::Int(1), 0);
        let keys = enumerate(&map);
        assert_eq!(keys[..2], ints(&[1, 3]));
        assert!(keys[2..].contains(&Key::Str("a")) && keys[2..].contains(&Key::Str("b")));
        assert_eq!(keys.len(), 4);
    }

    #[test]
    fn other_keys_count_towards_capacity() {
        let mut map = DynamicMap::new();
        for name in ["a", "b", "c", "d", "e", "f"] {
            map.insert(Key::Str(name), 0);
        }
        // With 16 slots, 9 and 1 don't collide. Without the other keys,
        // 1 would be probed past 9 into slot 2 of a 4 slot table.
        map.insert(Key::Int(9), 0);
        map.insert(Key::Int(1), 0);
        assert_eq!(enumerate(&map)[..2], ints(&[1, 9]));
    }

    #[test]
    fn readded_key_is_probed_past_its_tombstone() {
        let mut map = DynamicMap::new();
        for i in 1..=4 {
            map.insert(Key::Int(i), i);
        }
        assert!(map.remove(&Key::Int(2)).is_some());
        assert!(!map.contains_key(&Key::Int(2)));
        map.insert(Key::Int(2), 2);
        assert_eq!(enumerate(&map), ints(&[1, 3, 4, 2]));
    }

    #[test]
    fn growing_while_enumerating_keeps_the_cursor_slot() {
        let mut map = DynamicMap::new();
        for i in [1, 2, 3, 4, 5, 6, 7, 8, 17, 18] {
            map.insert(Key::Int(i), i);
        }

        let mut seen = Vec::new();
        let mut index = 0;
        while let Some(next) = map.next(index) {
            let key = *map.key_at(next).unwrap();
            seen.push(key);
            if key == Key::Int(4) {
                map.insert(Key::Int(40), 40);
                map.insert(Key::Int(41), 41);
            }
            index = next;
        }
        assert_eq!(seen, ints(&[1, 2, 3, 4, 5, 6, 7, 40, 41, 8, 17, 18]));
    }
}
