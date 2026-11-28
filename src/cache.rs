use std::{collections::HashMap, sync::LazyLock};

use icu_collator::{Collator, CollatorBorrowed};

use twilight_model::{
    application::command::CommandOptionChoice,
    channel::{Channel, ChannelType},
    guild::{Guild, Permissions, Role},
    id::{
        Id,
        marker::{ChannelMarker, GuildMarker, RoleMarker, UserMarker},
    },
};

use crate::{names, replies::choice};

static CHANNEL_NAME_ORDER: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    Collator::try_new(Default::default(), Default::default()).expect("Unicode collation data")
});

pub type Guilds = HashMap<Id<GuildMarker>, Option<GuildState>>;

pub struct GuildState {
    pub owner: Id<UserMarker>,
    pub roles: HashMap<Id<RoleMarker>, Permissions>,
    pub bot_roles: Option<Vec<Id<RoleMarker>>>,
    pub channels: HashMap<Id<ChannelMarker>, CachedChannel>,
}

impl GuildState {
    pub fn new(guild: &Guild, bot_id: Id<UserMarker>) -> Self {
        let channels = guild
            .channels
            .iter()
            .chain(&guild.threads)
            .map(|channel| (channel.id, CachedChannel::from(channel)))
            .collect();

        Self {
            owner: guild.owner_id,
            roles: collect_roles(&guild.roles),
            bot_roles: guild
                .members
                .iter()
                .find(|member| member.user.id == bot_id)
                .map(|member| member.roles.clone()),
            channels,
        }
    }

    pub fn permissions(
        &self,
        guild_id: Id<GuildMarker>,
        user: Id<UserMarker>,
        roles: &[Id<RoleMarker>],
    ) -> Permissions {
        if self.owner == user {
            return Permissions::all();
        }

        let everyone = guild_id.cast();
        roles
            .iter()
            .chain([&everyone])
            .fold(Permissions::empty(), |permissions, id| {
                permissions
                    | self
                        .roles
                        .get(id)
                        .copied()
                        .unwrap_or_else(Permissions::empty)
            })
    }

    pub fn category_choices(&self, query: &str) -> Vec<CommandOptionChoice> {
        let query = query.to_lowercase();
        let mut categories: Vec<_> = self
            .channels
            .iter()
            .filter(|(_, channel)| {
                channel.kind == ChannelType::GuildCategory
                    && channel.name.to_lowercase().contains(&query)
            })
            .collect();
        categories.sort_unstable_by_key(|(id, channel)| (channel.position, **id));
        categories
            .into_iter()
            .take(25)
            .map(|(id, channel)| choice(channel.name.clone(), id.to_string()))
            .collect()
    }

    pub fn channel_choices(&self, query: &str) -> Vec<CommandOptionChoice> {
        let query = names::channel_query(query);
        let mut matches: Vec<_> = self
            .channels
            .iter()
            .filter(|(_, channel)| channel.searchable())
            .filter_map(|(id, channel)| {
                let normalized = names::normalize(&channel.name);
                normalized.contains(&query).then_some((
                    !normalized.starts_with(&query),
                    normalized,
                    *id,
                    &channel.name,
                ))
            })
            .collect();

        matches.sort_unstable_by(
            |(left_prefix, left, left_id, _), (right_prefix, right, right_id, _)| {
                left_prefix
                    .cmp(right_prefix)
                    .then_with(|| CHANNEL_NAME_ORDER.compare(left, right))
                    .then_with(|| left_id.cmp(right_id))
            },
        );
        matches
            .into_iter()
            .take(25)
            .map(|(_, _, id, name)| {
                let label = format!("# {}", names::fold(name));
                choice(
                    names::truncate_utf16(&label, 100).to_owned(),
                    id.to_string(),
                )
            })
            .collect()
    }

    pub fn channel_by_name(&self, input: &str) -> Option<(Id<ChannelMarker>, ChannelType)> {
        let input = names::channel_query(input);
        self.channels
            .iter()
            .filter(|(_, channel)| channel.searchable() && names::normalize(&channel.name) == input)
            .min_by_key(|(id, _)| **id)
            .map(|(id, channel)| (*id, channel.kind))
    }
}

