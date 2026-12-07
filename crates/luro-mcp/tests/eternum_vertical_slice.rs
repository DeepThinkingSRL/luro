//! End-to-End Integration Test for Sprint v5.8: *Eternum: The War of Realms* Vertical Slice.
//!
//! Exercises ALL 8 sprints of Plan Maestro v5.0 together on real disk assets in
//! `examples/eternum_vertical_slice/`:
//! - `luro-rules`: 60-card catalog, 2 Sovereigns, 30-card decks, LURO1 DeckCodes, bit-for-bit Replay
//! - `luro-net` v2 (via `luro-runtime`): Authoritative 1v1 online match room, token auth, anti-spoof actor enforcement, reconnect deltas, delayed SpectatorView
//! - `luro-ui`: 4 declarative `UiScreenDocument` JSON screens + ES/EN `I18nCatalog`
//! - `luro-runtime::cdn_packs`: `.lpak` v3 `ContentManifestV3` + SHA-256 `CdnPackCache` sync & read
//! - `luro-mcp` + `luro-ai` + `luro-runtime`: AI QA Audit (`A+`) & 60-frame headless Smoke Test on `scenes/main.lscene`

use luro_mcp::McpServer;
use luro_rules::{
    CardCatalog, DeckList, MatchReplay, RuleCommand, RuleCommandEnvelope, RuleEngine, RulesetConfig,
};
use luro_runtime::{
    pack_modular_lpak_v3, AuthoritativeMatchServer, CdnPackCache, ClientWireMessage,
    ContentManifestV3, ContentPackKind, LiveMatchRoom, MatchRoomConfig, ServerWireMessage,
};
use luro_ui::{I18nCatalog, UiScreenDocument};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn slice_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples/eternum_vertical_slice")
}

