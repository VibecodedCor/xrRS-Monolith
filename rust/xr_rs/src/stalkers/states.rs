//! What is true of the world: lists of numbered properties, from `src/xrGame`: `operator_condition_inline.h`,
//! `condition_state_inline.h` and `property_storage_inline.h`.

/// `CWorldProperty`: something is so or is not. Lua gets pointers to these.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Property {
    pub id: u32,
    pub value: bool,
}

impl Property {
    /// Hash as `CRandom32` made it from the number and the value.
    fn hash(self) -> u32 {
        let draw = |seed: u32| (seed.wrapping_mul(0x0808_8405).wrapping_add(1) as u64 * 0xffff_ffff >> 32) as u32;
        let hash = draw(self.id.wrapping_add(1));
        hash ^ draw(hash.wrapping_add(self.value as u32))
    }
}

/// `CWorldState`: properties by their number.
///
/// A property can be in it twice, once true and once false, if a script adds it like that.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct State(Vec<Property>);

impl From<&[Property]> for State {
    fn from(list: &[Property]) -> Self {
        State(list.to_vec())
    }
}

impl State {
    pub fn list(&self) -> &[Property] {
        &self.0
    }

    /// The first property that does not come before this one.
    fn place(&self, property: Property) -> usize {
        self.0.partition_point(|p| *p < property)
    }

    /// Adds a property if none with its number is where it would go.
    pub fn add(&mut self, property: Property) {
        let at = self.place(property);
        if self.0.get(at).is_none_or(|p| p.id != property.id) {
            self.0.insert(at, property);
        }
    }

    pub fn remove(&mut self, id: u32) {
        let at = self.place(Property { id, value: false });
        if self.0.get(at).is_some_and(|p| p.id == id) {
            self.0.remove(at);
        }
    }

    /// Puts a property at a place that the caller has found.
    pub fn insert(&mut self, at: usize, property: Property) {
        self.0.insert(at.min(self.0.len()), property);
    }

    /// Adds a property behind all others, unless it belongs before them.
    pub fn push(&mut self, property: Property) {
        if self.0.last().is_none_or(|last| last.id < property.id) {
            self.0.push(property);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn has(&self, property: Property) -> bool {
        self.0.get(self.place(property)) == Some(&property)
    }

    /// The property with this number or, if there is none, the next one, as scripts are used to.
    pub fn property(&self, id: u32) -> Option<&Property> {
        self.0.get(self.place(Property { id, value: false }))
    }

    /// Is everything true here that is true there?
    pub fn includes(&self, other: &State) -> bool {
        let mut others = other.0.iter().peekable();
        for own in &self.0 {
            match others.peek() {
                None => return true,
                Some(p) if p.id > own.id => {}
                Some(p) if *p == own => {
                    others.next();
                }
                _ => return false,
            }
        }
        others.peek().is_none()
    }

    pub fn hash(&self) -> u32 {
        self.0.iter().fold(0, |hash, p| hash ^ p.hash())
    }
}

/// `CPropertyStorage`: what a planner and its actions remember, in the order in which it was first set.
#[derive(Clone, Default)]
pub struct Storage(pub Vec<Property>);

impl Storage {
    pub fn set(&mut self, id: u32, value: bool) {
        match self.0.iter_mut().find(|p| p.id == id) {
            Some(property) => property.value = value,
            None => self.0.push(Property { id, value }),
        }
    }

    /// The C++ read past its list if nobody had set the property. Here it is false.
    pub fn get(&self, id: u32) -> bool {
        self.0.iter().any(|p| p.id == id && p.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn state(list: &[(u32, bool)]) -> State {
        let mut state = State::default();
        list.iter().for_each(|&(id, value)| state.add(Property { id, value }));
        state
    }

    #[test]
    fn properties_are_added_once_but_for_a_true_one_after_a_false_one() {
        assert_eq!(state(&[(3, true), (1, false), (3, false)]).list().len(), 2);
        assert_eq!(state(&[(3, false), (3, true)]).list().len(), 2);
        let mut twice = state(&[(3, false), (3, true)]);
        twice.remove(3);
        assert_eq!(twice, state(&[(3, true)]));
    }

    #[test]
    fn a_missing_property_gives_the_next() {
        let state = state(&[(2, true), (7, false)]);
        assert_eq!(state.property(3).map(|p| p.id), Some(7));
        assert_eq!(state.property(8), None);
        assert!(state.has(Property { id: 7, value: false }) && !state.has(Property { id: 7, value: true }));
    }

    #[test]
    fn states_include_others() {
        let all = state(&[(1, true), (2, false), (5, true)]);
        assert!(all.includes(&state(&[(1, true), (5, true)])));
        assert!(all.includes(&State::default()));
        assert!(!all.includes(&state(&[(1, true), (5, false)])));
        assert!(!all.includes(&state(&[(3, true)])));
        assert!(!all.includes(&state(&[(6, true)])));
    }

    #[test]
    fn storage_keeps_its_order() {
        let mut storage = Storage::default();
        storage.set(5, true);
        storage.set(1, true);
        storage.set(5, false);
        assert_eq!(storage.0, [Property { id: 5, value: false }, Property { id: 1, value: true }]);
        assert!(!storage.get(9));
    }
}
