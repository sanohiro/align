//! A table which copies of a state share until one of them changes it.

use std::{
    collections::BTreeMap,
    hash::Hash,
    ops::{Deref, DerefMut, Fn},
    sync::Arc,
};

/// Every branch of a flow analysis gets a copy of the state before it, and changes few of its
/// tables. A copy of this is a pointer. Reading goes through `Deref`. Changing goes through
/// `DerefMut`, which first makes a shared table its own, so ask before taking a table to change.
#[derive(PartialEq, Eq, Debug)]
pub(super) struct Shared<T>(Arc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

#[cfg(test)]
impl<T> Shared<T> {
    /// Whether both are one table.
    pub(super) fn shares(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}

#[cfg(test)]
impl<I, T: FromIterator<I>> FromIterator<I> for Shared<T> {
    fn from_iter<S: IntoIterator<Item = I>>(items: S) -> Self {
        Self(Arc::new(items.into_iter().collect()))
    }
}

/// What both kinds of tables can do.
pub(super) trait Table: Clone + Extend<(Self::Key, Self::Value)> {
    type Key: Clone;
    type Value: Clone;

    fn items(&self) -> impl Iterator<Item = (&Self::Key, &Self::Value)>;
    fn find(&self, key: &Self::Key) -> Option<&Self::Value>;
    fn take(&mut self, key: &Self::Key) -> Option<Self::Value>;
    fn retain_items(&mut self, kept: impl Fn(&Self::Key, &Self::Value) -> bool);
    fn each_value(&mut self, change: impl FnMut(&mut Self::Value));
}

macro_rules! table {
    ($table:ident, $($key:tt)+) => {
        impl<K: Clone + $($key)+, V: Clone> Table for $table<K, V> {
            type Key = K;
            type Value = V;

            fn items(&self) -> impl Iterator<Item = (&K, &V)> {
                self.iter()
            }

            fn find(&self, key: &K) -> Option<&V> {
                self.get(key)
            }

            fn take(&mut self, key: &K) -> Option<V> {
                self.remove(key)
            }

            fn retain_items(&mut self, kept: impl Fn(&K, &V) -> bool) {
                self.retain(|key, value| kept(key, value));
            }

            fn each_value(&mut self, change: impl FnMut(&mut V)) {
                self.values_mut().for_each(change);
            }
        }
    };
}

use align_hash::HashMap;
table!(HashMap, Eq + Hash);
table!(BTreeMap, Ord);

impl<T: Table> Shared<T> {
    /// Join every entry of `incoming` into this table and say whether that changed it. An entry
    /// which is missing here is taken as it is. `join` of a fact with itself must be that fact:
    /// it is not asked about equal facts, and not at all if both are one table.
    pub(super) fn join_from(
        &mut self,
        incoming: &Self,
        join: impl Fn(&T::Value, &T::Value) -> T::Value,
    ) -> bool
    where
        T::Value: Eq,
    {
        if Arc::ptr_eq(&self.0, &incoming.0) {
            return false;
        }
        let mut changed = Vec::new();
        for (key, value) in incoming.items() {
            let next = match self.find(key) {
                Some(current) if current == value => continue,
                Some(current) => {
                    let next = join(current, value);
                    if next == *current {
                        continue;
                    }
                    next
                }
                None => value.clone(),
            };
            changed.push((key.clone(), next));
        }
        self.replace(changed)
    }

    /// Put these entries in, and say whether there were any.
    pub(super) fn replace(&mut self, entries: Vec<(T::Key, T::Value)>) -> bool {
        let any = !entries.is_empty();
        if any {
            self.extend(entries);
        }
        any
    }

    /// Keep the entries which `kept` accepts, and say whether one went.
    pub(super) fn keep(&mut self, kept: impl Fn(&T::Key, &T::Value) -> bool) -> bool {
        let any = !self.items().all(|(key, value)| kept(key, value));
        if any {
            self.retain_items(kept);
        }
        any
    }

    /// `change` every value if one of them `needs` it. For the others it must change nothing.
    pub(super) fn change(&mut self, needs: impl Fn(&T::Value) -> bool, change: impl FnMut(&mut T::Value)) {
        if self.items().any(|(_, value)| needs(value)) {
            self.each_value(change);
        }
    }

    pub(super) fn remove(&mut self, key: &T::Key) -> Option<T::Value> {
        self.find(key)?;
        self.take(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All tables of up to three keys with two bits each.
    fn tables<T: Table<Key = u8, Value = u8> + Default>() -> Vec<Shared<T>> {
        (0..5_u8.pow(3))
            .map(|seed| {
                let mut table = T::default();
                let digits = [seed % 5, seed / 5 % 5, seed / 25];
                table.extend((0..).zip(digits).filter(|&(_, digit)| digit < 4));
                Shared(Arc::new(table))
            })
            .collect()
    }

    fn joins<T: Table<Key = u8, Value = u8> + Default + Eq + std::fmt::Debug>() {
        let tables = tables::<T>();
        for a in &tables {
            for b in &tables {
                let expected: Vec<_> = (0..3)
                    .filter_map(|key| match (a.find(&key), b.find(&key)) {
                        (Some(a), Some(b)) => Some((key, a | b)),
                        (one, other) => one.or(other).map(|&value| (key, value)),
                    })
                    .collect();
                let mut plain = T::default();
                plain.extend(expected);
                let mut joined = a.clone();
                let changed = joined.join_from(b, |a, b| {
                    assert_ne!(a, b, "equal facts need no join");
                    a | b
                });
                assert_eq!(*joined, plain);
                assert_eq!(changed, plain != **a);
                assert_eq!(joined.shares(a), !changed, "only a change ends the sharing");
            }
        }
    }

    #[test]
    fn a_join_takes_what_is_new_and_keeps_an_unchanged_table_shared() {
        joins::<HashMap<u8, u8>>();
        joins::<BTreeMap<u8, u8>>();
        let mut one = Shared(Arc::new(BTreeMap::from([(1_u8, 1_u8)])));
        let copy = one.clone();
        assert!(!one.join_from(&copy, |_, _| panic!("one table needs no join")));
    }

    #[test]
    fn a_copy_shares_until_it_changes() {
        for table in tables::<HashMap<u8, u8>>() {
            let before = (*table).clone();
            for key in 0..3 {
                let mut copy = table.clone();
                assert_eq!(copy.remove(&key), before.get(&key).copied());
                assert_eq!(copy.shares(&table), !before.contains_key(&key));
                assert!(!copy.contains_key(&key));
                let mut copy = table.clone();
                assert_eq!(copy.keep(|&other, _| other != key), before.contains_key(&key));
                assert_eq!(copy.shares(&table), !before.contains_key(&key));
                assert!(!copy.contains_key(&key));
                let mut copy = table.clone();
                copy.change(|&value| value == key, |value| *value = if *value == key { 9 } else { *value });
                assert_eq!(copy.shares(&table), before.values().all(|&value| value != key));
                assert!(before.iter().all(|(at, &value)| copy[at] == if value == key { 9 } else { value }));
                let mut copy = table.clone();
                assert!(!copy.replace(Vec::new()) && copy.shares(&table));
                assert!(copy.replace(vec![(key, 9)]) && copy.get(&key) == Some(&9));
                assert_eq!(*table, before, "a change stays in its copy");
            }
        }
    }
}
