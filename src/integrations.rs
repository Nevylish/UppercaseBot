use std::time::Duration;

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, TimeZone, Utc};
use chrono_tz::Europe::Paris;
use reqwest::{
    StatusCode, Url,
    header::{AUTHORIZATION, HeaderMap, HeaderValue},
};
use serde::{Deserialize, Serialize};
use tokio::{
    sync::watch,
    time::{Instant, MissedTickBehavior, interval_at, sleep},
};
use twilight_http::Client;
use twilight_model::id::{
    Id,
    marker::{GuildMarker, WebhookMarker},
};

use crate::{names, replies};

pub struct DailyStatsWebhook {
    id: Id<WebhookMarker>,
    token: String,
}

impl DailyStatsWebhook {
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

    pub async fn post_daily(
        &self,
        http: &Client,
        token: &str,
        shards: watch::Receiver<Vec<Option<usize>>>,
    ) -> Result<()> {
        let mut headers = HeaderMap::new();
        let token = token.strip_prefix("Bot ").unwrap_or(token);
        let mut authorization = HeaderValue::from_str(&format!("Bot {token}"))
            .context("Invalid Discord authorization header")?;
        authorization.set_sensitive(true);
        headers.insert(AUTHORIZATION, authorization);
        let client = reqwest::Client::builder()
            .default_headers(headers)
            .user_agent(concat!(
                "DiscordBot (https://github.com/Nevylish/UppercaseBot, ",
                env!("CARGO_PKG_VERSION"),
                ")"
            ))
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let endpoint = Url::parse("https://discord.com/api/v10/users/@me/guilds")?;

        loop {
            let midnight = next_midnight(Utc::now());
            while let Ok(delay) = (midnight - Utc::now()).to_std() {
                if delay.is_zero() {
                    break;
                }
                sleep(delay).await;
            }

            let guilds_before = shards.borrow().iter().copied().sum::<Option<usize>>();
            let totals = match fetch_guild_totals(&client, &endpoint).await {
                Ok(totals) => totals,
                Err(error) => {
                    tracing::warn!(%error, "Unable to calculate Discord totals for the daily webhook");
                    continue;
                }
            };

            let report = daily_report(totals, guilds_before, &shards.borrow());
            let report = match report {
                Ok(report) => report,
                Err(error) => {
                    tracing::warn!(%error, "Skipping an incomplete Discord daily stats report");
                    continue;
                }
            };
            if http
                .execute_webhook(self.id, &self.token)
                .embeds(&[report])
                .await
                .is_err()
            {
                tracing::warn!("Unable to send the Discord daily stats webhook");
            } else {
                tracing::info!("Sent the Discord daily stats webhook");
            }
        }
    }
}

