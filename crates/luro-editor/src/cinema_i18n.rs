//! Localized copy for the editor's Cinema tools, built on the `luro-ui` catalog.
//!
//! Spanish is the default and English the fallback, as in `luro-ui`. Every user-facing
//! string of the Cinema tools comes from [`ENTRIES`]; refusals from
//! `luro_core::cinema_refs` are rendered through [`refusal_text`].

use luro_core::cinema_refs::{CinemaRef, Refusal};
use luro_ui::i18n::I18nCatalog;
use std::sync::{OnceLock, RwLock};

/// `(key, es, en)` for every Cinema editor string.
pub const ENTRIES: &[(&str, &str, &str)] = &[
    ("cinema.panel.title", "Cine: capas de actores", "Cinema: actor layers"),
    ("cinema.panel.empty", "No hay actores dirigidos en esta secuencia.", "This sequence has no directed actors."),
    ("cinema.panel.no_track", "Crea o abre una secuencia cinemática para ver sus capas.", "Create or open a cinematic sequence to see its layers."),
    ("cinema.locale", "Idioma", "Language"),
    ("cinema.locale.es", "Español", "Spanish"),
    ("cinema.locale.en", "Inglés", "English"),
    ("cinema.layers.summary", "{poses} poses · alcance {reach} · mirada {gaze} · cara {face} · visemas {visemes} · movimientos {motions} · apoyos {plants}", "{poses} poses · reach {reach} · gaze {gaze} · face {face} · visemes {visemes} · motions {motions} · plants {plants}"),
    ("cinema.layers.extra", "Secundario: {secondary} · Mechones: {strands} · Facial: {facial} · Terreno: {terrain}", "Secondary: {secondary} · Strands: {strands} · Facial: {facial} · Terrain: {terrain}"),
    ("cinema.yes", "sí", "yes"),
    ("cinema.no", "no", "no"),
    ("cinema.attachments.title", "Objetos llevados", "Worn items"),
    ("cinema.attachments.empty", "Ningún objeto sigue a un hueso.", "No item follows a bone."),
    ("cinema.attachment.row", "{item} en {actor} · hueso {bone}", "{item} on {actor} · bone {bone}"),
    ("cinema.attachment.missing", "Falta la entidad {name}", "Entity {name} is missing"),
    ("cinema.preview.here", "Previsualizar en el cursor", "Preview at cursor"),
    ("cinema.preview.stop", "Salir de la previsualización", "Exit preview"),
    ("cinema.preview.hint", "Muestra la pose compartida del renderizador en el tiempo de la línea de tiempo.", "Shows the renderer's shared pose at the timeline time."),
    ("cinema.bake.fps", "Muestras por segundo", "Samples per second"),
    ("cinema.bake.button", "Detectar apoyos de pies", "Detect foot plants"),
    ("cinema.bake.replace", "Reemplazar apoyos de pies", "Replace foot plants"),
    ("cinema.bake.hint", "Analiza una vez la pose sin corregir y guarda apoyos normales. No usa IA ni servicios externos.", "Analyses the uncorrected pose once and stores ordinary plants. Uses no AI or external service."),
    ("cinema.bake.replace_confirm", "Confirmar: reemplazar {n} apoyos de {actor}", "Confirm: replace {n} plants of {actor}"),
    ("cinema.bake.done", "{n} apoyos detectados para {actor}. Ctrl+Z lo deshace.", "{n} plants detected for {actor}. Ctrl+Z undoes it."),
    ("cinema.bake.not_actor", "{actor} no es un actor de la secuencia; añade una pose primero", "{actor} is not an actor of the sequence; add a pose first"),
    ("cinema.bake.exists", "{actor} ya tiene apoyos; usa «Reemplazar apoyos de pies» para sustituirlos", "{actor} already has foot plants; use \"Replace foot plants\" to substitute them"),
    ("cinema.bake.failed", "No se detectaron apoyos: {error}", "No plants detected: {error}"),
    ("cinema.actor.remove", "Quitar actor y sus capas", "Remove actor and its layers"),
    ("cinema.actor.remove_confirm", "Confirmar: quitar {actor} y {n} capas", "Confirm: remove {actor} and {n} layers"),
    ("cinema.actor.removed", "Quitado {actor} con sus capas: {refs}. Ctrl+Z lo deshace.", "Removed {actor} with its layers: {refs}. Ctrl+Z undoes it."),
    ("cinema.cancel", "Cancelar", "Cancel"),
    ("cinema.pose.remove", "Quitar", "Remove"),
    ("cinema.pose.remove_hint", "Quita esta pose. La última pose se protege mientras el actor tenga otras capas.", "Removes this pose. The last pose is kept while the actor has other layers."),
    ("cinema.rename.hint", "El cine usa este nombre. Pulsa Intro o Aplicar para renombrar todas sus referencias a la vez.", "Cinema uses this name. Press Enter or Apply to rename all of its references at once."),
    ("cinema.rename.apply", "Aplicar nombre", "Apply name"),
    ("cinema.rename.done", "Renombrado {old} a {new} ({n} referencias). Ctrl+Z lo deshace.", "Renamed {old} to {new} ({n} references). Ctrl+Z undoes it."),
    ("cinema.delete.title", "Eliminar con capas de cine", "Delete with cinema layers"),
    ("cinema.delete.body", "Se eliminarán {names} junto con: {refs}. Ctrl+Z lo deshace.", "{names} will be deleted together with: {refs}. Ctrl+Z undoes it."),
    ("cinema.delete.confirm", "Eliminar", "Delete"),
    ("cinema.delete.done", "Eliminada(s) {n} entidad(es). Ctrl+Z lo deshace.", "Deleted {n} entity(ies). Ctrl+Z undoes it."),
    ("cinema.refused", "No se aplicó: {reason}", "Not applied: {reason}"),
    ("cinema.refusal.empty", "el nombre no puede estar vacío", "the name cannot be empty"),
    ("cinema.refusal.name_taken", "el nombre {name} ya está en uso; elige otro", "the name {name} is already used; choose another"),
    ("cinema.refusal.shared", "{count} entidades se llaman {name} y el cine usa ese nombre; dales nombres únicos primero", "{count} entities are named {name} and cinema uses that name; give them unique names first"),
    ("cinema.refusal.blocked", "eliminar {name} rompería {refs}; quítalas o cambia su destino primero, o elimina también a sus dueños", "deleting {name} would break {refs}; remove or retarget them first, or delete their owners too"),
    ("cinema.refusal.last_pose", "{actor} necesita una pose mientras tenga {refs}; usa «Quitar actor y sus capas»", "{actor} needs a pose while it has {refs}; use \"Remove actor and its layers\""),
    ("cinema.refusal.no_pose", "{actor} no tiene la pose {index}", "{actor} has no pose {index}"),
    ("cinema.ref.poses", "poses de {owner}", "poses of {owner}"),
    ("cinema.ref.acting", "actuación de {owner}", "acting of {owner}"),
    ("cinema.ref.footing", "apoyos de {owner}", "footing of {owner}"),
    ("cinema.ref.secondary", "movimiento secundario de {owner}", "secondary motion of {owner}"),
    ("cinema.ref.strands", "mechones de {owner}", "strands of {owner}"),
    ("cinema.ref.facial", "capa facial de {owner}", "facial layer of {owner}"),
    ("cinema.ref.terrain", "terreno de {owner}", "terrain of {owner}"),
    ("cinema.ref.worn_item", "objeto llevado por {owner}", "item worn by {owner}"),
    ("cinema.ref.carrier", "portador de {owner}", "carrier of {owner}"),
    ("cinema.ref.reach_anchor", "alcance de {owner}", "reach of {owner}"),
    ("cinema.ref.pole_anchor", "polo de {owner}", "pole of {owner}"),
    ("cinema.ref.gaze_anchor", "mirada de {owner}", "gaze of {owner}"),
    ("cinema.undo.rename", "Renombrar entidad", "Rename entity"),
    ("cinema.undo.delete", "Eliminar entidades", "Delete entities"),
    ("cinema.undo.pose", "Quitar pose", "Remove pose"),
    ("cinema.undo.actor", "Quitar actor", "Remove actor"),
    ("cinema.undo.bake", "Detectar apoyos", "Detect plants"),
];

