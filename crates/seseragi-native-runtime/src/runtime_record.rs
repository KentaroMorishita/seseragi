/// The fields of a record or the members of a dictionary, ordered by name.
///
/// A record has a few fields, so one sorted vector replaces a tree: building
/// one allocates once, and a lookup is a binary search over the names. The
/// API follows the `BTreeMap` that this type replaced, including its
/// iteration order.
#[derive(Clone, Default)]
pub struct Fields {
    entries: Vec<(FieldName, V)>,
}
impl Fields {
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
        }
    }
    #[inline]
    fn position(&self, key: &str) -> Result<usize, usize> {
        self.entries
            .binary_search_by(|(name, _)| name.as_ref().cmp(key))
    }
    #[inline]
    pub fn get(&self, key: &str) -> Option<&V> {
        self.position(key).ok().map(|index| &self.entries[index].1)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.position(key)
            .ok()
            .map(|index| &mut self.entries[index].1)
    }
    pub fn contains_key(&self, key: &str) -> bool {
        self.position(key).is_ok()
    }
    /// Sets a field and returns the value it replaced. Fields written in
    /// name order append without a search.
    #[inline]
    pub fn insert(&mut self, key: FieldName, value: V) -> Option<V> {
        if self
            .entries
            .last()
            .is_none_or(|(last, _)| last.as_ref() < key.as_ref())
        {
            self.entries.push((key, value));
            return None;
        }
        match self.position(&key) {
            Ok(index) => Some(std::mem::replace(&mut self.entries[index].1, value)),
            Err(index) => {
                self.entries.insert(index, (key, value));
                None
            }
        }
    }
    pub fn remove(&mut self, key: &str) -> Option<V> {
        self.position(key)
            .ok()
            .map(|index| self.entries.remove(index).1)
    }
    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn iter(
        &self,
    ) -> impl DoubleEndedIterator<Item = (&FieldName, &V)> + ExactSizeIterator + Clone {
        self.entries.iter().map(|(name, value)| (name, value))
    }
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &FieldName> + ExactSizeIterator + Clone {
        self.entries.iter().map(|(name, _)| name)
    }
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> + ExactSizeIterator + Clone {
        self.entries.iter().map(|(_, value)| value)
    }
    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut V> + ExactSizeIterator {
        self.entries.iter_mut().map(|(_, value)| value)
    }
}
impl std::ops::Index<&str> for Fields {
    type Output = V;
    fn index(&self, key: &str) -> &V {
        self.get(key).expect("Rust ABI: missing field")
    }
}
impl Extend<(FieldName, V)> for Fields {
    fn extend<I: IntoIterator<Item = (FieldName, V)>>(&mut self, items: I) {
        for (name, value) in items {
            self.insert(name, value);
        }
    }
}
impl FromIterator<(FieldName, V)> for Fields {
    /// Sorts once instead of inserting one by one. A later field with the
    /// same name replaces the earlier one, as `insert` does.
    fn from_iter<I: IntoIterator<Item = (FieldName, V)>>(items: I) -> Self {
        let mut entries: Vec<(FieldName, V)> = items.into_iter().collect();
        if !entries.is_sorted_by(|(left, _), (right, _)| left < right) {
            entries.sort_by(|(left, _), (right, _)| left.cmp(right));
            entries.dedup_by(|(name, later), (kept_name, kept)| {
                let duplicate = name == kept_name;
                if duplicate {
                    std::mem::swap(later, kept);
                }
                duplicate
            });
        }
        Self { entries }
    }
}
impl<const N: usize> From<[(FieldName, V); N]> for Fields {
    fn from(items: [(FieldName, V); N]) -> Self {
        items.into_iter().collect()
    }
}
impl IntoIterator for Fields {
    type Item = (FieldName, V);
    type IntoIter = std::vec::IntoIter<(FieldName, V)>;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}
impl<'a> IntoIterator for &'a Fields {
    type Item = (&'a FieldName, &'a V);
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, (FieldName, V)>,
        fn(&'a (FieldName, V)) -> (&'a FieldName, &'a V),
    >;
    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter().map(|(name, value)| (name, value))
    }
}

