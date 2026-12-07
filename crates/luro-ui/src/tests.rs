//! Unit tests for `luro-ui`: RichText, i18n, VirtualGrid (1,000+ cards), ScreenRouter,
//! Accessibility/StreamerMode, and StorySequenceRunner.

use crate::*;

#[test]
fn rich_text_parses_bold_colors_inline_icons_and_keyword_tooltips() {
    let raw = "<b>Invocación:</b> inflige <color=#8C3143>6</color> <icon=damage> y otorga <kw=Shield> y <kw=Guard>.";
    let spans = parse_rich_text(raw);
    assert!(spans.iter().any(|s| matches!(s, RichSpan::Text { text, bold: true, .. } if text == "Invocación:")));
    assert!(spans.iter().any(|s| matches!(s, RichSpan::Text { text, color: Some([0x8C, 0x31, 0x43, 0xFF]), .. } if text == "6")));
    assert!(spans.iter().any(|s| matches!(s, RichSpan::Icon(InlineIcon::Damage))));
    assert!(spans.iter().any(|s| matches!(s, RichSpan::KeywordRef { keyword_id, tooltip_key, .. } if keyword_id == "Shield" && tooltip_key == "kw.Shield.tip")));
    assert!(spans.iter().any(|s| matches!(s, RichSpan::KeywordRef { keyword_id, .. } if keyword_id == "Guard")));
}

#[test]
fn i18n_switches_locales_interpolates_variables_and_roundtrips_json() {
    let mut i18n = I18nCatalog::with_default_ccg_keywords();
    i18n.insert("es", "combat.blast", "Inflige {dmg} de daño a {target}.");
    i18n.insert("en", "combat.blast", "Deal {dmg} damage to {target}.");
    i18n.insert("en", "only.en", "Fallback English");

    assert_eq!(i18n.t("kw.Guard.name"), "Guardia");
    assert_eq!(
        i18n.t_fmt("combat.blast", &[("dmg", "6"), ("target", "Aurelius")]),
        "Inflige 6 de daño a Aurelius."
    );
    // Falls back cleanly to fallback_locale ("en") when key missing in "es"
    assert_eq!(i18n.t("only.en"), "Fallback English");

    i18n.set_locale("en");
    assert_eq!(i18n.t("kw.Guard.name"), "Guard");

    let json = i18n.to_json_pretty().expect("json");
    let loaded = I18nCatalog::from_json(&json).expect("reload");
    assert_eq!(loaded, i18n);
}

#[test]
fn virtual_grid_handles_1200_cards_in_o1_and_filters_accurately() {
    let rows: Vec<CardCatalogRow> = (0..1200)
        .map(|i| CardCatalogRow {
            id: format!("card_{i:04}"),
            display_name: if i == 42 {
                "Aurelius, el Inmortal".into()
            } else {
                format!("Unidad #{i}")
            },
            description_plain: if i % 5 == 0 { "Guardia y Escudo".into() } else { "Ataque rápido".into() },
            faction: if i % 2 == 0 { "Celestial".into() } else { "Undead".into() },
            card_type: "Creature".into(),
            rarity: if i % 20 == 0 { "Legendary".into() } else { "Common".into() },
            expansion: "Core".into(),
            cost: (i % 10) as u32,
            attack: 3,
            health: 4,
            owned_copies: if i % 3 == 0 { 2 } else { 0 },
            max_copies: 2,
        })
        .collect();

    // Virtual window for 1,200 cards in 5 columns, scrolled down to 2,000 px on a 600 px viewport
    let win = VirtualGridWindow::compute(rows.len(), 5, 180.0, 2000.0, 600.0, 1);
    assert_eq!(win.total_rows, 240);
    assert!(win.end_index - win.start_index <= 40, "Must only materialize visible slice, got {}", win.end_index - win.start_index);
    assert!(win.top_spacer_px > 0.0 && win.bottom_spacer_px > 0.0);

    // Search + faction + owned filter
    let filter = CatalogFilter {
        search_text: "Aurelius".into(),
        faction: Some("Celestial".into()),
        owned_only: true,
        ..Default::default()
    };
    let hits = filter.apply(&rows);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "card_0042");
}

