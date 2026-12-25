use puffkin_core::block::BlockBehaviour;
use puffkin_core::block::GetInsideCollisionShapeArgs;
use puffkin_core::block::OnEntityCollisionArgs;
use puffkin_core::block::PlacedArgs;
use puffkin_core::block::entities::end_portal::EndPortalBlockEntity;
use puffkin_data::block_properties::COLLISION_SHAPES;
use puffkin_data::dimension::Dimension;
use puffkin_macros::puffkin_block;
use puffkin_util::math::boundingbox::BoundingBox;

#[puffkin_block("minecraft:end_portal")]
pub struct EndPortalBlock;

impl BlockBehaviour for EndPortalBlock {
    fn get_inside_collision_shape(&self, args: GetInsideCollisionShapeArgs<'_>) -> BoundingBox {
        // End portals use their single outline box for contact, despite having no collision.
        COLLISION_SHAPES[usize::from(args.state.outline_shapes[0])]
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        let target_world = if args.world.dimension == Dimension::THE_END {
            args.server.find_respawn_dimension()
        } else if let Some(end) = args.server.get_loaded_world(&Dimension::THE_END) {
            end
        } else {
            return;
        };
        args.entity.get_entity().try_use_portal(
            args.entity,
            target_world,
            *args.position,
            puffkin_core::world::portal::PortalType::End,
        );
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        let nbt = EndPortalBlockEntity::create_nbt(*args.position);
        args.world.add_block_entity_nbt(*args.position, &nbt);
    }
}
