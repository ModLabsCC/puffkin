//! How Bedrock players see paintings. They have a packet of their own, and the client crashes
//! while it draws one whose motif it does not know.

use bytes::Bytes;
use puffkin_data::painting_variant::PaintingVariant;
use puffkin_protocol::{
    bedrock::client::CAddPainting,
    codec::{var_int::VarInt, var_long::VarLong, var_ulong::VarULong},
};

use super::{PaintingEntity, facing_to_horizontal};
use crate::{
    entity::decoration::{hanging_block, hanging_position},
    net::bedrock::BedrockClient,
};

/// The name of a motif on Bedrock. Those from before 1.21 are written differently there.
const fn motif(variant: PaintingVariant) -> &'static str {
    use PaintingVariant as V;
    match variant {
        V::Alban => "Alban",
        V::Aztec => "Aztec",
        V::Aztec2 => "Aztec2",
        V::Bomb => "Bomb",
        V::BurningSkull => "BurningSkull",
        V::Bust => "Bust",
        V::Courbet => "Courbet",
        V::Creebet => "Creebet",
        V::DonkeyKong => "DonkeyKong",
        V::Earth => "Earth",
        V::Fighters => "Fighters",
        V::Fire => "Fire",
        V::Graham => "Graham",
        V::Kebab => "Kebab",
        V::Match => "Match",
        V::Pigscene => "Pigscene",
        V::Plant => "Plant",
        V::Pointer => "Pointer",
        V::Pool => "Pool",
        V::Sea => "Sea",
        V::Skeleton => "Skeleton",
        V::SkullAndRoses => "SkullAndRoses",
        V::Stage => "Stage",
        V::Sunset => "Sunset",
        V::Void => "Void",
        V::Wanderer => "Wanderer",
        V::Wasteland => "Wasteland",
        V::Water => "Water",
        V::Wind => "Wind",
        V::Wither => "Wither",
        V::Backyard
        | V::Baroque
        | V::Bouquet
        | V::Cavebird
        | V::Changing
        | V::Cotan
        | V::Dennis
        | V::Endboss
        | V::Fern
        | V::Finding
        | V::Humble
        | V::Lowmist
        | V::Meditative
        | V::Orb
        | V::Owlemons
        | V::Passage
        | V::Pond
        | V::PrairieRide
        | V::Sunflowers
        | V::Tides
        | V::Unpacked => variant.to_name(),
    }
}

/// What Bedrock shows of a painting that is this large. Only the motifs of the game exist there,
/// so one of a data pack looks like the largest of them that fits, which is always the same one.
fn shown_as(variant: Option<PaintingVariant>, (width, height): (u32, u32)) -> PaintingVariant {
    let fits = |shown: &PaintingVariant| shown.width() <= width && shown.height() <= height;
    variant
        .filter(|shown| (shown.width(), shown.height()) == (width, height))
        .or_else(|| {
            let fitting = PaintingVariant::all().iter().copied().filter(fits);
            fitting.max_by_key(|shown| (shown.width() * shown.height(), u32::MAX - shown.id()))
        })
        .unwrap_or(PaintingVariant::Kebab)
}

impl PaintingEntity {
    pub(super) fn bedrock_packet(&self) -> CAddPainting {
        let (facing, (width, height)) = (self.facing(), self.dimensions());
        let builtin = PaintingVariant::all().get(self.variant_id() as usize);
        let shown = shown_as(builtin.copied(), (width, height));
        // A smaller one hangs in the same block.
        let block = hanging_block(self.entity.pos.load(), facing, width, height);
        let middle = hanging_position(block, facing, shown.width(), shown.height());
        let id = self.entity.entity_id;
        CAddPainting {
            target_actor_id: VarLong(i64::from(id)),
            target_runtime_id: VarULong(id as u64),
            position: middle.to_f32_lossy(),
            direction: VarInt(i32::from(facing_to_horizontal(facing))),
            motif: motif(shown).to_string(),
        }
    }

    pub(super) fn send_bedrock_painting(
        &self,
        client: &BedrockClient,
        send: &mut dyn FnMut(Bytes),
    ) {
        if let Ok(data) = client.serialize_packet(&self.bedrock_packet()) {
            send(data);
        }
    }