/// A fresh catalog with every Cinema string, active locale `locale`, fallback `en`.
pub fn catalog(locale: &str) -> I18nCatalog {
    let mut c = I18nCatalog::new(locale, "en");
    for (key, es, en) in ENTRIES {
        c.insert("es", *key, *es);
        c.insert("en", *key, *en);
    }
    c
}

fn shared() -> &'static RwLock<I18nCatalog> {
    static CATALOG: OnceLock<RwLock<I18nCatalog>> = OnceLock::new();
    CATALOG.get_or_init(|| RwLock::new(catalog("es")))
}

/// Active locale of the editor's Cinema tools.
pub fn locale() -> String {
    shared()
        .read()
        .map(|c| c.active_locale.clone())
        .unwrap_or_else(|_| "es".into())
}

pub fn set_locale(locale: &str) {
    if let Ok(mut c) = shared().write() {
        c.set_locale(locale);
    }
}

/// Localized text for `key` in the active locale.
pub fn tr(key: &str) -> String {
    tr_fmt(key, &[])
}

pub fn tr_fmt(key: &str, vars: &[(&str, &str)]) -> String {
    shared()
        .read()
        .map(|c| c.t_fmt(key, vars))
        .unwrap_or_else(|_| key.to_string())
}

/// One reference as readable text in `cat`.
pub fn ref_text_in(cat: &I18nCatalog, r: &CinemaRef) -> String {
    cat.t_fmt(
        &format!("cinema.ref.{}", r.kind.key()),
        &[("owner", &r.owner)],
    )
}

