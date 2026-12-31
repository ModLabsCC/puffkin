use puffkin_core::{
    entity::player::{
        TransferArrival, TransferError as CoreError, TransferRequest as CoreRequest,
        TransferWay as CoreWay,
    },
    plugin::events::player::{PlayerTransferArriveEvent, PlayerTransferReadyEvent},
};
use wasmtime::component::{Accessor, HasSelf, Resource};

use crate::{
    AccessorExt, in_active_context,
    puffkin::plugin::{
        player::Player as WitPlayer,
        transfer::{
            Arrival, ArrivedPlayer, Departure, Host, HostWithStore, TransferError, TransferRequest,
            TransferWay,
        },
    },
    state::PluginHostState,
};

const fn to_wit_way(way: CoreWay) -> TransferWay {
    match way {
        CoreWay::SameWorld => TransferWay::SameWorld,
        CoreWay::NewWorld => TransferWay::NewWorld,
        CoreWay::Configuration => TransferWay::Configuration,
        CoreWay::NewConnection => TransferWay::NewConnection,
    }
}

fn to_wit_arrival(arrival: TransferArrival) -> Arrival {
    Arrival {
        way: to_wit_way(arrival.way),
        data: arrival.data,
        came_back: arrival.came_back,
    }
}

impl Host for PluginHostState {
    fn get_arrival(&mut self, player: Resource<WitPlayer>) -> wasmtime::Result<Option<Arrival>> {
        let arrival = self.get(&player)?.transfer_arrival();
        Ok(arrival.map(to_wit_arrival))
    }

    fn register_departure_handler(&mut self, handler_id: u32) -> wasmtime::Result<()> {
        self.register::<PlayerTransferReadyEvent>(handler_id, true)
    }

    fn register_arrival_handler(&mut self, handler_id: u32) -> wasmtime::Result<()> {
        self.register::<PlayerTransferArriveEvent>(handler_id, false)
    }
}

impl HostWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn send(
        accessor: &Accessor<PluginHostState, Self>,
        player: Resource<WitPlayer>,
        request: TransferRequest,
    ) -> wasmtime::Result<Result<TransferWay, TransferError>> {
        let player = accessor.get_res(&player)?;
        let request = CoreRequest {
            host: request.host,
            port: request.port,
            data: request.data,
            new_connection: request.new_connection,
        };
        // This plugin can hear of the departure, and has to go on meanwhile
        let transfer = Box::pin(player.transfer_with(request));
        let result = in_active_context(accessor, transfer).await?;
        Ok(match result {
            Ok(way) => Ok(to_wit_way(way)),
            Err(CoreError::Cancelled) => Err(TransferError::Cancelled),
            Err(CoreError::Refused(reason)) => {
                Err(TransferError::Refused(accessor.add_res(reason)?))
            }
            Err(CoreError::Failed) => Err(TransferError::Failed),
        })
    }
}

impl PluginHostState {
    pub(crate) fn add_departure(
        &mut self,
        event: PlayerTransferReadyEvent,
    ) -> wasmtime::Result<Departure> {
        Ok(Departure {
            player: self.add(event.player)?,
            host: event.host,
            port: event.port,
            way: to_wit_way(event.way),
            data: event.data,
        })
    }

    pub(crate) fn add_arrived_player(
        &mut self,
        event: PlayerTransferArriveEvent,
    ) -> wasmtime::Result<ArrivedPlayer> {
        Ok(ArrivedPlayer {
            player: self.add(event.player)?,
            arrival: to_wit_arrival(event.arrival),
        })
    }
}