fn next_midnight(now: DateTime<Utc>) -> DateTime<Utc> {
    let tomorrow = now
        .with_timezone(&Paris)
        .date_naive()
        .succ_opt()
        .expect("next calendar day");
    Paris
        .from_local_datetime(&tomorrow.and_hms_opt(0, 0, 0).expect("midnight"))
        .single()
        .expect("unambiguous midnight in Paris")
        .with_timezone(&Utc)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct GuildTotals {
    guilds: usize,
    members: u64,
}

#[derive(Deserialize)]
struct GuildCount {
    id: Id<GuildMarker>,
    approximate_member_count: u64,
}

#[derive(Deserialize)]
struct DiscordRateLimit {
    retry_after: f64,
}

const GUILD_PAGE_SIZE: usize = 200;

async fn fetch_guild_totals(client: &reqwest::Client, endpoint: &Url) -> Result<GuildTotals> {
    let mut totals = GuildTotals::default();
    let mut after = 0;

    loop {
        let mut url = endpoint.clone();
        url.query_pairs_mut()
            .append_pair("limit", &GUILD_PAGE_SIZE.to_string())
            .append_pair("with_counts", "true")
            .append_pair("after", &after.to_string());
        let page = fetch_guild_page(client, &url).await?;
        // Discord can return a short page even when more guilds follow.
        if page.is_empty() {
            return Ok(totals);
        }
        for guild in &page {
            ensure!(
                guild.id.get() > after,
                "Discord did not advance guild pagination"
            );
            totals.members += guild.approximate_member_count;
        }
        totals.guilds += page.len();
        after = page
            .iter()
            .map(|guild| guild.id.get())
            .max()
            .expect("non-empty guild page");
    }
}

async fn fetch_guild_page(client: &reqwest::Client, url: &Url) -> Result<Vec<GuildCount>> {
    for attempt in 0..3 {
        let response = client
            .get(url.clone())
            .send()
            .await
            .map_err(reqwest::Error::without_url)?;
        if response.status() != StatusCode::TOO_MANY_REQUESTS {
            return Ok(response
                .error_for_status()
                .map_err(reqwest::Error::without_url)?
                .json()
                .await
                .map_err(reqwest::Error::without_url)?);
        }
        if attempt < 2 {
            let limit: DiscordRateLimit =
                response.json().await.map_err(reqwest::Error::without_url)?;
            let delay = Duration::try_from_secs_f64(limit.retry_after)
                .context("Invalid Discord retry delay")?;
            ensure!(
                delay <= Duration::from_secs(60),
                "Discord guild list rate limit exceeds one minute"
            );
            sleep(delay).await;
        }
    }
    anyhow::bail!("Discord guild list remained rate limited")
}

fn daily_report(
    totals: GuildTotals,
    guilds_before: Option<usize>,
    shards: &[Option<usize>],
) -> Result<twilight_model::channel::message::embed::Embed> {
    let guilds_after = shards.iter().copied().sum::<Option<usize>>();
    if let (Some(before), Some(after)) = (guilds_before, guilds_after) {
        let minimum = before.min(after);
        ensure!(
            totals.guilds >= minimum,
            "Discord returned {} guilds but the gateway knows at least {minimum}",
            totals.guilds
        );
    }

    let active_shards = shards.iter().flatten().count();
    Ok(replies::embed(
        format!(
            "**Guilds:** {}\n**Total members (approx.):** {}\n**Active shards:** {active_shards}/{}",
            names::format_count(totals.guilds as u64),
            names::format_count(totals.members),
            shards.len(),
        ),
        0x57f287,
    ))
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

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    use serde_json::json;

    use super::*;

    #[test]
    fn midnight_in_paris_follows_summer_and_winter_time() {
        let utc = |month, day, hour| Utc.with_ymd_and_hms(2026, month, day, hour, 0, 0).unwrap();
        assert_eq!(next_midnight(utc(3, 28, 23)), utc(3, 29, 22));
        assert_eq!(next_midnight(utc(10, 24, 22)), utc(10, 25, 23));
    }

    #[tokio::test]
    async fn report_continues_after_short_pages_and_only_shows_totals() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/guilds", listener.local_addr().unwrap())).unwrap();
        let server = thread::spawn(move || {
            let first: Vec<_> = (1..GUILD_PAGE_SIZE)
                .map(|id| json!({ "id": id.to_string(), "approximate_member_count": 5, "name": "private" }))
                .collect();
            for (cursor, status, body) in [
                (0, "429 Too Many Requests", json!({"retry_after": 0})),
                (0, "200 OK", json!(first)),
                (
                    GUILD_PAGE_SIZE - 1,
                    "200 OK",
                    json!([
                        {
                            "id": GUILD_PAGE_SIZE.to_string(),
                            "approximate_member_count": 7,
                            "name": "also private"
                        },
                        {
                            "id": (GUILD_PAGE_SIZE + 1).to_string(),
                            "approximate_member_count": 8
                        }
                    ]),
                ),
                (GUILD_PAGE_SIZE + 1, "200 OK", json!([])),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(
                    line,
                    format!(
                        "GET /guilds?limit={GUILD_PAGE_SIZE}&with_counts=true&after={cursor} HTTP/1.1\r\n"
                    )
                );
                loop {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                let body = body.to_string();
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ).unwrap();
            }
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let totals = fetch_guild_totals(&client, &url).await.unwrap();
        server.join().unwrap();
        assert_eq!(
            totals,
            GuildTotals {
                guilds: 201,
                members: 1_010
            }
        );
        let report = daily_report(totals, Some(201), &[Some(130), None, Some(70)]).unwrap();
        assert_eq!(
            report.description.as_deref(),
            Some("**Guilds:** 201\n**Total members (approx.):** 1.010\n**Active shards:** 2/3")
        );
        assert!(report.author.is_none() && report.footer.is_none() && report.image.is_none());
    }

    #[test]
    fn report_rejects_rest_totals_below_the_connected_shards() {
        let totals = GuildTotals {
            guilds: 199,
            members: 165_733,
        };
        let report = daily_report(totals, Some(3200), &[Some(1600), Some(1600)]);
        assert!(
            report
                .unwrap_err()
                .to_string()
                .contains("gateway knows at least 3200")
        );
    }
}
