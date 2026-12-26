use std::{collections::HashMap, str::FromStr, time::Duration};

use base64::prelude::*;

use super::Game;

/// How long to wait for the latest keys before going on with the shipped ones.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5);

/// How many bytes every dispatch key has.
const KEY_LEN: usize = 4096;

/// A game's dispatch keys with what each belongs to: a version for HSR and GI, a
/// region gateway for ZZZ. The latest are at the end.
#[derive(Debug, Clone, PartialEq)]
pub struct Keys(Vec<(String, Vec<u8>)>);

impl Keys {
    /// The keys this exporter was built with.
    pub fn shipped(game: Game) -> anyhow::Result<Self> {
        Self::parse(match game {
            Game::Hsr => include_bytes!("../../keys/hsr.json"),
            Game::Gi => include_bytes!("../../keys/gi.json"),
            Game::Zzz => include_bytes!("../../keys/zzz.json"),
        })
    }

    /// The shipped keys and those in the repository, which gets the keys of new game
    /// versions without a release. Without internet, it's only the shipped ones.
    pub fn latest(game: Game) -> anyhow::Result<Self> {
        let file = match game {
            Game::Hsr => "hsr.json",
            Game::Gi => "gi.json",
            Game::Zzz => "zzz.json",
        };
        Self::shipped_and_from(
            game,
            &format!(
                "https://raw.githubusercontent.com/juliuskreutz/stardb-exporter/master/keys/{file}"
            ),
        )
    }

    pub(super) fn shipped_and_from(game: Game, url: &str) -> anyhow::Result<Self> {
        let mut keys = Self::shipped(game)?;
        match Self::download(url) {
            Ok(downloaded) => {
                let added = keys.add(downloaded);
                tracing::info!("Downloaded the latest keys, {added} of them new");
            }
            Err(e) => tracing::warn!("Using only the shipped keys, couldn't download {url}: {e}"),
        }
        Ok(keys)
    }

    fn download(url: &str) -> anyhow::Result<Self> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(DOWNLOAD_TIMEOUT))
            .build()
            .into();
        Self::parse(&agent.get(url).call()?.into_body().read_to_vec()?)
    }

    fn parse(json: &[u8]) -> anyhow::Result<Self> {
        let keys: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(json)?;

        keys.into_iter()
            .map(|(name, key)| {
                let key = BASE64_STANDARD.decode(key.as_str().unwrap_or_default())?;
                anyhow::ensure!(key.len() == KEY_LEN, "the key for {name} is malformed");
                Ok((name, key))
            })
            .collect::<anyhow::Result<_>>()
            .map(Self)
    }

    /// Add the keys that aren't in here yet, and return how many that were.
    fn add(&mut self, other: Self) -> usize {
        let before = self.0.len();
        for key in other.0 {
            if !self.0.contains(&key) {
                self.0.push(key);
            }
        }
        self.0.len() - before
    }

    /// The keys by version. Of several for the same one, the latest counts.
    pub fn by_version<V: FromStr + Eq + std::hash::Hash>(&self) -> HashMap<V, Vec<u8>> {
        self.0
            .iter()
            .filter_map(|(version, key)| Some((version.parse().ok()?, key.clone())))
            .collect()
    }

    /// The keys without what they belong to, for testing each against the traffic.
    pub fn in_order(&self) -> Vec<Vec<u8>> {
        self.0.iter().map(|(_, key)| key.clone()).collect()
    }
}
