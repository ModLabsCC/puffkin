//! Players for `benchmarks/servers.py`. They know only the protocol, so every server gets the same.
//!
//! `puffkin-bench-bots <port> <protocol> <view distance>` reads one command per line and answers
//! each with one line of JSON. All times are seconds since the program started.

mod bot;
mod wire;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::time::{sleep, timeout};

use bot::Bot;
use wire::Ids;

const JOIN_TIMEOUT: Duration = Duration::from_mins(3);
const POLL: Duration = Duration::from_millis(2);

struct Pool {
    ids: Ids,
    port: u16,
    view: i32,
    started: Instant,
    bots: Vec<Bot>,
}

#[tokio::main]
#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "the answers go to the benchmark"
)]
async fn main() {
    let arguments: Vec<i32> = std::env::args()
        .skip(1)
        .filter_map(|argument| argument.parse().ok())
        .collect();
    let (Some((port, view)), Some(ids)) = (
        match arguments[..] {
            [port, _, view] => u16::try_from(port).ok().zip(Some(view)),
            _ => None,
        },
        arguments.get(1).copied().and_then(Ids::of),
    ) else {
        eprintln!("puffkin-bench-bots <port> <777 or 779> <view distance>");
        std::process::exit(2);
    };
    let mut pool = Pool {
        ids,
        port,
        view,
        started: Instant::now(),
        bots: Vec::new(),
    };
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let answer = pool.run(&line).await;
        println!("{}", answer.unwrap_or_else(|error| json!({"error": error})));
    }
}

impl Pool {
    fn at(&self, moment: Instant) -> f64 {
        moment.duration_since(self.started).as_secs_f64()
    }

