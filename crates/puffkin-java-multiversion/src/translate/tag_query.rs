//! `TAG_QUERY`.

use puffkin_protocol::ser::{NetworkReadExt, NetworkWriteExt};
use puffkin_util::version::JavaMinecraftVersion;

use crate::translate::nbt::write_network_nbt;

/// The answer to F3+I: the data of a block or entity.
pub fn tag_query_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(payload.len() + 2);
    out.write_var_int(&payload.get_var_int().ok()?).ok()?;
    write_network_nbt(payload, version, &mut out);
    Some(out)
}
