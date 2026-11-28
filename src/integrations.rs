use std::time::Duration;

use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use reqwest::Url;
use serde::Serialize;
use tokio::{
    sync::watch,
    time::{Instant, MissedTickBehavior, interval_at},
};
use twilight_http::Client;
use twilight_model::{
    channel::message::embed::{EmbedImage, EmbedThumbnail},
    guild::Guild,
    id::{
        Id,
        marker::{GuildMarker, UserMarker, WebhookMarker},
    },
    user::CurrentUser,
    util::ImageHash,
};

use crate::{names, replies};

pub struct JoinWebhook {
    id: Id<WebhookMarker>,
    token: String,
}

impl JoinWebhook {
    pub fn parse(value: &str) -> Result<Self> {
        let url = Url::parse(value).map_err(|_| anyhow::anyhow!("WEBHOOK_URL is invalid"))?;
        ensure!(
            url.scheme() == "https"
                && matches!(
                    url.host_str(),
                    Some(
                        "discord.com"
                            | "canary.discord.com"
                            | "ptb.discord.com"
                            | "discordapp.com"
                            | "canary.discordapp.com"
                            | "ptb.discordapp.com"
                    )
                )
                && url.username().is_empty()
                && url.password().is_none(),
            "WEBHOOK_URL must be a Discord webhook URL"
        );
        let segments: Vec<_> = url.path().trim_end_matches('/').split('/').collect();
        let (id, token) = match segments.as_slice() {
            ["", "api", "webhooks", id, token] => (id, token),
            ["", "api", version, "webhooks", id, token] if version.starts_with('v') => (id, token),
            _ => anyhow::bail!("WEBHOOK_URL must be a Discord webhook URL"),
        };
        ensure!(!token.is_empty(), "WEBHOOK_URL is missing its token");
        Ok(Self {
            id: id
                .parse()
                .context("WEBHOOK_URL must contain a webhook ID")?,
            token: (*token).into(),
        })
    }

    pub async fn notify(&self, http: &Client, bot: &CurrentUser, guild: JoinNotice) -> Result<()> {
        let owner = http
            .guild_member(guild.id, guild.owner)
            .await?
            .model()
            .await?
            .user;
        let owner_avatar = owner
            .avatar
            .map(|hash| replies::cdn_image(&format!("avatars/{}", owner.id), hash, 128));
        let owner_name = owner.global_name.as_deref().unwrap_or(&owner.name);
        let tag = if owner.discriminator == 0 {
            owner.name.clone()
        } else {
            format!("{}#{:04}", owner.name, owner.discriminator)
        };

        let created = ((guild.id.get() >> 22) + 1_420_070_400_000) / 1000;
        let formatted_date = DateTime::from_timestamp(created as i64, 0)
            .map(|date| date.format("%B %-d, %Y %-I:%M:%S %p UTC").to_string())
            .unwrap_or_else(|| format!("<t:{created}:F>"));
        let mut notification = replies::embed(
            format!(
                "\n\n👥\u{2005}Members: {}\n🌍\u{2005}Region: {}\n🆔\u{2005}Guild ID: `{}`\n📅\u{2005}Created at {formatted_date}\n\u{2005}\u{2005}\u{2005}\u{2005}\u{2005}\u{2005}\u{2005}(<t:{created}:R>)",
                names::format_count(guild.members),
                guild.locale,
                guild.id,
            ),
            0x57f287,
        );
        let icon = guild
            .icon
            .map(|hash| replies::cdn_image(&format!("icons/{}", guild.id), hash, 256));
        notification.author = Some(replies::author(guild.name, icon.clone()));
        notification.thumbnail = icon.map(|url| EmbedThumbnail {
            height: None,
            proxy_url: None,
            url,
            width: None,
        });
        notification.footer = Some(replies::footer(
            format!("{owner_name} — {tag} | {}", owner.id),
            owner_avatar,
        ));
        notification.image = guild.banner.map(|hash| EmbedImage {
            height: None,
            proxy_url: None,
            url: replies::cdn_image(&format!("banners/{}", guild.id), hash, 2048),
            width: None,
        });
        let avatar = replies::avatar_url(bot.id, bot.avatar, bot.discriminator, 256);
        http.execute_webhook(self.id, &self.token)
            .username(bot.global_name.as_deref().unwrap_or(&bot.name))
            .avatar_url(&avatar)
            .embeds(&[notification])
            .await?;
        Ok(())
    }
}

pub struct JoinNotice {
    pub id: Id<GuildMarker>,
    owner: Id<UserMarker>,
    name: String,
    locale: String,
    members: u64,
    icon: Option<ImageHash>,
    banner: Option<ImageHash>,
}

impl From<Guild> for JoinNotice {
    fn from(guild: Guild) -> Self {
        Self {
            id: guild.id,
            owner: guild.owner_id,
            name: guild.name,
            locale: guild.preferred_locale,
            members: guild.member_count.unwrap_or_default(),
            icon: guild.icon,
            banner: guild.banner,
        }
    }
}

#[derive(Serialize)]
struct TopggStats {
    server_count: usize,
    shard_count: usize,
}

pub async fn post_topgg_stats(
    token: String,
    mut counts: watch::Receiver<Vec<Option<usize>>>,
) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    counts
        .wait_for(|counts| counts.iter().all(Option::is_some))
        .await?;
    let mut tick = interval_at(
        Instant::now() + Duration::from_secs(65),
        Duration::from_secs(30 * 60),
    );
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let stats = {
            let counts = counts.borrow();
            counts
                .iter()
                .copied()
                .sum::<Option<usize>>()
                .map(|server_count| TopggStats {
                    server_count,
                    shard_count: counts.len(),
                })
        };
        let Some(stats) = stats else { continue };
        let response = client
            .post("https://top.gg/api/bots/stats")
            .header(reqwest::header::AUTHORIZATION, &token)
            .json(&stats)
            .send()
            .await;
        match response {
            Ok(response) if response.status().is_success() => {
                tracing::info!(
                    servers = stats.server_count,
                    shards = stats.shard_count,
                    "Posted Top.gg stats"
                );
            }
            Ok(response) => {
                tracing::warn!(status = %response.status(), "Top.gg rejected the stats update")
            }
            Err(error) => {
                tracing::warn!(error = %error.without_url(), "Unable to post Top.gg stats")
            }
        }
    }
}
