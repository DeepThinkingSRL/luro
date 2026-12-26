//! Offline models shipped with the engine. Geometry is only decoded on first use.
#[derive(Debug)]
pub struct Asset {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub keywords: &'static str,
    pub uri: &'static str,
    pub bytes: &'static [u8],
    pub recipe: &'static str,
}

impl Asset {
    pub fn character(&self) -> bool {
        self.category == "personajes"
    }

    pub fn matches(&self, query: &str) -> bool {
        let words = format!(
            "{} {} {} {} {}",
            self.id,
            self.name,
            self.category,
            self.keywords,
            if self.character() {
                "animado animated hero caminar correr atacar humanoide personaje"
            } else {
                "objeto prop"
            }
        );
        let clean = |s: &str| {
            s.to_lowercase()
                .replace('á', "a")
                .replace('é', "e")
                .replace('í', "i")
                .replace('ó', "o")
                .replace('ú', "u")
        };
        let text = clean(&words);
        clean(query)
            .split_whitespace()
            .all(|word| text.contains(word))
    }
}

macro_rules! asset {
    ($id:literal,$file:literal,$title:literal,$category:literal,$keywords:literal) => {
        Asset {
            id: $id,
            name: $title,
            category: $category,
            keywords: $keywords,
            uri: concat!("builtin://", $id),
            bytes: include_bytes!(concat!("../assets/", $file, ".glb")),
            recipe: include_str!(concat!("../assets/recipes/", $id, ".json")),
        }
    };
}

pub static ASSETS: &[Asset] = &[
    asset!(
        "kaze",
        "Kaze",
        "Kaze",
        "personajes",
        "samurái espada ninja sword"
    ),
    asset!(
        "sol",
        "sol",
        "Sol",
        "personajes",
        "caballero paladín escudo knight"
    ),
    asset!(
        "iris",
        "iris",
        "Iris",
        "personajes",
        "maga hechicera magic witch"
    ),
    asset!(
        "volt",
        "volt",
        "Volt",
        "personajes",
        "robot sci fi futurista"
    ),
    asset!(
        "brann",
        "brann",
        "Brann",
        "personajes",
        "vikingo hacha guerrero viking"
    ),
    asset!("yoru", "yoru", "Yoru", "personajes", "ninja sombra asesino"),
    asset!(
        "sage",
        "sage",
        "Sage",
        "personajes",
        "druida bosque elfo ranger"
    ),
    asset!(
        "campfire",
        "campfire",
        "Fogata",
        "campamento",
        "fuego campamento fire"
    ),
    asset!("tent", "tent", "Tienda", "campamento", "refugio carpa"),
    asset!("well", "well", "Pozo", "campamento", "agua pueblo"),
    asset!("fence", "fence", "Valla", "campamento", "madera cerca"),
    asset!("sign", "sign", "Señal", "campamento", "flecha camino"),
    asset!("bench", "bench", "Banco", "campamento", "asiento silla"),
    asset!("barrel", "barrel", "Barril", "campamento", "madera taberna"),
    asset!("cart", "cart", "Carreta", "campamento", "carro mercado"),
    asset!(
        "mushroom",
        "mushroom",
        "Seta",
        "naturaleza",
        "hongo mushroom"
    ),
    asset!("cactus", "cactus", "Cactus", "naturaleza", "desierto oasis"),
    asset!("lotus", "lotus", "Loto", "naturaleza", "flor agua"),
    asset!("oak", "oak", "Roble", "naturaleza", "árbol verde bosque"),
    asset!(
        "reed",
        "reed",
        "Juncos",
        "naturaleza",
        "caña humedal pantano"
    ),
    asset!("rouge", "rouge", "Arce", "naturaleza", "árbol otoño rojo"),
    asset!("pagoda", "pagoda", "Pagoda", "fantasia", "santuario templo"),
    asset!(
        "lantern",
        "lantern",
        "Farol",
        "fantasia",
        "lámpara luz japon"
    ),
    asset!("torii", "torii", "Torii", "fantasia", "arco puerta portal"),
    asset!(
        "obelisk",
        "obelisk",
        "Obelisco",
        "fantasia",
        "cristal mágico"
    ),
    asset!("pillar", "pillar", "Columna", "fantasia", "ruina templo"),
    asset!("brazier", "brazier", "Brasero", "fantasia", "fuego"),
    asset!("altar", "altar", "Altar", "fantasia", "piedra culto"),
    asset!("flag", "flag", "Estandarte", "fantasia", "bandera castillo"),
    asset!("potion", "potion", "Poción", "fantasia", "vial vida"),
    asset!("coin", "coin", "Moneda", "fantasia", "oro tesoro"),
    asset!("ore", "ore", "Mineral", "fantasia", "gema cristal mina"),
    asset!("drone", "drone", "Dron", "tecnologia", "robot nave"),
    asset!(
        "reactor",
        "reactor",
        "Reactor",
        "tecnologia",
        "energía plasma"
    ),
    asset!(
        "terminal",
        "terminal",
        "Terminal",
        "tecnologia",
        "consola ordenador"
    ),
    asset!("beacon", "beacon", "Baliza", "tecnologia", "luz neón"),
    asset!("pad", "pad", "Plataforma", "tecnologia", "aterrizaje base"),
    asset!(
        "barrier",
        "barrier",
        "Barrera",
        "tecnologia",
        "láser defensa"
    ),
    asset!("battery", "battery", "Batería", "tecnologia", "energía"),
];

