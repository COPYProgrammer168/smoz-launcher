use std::convert::TryFrom;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};

const CLIENT_ID: &str = "1579429653716926567";
const RETRY_DELAY: Duration = Duration::from_secs(15);

static PRESENCE_SENDER: OnceLock<Sender<Presence>> = OnceLock::new();

#[derive(Clone)]
struct Presence {
    details: String,
    state: String,
    start_timestamp: Option<i64>,
}

impl Presence {
    fn idle() -> Self {
        Self {
            details: "Using SMOZ Launcher".to_owned(),
            state: "Browsing games".to_owned(),
            start_timestamp: None,
        }
    }
}

pub fn start() {
    if PRESENCE_SENDER.get().is_some() {
        return;
    }

    let (sender, receiver) = mpsc::channel();
    if PRESENCE_SENDER.set(sender).is_err() {
        return;
    }

    if let Err(error) = thread::Builder::new()
        .name("discord-rich-presence".into())
        .spawn(move || run(receiver))
    {
        eprintln!("[discord-rpc] could not start worker thread: {error}");
    }
}

pub fn set_game(name: &str) -> Result<(), String> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("[discord-rpc] system clock is before UNIX epoch: {error}"))?;
    let start_timestamp = i64::try_from(timestamp.as_secs())
        .map_err(|error| format!("[discord-rpc] start timestamp is out of range: {error}"))?;

    send_presence(Presence {
        details: format!("Playing {name}"),
        state: "via SMOZ Launcher".to_owned(),
        start_timestamp: Some(start_timestamp),
    })
}

pub fn set_idle() -> Result<(), String> {
    send_presence(Presence::idle())
}

fn send_presence(presence: Presence) -> Result<(), String> {
    let sender = PRESENCE_SENDER
        .get()
        .ok_or_else(|| "[discord-rpc] worker thread has not started".to_owned())?;
    sender
        .send(presence)
        .map_err(|error| format!("[discord-rpc] worker thread is unavailable: {error}"))
}

fn run(receiver: Receiver<Presence>) {
    let mut presence = Presence::idle();

    loop {
        let mut client = match DiscordIpcClient::new(CLIENT_ID) {
            Ok(client) => client,
            Err(error) => {
                eprintln!("[discord-rpc] could not create IPC client: {error}");
                thread::sleep(RETRY_DELAY);
                continue;
            }
        };

        if let Err(error) = client.connect() {
            eprintln!("[discord-rpc] could not connect to Discord: {error}");
            thread::sleep(RETRY_DELAY);
            continue;
        }

        if let Err(error) = client.set_activity(build_activity(&presence)) {
            eprintln!("[discord-rpc] could not set Discord activity: {error}");
            thread::sleep(RETRY_DELAY);
            continue;
        }

        loop {
            match receiver.recv_timeout(RETRY_DELAY) {
                Ok(next_presence) => {
                    presence = next_presence;
                    if let Err(error) = client.set_activity(build_activity(&presence)) {
                        eprintln!("[discord-rpc] Discord IPC disconnected: {error}");
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Err(error) = client.set_activity(build_activity(&presence)) {
                        eprintln!("[discord-rpc] Discord IPC disconnected: {error}");
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }

        thread::sleep(RETRY_DELAY);
    }
}

fn build_activity(presence: &Presence) -> activity::Activity<'_> {
    let activity = activity::Activity::new()
        .details(&presence.details)
        .state(&presence.state)
        .assets(
            activity::Assets::new()
                .large_image("smozlauncher")
                .large_text("SMOZ Launcher"),
        );

    match presence.start_timestamp {
        Some(start_timestamp) => {
            activity.timestamps(activity::Timestamps::new().start(start_timestamp))
        }
        None => activity,
    }
}
