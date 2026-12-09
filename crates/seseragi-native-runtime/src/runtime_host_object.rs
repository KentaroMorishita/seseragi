// An object of a `foreign` host that a native bridge made (spec 7.16), such
// as a value of an `opaque type`. The runtime only holds it: the bridge's
// glue keeps its handle in `value` and passes it back to the bridge. When
// the program no longer refers to it, dropping it hands the handle back, so
// the bridge can free what the object holds.
pub struct NativeHostObject {
    /// The opaque type the object belongs to, by its canonical symbol.
    pub type_name: &'static str,
    pub value: Box<dyn std::any::Any>,
}

impl TraceValue for NativeHostObject {
    fn edges(&self, _: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        Ok(())
    }
}

impl V {
    pub fn host_object(type_name: &'static str, value: Box<dyn std::any::Any>) -> V {
        V::HostObject(Shared::new(NativeHostObject { type_name, value }))
    }
}
