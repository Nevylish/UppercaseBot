mod cache;
mod commands;
mod config;
mod integrations;
mod names;
mod replies;

use std::{
    sync::{Arc, RwLock},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use tokio::{signal, sync::watch, task::JoinSet, time::timeout};
use tracing_subscriber::EnvFilter;
use twilight_gateway::{
    CloseFrame, ConfigBuilder, Event, EventTypeFlags as Flags, Intents, Shard, ShardId, ShardState,
    StreamExt as _, queue::InMemoryQueue,
};
use twilight_http::Client;
use twilight_model::{
    channel::Channel,
    gateway::{
        payload::{incoming::GuildCreate, outgoing::update_presence::UpdatePresencePayload},
        presence::{ActivityType, MinimalActivity, Status},
    },
    guild::Permissions,
    id::{
        Id,
        marker::{ChannelMarker, GuildMarker, RoleMarker},
    },
    user::CurrentUser,
};

use crate::{
    cache::{CachedChannel, GuildState, Guilds, collect_roles},
    config::Config,
    integrations::{JoinNotice, JoinWebhook},
    replies::CommandMentions,
};

struct Bot {
    http: Client,
    user: CurrentUser,
    mentions: CommandMentions,
    webhook: Option<JoinWebhook>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let config = Config::load()?;
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let webhook = config
        .webhook_url
        .as_deref()
        .map(JoinWebhook::parse)
        .transpose()?;
    let http = Client::new(config.token.clone());
    let user = http
        .current_user()
        .await
        .context("Unable to authenticate with Discord")?
        .model()
        .await?;
    let application = http
        .current_user_application()
        .await
        .context("Unable to get the Discord application")?
        .model()
        .await?;

    let connection = http
        .gateway()
        .authed()
        .await
        .context("Unable to retrieve Discord's recommended shards")?
        .model()
        .await?;
    let shard_count = connection.shards;
    anyhow::ensure!(shard_count > 0, "Discord returned an invalid shard count");
    let limit = connection.session_start_limit;
    let queue = InMemoryQueue::new(
        limit.max_concurrency,
        limit.remaining,
        Duration::from_millis(limit.reset_after),
        limit.total,
    );
    let presence = MinimalActivity {
        kind: ActivityType::Watching,
        name: "/about".into(),
        url: None,
    };
    let gateway = ConfigBuilder::new(config.token, Intents::GUILDS)
        .proxy_url(connection.url)
        .queue(queue)
        .presence(UpdatePresencePayload::new(
            vec![presence.into()],
            false,
            None,
            Status::Online,
        )?)
        .build();
    let mentions = commands::register(&http, application.id, config.dev_guild).await?;
    let bot = Arc::new(Bot {
        http,
        user,
        mentions,
        webhook,
    });

    tracing::info!(shards = shard_count, bot = %bot.user.name, "Starting Discord gateway");
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (counts, stats) = watch::channel(vec![None; shard_count as usize]);
    let mut sharding = JoinSet::new();
    for number in 0..shard_count {
        let shard = Shard::with_config(ShardId::new(number, shard_count), gateway.clone());
        sharding.spawn(run_shard(
            shard,
            Arc::clone(&bot),
            shutdown_rx.clone(),
            counts.clone(),
        ));
    }

    let topgg = config.topgg_token.map(|token| {
        tokio::spawn(async move {
            if let Err(error) = integrations::post_topgg_stats(token, stats).await {
                tracing::warn!(%error, "Top.gg stats task stopped");
            }
        })
    });

    let outcome = tokio::select! {
        signal = shutdown_signal() => signal.context("Unable to listen for the shutdown signal"),
        stopped = sharding.join_next() => match stopped {
            Some(Ok(Err(error))) => Err(error),
            Some(Err(error)) => Err(error.into()),
            _ => Err(anyhow!("Discord gateway stopped unexpectedly")),
        },
    };

    tracing::info!("Stopping Discord gateway");
    shutdown_tx.send_replace(true);
    if let Some(topgg) = topgg {
        topgg.abort();
    }
    if timeout(Duration::from_secs(10), async {
        while let Some(result) = sharding.join_next().await {
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(%error, "Shard exited during shutdown"),
                Err(error) => tracing::warn!(%error, "Shard task failed during shutdown"),
            }
        }
    })
    .await
    .is_err()
    {
        tracing::warn!("Timed out waiting for shards to stop");
        sharding.shutdown().await;
    }

    outcome
}