fn refs_text_in(cat: &I18nCatalog, refs: &[CinemaRef]) -> String {
    refs.iter()
        .map(|r| ref_text_in(cat, r))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A refusal as an actionable sentence in `cat`.
pub fn refusal_text_in(cat: &I18nCatalog, refusal: &Refusal) -> String {
    let reason = match refusal {
        Refusal::EmptyName => cat.t("cinema.refusal.empty").to_string(),
        Refusal::NameTaken { name } => cat.t_fmt("cinema.refusal.name_taken", &[("name", name)]),
        Refusal::SharedName { name, count } => cat.t_fmt(
            "cinema.refusal.shared",
            &[("name", name), ("count", &count.to_string())],
        ),
        Refusal::Blocked { name, refs } => cat.t_fmt(
            "cinema.refusal.blocked",
            &[("name", name), ("refs", &refs_text_in(cat, refs))],
        ),
        Refusal::LastPose { actor, refs } => cat.t_fmt(
            "cinema.refusal.last_pose",
            &[("actor", actor), ("refs", &refs_text_in(cat, refs))],
        ),
        Refusal::NoSuchPose { actor, index } => cat.t_fmt(
            "cinema.refusal.no_pose",
            &[("actor", actor), ("index", &index.to_string())],
        ),
    };
    cat.t_fmt("cinema.refused", &[("reason", &reason)])
}

/// [`refusal_text_in`] with the active locale.
pub fn refusal_text(refusal: &Refusal) -> String {
    shared()
        .read()
        .map(|c| refusal_text_in(&c, refusal))
        .unwrap_or_else(|_| refusal.to_string())
}

/// References as readable text with the active locale.
pub fn refs_text(refs: &[CinemaRef]) -> String {
    shared()
        .read()
        .map(|c| refs_text_in(&c, refs))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::cinema_refs::RefKind;

    #[test]
    fn every_key_is_unique_and_translated_in_both_locales() {
        let mut seen = std::collections::HashSet::new();
        for (key, es, en) in ENTRIES {
            assert!(seen.insert(*key), "duplicate {key}");
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "{key}");
        }
        let es = catalog("es");
        let en = catalog("en");
        assert_eq!(es.t("cinema.cancel"), "Cancelar");
        assert_eq!(en.t("cinema.cancel"), "Cancel");
    }

    #[test]
    fn every_reference_kind_and_refusal_is_localized() {
        let kinds = [
            RefKind::Poses,
            RefKind::Acting,
            RefKind::Footing,
            RefKind::Secondary,
            RefKind::Strands,
            RefKind::Facial,
            RefKind::Terrain,
            RefKind::WornItem,
            RefKind::Carrier,
            RefKind::ReachAnchor,
            RefKind::PoleAnchor,
            RefKind::GazeAnchor,
        ];
        for locale in ["es", "en"] {
            let cat = catalog(locale);
            for kind in kinds {
                let text = ref_text_in(
                    &cat,
                    &CinemaRef {
                        kind,
                        owner: "Mara".into(),
                    },
                );
                assert!(
                    text.contains("Mara") && !text.starts_with("cinema."),
                    "{text}"
                );
            }
            let r = vec![CinemaRef {
                kind: RefKind::GazeAnchor,
                owner: "Mara".into(),
            }];
            for refusal in [
                Refusal::EmptyName,
                Refusal::NameTaken {
                    name: "Elias".into(),
                },
                Refusal::SharedName {
                    name: "Mara".into(),
                    count: 2,
                },
                Refusal::Blocked {
                    name: "Elias".into(),
                    refs: r.clone(),
                },
                Refusal::LastPose {
                    actor: "Mara".into(),
                    refs: r.clone(),
                },
                Refusal::NoSuchPose {
                    actor: "Mara".into(),
                    index: 3,
                },
            ] {
                let text = refusal_text_in(&cat, &refusal);
                assert!(
                    !text.contains("cinema.") && !text.contains('{'),
                    "{locale}: {text}"
                );
            }
        }
    }
}
