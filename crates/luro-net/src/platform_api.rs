//! Typed HTTPS REST client (`/api/v1/...`) for connecting Luro games to any external
//! Live-Ops platform backend (.NET, Rust, Go, or Node — Eternum GDD Chapter 20).

use luro_rules::{CardCatalog, DeckList, MatchReplay};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerProfileDto {
    pub player_id: String,
    pub display_name: String,
    pub level: u32,
    pub rank_tier: String,
    pub gold: u64,
    pub essence: u64,
    pub crystals: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchmakingTicketDto {
    pub ticket_id: String,
    pub status: String,
    pub match_id: Option<String>,
    pub ws_endpoint: Option<String>,
    pub session_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentManifestDto {
    pub manifest_version: u32,
    pub ruleset_version: u32,
    pub catalog_version: u32,
    pub packs: Vec<RemotePackEntryDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePackEntryDto {
    pub pack_id: String,
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseRequestDto {
    pub product_id: String,
    pub platform: String,
    pub receipt_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseResultDto {
    pub transaction_id: String,
    pub status: String,
}

/// Versioned HTTPS REST client with Bearer token auth and `X-Idempotency-Key` support.
#[derive(Debug, Clone)]
pub struct PlatformApiClient {
    pub base_url: String,
    pub bearer_token: Option<String>,
    pub timeout_secs: u64,
}

impl PlatformApiClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            bearer_token: None,
            timeout_secs: 10,
        }
    }

    pub fn with_bearer_token(mut self, token: impl Into<String>) -> Self {
        self.bearer_token = Some(token.into());
        self
    }

    pub fn endpoint_url(&self, path: &str) -> String {
        format!("{}/{}", self.base_url, path.trim_start_matches('/'))
    }

    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(self.timeout_secs))
            .build()
    }

    fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T, String> {
        let mut req = self.agent().get(&self.endpoint_url(path));
        if let Some(tok) = &self.bearer_token {
            req = req.set("Authorization", &format!("Bearer {tok}"));
        }
        let resp = req.call().map_err(|e| format!("HTTP GET {path} failed: {e}"))?;
        resp.into_json::<T>()
            .map_err(|e| format!("JSON decode failed on {path}: {e}"))
    }

    fn post_json<B: Serialize, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
        idempotency_key: Option<&str>,
    ) -> Result<T, String> {
        let mut req = self.agent().post(&self.endpoint_url(path));
        if let Some(tok) = &self.bearer_token {
            req = req.set("Authorization", &format!("Bearer {tok}"));
        }
        if let Some(key) = idempotency_key {
            req = req.set("X-Idempotency-Key", key);
        }
        let resp = req
            .send_json(body)
            .map_err(|e| format!("HTTP POST {path} failed: {e}"))?;
        resp.into_json::<T>()
            .map_err(|e| format!("JSON decode failed on {path}: {e}"))
    }

    // --- Versioned `/api/v1/...` Contracts (Eternum GDD Chapter 20) ---

    pub fn get_profile(&self) -> Result<PlayerProfileDto, String> {
        self.get_json("/api/v1/profile")
    }

    pub fn get_card_catalog(&self) -> Result<CardCatalog, String> {
        self.get_json("/api/v1/cards")
    }

    pub fn get_decks(&self) -> Result<Vec<DeckList>, String> {
        self.get_json("/api/v1/decks")
    }

    pub fn create_deck(&self, deck: &DeckList, idempotency_key: &str) -> Result<DeckList, String> {
        self.post_json("/api/v1/decks", deck, Some(idempotency_key))
    }

    pub fn enqueue_matchmaking(
        &self,
        mode: &str,
        deck_id: &str,
    ) -> Result<MatchmakingTicketDto, String> {
        let body = serde_json::json!({ "mode": mode, "deckId": deck_id });
        self.post_json("/api/v1/matchmaking/queue", &body, None)
    }

    pub fn get_match_replay(&self, match_id: &str) -> Result<MatchReplay, String> {
        self.get_json(&format!("/api/v1/matches/{match_id}/replay"))
    }

    pub fn start_purchase(
        &self,
        purchase: &PurchaseRequestDto,
        idempotency_key: &str,
    ) -> Result<PurchaseResultDto, String> {
        self.post_json("/api/v1/store/purchases", purchase, Some(idempotency_key))
    }

    pub fn get_content_manifest(&self) -> Result<ContentManifestDto, String> {
        self.get_json("/api/v1/content/manifest")
    }
}
