use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

use serde_json::{Value, json};

use crate::cache::CachedChannel;

use super::*;

const GUILD: u64 = 100000000000000001;
const CATEGORY: u64 = 100000000000000002;
const CURRENT: u64 = 100000000000000003;
const OTHER: u64 = 100000000000000004;
const BOT: u64 = 100000000000000005;
const USER: u64 = 100000000000000006;
const INTERACTION: u64 = 100000000000000007;
const APPLICATION: u64 = 100000000000000008;

#[test]
fn original_command_names_and_options_are_preserved() {
    let [about, create, rename] = definitions(false);
    assert_eq!(about.name, "about");
    assert_eq!(about.contexts, None);
    assert_eq!(create.name, "create-channel");
    assert_eq!(rename.name, "rename-channel");
    assert_eq!(create.contexts, Some(vec![InteractionContextType::Guild]));
    assert_eq!(
        create.default_member_permissions,
        Some(Permissions::MANAGE_CHANNELS)
    );
    assert_eq!(
        rename.default_member_permissions,
        create.default_member_permissions
    );
    assert_eq!(
        create
            .options
            .iter()
            .map(|option| option.name.as_str())
            .collect::<Vec<_>>(),
        ["channel_name", "channel_type", "category"]
    );
    assert_eq!(
        rename
            .options
            .iter()
            .map(|option| option.name.as_str())
            .collect::<Vec<_>>(),
        ["channel", "new_name"]
    );
    assert_eq!(create.options[2].autocomplete, Some(true));
    assert_eq!(rename.options[0].autocomplete, Some(true));
    assert!(
        definitions(true)
            .iter()
            .all(|command| command.contexts.is_none())
    );
}

#[tokio::test]
async fn creates_and_renames_channels_and_rejects_ids_from_other_guilds() {
    let (http, server) = mock_discord([
        (
            "POST",
            format!("/interactions/{INTERACTION}/fake-token/callback"),
            None,
        ),
        (
            "POST",
            format!("/guilds/{GUILD}/channels"),
            Some(channel(CURRENT, GUILD, 0, "𝖧ello-𝖯aris")),
        ),
        (
            "PATCH",
            format!("/webhooks/{APPLICATION}/fake-token/messages/@original"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/interactions/{INTERACTION}/fake-token/callback"),
            None,
        ),
        (
            "PATCH",
            format!("/channels/{CURRENT}"),
            Some(channel(CURRENT, GUILD, 0, "𝖭ew-𝖭ame")),
        ),
        (
            "PATCH",
            format!("/webhooks/{APPLICATION}/fake-token/messages/@original"),
            Some(json!({})),
        ),
        (
            "POST",
            format!("/interactions/{INTERACTION}/fake-token/callback"),
            None,
        ),
        (
            "GET",
            format!("/channels/{OTHER}"),
            Some(channel(OTHER, GUILD + 1, 0, "Another guild")),
        ),
        (
            "PATCH",
            format!("/webhooks/{APPLICATION}/fake-token/messages/@original"),
            Some(json!({})),
        ),
    ]);
    let category = channel(CATEGORY, GUILD, 4, "General");
    let mut current = channel(CURRENT, GUILD, 0, "𝖧ello-𝖯aris");
    current["parent_id"] = json!(CATEGORY.to_string());
    let channels = [category, current]
        .into_iter()
        .map(|value| {
            let channel: twilight_model::channel::Channel = serde_json::from_value(value).unwrap();
            (channel.id, CachedChannel::from(&channel))
        })
        .collect();
    let guild = GuildState {
        owner: Id::new(USER),
        roles: [(Id::new(GUILD), Permissions::MANAGE_CHANNELS)]
            .into_iter()
            .collect(),
        bot_roles: Some(vec![]),
        channels,
    };
    let guilds = RwLock::new([(Id::new(GUILD), Some(guild))].into_iter().collect());
    let mentions = CommandMentions {
        create: None,
        rename: None,
    };
    let create = interaction(CREATE, &[("channel_name", "Hello Paris")]);
    let rename = interaction(
        RENAME,
        &[("channel", "#HELLO PARIS"), ("new_name", "New Name")],
    );
    let foreign = interaction(
        RENAME,
        &[("channel", &OTHER.to_string()), ("new_name", "Other")],
    );

    for command in [create, rename, foreign] {
        handle(&http, &guilds, Id::new(BOT), &mentions, command)
            .await
            .unwrap();
    }

    let bodies = server.join().unwrap();
    let deferred = json!({ "type": 5, "data": { "flags": 64 } });
    assert_eq!(bodies[0], deferred);
    assert_eq!(bodies[3], deferred);
    assert_eq!(bodies[6], deferred);
    assert_eq!(
        bodies[1],
        json!({ "name": "𝖧ello-𝖯aris", "type": 0, "parent_id": CATEGORY.to_string() })
    );
    assert_eq!(bodies[4], json!({ "name": "𝖭ew-𝖭ame" }));
    assert!(
        bodies[8]["embeds"][0]["description"]
            .as_str()
            .unwrap()
            .contains(CHANNEL_NOT_FOUND)
    );
}

fn interaction(command: &str, options: &[(&str, &str)]) -> Interaction {
    let options: Vec<_> = options
        .iter()
        .map(|(name, value)| json!({ "type": 3, "name": name, "value": value }))
        .collect();
    serde_json::from_value(json!({
        "type": 2,
        "id": INTERACTION.to_string(),
        "application_id": APPLICATION.to_string(),
        "guild_id": GUILD.to_string(),
        "authorizing_integration_owners": { "0": GUILD.to_string() },
        "entitlements": [],
        "context": 0,
        "channel": channel(CURRENT, GUILD, 0, "original"),
        "token": "fake-token",
        "member": {
            "user": { "id": USER.to_string(), "username": "moderator", "discriminator": "0" },
            "roles": [],
            "flags": 0,
            "deaf": false,
            "mute": false,
        },
        "data": { "id": "1", "type": 1, "name": command, "options": options },
        "version": 1,
    }))
    .unwrap()
}

fn channel(id: u64, guild: u64, kind: u8, name: &str) -> Value {
    json!({ "id": id.to_string(), "guild_id": guild.to_string(), "type": kind, "name": name })
}

fn mock_discord<const N: usize>(
    requests: [(&'static str, String, Option<Value>); N],
) -> (Client, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::builder()
        .proxy(listener.local_addr().unwrap().to_string(), true)
        .ratelimiter(None)
        .timeout(Duration::from_secs(3))
        .build();
    let server = thread::spawn(move || {
        requests.into_iter().map(|(method, path, response)| {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let mut first_line = line.split_whitespace();
            assert_eq!(first_line.next(), Some(method));
            let route = first_line.next().unwrap().split('?').next().unwrap();
            assert_eq!(route.strip_prefix("/api/v10"), Some(path.as_str()));

            let mut length = 0;
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut bytes = vec![0; length];
            reader.read_exact(&mut bytes).unwrap();
            let sent = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
            let (status, body) = match response {
                Some(response) => ("200 OK", response.to_string()),
                None => ("204 No Content", String::new()),
            };
            write!(
                stream,
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ).unwrap();
            sent
        }).collect()
    });
    (client, server)
}
