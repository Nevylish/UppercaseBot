use std::{error::Error as _, sync::RwLock};

use anyhow::{Context, Result};
use twilight_http::{Client, api_error::ApiError, error::ErrorType, request::AuditLogReason};
use twilight_model::{
    application::{
        command::{Command, CommandOption, CommandOptionChoice, CommandOptionType, CommandType},
        interaction::{
            Interaction, InteractionContextType, InteractionData, InteractionType,
            application_command::{CommandData, CommandOptionValue},
        },
    },
    channel::{ChannelType, message::MessageFlags},
    guild::Permissions,
    http::interaction::{InteractionResponse, InteractionResponseData, InteractionResponseType},
    id::{
        Id,
        marker::{ApplicationMarker, ChannelMarker, GuildMarker, UserMarker},
    },
};

use crate::{
    cache::{GuildState, Guilds},
    names,
    replies::{self, CommandMentions, Reply, choice},
};

const ABOUT: &str = "about";
const CREATE: &str = "create-channel";
const RENAME: &str = "rename-channel";
const CHANNEL_NOT_FOUND: &str =
    "Channel not found. Please pick a channel from the autocomplete list.";
const STAFF_REQUIRED: &str = "You do not have the necessary permissions to run this command.";
const GUILD_UNAVAILABLE: &str = "This server is temporarily unavailable. Please try again.";

const CHANNEL_TYPES: [(&str, &str, ChannelType); 3] = [
    ("Announcement", "5", ChannelType::GuildAnnouncement),
    ("Forum", "15", ChannelType::GuildForum),
    ("Text", "0", ChannelType::GuildText),
];

pub async fn register(
    http: &Client,
    application_id: Id<ApplicationMarker>,
    dev_guild: Option<Id<GuildMarker>>,
) -> Result<CommandMentions> {
    let client = http.interaction(application_id);
    let commands = definitions(dev_guild.is_some());
    let response = match dev_guild {
        Some(guild) => client.set_guild_commands(guild, &commands).await,
        None => client.set_global_commands(&commands).await,
    }
    .context("Unable to register slash commands")?;
    let commands = response
        .models()
        .await
        .context("Unable to read registered slash commands")?;
    let mentions = CommandMentions {
        create: commands
            .iter()
            .find(|command| command.name == CREATE)
            .and_then(|command| command.id),
        rename: commands
            .iter()
            .find(|command| command.name == RENAME)
            .and_then(|command| command.id),
    };
    tracing::info!(
        ?dev_guild,
        count = commands.len(),
        "Registered slash commands"
    );
    Ok(mentions)
}

#[allow(deprecated)] // The Discord model still includes dm_permission.
fn definitions(guild_scoped: bool) -> [Command; 3] {
    let command = |name: &str, description: &str, manages_channels: bool, options| Command {
        application_id: None,
        contexts: (manages_channels && !guild_scoped).then(|| vec![InteractionContextType::Guild]),
        default_member_permissions: manages_channels.then_some(Permissions::MANAGE_CHANNELS),
        dm_permission: None,
        description: description.into(),
        description_localizations: None,
        guild_id: None,
        id: None,
        integration_types: None,
        kind: CommandType::ChatInput,
        name: name.into(),
        name_localizations: None,
        nsfw: None,
        options,
        version: Id::new(1),
    };
    let mut channel_type = string_option(
        "channel_type",
        "Type for channel to create, Text, Forum or Announcement. Empty: Text",
        false,
        false,
    );
    channel_type.choices = Some(
        CHANNEL_TYPES
            .into_iter()
            .map(|(name, value, _)| choice(name.into(), value.into()))
            .collect(),
    );

    [
        command(
            ABOUT,
            "Learn more about UpperCase Bot and get an example of uppercase channels",
            false,
            vec![],
        ),
        command(
            CREATE,
            "Create channel with uppercase letters",
            true,
            vec![
                string_option(
                    "channel_name",
                    "Name for channel to create, write with uppercase, they will be replaced by alt uppercase letters",
                    true,
                    false,
                ),
                channel_type,
                string_option(
                    "category",
                    "Category where the channel will be created",
                    false,
                    true,
                ),
            ],
        ),
        command(
            RENAME,
            "Rename existing channel with uppercase letters",
            true,
            vec![
                string_option("channel", "Select channel to rename", true, true),
                string_option(
                    "new_name",
                    "New name for selected channel, write with uppercase, they will be replaced by alt uppercase letters",
                    true,
                    false,
                ),
            ],
        ),
    ]
}

