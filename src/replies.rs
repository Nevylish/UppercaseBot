use chrono::{Datelike, Utc};
use twilight_model::{
    application::{
        command::{CommandOptionChoice, CommandOptionChoiceValue},
        interaction::Interaction,
    },
    channel::message::{
        Component, EmojiReactionType,
        component::{ActionRow, Button, ButtonStyle},
        embed::{Embed, EmbedAuthor, EmbedField, EmbedFooter},
    },
    guild::Permissions,
    id::{
        Id,
        marker::{ChannelMarker, CommandMarker, GuildMarker, UserMarker},
    },
    util::ImageHash,
};

use crate::names;

const WEBSITE: &str = "https://uppercasebot.nevylish.fr";
const VOTE_URL: &str = "https://top.gg/bot/1072283043739467807/vote";
const BLURPLE: u32 = 0x5865f2;

pub struct CommandMentions {
    pub create: Option<Id<CommandMarker>>,
    pub rename: Option<Id<CommandMarker>>,
}

pub struct Reply {
    pub embeds: Vec<Embed>,
    pub components: Vec<Component>,
}

pub fn choice(name: String, value: String) -> CommandOptionChoice {
    CommandOptionChoice {
        name,
        name_localizations: None,
        value: CommandOptionChoiceValue::String(value),
    }
}

pub fn embed(description: String, color: u32) -> Embed {
    Embed {
        author: None,
        color: Some(color),
        description: Some(description),
        fields: Vec::new(),
        footer: None,
        image: None,
        kind: "rich".into(),
        provider: None,
        thumbnail: None,
        timestamp: None,
        title: None,
        url: None,
        video: None,
    }
}

pub fn author(name: String, icon_url: Option<String>) -> EmbedAuthor {
    EmbedAuthor {
        name,
        icon_url,
        proxy_icon_url: None,
        url: None,
    }
}

pub fn footer(text: String, icon_url: Option<String>) -> EmbedFooter {
    EmbedFooter {
        text,
        icon_url,
        proxy_icon_url: None,
    }
}

pub fn error(message: &str) -> Reply {
    let message = names::truncate_utf16(message, 4000);
    Reply {
        embeds: vec![embed(format!("**Error:** {message}"), 0xff614d)],
        components: vec![button_row([vote_button()])],
    }
}

pub fn channel_changed(
    guild: Id<GuildMarker>,
    channel: Id<ChannelMarker>,
    creating: bool,
) -> Reply {
    let url = format!("https://discord.com/channels/{guild}/{channel}");
    let description = if creating {
        format!(
            "🎉  **Channel created** ➜ [**Go to channel**]({url}) <#{channel}>\n\nYou can move the channel wherever you want, even rename it, change permissions, type, etc..."
        )
    } else {
        format!("🎉 **Channel renamed** ➜ [**Go to channel**]({url}) <#{channel}>.")
    };

    Reply {
        embeds: vec![embed(description, 0x75ff7a)],
        components: vec![button_row([
            link_button("Go to channel", "#️⃣", url),
            vote_button(),
        ])],
    }
}

pub fn about(
    interaction: &Interaction,
    bot_id: Id<UserMarker>,
    mentions: &CommandMentions,
) -> Reply {
    let mut introduction = embed(
        "UpperCase Bot allows you to create text channels with uppercase letters.\nIdeal for adding a touch of originality to your server.".into(),
        BLURPLE,
    );
    if let Some(user) = interaction.author() {
        let avatar = avatar_url(user.id, user.avatar, user.discriminator, 256);
        let name = user.global_name.as_deref().unwrap_or(&user.name);
        introduction.author = Some(author(format!("Hey {name} 👋"), Some(avatar)));
    }
    introduction.fields = vec![
        EmbedField {
            inline: true,
            name: "Before".into(),
            value: "`#a-super-channel` 💤".into(),
        },
        EmbedField {
            inline: true,
            name: "After".into(),
            value: format!("`#{}` ✨", names::alternative_uppercase("A SUPER Channel")),
        },
    ];

    let create = command_mention("create-channel", mentions.create);
    let rename = command_mention("rename-channel", mentions.rename);
    let mut help = embed(
        format!(
            "**How to use**:\n • {create}: Create a channel with uppercase letters\n • {rename}: Rename an existing channel with uppercase letters\n\n\
        **Permissions**:\nI need \"Manage channels\" permission on your server to work.\nMembers also need this permission to use the commands.\n\n\
        [**GitHub**](https://github.com/nevylish/uppercasebot) • [**Privacy Policy**]({WEBSITE}/privacy) • [**Terms of Service**]({WEBSITE}/terms)"
        ),
        BLURPLE,
    );
    help.footer = Some(footer(
        format!(
            "© {} UpperCase Bot by Strachamia Studios — All rights reserved.",
            Utc::now().year()
        ),
        None,
    ));

    let permissions = Permissions::MANAGE_CHANNELS
        | Permissions::VIEW_CHANNEL
        | Permissions::SEND_MESSAGES
        | Permissions::EMBED_LINKS;
    let invite = format!(
        "https://discord.com/oauth2/authorize?client_id={bot_id}&permissions={}&scope=bot%20applications.commands",
        permissions.bits()
    );
    Reply {
        embeds: vec![introduction, help],
        components: vec![button_row([
            link_button("Add me to another server", "➕", invite),
            vote_button(),
        ])],
    }
}

fn command_mention(name: &str, id: Option<Id<CommandMarker>>) -> String {
    id.map_or_else(|| format!("`/{name}`"), |id| format!("</{name}:{id}>"))
}

fn link_button(label: &str, emoji: &str, url: String) -> Component {
    Component::Button(Button {
        id: None,
        custom_id: None,
        disabled: false,
        emoji: Some(EmojiReactionType::Unicode { name: emoji.into() }),
        label: Some(label.into()),
        style: ButtonStyle::Link,
        url: Some(url),
        sku_id: None,
    })
}

fn vote_button() -> Component {
    link_button("Vote on Top.gg (please <3)", "❤️", VOTE_URL.into())
}

fn button_row<const N: usize>(components: [Component; N]) -> Component {
    Component::ActionRow(ActionRow {
        id: None,
        components: components.into(),
    })
}

pub fn cdn_image(path: &str, hash: ImageHash, size: u16) -> String {
    let extension = if hash.is_animated() { "gif" } else { "webp" };
    format!("https://cdn.discordapp.com/{path}/{hash}.{extension}?size={size}")
}

pub fn avatar_url(
    id: Id<UserMarker>,
    avatar: Option<ImageHash>,
    discriminator: u16,
    size: u16,
) -> String {
    if let Some(hash) = avatar {
        cdn_image(&format!("avatars/{id}"), hash, size)
    } else {
        let index = if discriminator == 0 {
            (id.get() >> 22) % 6
        } else {
            u64::from(discriminator) % 5
        };
        format!("https://cdn.discordapp.com/embed/avatars/{index}.png")
    }
}
