#[allow(clippy::wildcard_imports)]
use super::*;
use crate::command::client_suggestions::complete_command_name;
use crate::command::context::string_range::StringRange;
use crate::command::suggestion::{Suggestion, suggestions::Suggestions};
use puffkin_protocol::java::client::play::CommandSuggestion;
use puffkin_util::version::JavaMinecraftVersion;

impl JavaClient {
    pub fn handle_command_suggestion(
        &self,
        player: &Arc<Player>,
        packet: &SCommandSuggestion<'_>,
        server: &Arc<Server>,
    ) {
        // Command blocks send no slash
        let cmd = packet.command.strip_prefix('/').unwrap_or(packet.command);
        let slash = packet.command.len() - cmd.len();

        let dispatcher = server.command_dispatcher.load();
        let (before, word) = split_last_word(cmd);
        // Clients since 1.13 complete the command's name themselves
        let (range, suggestions) = if before.is_empty() {
            let names = complete_command_name(player, server, &dispatcher, word)
                .into_iter()
                .map(|name| CommandSuggestion::new(name, None))
                .collect();
            (StringRange::between(0, cmd.len()), names)
        } else {
            let mut found = dispatcher.suggest_with_range(cmd, &player.get_command_source(server));
            if self.version.load() < JavaMinecraftVersion::V_1_13 {
                found = replace_last_word(cmd, &found);
            }
            let texts = found
                .suggestions
                .into_iter()
                .map(|found| CommandSuggestion::new(found.text_as_string(), found.tooltip))
                .collect();
            (found.range, texts)
        };

        let response = CCommandSuggestions::new(
            packet.id,
            (java_length(&cmd[..range.start]) + slash as i32).into(),
            java_length(range.substring_slice(cmd)).into(),
            suggestions,
        );

        player.try_send_client_packet(&response);
    }
}

/// The suggestions for clients before 1.13, which replace the whole last word.
fn replace_last_word(cmd: &str, found: &Suggestions) -> Suggestions {
    let (before, _) = split_last_word(cmd);
    let word = StringRange::between(before.len(), cmd.len());
    let range = StringRange::encompass(found.range, word);
    let suggestions = found
        .suggestions
        .iter()
        .filter_map(|suggestion| {
            let suggestion = suggestion.expand(cmd, range);
            let text = suggestion
                .text_as_str()
                .strip_prefix(&cmd[range.start..word.start])?;
            Some(Suggestion::new(word, text, suggestion.tooltip.clone()))
        })
        .collect();
    Suggestions::new(word, suggestions)
}

/// Splits off the word being completed.
fn split_last_word(cmd: &str) -> (&str, &str) {
    let start = cmd
        .char_indices()
        .rfind(|(_, c)| c.is_whitespace())
        .map_or(0, |(at, space)| at + space.len_utf8());
    cmd.split_at(start)
}

/// The length of `text` in Java, which counts UTF-16 units.
fn java_length(text: &str) -> i32 {
    text.encode_utf16().count() as i32
}

#[cfg(test)]
mod tests {
    use super::{Suggestion, java_length, replace_last_word, split_last_word};
    use crate::command::suggestion::suggestions::SuggestionsBuilder;

    #[test]
    fn the_last_word_is_completed() {
        assert_eq!(split_last_word(""), ("", ""));
        assert_eq!(split_last_word("gi"), ("", "gi"));
        assert_eq!(split_last_word("give "), ("give ", ""));
        assert_eq!(split_last_word("give @s st"), ("give @s ", "st"));
    }

    #[test]
    fn ranges_count_utf16_units() {
        for (text, length) in [("gi", 2), ("é", 1), ("😀", 2)] {
            assert_eq!(java_length(text), length, "{text}");
        }
    }

    #[test]
    fn older_clients_replace_the_whole_word() {
        for (cmd, start, text, expected) in [
            ("give @s st", 8, "stick", "stick"),
            ("give @s stick[dam", 14, "damage=", "stick[damage="),
            ("give @s stick", 13, "[", "stick["),
            // Replaces the words before it as well
            ("say \"a b", 4, "\"a bc\"", "bc\""),
        ] {
            let found = SuggestionsBuilder::new(cmd, start).suggest(text).build();
            let replaced = replace_last_word(cmd, &found);
            let texts: Vec<_> = replaced
                .suggestions
                .iter()
                .map(Suggestion::text_as_str)
                .collect();
            assert_eq!(texts, [expected], "{cmd}");
        }
    }
}