fn string_option(
    name: &str,
    description: &str,
    required: bool,
    autocomplete: bool,
) -> CommandOption {
    CommandOption {
        autocomplete: autocomplete.then_some(true),
        channel_types: None,
        choices: None,
        description: description.into(),
        description_localizations: None,
        kind: CommandOptionType::String,
        max_length: None,
        max_value: None,
        min_length: None,
        min_value: None,
        name: name.into(),
        name_localizations: None,
        options: None,
        required: Some(required),
    }
}

pub async fn handle(
    http: &Client,
    guilds: &RwLock<Guilds>,
    bot_id: Id<UserMarker>,
    mentions: &CommandMentions,
    interaction: Interaction,
) -> Result<()> {
    let Some(InteractionData::ApplicationCommand(data)) = &interaction.data else {
        return Ok(());
    };
    let client = http.interaction(interaction.application_id);

    if interaction.kind == InteractionType::ApplicationCommandAutocomplete {
        let choices = autocomplete(guilds, &interaction, data);
        client
            .create_response(
                interaction.id,
                &interaction.token,
                &InteractionResponse {
                    kind: InteractionResponseType::ApplicationCommandAutocompleteResult,
                    data: Some(InteractionResponseData {
                        choices: Some(choices),
                        ..Default::default()
                    }),
                },
            )
            .await?;
        return Ok(());
    }

    if interaction.kind != InteractionType::ApplicationCommand {
        return Ok(());
    }

    client
        .create_response(
            interaction.id,
            &interaction.token,
            &InteractionResponse {
                kind: InteractionResponseType::DeferredChannelMessageWithSource,
                data: Some(InteractionResponseData {
                    flags: (data.name != ABOUT).then_some(MessageFlags::EPHEMERAL),
                    ..Default::default()
                }),
            },
        )
        .await
        .context("Unable to acknowledge the interaction")?;

    let reply = match data.name.as_str() {
        ABOUT => replies::about(&interaction, bot_id, mentions),
        CREATE | RENAME => match edit_channel(http, guilds, bot_id, &interaction, data).await {
            Ok(reply) => reply,
            Err(message) => replies::error(&message),
        },
        _ => replies::error("This command does not exist or has been deleted."),
    };

    client
        .update_response(&interaction.token)
        .embeds(Some(&reply.embeds))
        .components(Some(&reply.components))
        .await
        .context("Unable to edit the interaction reply")?;
    Ok(())
}

fn autocomplete(
    guilds: &RwLock<Guilds>,
    interaction: &Interaction,
    data: &CommandData,
) -> Vec<CommandOptionChoice> {
    let (Some(guild_id), Some(member), Some(user_id)) = (
        interaction.guild_id,
        &interaction.member,
        interaction.author_id(),
    ) else {
        return Vec::new();
    };
    let guilds = guilds.read().expect("guild cache lock");
    let Some(Some(guild)) = guilds.get(&guild_id) else {
        return Vec::new();
    };
    if !is_staff(guild.permissions(guild_id, user_id, &member.roles)) {
        return Vec::new();
    }

    data.options
        .iter()
        .find_map(|option| match (&*data.name, &*option.name, &option.value) {
            (CREATE, "category", CommandOptionValue::Focused(query, _)) => {
                Some(guild.category_choices(query))
            }
            (RENAME, "channel", CommandOptionValue::Focused(query, _)) => {
                Some(guild.channel_choices(query))
            }
            _ => None,
        })
        .unwrap_or_default()
}

fn is_staff(permissions: Permissions) -> bool {
    permissions.intersects(
        Permissions::MANAGE_CHANNELS | Permissions::MANAGE_GUILD | Permissions::ADMINISTRATOR,
    )
}