    async fn run(&mut self, line: &str) -> Result<Value, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |text: &str| text.parse::<u32>().map_err(|error| error.to_string());
        match words[..] {
            ["clock"] => Ok(json!({"clock": self.at(Instant::now())})),
            ["first", seconds] => {
                self.first(Duration::from_secs(number(seconds)?.into()))
                    .await
            }
            ["join", count, per_second] => self.join(number(count)?, number(per_second)?).await,
            ["walk", roam] => {
                let roam = number(roam)?;
                for bot in &self.bots {
                    bot.roam.store(roam, Relaxed);
                }
                Ok(json!({}))
            }
            ["reset"] => {
                for bot in &self.bots {
                    bot.seen().reset();
                }
                Ok(json!({"at": self.at(Instant::now())}))
            }
            ["stats"] => Ok(self.stats()),
            ["leave"] => {
                self.bots.clear();
                Ok(json!({}))
            }
            _ => Err(format!("There is no command {line:?}")),
        }
    }

    /// Tries to join a server that is still starting, until the player has its whole view.
    async fn first(&mut self, limit: Duration) -> Result<Value, String> {
        let deadline = Instant::now() + limit;
        let mut attempts = 0;
        let mut last = String::new();
        while Instant::now() < deadline {
            attempts += 1;
            match Bot::join(self.ids, self.port, 0, self.view).await {
                Ok(bot) => {
                    let joined = Instant::now();
                    loop {
                        let (near, complete, lost) = {
                            let seen = bot.seen();
                            (seen.near, seen.complete, seen.lost.clone())
                        };
                        if let Some(reason) = lost {
                            last = reason;
                            break;
                        }
                        if let (Some(near), Some(complete)) = (near, complete) {
                            self.bots.push(bot);
                            return Ok(json!({
                                "attempts": attempts,
                                "joined": self.at(joined),
                                "in_world": self.at(near),
                                "whole_view": self.at(complete),
                            }));
                        }
                        if Instant::now() >= deadline {
                            return Err("The view never got complete".to_owned());
                        }
                        sleep(POLL).await;
                    }
                }
                Err(error) => last = error,
            }
            sleep(POLL).await;
        }
        Err(format!("Could not join: {last}"))
    }

    async fn join(&mut self, count: u32, per_second: u32) -> Result<Value, String> {
        let from = self.bots.len();
        let start = Instant::now();
        let (ids, port, view) = (self.ids, self.port, self.view);
        let logins: Vec<_> = (0..count)
            .map(|offset| {
                let wait = Duration::from_secs_f64(f64::from(offset) / f64::from(per_second));
                tokio::spawn(async move {
                    sleep(wait).await;
                    Bot::join(ids, port, from + offset as usize, view).await
                })
            })
            .collect();
        let mut problems = Vec::new();
        for login in logins {
            match login.await {
                Ok(Ok(bot)) => self.bots.push(bot),
                Ok(Err(error)) => problems.push(error),
                Err(error) => problems.push(error.to_string()),
            }
        }
        let spawned = timeout(JOIN_TIMEOUT, async {
            while self.bots.iter().any(|bot| {
                let seen = bot.seen();
                seen.spawned.is_none() && seen.lost.is_none()
            }) {
                sleep(POLL).await;
            }
        });
        if spawned.await.is_err() {
            problems.push("Not everybody spawned".to_owned());
        }
        Ok(json!({"seconds": start.elapsed().as_secs_f64(), "problems": problems}))
    }

    fn stats(&self) -> Value {
        let mut chunks: HashSet<(i32, i32)> = HashSet::new();
        let mut complete: Vec<f64> = Vec::new();
        let mut lost = Vec::new();
        let (mut moves, mut teleports, mut packets, mut missing) = (0, 0, 0, 0);
        for bot in &self.bots {
            let seen = bot.seen();
            chunks.extend(&seen.received);
            complete.extend(seen.complete.map(|at| self.at(at)));
            lost.extend(seen.lost.clone());
            moves += seen.moves;
            teleports += seen.teleports;
            packets += seen.packets;
            missing += seen.missing(self.view);
        }
        let ticks: Vec<_> = self
            .bots
            .iter()
            .filter_map(|bot| tick_rate(&bot.seen().times))
            .collect();
        let first = self.bots.first().map(|bot| {
            let seen = bot.seen();
            let mut entities: HashMap<String, u32> = HashMap::new();
            for kind in seen.entities.values() {
                *entities.entry(kind.to_string()).or_default() += 1;
            }
            json!({
                "position": seen.position,
                "entities": entities,
                "appeared": seen.appeared.iter().map(|(kind, count)| (kind.to_string(), *count)).collect::<HashMap<_, _>>(),
                "explosions": seen.explosions.len(),
                "first_explosion": seen.explosions.first().map(|at| self.at(*at)),
                "last_explosion": seen.explosions.last().map(|at| self.at(*at)),
                "times": seen.times.iter().map(|(at, time)| (self.at(*at), *time)).collect::<Vec<_>>(),
            })
        });
        json!({
            "at": self.at(Instant::now()),
            "online": self.bots.len() - lost.len(),
            "lost": lost.into_iter().take(5).collect::<Vec<_>>(),
            "chunks": chunks.len(),
            "missing": missing,
            "last_complete": complete.into_iter().reduce(f64::max),
            "moves": moves,
            "teleports": teleports,
            "packets": packets,
            "tps": {
                "players": ticks.len(),
                "lowest": ticks.iter().copied().reduce(f64::min),
                "mean": (!ticks.is_empty()).then(|| ticks.iter().sum::<f64>() / ticks.len() as f64),
            },
            "first": first,
        })
    }
}

/// Ticks per second between the first and the last game time a player got.
fn tick_rate(times: &[(Instant, i64)]) -> Option<f64> {
    let ((from, first), (to, last)) = (times.first()?, times.last()?);
    let seconds = to.duration_since(*from).as_secs_f64();
    (seconds > 0.0).then(|| (last - first) as f64 / seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tick_rate_comes_from_the_game_time() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(tick_rate(&[(start, 100)]), None);
        let times = [(start, 100), (after(1), 120), (after(4), 160)];
        assert_eq!(tick_rate(&times), Some(15.0));
    }
}