pub fn collect_roles(roles: &[Role]) -> HashMap<Id<RoleMarker>, Permissions> {
    roles
        .iter()
        .map(|role| (role.id, role.permissions))
        .collect()
}

pub struct CachedChannel {
    pub kind: ChannelType,
    pub parent: Option<Id<ChannelMarker>>,
    name: String,
    position: i32,
}

impl CachedChannel {
    fn searchable(&self) -> bool {
        !self.name.is_empty()
            && !self.kind.is_thread()
            && !matches!(
                self.kind,
                ChannelType::GuildVoice | ChannelType::GuildStageVoice | ChannelType::GuildCategory
            )
    }
}

impl From<&Channel> for CachedChannel {
    fn from(channel: &Channel) -> Self {
        Self {
            kind: channel.kind,
            parent: channel.parent_id,
            name: channel.name.clone().unwrap_or_default(),
            position: channel.position.unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use twilight_model::application::command::CommandOptionChoiceValue;

    fn choice_id(item: &CommandOptionChoice) -> &str {
        match &item.value {
            CommandOptionChoiceValue::String(id) => id,
            _ => panic!("expected a string choice"),
        }
    }

    fn example_guild() -> GuildState {
        let channels = [
            (10, "other-𝖠nnouncements", ChannelType::GuildText, 1),
            (11, "𝖠nnouncements", ChannelType::GuildAnnouncement, 2),
            (12, "Announcements voice", ChannelType::GuildVoice, 4),
            (13, "Announcements thread", ChannelType::PublicThread, 5),
            (14, "Announcements Second", ChannelType::GuildCategory, 4),
            (15, "Announcements First", ChannelType::GuildCategory, 1),
        ]
        .into_iter()
        .map(|(id, name, kind, position)| {
            (
                Id::new(id),
                CachedChannel {
                    kind,
                    parent: None,
                    name: name.into(),
                    position,
                },
            )
        })
        .collect();

        GuildState {
            channels,
            owner: Id::new(20),
            roles: [
                (Id::new(100), Permissions::VIEW_CHANNEL),
                (Id::new(200), Permissions::MANAGE_GUILD),
            ]
            .into_iter()
            .collect(),
            bot_roles: None,
        }
    }

    #[test]
    fn autocomplete_folds_names_and_ranks_prefixes_before_other_matches() {
        let guild = example_guild();
        let choices = guild.channel_choices("#ANNOUNCE");
        assert_eq!(
            choices.iter().map(choice_id).collect::<Vec<_>>(),
            ["11", "10"]
        );
        assert_eq!(choices[0].name, "# Announcements");
        assert_eq!(
            guild.channel_by_name("#ANNOUNCEMENTS"),
            Some((Id::new(11), ChannelType::GuildAnnouncement))
        );
    }

    #[test]
    fn autocomplete_sorts_accented_names_with_their_base_letters() {
        let mut guild = example_guild();
        for (id, name) in [(30, "Équipe"), (31, "Zèbre")] {
            guild.channels.insert(
                Id::new(id),
                CachedChannel {
                    kind: ChannelType::GuildText,
                    name: name.into(),
                    parent: None,
                    position: 0,
                },
            );
        }
        let choices = guild.channel_choices("");
        assert_eq!(
            choices.iter().map(choice_id).collect::<Vec<_>>(),
            ["11", "30", "10", "31"]
        );
    }

    #[test]
    fn categories_are_sorted_by_position_and_filtered_case_insensitively() {
        let choices = example_guild().category_choices("annOunce");
        assert_eq!(
            choices.iter().map(choice_id).collect::<Vec<_>>(),
            ["15", "14"]
        );
    }

    #[test]
    fn uses_server_role_permissions_and_recognizes_the_owner() {
        let guild = example_guild();
        assert_eq!(
            guild.permissions(Id::new(100), Id::new(21), &[Id::new(200)]),
            Permissions::VIEW_CHANNEL | Permissions::MANAGE_GUILD
        );
        assert_eq!(
            guild.permissions(Id::new(100), Id::new(20), &[]),
            Permissions::all()
        );
    }
}
