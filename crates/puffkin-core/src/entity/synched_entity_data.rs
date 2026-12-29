use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use bytes::BufMut;
use puffkin_data::meta_data_type::MetaDataType;
use puffkin_data::tracked_data::{TrackedData, TrackedId};
use puffkin_protocol::java::client::play::{Metadata, MetadataSerializer};
use puffkin_protocol::ser::WritingError;
use puffkin_util::version::JavaMinecraftVersion;

pub trait ErasedSerializer: Send + Sync {
    fn write(
        &self,
        index: TrackedId,
        r#type: MetaDataType,
        writer: &mut dyn std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError>;

    fn write_canonical(&self, index: TrackedId, r#type: MetaDataType) -> Vec<u8>;
}

struct SerializerHolder<T> {
    value: T,
}

impl<T: MetadataSerializer + Clone + Send + Sync + 'static> ErasedSerializer
    for SerializerHolder<T>
{
    fn write(
        &self,
        index: TrackedId,
        r#type: MetaDataType,
        writer: &mut dyn std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        let meta = Metadata::new_raw(index, r#type, &self.value);
        meta.write(writer, version)
    }

    fn write_canonical(&self, index: TrackedId, r#type: MetaDataType) -> Vec<u8> {
        let mut buf = Vec::new();
        let meta = Metadata::new_raw(index, r#type, &self.value);
        let _ = meta.write(&mut buf, &JavaMinecraftVersion::V_26_4);
        buf
    }
}

pub struct DataItem {
    pub tracked: TrackedData,
    pub serializer: Box<dyn ErasedSerializer>,
    pub canonical_bytes: Vec<u8>,
    pub dirty: bool,
    pub is_default: bool,
}

pub struct SynchedEntityData {
    /// In the order of their ids, in which vanilla sends them.
    items: Mutex<Vec<DataItem>>,
    is_dirty: AtomicBool,
}

impl Default for SynchedEntityData {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the item of `tracked` is, or where it has to be inserted.
fn find(items: &[DataItem], tracked: TrackedData) -> Result<usize, usize> {
    let key = |tracked: TrackedData| (tracked.id.0, tracked.r#type);
    items.binary_search_by_key(&key(tracked), |item| key(item.tracked))
}

/// Stores `item` where [`find`] said.
fn put(items: &mut Vec<DataItem>, place: Result<usize, usize>, item: DataItem) {
    match place {
        Ok(at) => items[at] = item,
        Err(at) => items.insert(at, item),
    }
}

impl SynchedEntityData {
    /// An empty tracker; values are added by [`Self::define`] and [`Self::set`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Mutex::new(Vec::new()),
            is_dirty: AtomicBool::new(false),
        }
    }

    /// Registers a tracked value with the default the client already assumes, so it
    /// is only sent once something actually sets it.
    pub fn define<T: MetadataSerializer + Clone + Send + Sync + 'static>(
        &self,
        tracked: TrackedData,
        value: T,
    ) {
        let holder = SerializerHolder { value };
        let canonical_bytes = holder.write_canonical(tracked.id, tracked.r#type);
        let mut items = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let item = DataItem {
            tracked,
            serializer: Box::new(holder),
            canonical_bytes,
            dirty: false,
            is_default: true,
        };
        let place = find(&items, tracked);
        put(&mut items, place, item);
    }

    /// Stores a tracked value and marks it dirty, returning whether it differs from
    /// the value that was already stored.
    pub fn set<T: MetadataSerializer + Clone + Send + Sync + 'static>(
        &self,
        tracked: TrackedData,
        value: T,
    ) -> bool {
        self.set_with_force(tracked, value, false)
    }

    /// Like [`Self::set`], but marks the value dirty even when it is unchanged, so it is sent
    /// again. Vanilla `set(accessor, value, true)`.
    pub fn set_forced<T: MetadataSerializer + Clone + Send + Sync + 'static>(
        &self,
        tracked: TrackedData,
        value: T,
    ) {
        self.set_with_force(tracked, value, true);
    }

    fn set_with_force<T: MetadataSerializer + Clone + Send + Sync + 'static>(
        &self,
        tracked: TrackedData,
        value: T,
        force: bool,
    ) -> bool {
        let holder = SerializerHolder { value };
        let new_canonical = holder.write_canonical(tracked.id, tracked.r#type);

        let mut items = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let place = find(&items, tracked);
        if let Ok(at) = place
            && !force
            && items[at].canonical_bytes == new_canonical
        {
            return false;
        }
        let item = DataItem {
            tracked,
            serializer: Box::new(holder),
            canonical_bytes: new_canonical,
            dirty: true,
            is_default: false,
        };
        put(&mut items, place, item);
        self.is_dirty.store(true, Ordering::Release);
        true
    }

    /// Whether any value changed since the last [`Self::clear_dirty`].
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.is_dirty.load(Ordering::Acquire)
    }

    /// Serializes the values that changed since the last [`Self::clear_dirty`], or
    /// `None` when nothing changed.
    pub fn pack_dirty_for_version(&self, version: &JavaMinecraftVersion) -> Option<Box<[u8]>> {
        if !self.is_dirty.load(Ordering::Acquire) {
            return None;
        }
        self.pack(*version, |item| item.dirty)
    }

    fn pack(
        &self,
        version: JavaMinecraftVersion,
        filter: impl Fn(&DataItem) -> bool,
    ) -> Option<Box<[u8]>> {
        let items = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut buf = Vec::new();
        let mut has_any = false;

        for item in items.iter() {
            if filter(item) {
                let before_len = buf.len();
                if item
                    .serializer
                    .write(item.tracked.id, item.tracked.r#type, &mut buf, &version)
                    .is_ok()
                    && buf.len() > before_len
                {
                    has_any = true;
                }
            }
        }

        if !has_any {
            return None;
        }

        buf.put_u8(255);
        Some(buf.into_boxed_slice())
    }

    /// Marks every value as sent.
    pub fn clear_dirty(&self) {
        let mut items = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for item in items.iter_mut() {
            item.dirty = false;
        }
        self.is_dirty.store(false, Ordering::Release);
    }

    /// Serializes every value that differs from the default the client assumes, or
    /// `None` when they are all still at their default.
    pub fn get_non_default_values_for_version(
        &self,
        version: &JavaMinecraftVersion,
    ) -> Option<Box<[u8]>> {
        self.pack(*version, |item| !item.is_default)
    }

    /// Every value, for a client that may hold others from before a hot restart.
    pub fn get_all_values_for_version(&self, version: &JavaMinecraftVersion) -> Option<Box<[u8]>> {
        self.pack(*version, |_| true)
    }
}

#[cfg(test)]
mod test {
    use puffkin_data::tracked_data::player::{
        DATA_HEALTH_ID, DATA_SHARED_FLAGS_ID, PLAYER_MODE_CUSTOMISATION,
    };

    use super::*;

    /// Metadata ids no longer vary per version: core serializes the current format for
    /// every client and `puffkin-java-multiversion` translates. So the senders need no
    /// version check of their own to decide whether a value reaches a client.
    #[test]
    fn a_set_value_is_serialized_for_every_version() {
        let data = SynchedEntityData::new();
        data.define(PLAYER_MODE_CUSTOMISATION, 0u8);
        assert!(data.set(PLAYER_MODE_CUSTOMISATION, 0x7Fu8));

        let current = data.get_non_default_values_for_version(&JavaMinecraftVersion::V_26_4);
        let legacy = data.get_non_default_values_for_version(&JavaMinecraftVersion::V_1_20_5);
        assert!(current.is_some());
        assert_eq!(current, legacy);
        assert_eq!(
            data.pack_dirty_for_version(&JavaMinecraftVersion::V_1_20_5),
            current
        );
    }

    /// Vanilla walks an array of the values, so they go out in the order of their ids.
    #[test]
    fn values_are_sent_in_the_order_of_their_ids() {
        let data = SynchedEntityData::new();
        data.define(PLAYER_MODE_CUSTOMISATION, 1u8);
        data.set(DATA_HEALTH_ID, 2.0f32);
        data.set(DATA_SHARED_FLAGS_ID, 3u8);
        data.set(PLAYER_MODE_CUSTOMISATION, 4u8);

        let packed = data.get_all_values_for_version(&JavaMinecraftVersion::V_26_4);
        let expected = [&[0, 0, 3][..], &[9, 3, 0x40, 0, 0, 0], &[16, 0, 4], &[255]].concat();
        assert_eq!(packed.as_deref(), Some(&expected[..]));
    }

    /// A value still at the default the client assumes is not sent.
    #[test]
    fn default_values_are_not_serialized() {
        let data = SynchedEntityData::new();
        data.define(PLAYER_MODE_CUSTOMISATION, 0u8);

        assert!(
            data.get_non_default_values_for_version(&JavaMinecraftVersion::V_26_4)
                .is_none()
        );
    }

    /// Setting an unchanged value sends nothing, but a forced set sends it again, which is what
    /// restarts a display's interpolation (vanilla `setTransformationInterpolationDelay`).
    #[test]
    fn a_forced_set_resends_an_unchanged_value() {
        let data = SynchedEntityData::new();
        data.define(PLAYER_MODE_CUSTOMISATION, 0u8);
        data.set(PLAYER_MODE_CUSTOMISATION, 3u8);
        data.clear_dirty();

        assert!(!data.set(PLAYER_MODE_CUSTOMISATION, 3u8));
        assert!(
            data.pack_dirty_for_version(&JavaMinecraftVersion::V_26_3)
                .is_none()
        );

        data.set_forced(PLAYER_MODE_CUSTOMISATION, 3u8);
        assert!(
            data.pack_dirty_for_version(&JavaMinecraftVersion::V_26_3)
                .is_some()
        );
    }
}
