use std::{env, io::ErrorKind};

use anyhow::{Context, Result};
use twilight_model::id::{Id, marker::GuildMarker};

const ORIGINAL_DEV_GUILD: Id<GuildMarker> = Id::new(822720523234181150);

pub struct Config {
    pub token: String,
    pub dev_guild: Option<Id<GuildMarker>>,
    pub topgg_token: Option<String>,
    pub webhook_url: Option<String>,
}

impl Config {
    pub fn load() -> Result<Self> {
        match dotenvy::from_path(".env") {
            Ok(_) => {}
            Err(dotenvy::Error::Io(error)) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => anyhow::bail!("Unable to read .env"),
        }

        let token = optional_env("TOKEN").context("TOKEN is required")?;
        let dev_guild = match optional_env("ENVIRONMENT").as_deref().unwrap_or("DEV") {
            "DEV" => Some(
                optional_env("DEV_GUILD_ID")
                    .map(|value| {
                        value
                            .parse()
                            .context("DEV_GUILD_ID must be a Discord server ID")
                    })
                    .transpose()?
                    .unwrap_or(ORIGINAL_DEV_GUILD),
            ),
            "RELEASE" => None,
            _ => anyhow::bail!("ENVIRONMENT must be DEV or RELEASE"),
        };
        let topgg_token = if dev_guild.is_none() {
            optional_env("TOPGG_TOKEN")
        } else {
            None
        };

        Ok(Self {
            token,
            dev_guild,
            topgg_token,
            webhook_url: optional_env("WEBHOOK_URL"),
        })
    }
}

fn optional_env(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}
