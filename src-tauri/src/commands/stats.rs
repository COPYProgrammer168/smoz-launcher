use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Timelike, Utc};
use serde::Serialize;
use tauri::State;

use crate::commands::games::COLUMNS as GAME_COLUMNS;
use crate::commands::sessions::{map_session, COLUMNS as SESSION_COLUMNS};
use crate::db;
use crate::db::models::Session;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStat {
    pub game_id: String,
    pub name: String,
    pub seconds: i64,
    pub sessions: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayStat {
    pub date: String,
    pub seconds: i64,
    pub sessions: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HourStat {
    pub hour: i32,
    pub seconds: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsSnapshot {
    pub range: String,
    pub total_seconds: i64,
    pub session_count: i64,
    pub active_days: i64,
    pub games_played: i64,
    pub per_game: Vec<GameStat>,
    pub per_day: Vec<DayStat>,
    pub hours: Vec<HourStat>,
    pub longest_session: Option<Session>,
    pub streak_days: i64,
}

#[tauri::command]
pub fn get_stats(range: String, state: State<'_, AppState>) -> Result<StatsSnapshot, String> {
    let conn = db::lock_mutex(&state.db)?;

    let mut game_stmt = conn
        .prepare(&format!("SELECT {GAME_COLUMNS} FROM games"))
        .map_err(|e| e.to_string())?;
    let games: Vec<(String, String)> = game_stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    let names: HashMap<String, String> = games.into_iter().collect();

    let mut session_stmt = conn
        .prepare(&format!("SELECT {SESSION_COLUMNS} FROM sessions"))
        .map_err(|e| e.to_string())?;
    let sessions: Vec<Session> = session_stmt
        .query_map([], map_session)
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    let days = match range.as_str() {
        "7d" => Some(7i64),
        "30d" => Some(30i64),
        _ => None,
    };
    let cutoff = days.map(|d| Utc::now() - Duration::days(d));

    let mut per_game: HashMap<String, (i64, i64)> = HashMap::new();
    let mut per_day: HashMap<String, (i64, i64)> = HashMap::new();
    let mut hours = [0i64; 24];
    let mut active_dates = HashSet::new();
    let mut longest: Option<&Session> = None;
    let mut total = 0i64;
    let mut count = 0i64;

    for session in &sessions {
        let started = match DateTime::parse_from_rfc3339(&session.started_at) {
            Ok(value) => value.with_timezone(&Utc),
            Err(_) => continue,
        };
        if let Some(cutoff) = cutoff {
            if started < cutoff {
                continue;
            }
        }

        let seconds = session.duration_seconds.max(0);
        total += seconds;
        count += 1;

        let entry = per_game.entry(session.game_id.clone()).or_insert((0, 0));
        entry.0 += seconds;
        entry.1 += 1;

        let date = started.format("%Y-%m-%d").to_string();
        let day = per_day.entry(date.clone()).or_insert((0, 0));
        day.0 += seconds;
        day.1 += 1;
        active_dates.insert(date);

        hours[started.hour() as usize] += seconds;

        if longest
            .map(|l| session.duration_seconds > l.duration_seconds)
            .unwrap_or(true)
        {
            longest = Some(session);
        }
    }

    let mut per_day: Vec<DayStat> = per_day
        .into_iter()
        .map(|(date, (seconds, sessions))| DayStat {
            date,
            seconds,
            sessions,
        })
        .collect();
    per_day.sort_by(|a, b| a.date.cmp(&b.date));

    if let Some(days) = days {
        let today = Utc::now().date_naive();
        let mut filled: Vec<DayStat> = Vec::new();
        for offset in (0..days).rev() {
            let date = (today - Duration::days(offset))
                .format("%Y-%m-%d")
                .to_string();
            let existing = per_day.iter().find(|d| d.date == date);
            filled.push(DayStat {
                date,
                seconds: existing.map(|d| d.seconds).unwrap_or(0),
                sessions: existing.map(|d| d.sessions).unwrap_or(0),
            });
        }
        per_day = filled;
    }

    let mut per_game: Vec<GameStat> = per_game
        .into_iter()
        .map(|(game_id, (seconds, sessions))| GameStat {
            name: names
                .get(&game_id)
                .cloned()
                .unwrap_or_else(|| "Unknown".into()),
            game_id,
            seconds,
            sessions,
        })
        .filter(|stat| stat.seconds > 0)
        .collect();
    per_game.sort_by(|a, b| b.seconds.cmp(&a.seconds));

    let hours: Vec<HourStat> = hours
        .into_iter()
        .enumerate()
        .map(|(hour, seconds)| HourStat {
            hour: hour as i32,
            seconds,
        })
        .collect();

    let mut streak = 0i64;
    let mut cursor = Utc::now().date_naive();
    if !active_dates.contains(&cursor.format("%Y-%m-%d").to_string()) {
        cursor -= Duration::days(1);
    }
    while active_dates.contains(&cursor.format("%Y-%m-%d").to_string()) {
        streak += 1;
        cursor -= Duration::days(1);
    }

    Ok(StatsSnapshot {
        range,
        total_seconds: total,
        session_count: count,
        active_days: active_dates.len() as i64,
        games_played: per_game.len() as i64,
        per_game,
        per_day,
        hours,
        longest_session: longest.cloned(),
        streak_days: streak,
    })
}