// Only records connected to an HTML style input carry insertion order.
#[derive(Clone, Default)]
pub struct NativeStyleRecord {
    fields: Fields,
    order: Vec<FieldName>,
}
impl NativeStyleRecord {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn insert(&mut self, name: FieldName, value: V) -> Option<V> {
        if !self.fields.contains_key(&name) {
            self.order.push(name.clone());
        }
        self.fields.insert(name, value)
    }
    pub fn extend(&mut self, fields: impl IntoIterator<Item = (FieldName, V)>) {
        for (name, value) in fields {
            self.insert(name, value);
        }
    }
    pub fn ordered(&self) -> impl Iterator<Item = (&FieldName, &V)> {
        self.order
            .iter()
            .map(|name| (name, &self.fields[name.as_ref()]))
    }
}
impl std::ops::Deref for NativeStyleRecord {
    type Target = Fields;
    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}
impl TraceValue for NativeStyleRecord {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        for value in self.fields.values() {
            visit(value);
        }
        Ok(())
    }
}

#[cfg(test)]
mod record_order_tests {
    use super::*;

    fn names(fields: &Fields) -> Vec<&str> {
        fields.keys().map(|name| name.as_ref()).collect()
    }

    #[test]
    fn fields_keep_name_order_and_let_the_last_value_win_like_a_tree_map() {
        let mut fields = Fields::with_capacity(3);
        assert!(fields.insert("zeta".into(), V::Int(1)).is_none());
        assert!(fields.insert("alpha".into(), V::Int(2)).is_none());
        assert!(fields.insert("mid".to_owned().into(), V::Int(3)).is_none());
        assert!(matches!(
            fields.insert("alpha".into(), V::Int(4)),
            Some(V::Int(2))
        ));
        assert_eq!(names(&fields), ["alpha", "mid", "zeta"]);
        assert!(matches!(fields["alpha"], V::Int(4)));
        assert!(fields.get("missing").is_none());
        assert!(fields.contains_key("mid"));
        assert!(matches!(fields.remove("mid"), Some(V::Int(3))));
        assert_eq!(names(&fields), ["alpha", "zeta"]);

        let collected: Fields = [
            ("b".into(), V::Int(1)),
            ("a".into(), V::Int(2)),
            ("b".into(), V::Int(3)),
            ("c".into(), V::Int(4)),
            ("b".into(), V::Int(5)),
        ]
        .into_iter()
        .collect();
        assert_eq!(names(&collected), ["a", "b", "c"]);
        assert!(matches!(collected["b"], V::Int(5)));

        let mut extended = Fields::from([("x".into(), V::Int(1)), ("y".into(), V::Int(2))]);
        extended.extend([("y".into(), V::Int(3)), ("w".into(), V::Int(4))]);
        assert_eq!(names(&extended), ["w", "x", "y"]);
        assert!(matches!(extended["y"], V::Int(3)));
        assert_eq!(
            extended
                .iter()
                .rev()
                .map(|(name, _)| name.as_ref())
                .collect::<Vec<_>>(),
            ["y", "x", "w"]
        );
    }

    #[test]
    fn updates_and_spreads_keep_the_first_insertion_order_and_sorted_lookup() {
        let mut base = NativeStyleRecord::new();
        base.insert("zIndex".into(), V::text("2"));
        base.insert("color".into(), V::text("red"));
        let mut record = NativeStyleRecord::new();
        record.extend(
            base.ordered()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        record.insert("color".into(), V::text("blue"));
        record.insert("backgroundColor".into(), V::text("white"));
        assert_eq!(
            record
                .ordered()
                .map(|(name, _)| name.as_ref())
                .collect::<Vec<_>>(),
            ["zIndex", "color", "backgroundColor"]
        );
        assert_eq!(
            record.keys().map(|name| name.as_ref()).collect::<Vec<_>>(),
            ["backgroundColor", "color", "zIndex"]
        );
        assert_eq!(native_text(record.get("color").unwrap()), "blue");
        drop(record);
        drop(base);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}

impl V {
    fn record_fields(&self) -> &Fields {
        match self {
            Self::Record(record) => record.get(),
            Self::HtmlStyleRecord(record) => &record.get().fields,
            _ => panic!("Rust ABI: expected record"),
        }
    }
    pub fn style_fields(&self) -> Vec<(&FieldName, &V)> {
        match self {
            Self::HtmlStyleRecord(record) => record.get().ordered().collect(),
            Self::Record(record) => record.get().iter().collect(),
            _ => panic!("Rust ABI: expected record"),
        }
    }
}