/// Original cast for games and cinematic tracks. Separate from the fixed legacy rig library.
pub static HUMANOIDS: &[Asset] = &[
    asset!("mara", "mara", "Mara", "personajes", "humanoid humana mujer woman civilian civil drama thriller"),
    asset!("elias", "elias", "Elías", "personajes", "humanoid humano hombre man civilian civil drama suspense"),
    asset!("hollow", "hollow", "Hollow", "personajes", "humanoid espectro sombra ghost shadow horror terror supernatural"),
];

pub fn all() -> impl Iterator<Item = &'static Asset> {
    ASSETS.iter().chain(HUMANOIDS.iter())
}

#[cfg(test)]
mod humanoid_tests {
    use super::*;
    #[test]
    fn bundled_cast_is_playable_and_addressable() {
        let mut seen = std::collections::HashSet::new();
        for asset in all() {
            assert!(seen.insert(asset.id));
        }
        for item in HUMANOIDS {
            assert!(item.character() && item.matches("humanoid"));
            assert_eq!(get(item.id).unwrap().uri, item.uri);
            assert_eq!(get(item.uri).unwrap().id, item.id);
            let rig = crate::SkinnedAsset::load_character(item.uri).unwrap();
            for clip in ["Idle", "Walk", "Run"] {
                assert!(rig.clips.iter().any(|c| c.name == clip), "{}: {clip}", item.id);
            }
            for joint in ["Head", "Hand.L", "Hand.R", "Eye.L", "Eye.R", "Mouth"] {
                assert!(rig.bones.iter().any(|b| b.name == joint), "{}: {joint}", item.id);
            }
        }
    }
}

pub fn get(id: &str) -> Option<&'static Asset> {
    all().find(|a| a.id == id || a.uri == id)
}

#[cfg(test)]
mod label_tests {
    use super::*;
    #[test]
    fn elias_label_is_utf8_and_id_is_unchanged() {
        let elias = get("elias").expect("elias is in the public catalog");
        assert_eq!(elias.id, "elias");
        assert_eq!(elias.uri, "builtin://elias");
        assert_eq!(elias.name, "El\u{ed}as");
        assert_eq!(get("builtin://elias").map(|a| a.name), Some("El\u{ed}as"));
        assert!(all().any(|a| a.id == "elias" && a.name == "El\u{ed}as"));
        assert!(elias.matches("elias"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_models_are_embedded_and_ready_for_reuse() {
        let mut ids = std::collections::HashSet::new();
        for item in ASSETS {
            assert!(ids.insert(item.id));
            let asset = crate::load_gltf_asset(item.uri).unwrap();
            assert!(!asset.mesh.indices.is_empty());
            if item.character() {
                let rig = crate::SkinnedAsset::load_character(item.uri).unwrap();
                assert_eq!(rig.clips.len(), 12);
                assert_eq!(rig.bones.len(), 22);
                for name in ["Eye.L","Eye.R","Brow.L","Brow.R","Mouth"] {
                    assert!(rig.bones.iter().any(|b|b.name==name));
                }
            }
        }
        assert_eq!(
            ASSETS
                .iter()
                .filter(|a| a.matches("animado caminar"))
                .count(),
            7
        );
    }
}