async fn shutdown_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())?;
        tokio::select! {
            signal = signal::ctrl_c() => signal,
            _ = terminate.recv() => Ok(()),
        }
    }

    #[cfg(not(unix))]
    signal::ctrl_c().await
}

async fn run_shard(
    mut shard: Shard,
    bot: Arc<Bot>,
    mut shutdown: watch::Receiver<bool>,
    counts: watch::Sender<Vec<Option<usize>>>,
) -> Result<()> {
    let id = shard.id();
    let index = id.number() as usize;
    let guilds = Arc::new(RwLock::new(Guilds::new()));
    let mut jobs = JoinSet::new();

    let events = Flags::READY
        | Flags::RESUMED
        | Flags::GUILD_CREATE
        | Flags::GUILD_DELETE
        | Flags::GUILD_UPDATE
        | Flags::CHANNEL_CREATE
        | Flags::CHANNEL_UPDATE
        | Flags::CHANNEL_DELETE
        | Flags::ROLE_CREATE
        | Flags::ROLE_UPDATE
        | Flags::ROLE_DELETE
        | Flags::MEMBER_UPDATE
        | Flags::THREAD_CREATE
        | Flags::THREAD_UPDATE
        | Flags::THREAD_DELETE
        | Flags::THREAD_LIST_SYNC
        | Flags::INTERACTION_CREATE;

    loop {
        tokio::select! {
            _ = shutdown.wait_for(|stopping| *stopping) => break,
            result = jobs.join_next(), if !jobs.is_empty() => {
                if let Some(Err(error)) = result {
                    tracing::error!(shard = %id, %error, "Gateway event task failed");
                }
            }
            received = shard.next_event(events) => {
                let event = match received {
                    Some(Ok(event)) => event,
                    Some(Err(error)) => {
                        if !shard.state().is_identified() {
                            set_count(&counts, index, None);
                        }
                        tracing::warn!(shard = %id, %error, "Unable to receive a gateway event");
                        continue;
                    }
                    None => return Err(anyhow!("Discord shard {id} stopped")),
                };

                if let Event::GatewayClose(frame) = event {
                    set_count(&counts, index, None);
                    let code = frame.map(|frame| frame.code);
                    if shard.state() == ShardState::FatallyClosed {
                        return Err(anyhow!("Discord shard {id} closed permanently (code {code:?})"));
                    }
                    tracing::warn!(shard = %id, ?code, "Discord gateway disconnected");
                    continue;
                }

                if let Event::InteractionCreate(event) = event {
                    let bot = Arc::clone(&bot);
                    let guilds = Arc::clone(&guilds);
                    jobs.spawn(async move {
                        let interaction_id = event.0.id;
                        if let Err(error) = commands::handle(&bot.http, &guilds, bot.user.id, &bot.mentions, event.0).await {
                            tracing::error!(interaction = %interaction_id, %error, "Unable to handle interaction");
                        }
                    });
                    continue;
                }

                let mut guilds = guilds.write().expect("guild cache lock");
                let resynchronized = matches!(event, Event::Ready(_) | Event::Resumed);
                let previous_count = guilds.len();
                match event {
                    Event::Ready(ready) => {
                        guilds.clear();
                        guilds.extend(ready.guilds.into_iter().map(|guild| (guild.id, None)));
                        tracing::info!(shard = %id, servers = guilds.len(), "Discord shard ready");
                    }
                    Event::Resumed => tracing::info!(shard = %id, "Discord shard resumed"),
                    Event::GuildCreate(event) => match *event {
                        GuildCreate::Available(guild) => {
                            let previous = guilds.insert(guild.id, Some(GuildState::new(&guild, bot.user.id)));
                            if previous.is_none() && bot.webhook.is_some() {
                                let bot = Arc::clone(&bot);
                                let guild = JoinNotice::from(guild);
                                jobs.spawn(async move {
                                    let guild_id = guild.id;
                                    if let Some(webhook) = &bot.webhook
                                        && let Err(error) = webhook.notify(&bot.http, &bot.user, guild).await
                                    {
                                        tracing::warn!(guild = %guild_id, %error, "Unable to send the server join webhook");
                                    }
                                });
                            }
                        }
                        GuildCreate::Unavailable(guild) => { guilds.insert(guild.id, None); }
                    },
                    Event::GuildDelete(guild) => {
                        if guild.unavailable == Some(true) {
                            guilds.insert(guild.id, None);
                        } else {
                            guilds.remove(&guild.id);
                        }
                    }
                    Event::GuildUpdate(event) => {
                        if let Some(Some(guild)) = guilds.get_mut(&event.0.id) {
                            guild.owner = event.0.owner_id;
                            guild.roles = collect_roles(&event.0.roles);
                        }
                    }
                    Event::MemberUpdate(member) if member.user.id == bot.user.id => {
                        if let Some(Some(guild)) = guilds.get_mut(&member.guild_id) {
                            guild.bot_roles = Some(member.roles);
                        }
                    }
                    Event::RoleCreate(event) => set_role(&mut guilds, event.guild_id, event.role.id, Some(event.role.permissions)),
                    Event::RoleUpdate(event) => set_role(&mut guilds, event.guild_id, event.role.id, Some(event.role.permissions)),
                    Event::RoleDelete(event) => set_role(&mut guilds, event.guild_id, event.role_id, None),
                    Event::ChannelCreate(event) => remember_channel(&mut guilds, &event.0),
                    Event::ChannelUpdate(event) => remember_channel(&mut guilds, &event.0),
                    Event::ChannelDelete(event) => forget_channel(&mut guilds, event.0.guild_id, event.0.id),
                    Event::ThreadCreate(event) => remember_channel(&mut guilds, &event.0),
                    Event::ThreadUpdate(event) => remember_channel(&mut guilds, &event.0),
                    Event::ThreadDelete(event) => forget_channel(&mut guilds, Some(event.guild_id), event.id),
                    Event::ThreadListSync(event) => {
                        if let Some(Some(guild)) = guilds.get_mut(&event.guild_id) {
                            guild.channels.retain(|_, channel| {
                                !channel.kind.is_thread()
                                    || (!event.channel_ids.is_empty()
                                        && channel.parent.is_none_or(|parent| !event.channel_ids.contains(&parent)))
                            });
                            for thread in &event.threads {
                                guild.channels.insert(thread.id, CachedChannel::from(thread));
                            }
                        }
                    }
                    _ => {}
                }
                if resynchronized || previous_count != guilds.len() {
                    set_count(&counts, index, (shard.state() == ShardState::Active).then_some(guilds.len()));
                }
            }
        }
    }

    set_count(&counts, index, None);
    shard.close(CloseFrame::NORMAL);
    let _ = timeout(Duration::from_secs(3), async {
        while let Some(event) = shard.next_event(Flags::empty()).await {
            if matches!(event, Ok(Event::GatewayClose(_))) {
                break;
            }
        }
    })
    .await;
    while let Some(result) = jobs.join_next().await {
        if let Err(error) = result {
            tracing::error!(shard = %id, %error, "Gateway event task failed during shutdown");
        }
    }
    Ok(())
}

