use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct StableIndexVector<T> {
    indices: Vec<usize>,
    ids: Vec<usize>,
    values: Vec<T>,
}

impl<T> StableIndexVector<T> {
    pub const fn new() -> Self {
        Self {
            indices: Vec::new(),
            ids: Vec::new(),
            values: Vec::new(),
        }
    }

    pub fn clone_ids<U>(&self) -> StableIndexVector<U> {
        StableIndexVector {
            indices: self.indices.clone(),
            ids: self.ids.clone(),
            values: Vec::with_capacity(self.values.capacity()),
        }
    }

    pub fn map_ref<U, F>(&self, f: F) -> StableIndexVector<U>
    where
        F: FnMut(&T) -> U,
    {
        StableIndexVector {
            indices: self.indices.clone(),
            ids: self.ids.clone(),
            values: self.values.iter().map(f).collect(),
        }
    }

    pub fn map<U, F>(self, f: F) -> StableIndexVector<U>
    where
        F: FnMut(T) -> U,
    {
        StableIndexVector {
            indices: self.indices,
            ids: self.ids,
            values: self.values.into_iter().map(f).collect(),
        }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            indices: Vec::with_capacity(capacity),
            ids: Vec::with_capacity(capacity),
            values: Vec::with_capacity(capacity),
        }
    }

    pub fn ensure_capacity(&mut self, target_capacity: usize) {
        if target_capacity <= self.capacity() {
            return;
        }

        self.indices.reserve(target_capacity - self.indices.len());
        self.ids.reserve(target_capacity - self.ids.len());
        self.values.reserve(target_capacity - self.values.len());
    }

    pub fn push(&mut self, value: T) -> usize {
        let di_len = self.indices.len();
        let d_len = self.values.len();

        if di_len == d_len {
            self.indices.push(di_len);
            self.ids.push(di_len);
        }

        self.values.push(value);
        self.ids[d_len]
    }

    pub const fn capacity(&self) -> usize {
        self.values.capacity()
    }

    pub fn remove(&mut self, id: usize) -> T {
        match self.try_remove(id) {
            Some(elem) => elem,
            None => panic!("removal id (is {id}) is not valid"),
        }
    }

    pub fn try_remove(&mut self, id: usize) -> Option<T> {
        let index = *self.indices.get(id)?;
        let d_len = self.values.len();

        if index >= d_len {
            return None;
        }

        let last_index = d_len - 1;
        let moved_id = *self.ids.get(last_index)?;

        self.indices.swap(id, moved_id);
        self.ids.swap(index, last_index);
        Some(self.values.swap_remove(index))
    }

    pub fn clear(&mut self) {
        self.indices.clear();
        self.ids.clear();
        self.values.clear();
    }

    pub const fn len(&self) -> usize {
        self.values.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn get(&self, id: usize) -> Option<&T> {
        let index = *self.indices.get(id)?;
        self.values.get(index)
    }

    pub fn get_mut(&mut self, id: usize) -> Option<&mut T> {
        let index = *self.indices.get(id)?;
        self.values.get_mut(index)
    }

    pub fn iter_values(&self) -> std::slice::Iter<'_, T> {
        self.values.iter()
    }

    pub fn iter_values_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.values.iter_mut()
    }

    pub fn iter_ids(&self) -> std::slice::Iter<'_, usize> {
        self.ids.iter()
    }

    pub fn indices(&self) -> &[usize] {
        &self.indices
    }

    pub fn ids(&self) -> &[usize] {
        &self.ids
    }

    pub fn values(&self) -> &[T] {
        &self.values
    }
}

impl<T, E> StableIndexVector<Result<T, E>> {
    pub fn try_collect_ref<F>(&self) -> Result<StableIndexVector<T>, F>
    where
        T: Clone,
        E: Clone,
        F: From<E>,
    {
        Ok(StableIndexVector {
            indices: self.indices.clone(),
            ids: self.ids.clone(),
            values: self
                .values
                .iter()
                .map(|result| result.clone().map_err(F::from))
                .collect::<Result<_, F>>()?,
        })
    }

    pub fn try_collect<F>(self) -> Result<StableIndexVector<T>, F>
    where
        F: From<E>,
    {
        Ok(StableIndexVector {
            indices: self.indices,
            ids: self.ids,
            values: self
                .values
                .into_iter()
                .map(|result| result.map_err(F::from))
                .collect::<Result<_, F>>()?,
        })
    }
}

impl<T> Default for StableIndexVector<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> From<Vec<T>> for StableIndexVector<T> {
    fn from(values: Vec<T>) -> Self {
        let mut indices = Vec::with_capacity(values.capacity());
        let mut ids = Vec::with_capacity(values.capacity());

        for i in 0..values.len() {
            indices.push(i);
            ids.push(i);
        }

        Self {
            indices,
            ids,
            values,
        }
    }
}

