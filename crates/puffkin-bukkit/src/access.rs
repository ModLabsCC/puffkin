//! Operators, the whitelist and the bans.

use std::{
    sync::{PoisonError, atomic::Ordering::Relaxed},
    time::SystemTime,
};

use puffkin_core::command::CommandSender;
use puffkin_util::permission::PermissionLvl;
use soulshale_abi::{
    Uuid,
    server::{AccessEntry, access_list},
};
use soulshale_plugin_host::api::{Error, Result};

use crate::{convert, server::GameServer};

macro_rules! read {
    ($list:expr) => {
        $list.read().unwrap_or_else(PoisonError::into_inner)
    };
}

/// Whether `name` fits into a command as one word.
fn one_word(name: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '-');
    !name.is_empty() && name.chars().all(fits)
}

impl GameServer {
    /// Changes a list as the console's command does, which also saves it and tells or kicks the
    /// player.
    pub fn change_access(&self, entry: &AccessEntry, add: bool) -> Result<()> {
        let mut name = convert::str_of(&entry.name)?.to_owned();
        if name.is_empty() && !entry.player.is_nil() {
            let id = convert::uuid(entry.player);
            name = self
                .cached_name(id)
                .ok_or_else(|| Error::not_found("the player's name is not known"))?;
        }
        if entry.list != access_list::WHITELIST_ON && !one_word(&name) {
            return Err(Error::invalid("no such player or address"));
        }
        let reason = convert::str_of(&entry.reason)?.replace(['\n', '\r'], " ");
        let line = match (entry.list, add) {
            (access_list::OPERATOR, true) => format!("op {name}"),
            (access_list::OPERATOR, false) => format!("deop {name}"),
            (access_list::WHITELIST, true) => format!("whitelist add {name}"),
            (access_list::WHITELIST, false) => format!("whitelist remove {name}"),
            (access_list::BAN, true) => format!("ban {name} {reason}"),
            (access_list::BAN, false) => format!("pardon {name}"),
            (access_list::IP_BAN, true) => format!("ban-ip {name} {reason}"),
            (access_list::IP_BAN, false) => format!("pardon-ip {name}"),
            (access_list::WHITELIST_ON, true) => "whitelist on".to_owned(),
            (access_list::WHITELIST_ON, false) => "whitelist off".to_owned(),
            _ => return Err(Error::invalid("no such list")),
        };
        let source = CommandSender::Console.into_source(&self.server);
        self.server
            .command_dispatcher
            .load()
            .handle_command(&source, line.trim_end());
        Ok(())
    }

    pub fn has_access(&self, list: u32, player: Uuid, name: &str) -> Result<bool> {
        let data = &self.server.data;
        let id = convert::uuid(player);
        Ok(match list {
            access_list::OPERATOR => read!(data.operator_config)
                .ops
                .iter()
                .any(|entry| entry.uuid == id && entry.level > PermissionLvl::Zero),
            access_list::WHITELIST => read!(data.whitelist_config)
                .whitelist
                .iter()
                .any(|entry| entry.uuid == id),
            access_list::BAN => self.banned().contains(&id),
            access_list::IP_BAN => {
                let address = name.parse().map_err(|_| Error::invalid("not an address"))?;
                data.banned_ip_list
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_entry(&address)
                    .is_some()
            }
            access_list::WHITELIST_ON => self.server.white_list.load(Relaxed),
            _ => return Err(Error::invalid("no such list")),
        })
    }

    pub fn list_access(&self, list: u32, out: &mut dyn FnMut(&Uuid)) -> Result<()> {
        let data = &self.server.data;
        let ids: Vec<uuid::Uuid> = match list {
            access_list::OPERATOR => {
                let operators = read!(data.operator_config);
                operators.ops.iter().map(|entry| entry.uuid).collect()
            }
            access_list::WHITELIST => {
                let whitelist = read!(data.whitelist_config);
                whitelist.whitelist.iter().map(|entry| entry.uuid).collect()
            }
            access_list::BAN => self.banned(),
            _ => return Err(Error::invalid("not a list of players")),
        };
        for id in ids {
            out(&convert::abi_uuid(id));
        }
        Ok(())
    }

    /// The bans of a list, one JSON object each as in the list's file.
    pub fn ban_list(&self, list: u32) -> Result<Vec<String>> {
        fn lines<T: serde::Serialize>(entries: &[T]) -> Vec<String> {
            entries
                .iter()
                .filter_map(|entry| serde_json::to_string(entry).ok())
                .collect()
        }
        let data = &self.server.data;
        match list {
            access_list::BAN => Ok(lines(&read!(data.banned_player_list).banned_players)),
            access_list::IP_BAN => Ok(lines(&read!(data.banned_ip_list).banned_ips)),
            _ => Err(Error::invalid("not a ban list")),
        }
    }

    fn banned(&self) -> Vec<uuid::Uuid> {
        let now = SystemTime::now();
        read!(self.server.data.banned_player_list)
            .banned_players
            .iter()
            .filter(|entry| entry.expires.is_none_or(|expires| expires >= now))
            .map(|entry| entry.uuid)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::one_word;

    #[test]
    fn a_name_cannot_add_words_to_a_command() {
        assert!(one_word("Some_Player1"));
        assert!(one_word("2001:db8::1"));
        assert!(!one_word("Some Player"));
        assert!(!one_word("@a"));
        assert!(!one_word(""));
    }
}
