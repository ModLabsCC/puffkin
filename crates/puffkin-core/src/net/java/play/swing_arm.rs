#[allow(clippy::wildcard_imports)]
use super::*;

impl JavaClient {
    pub fn handle_swing_arm(
        &self,
        server: &Arc<Server>,
        player: &Arc<Player>,
        swing_arm: &SSwingArm,
    ) {
        player.update_last_action_time();
        player.on_swing();
        let Ok(hand) = Hand::from_packet_id(swing_arm.hand.0) else {
            self.try_kick(&TextComponent::text("Invalid hand"));
            return;
        };

        let mut anim_event = crate::plugin::api::events::player::player_animation::PlayerAnimationEvent::new(
            player.clone(),
            match hand {
                Hand::Left => crate::plugin::api::events::player::player_animation::PlayerAnimationType::ArmSwingOff,
                Hand::Right => crate::plugin::api::events::player::player_animation::PlayerAnimationType::ArmSwingMain,
            },
        );
        anim_event = server.plugin_manager.fire_blocking(server, anim_event);
        if anim_event.cancelled {
            return;
        }

        let (yaw, pitch) = player.rotation();
        let hit = player.world().clip(&puffkin_world::clip::ClipContext::new(
            player.eye_position(),
            player
                .eye_position()
                .add(&(Vector3::rotation_vector(pitch, yaw) * 4.5)),
            puffkin_world::clip::ClipBlock::Outline,
            puffkin_world::clip::ClipFluid::None,
        ));

        if hit.is_miss {
            let event = PlayerInteractEvent::new(
                player,
                InteractAction::LeftClickAir,
                &Block::AIR,
                None,
                None,
                hand,
            );
            send_cancellable_blocking! {{
                &server;
                event;
                'after: {
                    punch(player, hand);
                }
            }}
        } else {
            punch(player, hand);
        }
    }
}

/// Vanilla `handlePunch`: the cooldown starts again even when no new swing does.
fn punch(player: &Player, hand: Hand) {
    let animation = player
        .inventory()
        .get_stack_in_hand(hand)
        .get_swing_animation();
    player.living_entity.swing(hand, &animation, false);
    player.reset_attack_strength_ticker();
}