    /// Shows Bedrock players the painting anew, because only that changes its motif.
    pub(super) fn show_bedrock_motif(&self) {
        let world = self.entity.world.load();
        if let Some(tracked) = (world.entity_tracker).get_tracked_entity(self.entity.entity_id) {
            tracked.pair_bedrock_viewers_again();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, sync::Arc};

    use puffkin_data::{BlockDirection, dimension::Dimension, entity::EntityType};
    use puffkin_protocol::{
        bedrock::client::{CAddActor, remove_actor::CRemoveActor},
        codec::var_uint::VarUInt,
        packet::Packet,
        serial::PacketRead,
    };
    use puffkin_util::math::{position::BlockPos, vector3::Vector3};

    use super::*;
    use crate::{
        content::Content,
        entity::{Entity, EntityBase, player::bedrock_skin::tests::join},
        test_support::{bedrock_packets, server_with},
    };

    /// All motifs of the Bedrock client 1.26.71 with their width and height in blocks.
    const CLIENT: [(&str, u32, u32); 51] = [
        ("Kebab", 1, 1),
        ("Aztec", 1, 1),
        ("Alban", 1, 1),
        ("Aztec2", 1, 1),
        ("Bomb", 1, 1),
        ("Plant", 1, 1),
        ("Wasteland", 1, 1),
        ("Pool", 2, 1),
        ("Courbet", 2, 1),
        ("Sea", 2, 1),
        ("Sunset", 2, 1),
        ("Creebet", 2, 1),
        ("Wanderer", 1, 2),
        ("Graham", 1, 2),
        ("Match", 2, 2),
        ("Bust", 2, 2),
        ("Stage", 2, 2),
        ("Void", 2, 2),
        ("SkullAndRoses", 2, 2),
        ("Wither", 2, 2),
        ("Fighters", 4, 2),
        ("Pointer", 4, 4),
        ("Pigscene", 4, 4),
        ("BurningSkull", 4, 4),
        ("Skeleton", 4, 3),
        ("DonkeyKong", 4, 3),
        ("Earth", 2, 2),
        ("Wind", 2, 2),
        ("Fire", 2, 2),
        ("Water", 2, 2),
        ("baroque", 2, 2),
        ("humble", 2, 2),
        ("meditative", 1, 1),
        ("prairie_ride", 1, 2),
        ("unpacked", 4, 4),
        ("backyard", 3, 4),
        ("bouquet", 3, 3),
        ("cavebird", 3, 3),
        ("changing", 4, 2),
        ("cotan", 3, 3),
        ("endboss", 3, 3),
        ("fern", 3, 3),
        ("finding", 4, 2),
        ("lowmist", 4, 2),
        ("orb", 4, 4),
        ("owlemons", 3, 3),
        ("passage", 4, 2),
        ("pond", 3, 4),
        ("sunflowers", 3, 3),
        ("tides", 3, 3),
        ("dennis", 3, 3),
    ];

    #[test]
    fn every_motif_is_one_that_the_client_has() {
        let ours = PaintingVariant::all()
            .iter()
            .map(|variant| (motif(*variant), variant.width(), variant.height()));
        assert_eq!(ours.collect::<BTreeSet<_>>(), BTreeSet::from(CLIENT));
    }

    #[test]
    fn motifs_of_data_packs_look_like_the_largest_that_fits() {
        let size = |variant: PaintingVariant| (variant.width(), variant.height());
        for known in PaintingVariant::all() {
            assert_eq!(shown_as(Some(*known), size(*known)), *known);
            assert_eq!(size(shown_as(None, size(*known))), size(*known));
        }
        // A data pack can also give one of the game's motifs another size
        assert_eq!(size(shown_as(Some(PaintingVariant::Kebab), (2, 2))), (2, 2));
        assert_eq!(size(shown_as(None, (1, 16))), (1, 2));
        assert_eq!(size(shown_as(None, (16, 16))), (4, 4));
        assert_eq!(size(shown_as(None, (3, 1))), (2, 1));
    }

    /// The IDs of the packets that show the painting, and where and how it was shown last.
    async fn sent(client: &BedrockClient) -> std::io::Result<(Vec<i32>, Option<CAddPainting>)> {
        let (mut ids, mut last) = (Vec::new(), None);
        for packet in bedrock_packets(client).await {
            let mut payload = packet.as_ref();
            let id = VarUInt::read(&mut payload)?.0 as i32;
            if id == CAddPainting::PACKET_ID {
                last = Some(CAddPainting::read(&mut payload)?);
            }
            if [
                CAddPainting::PACKET_ID,
                CAddActor::PACKET_ID,
                CRemoveActor::PACKET_ID,
            ]
            .contains(&id)
            {
                ids.push(id);
            }
        }
        Ok((ids, last))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bedrock_players_see_paintings_with_their_motif()
    -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = server_with(&folder, Content::EMPTY, |config| {
            config.networking.bedrock.enabled = true;
        })
        .await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (client, viewer) = join(&server, &world, "Viewer", None).await?;
        let wall = BlockPos(Vector3::new(4, 64, 4));
        for (facing, direction) in [
            (BlockDirection::South, 0),
            (BlockDirection::West, 1),
            (BlockDirection::North, 2),
            (BlockDirection::East, 3),
        ] {
            let middle = PaintingEntity::calculate_center_pos(wall, facing, 2, 2);
            let painting = Arc::new(PaintingEntity::new_with_variant(
                Entity::new(world.clone(), middle, &EntityType::PAINTING),
                PaintingVariant::SkullAndRoses,
                (2, 2),
            ));
            let entity = &painting.entity;
            entity.data.store(
                i32::from(facing.to_index()),
                super::super::Ordering::Relaxed,
            );
            let shown: Arc<dyn EntityBase> = painting.clone();
            world.show_entity(&shown);
            let tracked =
                (world.entity_tracker.get_tracked_entity(entity.entity_id)).ok_or("Not tracked")?;
            let _ = sent(&client).await?;
            tracked.add_pairing(&viewer);
            let (ids, last) = sent(&client).await?;
            assert_eq!(ids, [CAddPainting::PACKET_ID], "{facing:?}");
            let last = last.ok_or("No painting")?;
            assert_eq!(last.motif, "SkullAndRoses");
            assert_eq!(last.direction.0, direction);
            assert_eq!(last.position, middle.to_f32_lossy(), "{facing:?}");
            assert_eq!(last.target_actor_id.0, i64::from(entity.entity_id));

            // Only a new painting has another motif
            painting.set_variant(PaintingVariant::Bust);
            let (ids, last) = sent(&client).await?;
            assert_eq!(ids, [CRemoveActor::PACKET_ID, CAddPainting::PACKET_ID]);
            assert_eq!(last.ok_or("No painting")?.motif, "Bust");
        }
        client.close().await;
        server.shutdown().await;
        Ok(())
    }
}
