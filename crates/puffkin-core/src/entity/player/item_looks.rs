//! Shows a player their items again when plugins change how these look.

use std::sync::PoisonError;

use puffkin_data::screen::WindowType;
use puffkin_inventory::{
    crafting::recipe_provider::RecipeProvider,
    merchant::merchant_screen_handler::MerchantScreenHandler, screen_handler::ScreenHandler,
};
use puffkin_protocol::java::client::play::{CMerchantOffers, CRecipeBookGive, CUpdateRecipes};

use super::Player;
use crate::{
    net::item_looks::Recipes,
    server::{Server, recipe::encode_update_recipes},
};

impl Player {
    /// Asks the plugins again how items look to this player, and shows all of them again.
    pub fn refresh_item_looks(&self) {
        self.item_looks.ask_again();
    }

    /// Sends the client its items again if they may look different now.
    pub(super) fn send_changed_looks(&self) {
        let world = self.world();
        let Some(server) = world.server.upgrade() else {
            return;
        };
        let plugins = &server.plugin_manager;
        if !self.item_looks.is_outdated(plugins.item_look_changes()) {
            return;
        }
        let screen_handler = self
            .current_screen_handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        // The next tick tries again while somebody uses it.
        let Ok(mut screen_handler) = screen_handler.try_lock() else {
            return;
        };
        if screen_handler.sync_id() != 0 {
            // It also shows armor, which the open screen doesn't have.
            let Ok(mut own) = self.player_screen_handler.try_lock() else {
                return;
            };
            show_again(&mut *own);
        }
        show_again(&mut *screen_handler);
        self.item_looks.note_shown();
        if !plugins.has_item_looks() {
            self.item_looks.undress();
        }
        if let Some(trade) = screen_handler.as_any().downcast_ref() {
            self.send_trade_again(trade);
        }
        let window = screen_handler.window_type();
        drop(screen_handler);
        if window == Some(WindowType::Stonecutter) {
            self.see_stonecutter_recipes(&server);
        }
        if self.item_looks.is_book_open() {
            self.see_recipe_book(&server);
        }
    }

    fn send_trade_again(&self, handler: &MerchantScreenHandler) {
        if let Some(trade) = self.item_looks.take_trade(handler.sync_id()) {
            self.try_send_client_packet(&CMerchantOffers {
                offers: handler.offers.clone(),
                ..trade
            });
        }
    }

    /// Lets the results in the recipe book look like plugins want, which the player opens.
    pub(crate) fn see_recipe_book(&self, server: &Server) {
        let has_looks = server.plugin_manager.has_item_looks();
        if self.item_looks.see_recipes(Recipes::Book, has_looks)
            && server.advanced_config.recipe.send_recipes
        {
            let recipes = server.recipe_manager.recipes();
            self.try_send_client_packet(&CRecipeBookGive::all(&recipes, true));
        }
    }

    /// A client from before a restart may have the recipe book open, which it doesn't say again. So
    /// the recipes that follow get their looks.
    pub(crate) fn note_open_recipe_book(&self, server: &Server) {
        self.item_looks.set_book_open(0, true);
        let has_looks = server.plugin_manager.has_item_looks();
        self.item_looks.see_recipes(Recipes::Book, has_looks);
    }

    /// The same as [`Self::see_recipe_book`] for the results that a stonecutter offers.
    pub(super) fn see_stonecutter_recipes(&self, server: &Server) {
        let has_looks = server.plugin_manager.has_item_looks();
        if self.item_looks.see_recipes(Recipes::Stonecutter, has_looks)
            && let Ok(recipes) = encode_update_recipes(&server.recipe_manager.recipes())
        {
            self.try_send_client_packet(&CUpdateRecipes::new(&recipes));
        }
    }
}

/// Sends the client all items of a screen again with the next updates.
fn show_again(screen_handler: &mut dyn ScreenHandler) {
    let behaviour = screen_handler.get_behaviour_mut();
    behaviour.send_again(|stack| !stack.is_empty());
}