fn set_count(counts: &watch::Sender<Vec<Option<usize>>>, index: usize, count: Option<usize>) {
    counts.send_if_modified(|counts| {
        if counts[index] == count {
            return false;
        }
        counts[index] = count;
        true
    });
}

fn set_role(
    guilds: &mut Guilds,
    guild_id: Id<GuildMarker>,
    role_id: Id<RoleMarker>,
    permissions: Option<Permissions>,
) {
    if let Some(Some(guild)) = guilds.get_mut(&guild_id) {
        if let Some(permissions) = permissions {
            guild.roles.insert(role_id, permissions);
        } else {
            guild.roles.remove(&role_id);
        }
    }
}

fn remember_channel(guilds: &mut Guilds, channel: &Channel) {
    if let Some(Some(guild)) = channel.guild_id.and_then(|id| guilds.get_mut(&id)) {
        guild
            .channels
            .insert(channel.id, CachedChannel::from(channel));
    }
}

fn forget_channel(
    guilds: &mut Guilds,
    guild_id: Option<Id<GuildMarker>>,
    channel_id: Id<ChannelMarker>,
) {
    if let Some(Some(guild)) = guild_id.and_then(|id| guilds.get_mut(&id)) {
        guild.channels.remove(&channel_id);
        guild
            .channels
            .retain(|_, channel| !channel.kind.is_thread() || channel.parent != Some(channel_id));
    }
}