impl<T> From<HashMap<usize, T>> for StableIndexVector<T> {
    /// Rebuilds the vector from live `id -> value` entries. Ids missing below
    /// the largest id become free slots, reused by later pushes like slots of
    /// removed values.
    fn from(value: HashMap<usize, T>) -> Self {
        let Some(&max_id) = value.keys().max() else {
            return Default::default();
        };

        let mut entries: Vec<_> = value.into_iter().collect();
        entries.sort_unstable_by_key(|(id, _)| *id);

        let mut live = vec![false; max_id + 1];
        let mut ids = Vec::with_capacity(max_id + 1);
        let mut values = Vec::with_capacity(entries.len());
        for (id, value) in entries {
            live[id] = true;
            ids.push(id);
            values.push(value);
        }
        ids.extend((0..=max_id).filter(|id| !live[*id]));

        let mut indices = vec![0; max_id + 1];
        for (index, id) in ids.iter().enumerate() {
            indices[*id] = index;
        }

        Self {
            indices,
            ids,
            values,
        }
    }
}

impl<T> From<StableIndexVector<T>> for HashMap<usize, T> {
    fn from(value: StableIndexVector<T>) -> Self {
        value.into_iter().collect()
    }
}

impl<'a, T> IntoIterator for &'a StableIndexVector<T> {
    type Item = (&'a usize, &'a T);
    type IntoIter = std::iter::Zip<std::slice::Iter<'a, usize>, std::slice::Iter<'a, T>>;

    fn into_iter(self) -> Self::IntoIter {
        self.ids.iter().zip(self.values.iter())
    }
}

impl<'a, T> IntoIterator for &'a mut StableIndexVector<T> {
    type Item = (&'a usize, &'a mut T);
    type IntoIter = std::iter::Zip<std::slice::Iter<'a, usize>, std::slice::IterMut<'a, T>>;

    fn into_iter(self) -> Self::IntoIter {
        self.ids.iter().zip(self.values.iter_mut())
    }
}

impl<T> IntoIterator for StableIndexVector<T> {
    type Item = (usize, T);
    type IntoIter = std::iter::Zip<std::vec::IntoIter<usize>, std::vec::IntoIter<T>>;

    fn into_iter(self) -> Self::IntoIter {
        self.ids.into_iter().zip(self.values)
    }
}

impl<T> serde::Serialize for StableIndexVector<T>
where
    T: serde::Serialize,
{
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;

        // In id order, not storage order (which removals shuffle), so that
        // equal vectors serialize alike: project fingerprints hash this.
        let mut map = serializer.serialize_map(Some(self.values.len()))?;

        for (id, &index) in self.indices.iter().enumerate() {
            if let Some(value) = self.values.get(index) {
                map.serialize_entry(&id, value)?;
            }
        }

        map.end()
    }
}

/// The bound on a loaded id, far above any real collection's.
const MAX_LOADED_ID: usize = 1 << 20;

impl<'de, T> serde::Deserialize<'de> for StableIndexVector<T>
where
    T: serde::Deserialize<'de>,
{
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let map = HashMap::<usize, T>::deserialize(deserializer)?;
        // Loading allocates up to the largest id: an absurd one would
        // abort the process.
        if let Some(id) = map.keys().find(|&&id| id >= MAX_LOADED_ID) {
            return Err(serde::de::Error::custom(format!(
                "id {id} is too large; ids go up to {}",
                MAX_LOADED_ID - 1
            )));
        }
        Ok(map.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_in_id_order_whatever_was_removed() {
        let mut vector = StableIndexVector::new();
        for value in ["a", "b", "c", "d"] {
            vector.push(value);
        }
        vector.remove(0);

        let json = serde_json::to_string(&vector).unwrap();
        assert_eq!(json, r#"{"1":"b","2":"c","3":"d"}"#);

        let restored: StableIndexVector<String> = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&restored).unwrap(), json);
    }

    #[test]
    fn deserialized_gaps_are_free_slots() {
        let mut original = StableIndexVector::new();
        for value in ["a", "b", "c", "d"] {
            original.push(value.to_owned());
        }
        original.remove(1);
        original.remove(2);

        let json = serde_json::to_string(&original).unwrap();
        let mut restored: StableIndexVector<String> = serde_json::from_str(&json).unwrap();

        assert_eq!(restored.len(), 2);
        assert_eq!(restored.get(0).map(String::as_str), Some("a"));
        assert_eq!(restored.get(3).map(String::as_str), Some("d"));
        assert!(restored.get(1).is_none());
        assert!(restored.get(2).is_none());
        assert!(restored.try_remove(1).is_none());

        let first = restored.push("e".to_owned());
        let second = restored.push("f".to_owned());
        let third = restored.push("g".to_owned());
        let mut reused = [first, second];
        reused.sort_unstable();
        assert_eq!(reused, [1, 2]);
        assert_eq!(third, 4);
        assert_eq!(restored.get(first).map(String::as_str), Some("e"));
        assert_eq!(restored.get(0).map(String::as_str), Some("a"));
        assert_eq!(restored.len(), 5);
    }
}