#[test]
fn eternum_vertical_slice_e2e_rules_online_ui_cdn_and_smoke() {
    let root = slice_root();
    assert!(root.exists(), "Vertical slice folder missing: {}", root.display());

    // 1. Ruleset + 60-Card Catalog + 2 Sovereigns
    let ruleset: RulesetConfig =
        serde_json::from_str(&fs::read_to_string(root.join("rules/ruleset.json")).unwrap())
            .expect("valid ruleset.json");
    let catalog =
        CardCatalog::from_json(&fs::read_to_string(root.join("rules/catalog.json")).unwrap())
            .expect("valid 60-card catalog.json");
    assert_eq!(catalog.cards.len(), 60);
    assert_eq!(catalog.sovereigns.len(), 2);

    // 2. Starter 30-Card Decks + Shareable LURO1-... DeckCode Roundtrip
    let deck_cel: DeckList =
        serde_json::from_str(&fs::read_to_string(root.join("decks/celestial_dawn.json")).unwrap())
            .unwrap();
    let deck_leg: DeckList =
        serde_json::from_str(&fs::read_to_string(root.join("decks/legion_ashes.json")).unwrap())
            .unwrap();
    assert!(deck_cel.validate(&catalog, &ruleset).is_ok());
    assert!(deck_leg.validate(&catalog, &ruleset).is_ok());
    let cel_code = deck_cel.encode_deck_code().unwrap();
    assert!(cel_code.starts_with("LURO1-"));
    assert_eq!(DeckList::decode_deck_code(&cel_code).unwrap().cards, deck_cel.cards);

    // 3. Bit-for-Bit Deterministic Replay Verification
    let replay: MatchReplay = serde_json::from_str(
        &fs::read_to_string(root.join("replays/eternum_sample_match.json")).unwrap(),
    )
    .unwrap();
    let replayed = RuleEngine::replay_from_scratch(&replay, &catalog)
        .expect("Eternum sample replay must re-execute cleanly");
    assert_eq!(replayed.replay.events, replay.events);

    // 4. Online 1v1 Authoritative Match Server (Auth + Anti-Spoof + Reconnect + Delayed SpectatorView)
    let mut server = AuthoritativeMatchServer::new();
    let room = LiveMatchRoom::new(
        MatchRoomConfig {
            match_id: "eternum_live_01".into(),
            player_tokens: ["tok_aurelia".into(), "tok_malachar".into()],
            spectator_delay_secs: 30,
            reveal_hands_secret: Some("broadcast_secret".into()),
            max_commands_per_second: 10,
        },
        ruleset.clone(),
        catalog.clone(),
        202605,
        deck_cel.sovereign_id.clone(),
        deck_cel.cards.clone(),
        deck_leg.sovereign_id.clone(),
        deck_leg.cards.clone(),
    )
    .expect("create authoritative room");
    server.register_room(room);

    // Reject invalid session token
    let mut bad_sess = None;
    let bad_auth = server.handle_wire_message(
        &mut bad_sess,
        ClientWireMessage::Authenticate {
            session_token: "forged_token".into(),
            match_id: "eternum_live_01".into(),
        },
    );
    assert!(matches!(bad_auth[0], ServerWireMessage::CommandRejected { .. }));

    // Authenticate P0 (Aurelia) & P1 (Malachar)
    let mut p0_sess = None;
    let a0 = server.handle_wire_message(
        &mut p0_sess,
        ClientWireMessage::Authenticate {
            session_token: "tok_aurelia".into(),
            match_id: "eternum_live_01".into(),
        },
    );
    assert!(matches!(a0[0], ServerWireMessage::Authenticated { player: 0, .. }));

    let mut p1_sess = None;
    let a1 = server.handle_wire_message(
        &mut p1_sess,
        ClientWireMessage::Authenticate {
            session_token: "tok_malachar".into(),
            match_id: "eternum_live_01".into(),
        },
    );
    assert!(matches!(a1[0], ServerWireMessage::Authenticated { player: 1, .. }));

    // P0 submits Mulligan claiming actor=1 (spoof attempt); server strictly forces actor=0 from token!
    let m0 = server.handle_wire_message(
        &mut p0_sess,
        ClientWireMessage::SendCommand(RuleCommandEnvelope {
            command_id: "m0".into(),
            match_id: "eternum_live_01".into(),
            expected_state_version: Some(0),
            actor: 1, // spoofed! server overwrites to 0
            command: RuleCommand::SubmitMulligan {
                replace_instance_ids: vec![],
            },
        }),
    );
    assert!(matches!(m0[0], ServerWireMessage::EventsDelta { .. }));
    assert!(server.rooms["eternum_live_01"].engine.state.players[0].mulligan_done);
    assert!(!server.rooms["eternum_live_01"].engine.state.players[1].mulligan_done);

    // P1 submits Mulligan -> Match starts Turn 1
    let m1 = server.handle_wire_message(
        &mut p1_sess,
        ClientWireMessage::SendCommand(RuleCommandEnvelope {
            command_id: "m1".into(),
            match_id: "eternum_live_01".into(),
            expected_state_version: Some(1),
            actor: 1,
            command: RuleCommand::SubmitMulligan {
                replace_instance_ids: vec![],
            },
        }),
    );
    assert!(matches!(m1[0], ServerWireMessage::EventsDelta { .. }));

    // Reconnect P0 from event_seq=0 receives missed deltas cleanly
    let mut p0_reconn = None;
    let rec = server.handle_wire_message(
        &mut p0_reconn,
        ClientWireMessage::Reconnect {
            session_token: "tok_aurelia".into(),
            match_id: "eternum_live_01".into(),
            last_confirmed_event_seq: 0,
        },
    );
    assert!(matches!(rec[0], ServerWireMessage::Authenticated { player: 0, .. }));
    assert!(matches!(rec[1], ServerWireMessage::EventsDelta { .. }));

    // SpectatorView enforces 30s delay without leaking hands
    let (spec, delay) = server.rooms["eternum_live_01"].spectator_view(None);
    assert_eq!(spec.match_id, "eternum_live_01");
    assert_eq!(delay, 30);
    assert!(spec.revealed_hands.is_none());

    // 5. Declarative `luro-ui` Screens + ES/EN `I18nCatalog`
    for screen_file in ["main_menu.json", "deck_builder.json", "combat_board.json", "results.json"] {
        let doc = UiScreenDocument::from_json(
            &fs::read_to_string(root.join("ui/screens").join(screen_file)).unwrap(),
        )
        .expect("valid UiScreenDocument");
        assert!(!doc.nodes.is_empty());
    }
    let i18n = I18nCatalog::from_json(&fs::read_to_string(root.join("ui/i18n.json")).unwrap())
        .expect("valid I18nCatalog");
    assert_eq!(i18n.t("kw.Guard.name"), "Guardia");

    // 6. Modular `.lpak` v3 CDN Manifest & Verified `CdnPackCache` Sync (works on fresh CI clones too!)
    let disk_manifest = ContentManifestV3::from_json(
        &fs::read_to_string(root.join("packs/content_manifest.json")).unwrap(),
    )
    .expect("valid ContentManifestV3");
    assert_eq!(disk_manifest.packs.len(), 1);

    let cache_dir = std::env::temp_dir().join(format!("eternum_cdn_test_{}", uuid::Uuid::new_v4()));
    let temp_lpak = cache_dir.join("built_eternum_core_v1.lpak");
    let mut entries = BTreeMap::new();
    entries.insert("rules/ruleset.json".into(), fs::read(root.join("rules/ruleset.json")).unwrap());
    entries.insert("rules/catalog.json".into(), fs::read(root.join("rules/catalog.json")).unwrap());
    entries.insert("ui/i18n.json".into(), fs::read(root.join("ui/i18n.json")).unwrap());
    let packed_rec = pack_modular_lpak_v3(
        "eternum_core",
        ContentPackKind::CoreCatalog,
        1,
        "https://cdn.eternum.luro.gg/packs/eternum_core_v1.lpak",
        true,
        &entries,
        &temp_lpak,
    )
    .expect("pack_modular_lpak_v3");
    let lpak_bytes = fs::read(&temp_lpak).unwrap();
    let manifest = ContentManifestV3 {
        manifest_version: 1,
        ruleset_version: ruleset.ruleset_version,
        catalog_version: catalog.catalog_version,
        packs: vec![packed_rec],
    };

    let mut cache = CdnPackCache::open(cache_dir.join("cache")).unwrap();
    let sync = cache
        .sync_with_fetcher(&manifest, false, |_rec| Ok(lpak_bytes.clone()))
        .expect("CDN sync verifies SHA-256");
    assert_eq!(sync.downloaded, 1);
    let embedded_cat_bytes = cache
        .read_entry("eternum_core", 1, "rules/catalog.json")
        .expect("read catalog from verified .lpak v3");
    let embedded_cat = CardCatalog::from_json(&String::from_utf8(embedded_cat_bytes).unwrap()).unwrap();
    assert_eq!(embedded_cat.cards.len(), 60);
    let _ = fs::remove_dir_all(&cache_dir);

    // 7. Arena Scene QA Audit (A+) + 60-Frame Headless Smoke Test via `luro-mcp`
    let mut mcp = McpServer::new();
    let qa_res = mcp.call_tool(
        "luro_run_qa_and_smoke",
        &json!({
            "scene_path": root.join("scenes/main.lscene").to_string_lossy(),
            "frames": 60
        }),
    );
    assert_eq!(qa_res["isError"], false, "QA/Smoke failed: {qa_res}");
    let qa_json: Value =
        serde_json::from_str(qa_res["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(qa_json["qa_grade"], "A+");
    assert_eq!(qa_json["smoke_passed"], true);
}