enum ChannelAction<'a> {
    Create {
        name: &'a str,
        kind: ChannelType,
        category: Option<Id<ChannelMarker>>,
    },
    Rename {
        name: &'a str,
        channel: RenameTarget,
    },
}

enum RenameTarget {
    Cached(Id<ChannelMarker>, ChannelType),
    Fetch {
        id: Id<ChannelMarker>,
        fallback: Option<(Id<ChannelMarker>, ChannelType)>,
    },
}

async fn edit_channel(
    http: &Client,
    guilds: &RwLock<Guilds>,
    bot_id: Id<UserMarker>,
    interaction: &Interaction,
    data: &CommandData,
) -> Result<Reply, String> {
    let (Some(guild_id), Some(member), Some(user)) = (
        interaction.guild_id,
        &interaction.member,
        interaction.author(),
    ) else {
        return Err("This command is only available in a server.".into());
    };

    let (action, bot_permissions) = {
        let guilds = guilds.read().expect("guild cache lock");
        let guild = guilds
            .get(&guild_id)
            .and_then(Option::as_ref)
            .ok_or(GUILD_UNAVAILABLE)?;
        if !is_staff(guild.permissions(guild_id, user.id, &member.roles)) {
            return Err(STAFF_REQUIRED.into());
        }
        let action = if data.name == CREATE {
            create_action(interaction, data, guild)?
        } else {
            rename_action(data, guild)?
        };
        let bot_permissions = guild
            .bot_roles
            .as_ref()
            .map(|roles| guild.permissions(guild_id, bot_id, roles));
        (action, bot_permissions)
    };

    let bot_permissions = match bot_permissions {
        Some(permissions) => permissions,
        None => {
            let bot = async {
                http.guild_member(guild_id, bot_id)
                    .await?
                    .model()
                    .await
                    .map_err(anyhow::Error::from)
            };
            let bot = bot.await.map_err(|error| {
                tracing::warn!(%guild_id, %error, "Unable to check the bot's member roles");
                "Unable to check my server permissions. Please try again."
            })?;
            let guilds = guilds.read().expect("guild cache lock");
            let guild = guilds
                .get(&guild_id)
                .and_then(Option::as_ref)
                .ok_or(GUILD_UNAVAILABLE)?;
            guild.permissions(guild_id, bot_id, &bot.roles)
        }
    };

    let creating = matches!(action, ChannelAction::Create { .. });
    if !bot_permissions.intersects(Permissions::MANAGE_CHANNELS | Permissions::ADMINISTRATOR) {
        let verb = if creating { "create" } else { "rename" };
        return Err(format!(
            "**I don't have the necessary permissions to {verb} a channel.**\n\nPlease check that I have the **\"Manage channels\"** permission."
        ));
    }
    let reason = format!("@{} used /{} command", user.name, data.name);

    let result = match action {
        ChannelAction::Create {
            name,
            kind,
            category,
        } => {
            let name = names::alternative_uppercase(name);
            let mut request = http
                .create_guild_channel(guild_id, &name)
                .kind(kind)
                .reason(&reason);
            if let Some(category) = category {
                request = request.parent_id(category);
            }
            request.await
        }
        ChannelAction::Rename { name, channel } => {
            let (id, kind) = match channel {
                RenameTarget::Cached(id, kind) => (id, kind),
                RenameTarget::Fetch { id, fallback } => {
                    match fetch_target(http, guild_id, id).await {
                        Ok(target) => target,
                        Err(error) => fallback.ok_or(error)?,
                    }
                }
            };
            let name = names::alternative_uppercase(name);
            if kind.is_thread() {
                http.update_thread(id).name(&name).reason(&reason).await
            } else {
                http.update_channel(id).name(&name).reason(&reason).await
            }
        }
    };

    let response = result.map_err(|error| {
        tracing::warn!(%guild_id, command = %data.name, %error, "Discord rejected a channel change");
        let message = channel_error(&error);
        if creating { format!("**{message}**") } else { format!("Failed to rename channel: **{message}**") }
    })?;
    let channel = response.model().await.map_err(|error| {
        tracing::warn!(%guild_id, %error, "Unable to read the updated channel");
        "Discord accepted the change, but I couldn't read the updated channel."
    })?;
    Ok(replies::channel_changed(guild_id, channel.id, creating))
}

