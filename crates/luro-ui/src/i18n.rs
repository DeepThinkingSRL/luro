//! Versioned localization (`i18n`) catalog with live locale switching and `{var}` interpolation.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Versioned multi-language string table (Eternum GDD Chapters 17.1 & UI-108).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct I18nCatalog {
    pub version: u32,
    pub active_locale: String,
    pub fallback_locale: String,
    /// `locale_code -> (key -> localized_template)`
    pub tables: BTreeMap<String, BTreeMap<String, String>>,
}

impl Default for I18nCatalog {
    fn default() -> Self {
        Self::new("es", "en")
    }
}

impl I18nCatalog {
    pub fn new(active_locale: impl Into<String>, fallback_locale: impl Into<String>) -> Self {
        Self {
            version: 1,
            active_locale: active_locale.into(),
            fallback_locale: fallback_locale.into(),
            tables: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, locale: &str, key: impl Into<String>, text: impl Into<String>) {
        self.tables
            .entry(locale.to_string())
            .or_default()
            .insert(key.into(), text.into());
    }

    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.active_locale = locale.into();
    }

    pub fn available_locales(&self) -> Vec<&str> {
        self.tables.keys().map(String::as_str).collect()
    }

    /// Resolves `key` in `active_locale`, falling back to `fallback_locale`, and finally to `key`.
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        if let Some(table) = self.tables.get(&self.active_locale) {
            if let Some(val) = table.get(key) {
                return val.as_str();
            }
        }
        if let Some(table) = self.tables.get(&self.fallback_locale) {
            if let Some(val) = table.get(key) {
                return val.as_str();
            }
        }
        key
    }

    /// Resolves `key` and substitutes `{name}` placeholders cleanly.
    pub fn t_fmt(&self, key: &str, vars: &[(&str, &str)]) -> String {
        let mut s = self.t(key).to_string();
        for &(k, v) in vars {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }

    /// Registers default bilingual (ES/EN) keyword names & tooltips for CCG / strategy games.
    pub fn with_default_ccg_keywords() -> Self {
        let mut c = Self::new("es", "en");
        let entries = [
            ("kw.Guard.name", "Guardia", "Guard"),
            ("kw.Guard.tip", "Los enemigos deben atacar primero a criaturas con Guardia.", "Enemies must attack creatures with Guard first."),
            ("kw.Shield.name", "Escudo", "Shield"),
            ("kw.Shield.tip", "Absorbe la siguiente instancia positiva de daño.", "Absorbs the next positive instance of damage."),
            ("kw.Stealth.name", "Sigilo", "Stealth"),
            ("kw.Stealth.tip", "No puede ser objetivo directo enemigo hasta atacar o revelarse.", "Cannot be directly targeted by enemies until it attacks or is revealed."),
            ("kw.Poison.name", "Veneno", "Poison"),
            ("kw.Poison.tip", "Destruye a cualquier criatura que reciba daño de combate de esta unidad.", "Destroys any creature damaged in combat by this unit."),
            ("kw.Drain.name", "Drenaje", "Drain"),
            ("kw.Drain.tip", "Cura a tu Soberano según el daño efectivo infligido.", "Heals your Sovereign equal to effective damage dealt."),
            ("kw.Reborn.name", "Renacer", "Reborn"),
            ("kw.Reborn.tip", "Regresa una vez al tablero con 1 de salud al morir.", "Returns to the board once with 1 health upon death."),
            ("kw.Reaction.name", "Reacción", "Reaction"),
            ("kw.Reaction.tip", "Puede jugarse durante el turno enemigo usando reserva de reacción.", "May be played during the enemy turn using reaction reserve."),
        ];
        for (k, es, en) in entries {
            c.insert("es", k, es);
            c.insert("en", k, en);
        }
        c
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        serde_json::from_str(raw).map_err(|e| e.to_string())
    }
}