#[test]
fn screen_router_modals_and_declarative_screen_document_roundtrip() {
    let mut router = ScreenRouter::new(ScreenId::Splash);
    router.replace(ScreenId::MainMenu);
    router.push(ScreenId::DeckBuilder);
    router.open_modal(ModalSpec::Confirm {
        id: "delete_deck".into(),
        title_key: "ui.confirm".into(),
        body_key: "ui.confirm.delete".into(),
        confirm_action: "deck:delete".into(),
        destructive: true,
    });
    assert_eq!(router.current(), &ScreenId::DeckBuilder);
    assert_eq!(router.active_modals().len(), 1);

    // First Back closes modal, second Back pops DeckBuilder -> MainMenu!
    assert!(router.handle_back());
    assert!(router.active_modals().is_empty());
    assert_eq!(router.current(), &ScreenId::DeckBuilder);

    assert!(router.handle_back());
    assert_eq!(router.current(), &ScreenId::MainMenu);
    assert!(!router.can_go_back());

    let doc = UiScreenDocument {
        screen_id: ScreenId::MainMenu,
        version: 1,
        title_key: "ui.main.title".into(),
        nodes: vec![
            ScreenNode::Header {
                title_key: "ui.main.title".into(),
                subtitle_key: Some("ui.main.sub".into()),
                show_back_button: false,
            },
            ScreenNode::ActionButton {
                label_key: "ui.play".into(),
                action_id: "nav:mode_select".into(),
                primary: true,
            },
        ],
    };
    let ron = doc.to_ron_pretty().expect("ron");
    assert_eq!(UiScreenDocument::from_ron(&ron).expect("from ron"), doc);
}

#[test]
fn accessibility_colorblind_streamer_mode_and_story_dialogue_runner_work() {
    let mut a11y = AccessibilitySettings::default();
    assert_eq!(a11y.display_handle("ProPlayer99", "Soberano"), "ProPlayer99");
    a11y.streamer_mode = true;
    assert_eq!(a11y.display_handle("ProPlayer99", "Soberano"), "Soberano");

    let theme = GameUiTheme::dark_fantasy_obsidian();
    let normal = remap_color_for_accessibility(theme.danger, ColorblindMode::None);
    let protan = remap_color_for_accessibility(theme.danger, ColorblindMode::Protanopia);
    assert_ne!(normal, protan);

    let seq = StorySequence {
        sequence_id: "ch1_veil".into(),
        title_key: "story.ch1.title".into(),
        nodes: vec![
            DialogueNode {
                id: "n1".into(),
                speaker_name_key: "sov.aurelia".into(),
                speaker_faction: "Celestial".into(),
                portrait_asset: "portraits/aurelia.png".into(),
                text_key: "El Velo se ha roto.".into(),
                voice_cue_id: Some("vo_ch1_01".into()),
                cinematic_track_id: None,
                choices: vec![DialogueChoice {
                    label_key: "Responder con honor".into(),
                    next_node_id: Some("n2".into()),
                    flag_to_set: Some("oath_honor".into()),
                }],
                next_node_id: None,
            },
            DialogueNode {
                id: "n2".into(),
                speaker_name_key: "sov.malachar".into(),
                speaker_faction: "Undead".into(),
                portrait_asset: "portraits/malachar.png".into(),
                text_key: "Entonces la guerra comienza.".into(),
                voice_cue_id: None,
                cinematic_track_id: Some("veil_shatter".into()),
                choices: vec![],
                next_node_id: None,
            },
        ],
    };

    let mut runner = StorySequenceRunner::start(seq);
    runner.tick(0.1, 20, false);
    assert!(runner.visible_text("El Velo se ha roto.", false).len() < "El Velo se ha roto.".len());
    // Reduced motion reveals line instantaneously
    assert_eq!(runner.visible_text("El Velo se ha roto.", true), "El Velo se ha roto.");
    assert!(runner.choose(0));
    assert_eq!(runner.flags_set, vec!["oath_honor"]);
    assert_eq!(runner.current_node().unwrap().id, "n2");
    runner.advance("Entonces la guerra comienza.", true);
    assert!(runner.is_finished());
}