fn create_action<'a>(
    interaction: &Interaction,
    data: &'a CommandData,
    guild: &GuildState,
) -> Result<ChannelAction<'a>, &'static str> {
    let name = string_value(data, "channel_name").ok_or("Please provide a channel name.")?;
    let kind = match string_value(data, "channel_type") {
        None | Some("") => ChannelType::GuildText,
        Some(value) => CHANNEL_TYPES
            .iter()
            .find(|(_, choice, _)| *choice == value)
            .map(|(_, _, kind)| *kind)
            .ok_or("Please select a channel type from the list.")?,
    };
    let category = match string_value(data, "category").filter(|value| !value.is_empty()) {
        Some(category) => Some(
            category
                .parse::<Id<ChannelMarker>>()
                .ok()
                .filter(|id| {
                    guild
                        .channels
                        .get(id)
                        .is_some_and(|channel| channel.kind == ChannelType::GuildCategory)
                })
                .ok_or("Category not found. Please pick a category from the autocomplete list.")?,
        ),
        None => {
            let current = interaction.channel.as_ref();
            let parent = current.and_then(|channel| {
                guild
                    .channels
                    .get(&channel.id)
                    .map_or(channel.parent_id, |cached| cached.parent)
            });
            parent.and_then(|id| {
                guild.channels.get(&id).and_then(|channel| {
                    if channel.kind == ChannelType::GuildCategory {
                        Some(id)
                    } else {
                        channel.parent
                    }
                })
            })
        }
    };
    Ok(ChannelAction::Create {
        name,
        kind,
        category,
    })
}

fn rename_action<'a>(
    data: &'a CommandData,
    guild: &GuildState,
) -> Result<ChannelAction<'a>, &'static str> {
    let value = string_value(data, "channel").ok_or(CHANNEL_NOT_FOUND)?;
    let name = string_value(data, "new_name").ok_or("Please provide a new channel name.")?;
    let possible_id: Option<Id<ChannelMarker>> = ((17..=20).contains(&value.len())
        && value.bytes().all(|byte| byte.is_ascii_digit()))
    .then(|| value.parse().ok())
    .flatten();
    let channel = possible_id
        .and_then(|id| {
            guild
                .channels
                .get(&id)
                .map(|channel| RenameTarget::Cached(id, channel.kind))
        })
        .or_else(|| {
            if let Some(id) = possible_id {
                return Some(RenameTarget::Fetch {
                    id,
                    fallback: guild.channel_by_name(value),
                });
            }
            guild
                .channel_by_name(value)
                .map(|(id, kind)| RenameTarget::Cached(id, kind))
        })
        .ok_or(CHANNEL_NOT_FOUND)?;

    Ok(ChannelAction::Rename { name, channel })
}

async fn fetch_target(
    http: &Client,
    guild_id: Id<GuildMarker>,
    channel_id: Id<ChannelMarker>,
) -> Result<(Id<ChannelMarker>, ChannelType), &'static str> {
    let channel = http
        .channel(channel_id)
        .await
        .map_err(|_| CHANNEL_NOT_FOUND)?
        .model()
        .await
        .map_err(|_| CHANNEL_NOT_FOUND)?;
    if channel.guild_id != Some(guild_id) {
        return Err(CHANNEL_NOT_FOUND);
    }
    Ok((channel.id, channel.kind))
}

fn string_value<'a>(data: &'a CommandData, name: &str) -> Option<&'a str> {
    data.options.iter().find_map(|option| match &option.value {
        CommandOptionValue::String(value) if option.name == name => Some(value.as_str()),
        _ => None,
    })
}

fn channel_error(error: &twilight_http::Error) -> String {
    match error.kind() {
        ErrorType::Response {
            error: ApiError::General(error),
            ..
        } => error.message.clone(),
        ErrorType::Validation => error
            .source()
            .map_or_else(|| error.to_string(), ToString::to_string),
        _ => "Discord couldn't complete the channel change. Please try again.".into(),
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
