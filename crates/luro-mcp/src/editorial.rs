//! Opt-in deterministic editorial planner for the `director` input (Cinema 40).
//!
//! `director.editorial` takes supplied timing only (dialogue lines, intentional silences,
//! action and prop transfer beats, a tension curve and protected ranges) and plans actual
//! cuts and shot choices. The plan is compiled to ordinary Cinema 36 to 38 beats and then
//! through the normal film director into camera keys, cuts, rail and lens, so playback
//! needs nothing from this module. Choices are deterministic and explained:
//!
//! - lines (and listed protected ranges) are never cut inside; silences are held;
//! - cuts prefer motivation: dialogue turns, reactions after lines, cuts on action, an
//!   insert on a transferred prop, and a reveal at the start of a reveal silence;
//! - the preferred shot length shrinks from `max_shot` towards `min_shot` as tension
//!   rises, and every shot lasts at least `min_shot`; shots that must exceed `max_shot`
//!   (a long protected line, a long silence) are kept and explained.
//!
//! No audio is generated or analysed; timing comes from the caller.
use crate::film::{Beat, Insert, Intent};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Preferred longest shot when `max_shot` is omitted, seconds.
pub const DEFAULT_MAX_SHOT: f32 = 6.;
/// Tension used when no curve is given.
pub const DEFAULT_TENSION: f32 = 0.35;
/// Tension at or above which a speaking shot becomes a tightening single.
pub const TENSE: f32 = 0.65;
const TOL: f32 = 1e-3;
const MAX_ITEMS: usize = 512;

/// One timed line of supplied dialogue (no audio is read or generated).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub speaker: String,
    pub start: f32,
    pub end: f32,
    /// Who the line is addressed to; defaults to the other cast member.
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub text: String,
}

/// An intentional silence: never cut inside. With `reveal`, cut to that actor at its start.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Silence {
    pub start: f32,
    pub end: f32,
    #[serde(default)]
    pub reveal: Option<String>,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    /// A visible movement: prefer a cut on it.
    #[default]
    Action,
    /// A prop passes from `actor` to `to` at `time`: prefer an insert on the prop.
    Transfer,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionBeat {
    pub time: f32,
    pub actor: String,
    #[serde(default)]
    pub kind: ActionKind,
    #[serde(default)]
    pub prop: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensionKey {
    pub time: f32,
    pub value: f32,
}

/// A range that must not be cut inside.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Protected {
    pub start: f32,
    pub end: f32,
    #[serde(default)]
    pub reason: String,
}

fn yes() -> bool {
    true
}

/// Supplied editorial timing for `director.editorial`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Editorial {
    /// One or two actors; defaults to the speakers and action actors in order of appearance.
    #[serde(default)]
    pub cast: Vec<String>,
    #[serde(default)]
    pub dialogue: Vec<Line>,
    #[serde(default)]
    pub silences: Vec<Silence>,
    #[serde(default)]
    pub actions: Vec<ActionBeat>,
    #[serde(default)]
    pub tension: Vec<TensionKey>,
    #[serde(default)]
    pub protected: Vec<Protected>,
    /// Shortest shot; defaults to the director's `min_shot` and may not be shorter.
    #[serde(default)]
    pub min_shot: Option<f32>,
    /// Preferred longest shot (default 6 s); exceeded only when explained.
    #[serde(default)]
    pub max_shot: Option<f32>,
    /// Never cut inside a line (default true).
    #[serde(default = "yes")]
    pub protect_lines: bool,
    /// Open on a wide master (default true).
    #[serde(default = "yes")]
    pub establish: bool,
}

/// Why a shot starts where it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Motive {
    Start,
    DialogueTurn,
    Phrase,
    Reaction,
    CutOnAction,
    TransferInsert,
    BackFromInsert,
    Reveal,
    AfterPause,
    Pacing,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlannedShot {
    pub start: f32,
    pub end: f32,
    pub intent: Intent,
    pub primary: String,
    pub secondary: Option<String>,
    pub insert: Option<String>,
    pub motivation: Motive,
    pub tension: f32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Note {
    pub time: f32,
    pub reason: String,
}

/// A planned edit: beats to compile plus the explanation of every choice.
#[derive(Debug, Clone)]
pub struct Plan {
    pub beats: Vec<Beat>,
    pub shots: Vec<PlannedShot>,
    pub cuts: Vec<f32>,
    /// Motivated cut points that were not used, with the reason.
    pub rejected: Vec<Note>,
    /// Constraints that could not be met and why (e.g. a protected line longer than max_shot).
    pub exceeded: Vec<String>,
    pub min_shot: f32,
    pub max_shot: f32,
}

/// Known limits reported with every editorial plan.
pub const LIMITS: &[&str] = &[
    "Timing is only what the caller supplies (lines, silences, beats, tension); no audio is generated, read or analysed.",
    "Overlapping lines are not supported; one speaker at a time.",
    "Shot choices are the film director's framings (master, over the shoulder, singles, action, insert); camera placement, occlusion and focus follow the normal beats pipeline.",
    "Consecutive shots with the same framing are varied or merged so that every planned cut is a real cut; compiled_cuts reports what the director produced.",
];

/// Priority of a motivated cut; higher wins when two would be closer than `min_shot`.
fn prio(m: Motive) -> u8 {
    match m {
        Motive::Reveal => 9,
        Motive::TransferInsert => 8,
        Motive::BackFromInsert | Motive::DialogueTurn => 7,
        Motive::CutOnAction => 6,
        Motive::Reaction => 5,
        Motive::AfterPause => 4,
        Motive::Start => 3,
        Motive::Phrase => 2,
        Motive::Pacing => 1,
    }
}

#[derive(Debug, Clone)]
struct Cand {
    time: f32,
    /// Inserts also need their end cut, back to this actor.
    back: Option<(f32, String)>,
    motive: Motive,
    primary: String,
    intent: Intent,
    insert: Option<String>,
    why: String,
}

struct Ctx<'a> {
    lines: &'a [Line],
    forbidden: Vec<(f32, f32, String)>,
    tension: &'a [TensionKey],
    min: f32,
    max: f32,
}

impl Ctx<'_> {
    /// The protected range a cut at `t` would fall inside, if any.
    fn blocker(&self, t: f32) -> Option<&str> {
        self.forbidden
            .iter()
            .find(|(a, b, _)| t > a + TOL && t < b - TOL)
            .map(|f| f.2.as_str())
    }
    fn tension(&self, t: f32) -> f32 {
        let k = self.tension;
        if k.is_empty() {
            return DEFAULT_TENSION;
        }
        let i = k.partition_point(|x| x.time <= t);
        if i == 0 {
            return k[0].value;
        }
        if i == k.len() {
            return k[i - 1].value;
        }
        let (a, b) = (k[i - 1], k[i]);
        a.value + (b.value - a.value) * ((t - a.time) / (b.time - a.time))
    }
    /// Preferred shot length at `t`: `max_shot` when calm down to `min_shot` at full tension.
    fn pref(&self, t: f32) -> f32 {
        self.max - (self.max - self.min) * self.tension(t)
    }
    fn speaker_in(&self, a: f32, b: f32) -> Option<&str> {
        self.lines
            .iter()
            .find(|l| l.start < b - TOL && l.end > a + TOL)
            .map(|l| l.speaker.as_str())
    }
    fn talk(&self, t: f32) -> Intent {
        if self.tension(t) >= TENSE {
            Intent::Tension
        } else {
            Intent::Dialogue
        }
    }
    /// Pacing cuts inside `a..b` following the preferred length, at allowed points only.
    fn split(&self, a: f32, b: f32) -> Vec<f32> {
        let mut out = Vec::new();
        let mut t = a;
        loop {
            let l = self.pref(t + 0.5 * self.pref(t));
            if b - t <= l + TOL {
                break;
            }
            let mut want = t + l;
            if b - want < self.min {
                want = (t + b) * 0.5;
            }
            let (lo, hi) = (t + self.min, b - self.min);
            if lo > hi + TOL {
                break;
            }
            let found = (0..=2400)
                .flat_map(|k| {
                    let d = k as f32 * 0.05;
                    [want - d, want + d]
                })
                .map(|x| (x * 1000.).round() / 1000.)
                .take_while(|x| (*x - want).abs() <= (b - a) + 1.)
                .find(|x| *x >= lo - TOL && *x <= hi + TOL && self.blocker(*x).is_none());
            match found {
                Some(x) if x > t + TOL => {
                    out.push(x);
                    t = x;
                }
                _ => break,
            }
        }
        out
    }
}

/// Framing class the film director gives a shot; equal neighbours would merge into one shot.
fn frame_key(s: &PlannedShot) -> (u8, String) {
    if let Some(p) = &s.insert {
        return (4, p.clone());
    }
    match s.intent {
        Intent::Establish => (0, String::new()),
        Intent::Dialogue if s.secondary.is_some() => (1, s.primary.clone()),
        Intent::Action => (3, s.primary.clone()),
        _ => (2, s.primary.clone()),
    }
}

/// Validates `ed` against a take of `duration` seconds and plans the edit.
pub fn plan(ed: &Editorial, duration: f32, director_min: f32) -> Result<Plan, String> {
    let fin = |v: f32| v.is_finite();
    if !fin(duration) || duration <= 0. {
        return Err("editorial needs a finite director duration".into());
    }
    let min = ed.min_shot.unwrap_or(director_min);
    if !fin(min) || !(0.5..=10.).contains(&min) || min < director_min - 1e-4 {
        return Err(
            "editorial min_shot must be 0.5 to 10 s and not shorter than the director's min_shot"
                .into(),
        );
    }
    let max = ed.max_shot.unwrap_or(DEFAULT_MAX_SHOT.max(min));
    if !fin(max) || !(0.5..=60.).contains(&max) || max < min {
        return Err("editorial max_shot must be 0.5 to 60 s and at least min_shot".into());
    }
    if duration < min {
        return Err("editorial: the take is shorter than min_shot".into());
    }
    if [
        ed.dialogue.len(),
        ed.silences.len(),
        ed.actions.len(),
        ed.tension.len(),
        ed.protected.len(),
    ]
    .iter()
    .any(|n| *n > MAX_ITEMS)
    {
        return Err(format!(
            "editorial accepts up to {MAX_ITEMS} items per list"
        ));
    }
    let mut cast = ed.cast.clone();
    if cast.is_empty() {
        for n in ed
            .dialogue
            .iter()
            .map(|l| &l.speaker)
            .chain(ed.actions.iter().map(|a| &a.actor))
        {
            if !cast.contains(n) {
                cast.push(n.clone());
            }
        }
    }
    if cast.is_empty()
        || cast.len() > 2
        || (cast.len() == 2 && cast[0] == cast[1])
        || cast.iter().any(|c| c.is_empty())
    {
        return Err("editorial needs a cast of one or two different actors".into());
    }
    let in_cast = |n: &str| cast.iter().any(|c| c == n);
    let other = |n: &str| cast.iter().find(|c| *c != n).cloned();
    let range_ok =
        |a: f32, b: f32| fin(a) && fin(b) && a >= 0. && b > a + TOL && b <= duration + 1e-4;
    let mut lines = ed.dialogue.clone();
    for l in &lines {
        if !range_ok(l.start, l.end) {
            return Err(format!(
                "editorial line of {} needs finite 0 <= start < end <= duration",
                l.speaker
            ));
        }
        if !in_cast(&l.speaker)
            || l.to
                .as_deref()
                .is_some_and(|t| !in_cast(t) || t == l.speaker)
        {
            return Err(format!(
                "editorial line of {}: speaker and to must be different cast members",
                l.speaker
            ));
        }
        if l.text.chars().count() > 500 {
            return Err("editorial line text is limited to 500 characters".into());
        }
    }
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    for w in lines.windows(2) {
        if w[1].start < w[0].end - TOL {
            return Err(format!(
                "editorial lines overlap at {:.2} s ({} and {}); one speaker at a time",
                w[1].start, w[0].speaker, w[1].speaker
            ));
        }
    }
    for s in &ed.silences {
        if !range_ok(s.start, s.end) || s.note.chars().count() > 200 {
            return Err("editorial silence needs finite 0 <= start < end <= duration".into());
        }
        if s.reveal.as_deref().is_some_and(|r| !in_cast(r)) {
            return Err("editorial silence reveal must be a cast member".into());
        }
        if let Some(l) = lines
            .iter()
            .find(|l| l.start < s.end - TOL && l.end > s.start + TOL)
        {
            return Err(format!(
                "editorial silence {:.2}-{:.2} s overlaps the line of {} at {:.2}-{:.2} s",
                s.start, s.end, l.speaker, l.start, l.end
            ));
        }
    }
    let mut last = -1f32;
    for k in &ed.tension {
        if !fin(k.time)
            || !fin(k.value)
            || !(0.0..=1.).contains(&k.value)
            || k.time < 0.
            || k.time > duration + 1e-4
            || k.time <= last
        {
            return Err(
                "editorial tension keys need increasing times inside the take and values 0 to 1"
                    .into(),
            );
        }
        last = k.time;
    }
    for p in &ed.protected {
        if !range_ok(p.start, p.end) || p.reason.chars().count() > 200 {
            return Err(
                "editorial protected range needs finite 0 <= start < end <= duration".into(),
            );
        }
    }
    for a in &ed.actions {
        if !fin(a.time) || a.time < 0. || a.time > duration + 1e-4 || !in_cast(&a.actor) {
            return Err(format!(
                "editorial action of {} needs a cast actor and a time inside the take",
                a.actor
            ));
        }
        if a.to.as_deref().is_some_and(|t| !in_cast(t) || t == a.actor) {
            return Err("editorial action to must be another cast member".into());
        }
        match a.kind {
            ActionKind::Transfer => {
                if a.prop.as_deref().is_none_or(|p| p.is_empty() || in_cast(p)) {
                    return Err("editorial transfer needs a prop that is not a cast member".into());
                }
            }
            ActionKind::Action => {
                if a.prop.is_some() {
                    return Err("editorial prop is only used by transfer actions".into());
                }
            }
        }
    }
    let mut forbidden: Vec<(f32, f32, String)> = Vec::new();
    if ed.protect_lines {
        forbidden.extend(lines.iter().map(|l| {
            (
                l.start,
                l.end,
                format!("{}'s line {:.2}-{:.2} s", l.speaker, l.start, l.end),
            )
        }));
    }
    forbidden.extend(ed.silences.iter().map(|s| {
        (
            s.start,
            s.end,
            format!(
                "the intentional silence {:.2}-{:.2} s{}",
                s.start,
                s.end,
                if s.note.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", s.note)
                }
            ),
        )
    }));
    forbidden.extend(ed.protected.iter().map(|p| {
        (
            p.start,
            p.end,
            format!(
                "the protected range {:.2}-{:.2} s{}",
                p.start,
                p.end,
                if p.reason.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", p.reason)
                }
            ),
        )
    }));
    let ctx = Ctx {
        lines: &lines,
        forbidden,
        tension: &ed.tension,
        min,
        max,
    };

    // Motivated cut candidates.
    let mut cands: Vec<Cand> = Vec::new();
    let cand = |time: f32, motive, primary: String, intent, why: String| Cand {
        time,
        back: None,
        motive,
        primary,
        intent,
        insert: None,
        why,
    };
    for w in lines.windows(2) {
        let t = (w[0].end + w[1].start) * 0.5;
        if w[1].speaker != w[0].speaker {
            cands.push(cand(
                t,
                Motive::DialogueTurn,
                w[1].speaker.clone(),
                ctx.talk(t),
                format!(
                    "dialogue turn: {} answers {} at {:.2} s",
                    w[1].speaker, w[0].speaker, w[1].start
                ),
            ));
        } else {
            cands.push(cand(
                t,
                Motive::Phrase,
                w[1].speaker.clone(),
                ctx.talk(t),
                format!("phrase break between two lines of {}", w[1].speaker),
            ));
        }
    }
    for (k, l) in lines.iter().enumerate() {
        let next = lines.get(k + 1).map_or(duration, |n| n.start);
        if let Some(listener) = l.to.clone().or_else(|| other(&l.speaker)) {
            if next - l.end >= min - TOL {
                cands.push(cand(
                    l.end,
                    Motive::Reaction,
                    listener.clone(),
                    Intent::Reaction,
                    format!("reaction: {listener} takes in {}'s line", l.speaker),
                ));
            }
        }
    }
    for s in &ed.silences {
        if let Some(r) = &s.reveal {
            cands.push(cand(
                s.start,
                Motive::Reveal,
                r.clone(),
                Intent::Reveal,
                format!(
                    "reveal: cut to {r} as the silence begins and hold through it to {:.2} s",
                    s.end
                ),
            ));
        }
        if s.end < duration - TOL {
            let who = lines
                .iter()
                .find(|l| l.start >= s.end - TOL)
                .map(|l| l.speaker.clone())
                .or_else(|| s.reveal.as_deref().and_then(other))
                .unwrap_or_else(|| cast[cast.len() - 1].clone());
            cands.push(cand(
                s.end,
                Motive::AfterPause,
                who.clone(),
                ctx.talk(s.end),
                format!("after the pause: back to {who} once the silence has played out"),
            ));
        }
    }
    for a in &ed.actions {
        match a.kind {
            ActionKind::Action => cands.push(cand(
                a.time,
                Motive::CutOnAction,
                a.actor.clone(),
                Intent::Action,
                format!(
                    "cut on action: {}'s movement at {:.2} s hides the cut",
                    a.actor, a.time
                ),
            )),
            ActionKind::Transfer => {
                let prop = a.prop.clone().unwrap_or_default();
                let len = min.max(1.).min(max);
                let start = ((a.time - len * 0.5) * 1000.).round() / 1000.;
                let receiver = a.to.clone().unwrap_or_else(|| a.actor.clone());
                cands.push(Cand {
                    time: start,
                    back: Some((start + len, receiver.clone())),
                    motive: Motive::TransferInsert,
                    primary: a.actor.clone(),
                    intent: Intent::Action,
                    insert: Some(prop.clone()),
                    why: format!(
                        "transfer insert: {prop} passes from {} to {receiver} at {:.2} s",
                        a.actor, a.time
                    ),
                });
            }
        }
    }
    cands.sort_by(|a, b| {
        prio(b.motive)
            .cmp(&prio(a.motive))
            .then(a.time.total_cmp(&b.time))
    });

    // Greedy acceptance by priority; every shot keeps min_shot and no cut lands in a range.
    let mut acc: Vec<Cand> = Vec::new();
    let mut rejected: Vec<Note> = Vec::new();
    for c in cands {
        let mut times = vec![c.time];
        if let Some((e, _)) = &c.back {
            times.push(*e);
        }
        let why_not = times.iter().find_map(|&t| {
            if let Some(b) = ctx.blocker(t) {
                return Some(format!("it would cut inside {b}"));
            }
            if t < min - TOL || t > duration - min + TOL {
                return Some(format!(
                    "it leaves less than min_shot ({min:.2} s) at the start or end of the take"
                ));
            }
            acc.iter()
                .find(|a| (a.time - t).abs() < min - TOL)
                .map(|a| {
                    format!(
                        "it is within min_shot ({min:.2} s) of the stronger cut at {:.2} s ({:?})",
                        a.time, a.motive
                    )
                })
        });
        if let Some(why) = why_not {
            rejected.push(Note {
                time: c.time,
                reason: format!("{} rejected because {why}", c.why),
            });
            continue;
        }
        if let Some((e, receiver)) = c.back.clone() {
            let prop = c.insert.clone().unwrap_or_default();
            acc.push(cand(
                e,
                Motive::BackFromInsert,
                receiver.clone(),
                Intent::Reaction,
                format!("back from the insert of {prop} to {receiver}, who now holds it"),
            ));
        }
        acc.push(Cand { back: None, ..c });
    }
    acc.sort_by(|a, b| a.time.total_cmp(&b.time));
    rejected.sort_by(|a, b| a.time.total_cmp(&b.time));
    let first = lines
        .first()
        .map_or_else(|| cast[0].clone(), |l| l.speaker.clone());
    let opening = if ed.establish {
        cand(
            0.,
            Motive::Start,
            first,
            Intent::Establish,
            "establish: wide master sets the geography before the action".into(),
        )
    } else {
        let who = ctx
            .speaker_in(0., duration)
            .map_or_else(|| cast[0].clone(), str::to_owned);
        cand(
            0.,
            Motive::Start,
            who.clone(),
            ctx.talk(0.),
            format!("opening on {who} without an establishing master"),
        )
    };
    let mut starts = vec![opening];
    starts.extend(acc);

    // Shots, with pacing cuts from the tension curve.
    let mut shots: Vec<PlannedShot> = Vec::new();
    let mut exceeded = Vec::new();
    for k in 0..starts.len() {
        let (a, b) = (
            starts[k].time,
            starts.get(k + 1).map_or(duration, |n| n.time),
        );
        let splits = ctx.split(a, b);
        let mut bounds = vec![a];
        bounds.extend(splits);
        bounds.push(b);
        for (n, w) in bounds.windows(2).enumerate() {
            let (s, e) = (w[0], w[1]);
            let tension = ctx.tension((s + e) * 0.5).clamp(0., 1.);
            let shot = if n == 0 {
                let c = &starts[k];
                PlannedShot {
                    start: s,
                    end: e,
                    intent: c.intent,
                    primary: c.primary.clone(),
                    secondary: None,
                    insert: c.insert.clone(),
                    motivation: c.motive,
                    tension,
                    reason: c.why.clone(),
                }
            } else {
                let prev = shots
                    .last()
                    .map(|p: &PlannedShot| p.primary.clone())
                    .unwrap_or_else(|| cast[0].clone());
                let speaker = ctx.speaker_in(s, e).map(str::to_owned);
                let primary = speaker.clone().or_else(|| other(&prev)).unwrap_or(prev);
                let intent = if tension >= TENSE {
                    Intent::Tension
                } else if speaker.is_some() {
                    Intent::Dialogue
                } else {
                    Intent::Reaction
                };
                PlannedShot { start: s, end: e, intent, primary, secondary: None, insert: None, motivation: Motive::Pacing, tension,
                    reason: format!("pacing: tension {tension:.2} prefers shots of about {:.2} s (min_shot {min:.2}, max_shot {max:.2})", ctx.pref((s + e) * 0.5)) }
            };
            shots.push(shot);
        }
    }
    for s in &shots {
        if s.end - s.start > max + TOL {
            let inside: Vec<&str> = ctx
                .forbidden
                .iter()
                .filter(|(a, b, _)| *a < s.end - TOL && *b > s.start + TOL)
                .map(|f| f.2.as_str())
                .collect();
            exceeded.push(if inside.is_empty() {
                format!("shot {:.2}-{:.2} s lasts {:.2} s, longer than max_shot {max:.2} s: no cut keeps both parts at least min_shot", s.start, s.end, s.end - s.start)
            } else {
                format!("shot {:.2}-{:.2} s lasts {:.2} s, longer than max_shot {max:.2} s, because it may not be cut inside {}", s.start, s.end, s.end - s.start, inside.join(", "))
            });
        }
    }
    for s in &mut shots {
        if s.insert.is_none() && s.intent != Intent::Establish {
            s.secondary = other(&s.primary);
        } else if s.intent == Intent::Establish {
            s.secondary = other(&s.primary);
        }
    }
    // Neighbouring shots with the same framing would merge into one: vary the weaker one.
    for k in 1..shots.len() {
        if frame_key(&shots[k]) != frame_key(&shots[k - 1]) {
            continue;
        }
        let v = if prio(shots[k - 1].motivation) < prio(shots[k].motivation) {
            k - 1
        } else {
            k
        };
        let base = shots[v].clone();
        let mut options: Vec<(Intent, String)> = Vec::new();
        if base.secondary.is_some() {
            options.push((Intent::Dialogue, base.primary.clone()));
        }
        options.push((Intent::Reaction, base.primary.clone()));
        options.push((Intent::Action, base.primary.clone()));
        if let Some(o) = other(&base.primary) {
            options.push((Intent::Reaction, o));
        }
        for (intent, primary) in options {
            let mut t = base.clone();
            t.intent = intent;
            t.secondary = other(&primary);
            t.primary = primary;
            t.insert = None;
            let key = frame_key(&t);
            let clash = |j: Option<usize>| {
                j.and_then(|j| shots.get(j))
                    .is_some_and(|n| frame_key(n) == key)
            };
            if base.insert.is_none() && !clash(v.checked_sub(1)) && !clash(Some(v + 1)) {
                t.reason = format!(
                    "{}; framing varied so the cut at {:.2} s stays a real cut",
                    base.reason, base.start
                );
                shots[v] = t;
                break;
            }
        }
    }
    let beats: Vec<Beat> = shots
        .iter()
        .map(|s| {
            let text: String = lines
                .iter()
                .filter(|l| l.start >= s.start - TOL && l.start < s.end - TOL)
                .map(|l| l.text.as_str())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(500)
                .collect();
            Beat {
                start: s.start,
                duration: s.end - s.start,
                intent: s.intent,
                primary: s.primary.clone(),
                secondary: s.secondary.clone(),
                intensity: s.tension,
                insert: s.insert.clone().map(|prop| Insert {
                    prop,
                    offset: [0.; 3],
                    duration: None,
                }),
                reveal_at: (s.intent == Intent::Reveal).then_some(s.start),
                camera: None,
                text,
            }
        })
        .collect();
    let cuts = shots.iter().skip(1).map(|s| s.start).collect();
    Ok(Plan {
        beats,
        shots,
        cuts,
        rejected,
        exceeded,
        min_shot: min,
        max_shot: max,
    })
}

/// Replaces `director.editorial` with planned beats; returns the explanation report.
pub(crate) fn expand(director: &mut crate::director::Director) -> Result<Option<Value>, String> {
    let Some(ed) = director.editorial.take() else {
        return Ok(None);
    };
    if !director.beats.is_empty() || director.cues.is_some() {
        return Err("director.editorial replaces beats and cues; send only one of them".into());
    }
    let p = plan(&ed, director.duration, director.min_shot)?;
    director.beats = p.beats.clone();
    Ok(Some(report(&p)))
}

fn report(p: &Plan) -> Value {
    json!({"cuts":p.cuts,"shots":p.shots,"rejected":p.rejected,"exceeded":p.exceeded,
        "min_shot":p.min_shot,"max_shot":p.max_shot,"limits":LIMITS})
}

/// JSON schema of `director.editorial`.
pub(crate) fn schema() -> Value {
    let range = |extra: Value| {
        let mut p =
            json!({"start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0}});
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!({"type":"object","additionalProperties":false,"required":["start","end"],"properties":p})
    };
    json!({"type":"object","additionalProperties":false,
        "description":"Opt-in deterministic editorial planner (replaces beats and cues). From supplied timing only (no audio is generated or read) it plans real cuts and shot choices and compiles them to beats: never cuts inside lines or protected ranges, holds silences, prefers dialogue turns, reactions, cuts on action, an insert on a transferred prop and a reveal at the start of a reveal silence, shortens shots as tension rises within min_shot..max_shot, and explains every choice, rejected cut and exceeded limit in meta.director.editorial.",
        "properties":{
            "cast":{"type":"array","maxItems":2,"items":{"type":"string"}},
            "dialogue":{"type":"array","maxItems":MAX_ITEMS,"items":{"type":"object","additionalProperties":false,"required":["speaker","start","end"],"properties":{
                "speaker":{"type":"string"},"start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0},"to":{"type":"string"},"text":{"type":"string","maxLength":500}}}},
            "silences":{"type":"array","maxItems":MAX_ITEMS,"items":range(json!({"reveal":{"type":"string"},"note":{"type":"string","maxLength":200}}))},
            "actions":{"type":"array","maxItems":MAX_ITEMS,"items":{"type":"object","additionalProperties":false,"required":["time","actor"],"properties":{
                "time":{"type":"number","minimum":0},"actor":{"type":"string"},"kind":{"enum":["action","transfer"],"default":"action"},"prop":{"type":"string"},"to":{"type":"string"}}}},
            "tension":{"type":"array","maxItems":MAX_ITEMS,"items":{"type":"object","additionalProperties":false,"required":["time","value"],"properties":{
                "time":{"type":"number","minimum":0},"value":{"type":"number","minimum":0,"maximum":1}}}},
            "protected":{"type":"array","maxItems":MAX_ITEMS,"items":range(json!({"reason":{"type":"string","maxLength":200}}))},
            "min_shot":{"type":"number","minimum":0.5,"maximum":10},"max_shot":{"type":"number","minimum":0.5,"maximum":60,"default":DEFAULT_MAX_SHOT},
            "protect_lines":{"type":"boolean","default":true},"establish":{"type":"boolean","default":true}}})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed(v: Value) -> Editorial {
        serde_json::from_value(v).unwrap()
    }

    fn base() -> Value {
        json!({"cast":["Mara","Elias"],
            "dialogue":[{"speaker":"Mara","start":0.4,"end":2.6,"text":"I found this in the attic."},
                {"speaker":"Elias","start":2.9,"end":4.2,"text":"Where exactly?"},
                {"speaker":"Mara","start":4.4,"end":7.0,"text":"Under the floor, with the letters."}],
            "silences":[{"start":7.2,"end":9.0,"note":"he studies it"}],
            "tension":[{"time":0,"value":0.3},{"time":12,"value":0.3}],
            "min_shot":1.0,"max_shot":4.0})
    }

    fn inside(t: f32, a: f32, b: f32) -> bool {
        t > a + TOL && t < b - TOL
    }

    fn shot_at(p: &Plan, t: f32) -> &PlannedShot {
        p.shots.iter().find(|s| s.start <= t && t < s.end).unwrap()
    }

    fn bounded(p: &Plan) {
        let mut last = 0.;
        for s in &p.shots {
            assert!((s.start - last).abs() < 1e-4, "contiguous: {:?}", p.shots);
            assert!(s.end - s.start >= p.min_shot - 1e-4, "min_shot: {s:?}");
            last = s.end;
        }
        assert_eq!(p.beats.len(), p.shots.len());
        assert_eq!(
            p.cuts,
            p.shots.iter().skip(1).map(|s| s.start).collect::<Vec<_>>()
        );
    }

    #[test]
    fn lines_are_protected_and_dialogue_turns_are_motivated_cuts() {
        let p = plan(&ed(base()), 12., 1.).unwrap();
        bounded(&p);
        for c in &p.cuts {
            for (a, b) in [(0.4, 2.6), (2.9, 4.2), (4.4, 7.0), (7.2, 9.0)] {
                assert!(!inside(*c, a, b), "cut {c} inside {a}-{b}: {:?}", p.cuts);
            }
        }
        assert!(
            p.cuts.iter().any(|c| (2.6..=2.9).contains(c)),
            "{:?}",
            p.cuts
        );
        assert!(
            p.cuts.iter().any(|c| (4.2..=4.4).contains(c)),
            "{:?}",
            p.cuts
        );
        assert_eq!(shot_at(&p, 3.5).primary, "Elias");
        assert_eq!(shot_at(&p, 5.5).primary, "Mara");
        assert_eq!(p.shots[0].intent, Intent::Establish);
        assert!(
            p.shots.iter().all(|s| s.end - s.start <= 4. + 1e-4),
            "{:?}",
            p.shots
        );
        assert!(p.shots.iter().all(|s| !s.reason.is_empty()));
        assert!(p.exceeded.is_empty(), "{:?}", p.exceeded);
    }

    #[test]
    fn intentional_pause_is_held_and_reveal_silence_cuts_to_the_revealed_actor() {
        let mut v = base();
        v["silences"][0]["reveal"] = json!("Elias");
        let p = plan(&ed(v), 12., 1.).unwrap();
        bounded(&p);
        assert!(p.cuts.contains(&7.2), "{:?}", p.cuts);
        let r = shot_at(&p, 7.2);
        assert_eq!(
            (r.intent, r.primary.as_str(), r.motivation),
            (Intent::Reveal, "Elias", Motive::Reveal)
        );
        assert!(
            r.end >= 9. - 1e-4,
            "the reveal holds through the silence: {r:?}"
        );
        // Without a reveal the pause is held inside whatever shot covers it.
        let p = plan(&ed(base()), 12., 1.).unwrap();
        assert!(!p.cuts.iter().any(|c| inside(*c, 7.2, 9.)), "{:?}", p.cuts);
    }

    #[test]
    fn rising_tension_shortens_shots_within_bounds() {
        let pace = |tension: Value| {
            plan(
                &ed(json!({"cast":["Mara","Elias"],"tension":tension,"min_shot":1,"max_shot":5})),
                24.,
                1.,
            )
            .unwrap()
        };
        let mean = |p: &Plan, a: f32, b: f32| {
            let v: Vec<f32> = p
                .shots
                .iter()
                .filter(|s| s.start >= a && s.start < b)
                .map(|s| s.end - s.start)
                .collect();
            v.iter().sum::<f32>() / v.len() as f32
        };
        let calm = pace(json!([{"time":0,"value":0.05}]));
        let tense = pace(json!([{"time":0,"value":0.95}]));
        bounded(&calm);
        bounded(&tense);
        assert!(
            mean(&tense, 0., 24.) < mean(&calm, 0., 24.) - 1.,
            "{:?} vs {:?}",
            tense.cuts,
            calm.cuts
        );
        for p in [&calm, &tense] {
            assert!(
                p.shots.iter().all(|s| s.end - s.start <= 5. + 1e-4),
                "{:?}",
                p.shots
            );
        }
        let ramp = pace(json!([{"time":0,"value":0},{"time":24,"value":1}]));
        bounded(&ramp);
        assert!(
            mean(&ramp, 12., 24.) < mean(&ramp, 0., 12.),
            "{:?}",
            ramp.cuts
        );
        assert!(ramp
            .shots
            .iter()
            .any(|s| s.intent == Intent::Tension && s.tension >= TENSE));
    }

    #[test]
    fn cuts_on_action_and_transfer_inserts_but_never_inside_a_protected_line() {
        let v = json!({"cast":["Mara","Elias"],
            "dialogue":[{"speaker":"Mara","start":0.5,"end":2.0}],
            "actions":[{"time":1.2,"actor":"Elias"},{"time":3.0,"actor":"Elias"},
                {"time":6.0,"actor":"Mara","kind":"transfer","prop":"Photo","to":"Elias"}],
            "min_shot":1,"max_shot":4});
        let p = plan(&ed(v), 10., 1.).unwrap();
        bounded(&p);
        assert!(p.cuts.contains(&3.0), "{:?}", p.cuts);
        let a = shot_at(&p, 3.0);
        assert_eq!(
            (a.intent, a.primary.as_str(), a.motivation),
            (Intent::Action, "Elias", Motive::CutOnAction)
        );
        let i = shot_at(&p, 6.0);
        assert_eq!(i.insert.as_deref(), Some("Photo"), "{:?}", p.shots);
        assert_eq!(i.motivation, Motive::TransferInsert);
        assert!(
            i.start <= 6. - 0.2 && i.end >= 6. + 0.2,
            "the insert shows the transfer: {i:?}"
        );
        assert!(!p.cuts.iter().any(|c| inside(*c, 0.5, 2.0)), "{:?}", p.cuts);
        let r = p
            .rejected
            .iter()
            .find(|n| (n.time - 1.2).abs() < 1e-4)
            .expect("rejected action");
        assert!(r.reason.contains("line"), "{r:?}");
    }

    #[test]
    fn impossible_limits_are_kept_and_explained() {
        let v = json!({"cast":["Mara","Elias"],"dialogue":[{"speaker":"Mara","start":0.5,"end":9.0}],"min_shot":1,"max_shot":4});
        let p = plan(&ed(v), 10., 1.).unwrap();
        bounded(&p);
        assert!(!p.cuts.iter().any(|c| inside(*c, 0.5, 9.)), "{:?}", p.cuts);
        assert_eq!(p.exceeded.len(), 1, "{:?}", p.exceeded);
        assert!(
            p.exceeded[0].contains("Mara") && p.exceeded[0].contains("max_shot"),
            "{:?}",
            p.exceeded
        );
    }

    #[test]
    fn contradictory_and_nonfinite_inputs_are_rejected() {
        let with = |patch: Value| {
            let mut v = base();
            for (k, x) in patch.as_object().unwrap() {
                v[k] = x.clone();
            }
            v
        };
        let bad = [
            with(json!({"min_shot":3,"max_shot":2})),
            with(json!({"min_shot":0.8})),
            with(json!({"silences":[{"start":2.0,"end":3.0}]})),
            with(json!({"tension":[{"time":0,"value":1.5}]})),
            with(json!({"tension":[{"time":2,"value":0.5},{"time":1,"value":0.5}]})),
            with(json!({"dialogue":[{"speaker":"Mara","start":2,"end":2}]})),
            with(json!({"dialogue":[{"speaker":"Mara","start":11,"end":13}]})),
            with(json!({"dialogue":[{"speaker":"Nobody","start":1,"end":2}]})),
            with(
                json!({"dialogue":[{"speaker":"Mara","start":1,"end":3},{"speaker":"Elias","start":2,"end":4}]}),
            ),
            with(json!({"actions":[{"time":5,"actor":"Mara","kind":"transfer"}]})),
            with(json!({"actions":[{"time":5,"actor":"Mara","kind":"transfer","prop":"Elias"}]})),
            with(json!({"actions":[{"time":5,"actor":"Mara","prop":"Photo"}]})),
            with(json!({"protected":[{"start":4,"end":1}]})),
            with(json!({"dialogue":[{"speaker":"Mara","start":1e39,"end":1e40}]})),
            with(json!({"cast":["Mara","Mara"]})),
            json!({"dialogue":[]}),
        ];
        for v in bad {
            let e: Result<Editorial, _> = serde_json::from_value(v.clone());
            assert!(
                e.map_err(|e| e.to_string())
                    .and_then(|e| plan(&e, 12., 1.))
                    .is_err(),
                "{v}"
            );
        }
        assert!(plan(&ed(base()), 12., 1.).is_ok());
    }

    /// The documented recipe: already-held photo handoff, vertical director, editorial plan,
    /// continuity and preflight in one request, then a saved-shot continuity review.
    #[test]
    fn continuity_edit_recipe_runs_end_to_end() {
        use luro_core::asset_studio as lib;
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value =
            serde_json::from_str(include_str!("../studio/continuity-edit.json")).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), manifest.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let mut outs = Vec::new();
        for step in example["requests"].as_array().unwrap() {
            let mut a = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                a["project_dir"] = json!(root);
                server.assets_3d(&a).unwrap();
            } else {
                a["scene_path"] = json!(scene);
                let out = server.direct(&a).unwrap();
                outs.push(
                    serde_json::from_str::<Value>(out["content"][0]["text"].as_str().unwrap())
                        .unwrap(),
                );
            }
        }
        assert_eq!(outs.len(), 2);
        let (made, review) = (&outs[0], &outs[1]);
        assert_eq!(made["saved"], true);
        let e = &made["director"]["editorial"];
        assert_eq!(e["matches_plan"], true, "{e}");
        assert!(
            e["shots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["insert"] == "Photo.card"),
            "{e}"
        );
        assert!(
            e["shots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["motivation"] == "reveal"),
            "{e}"
        );
        assert!(made["choreography"].is_object());
        assert!(
            made["continuity"]["coverage"]["cuts_checked"]
                .as_u64()
                .unwrap()
                >= 2,
            "{}",
            made["continuity"]
        );
        assert!(made["preflight"]["coverage"]["checks_run"]
            .as_array()
            .unwrap()
            .contains(&json!("continuity")));
        assert_eq!(review["saved"], false);
        assert_eq!(
            review["continuity"]["coverage"]["cuts_checked"],
            made["continuity"]["coverage"]["cuts_checked"]
        );
        assert_eq!(review["continuity"]["coverage"]["focus_cues_checked"], 2);
    }

    #[test]
    fn editorial_compiles_to_real_cuts_previews_without_writing_and_saves() {
        use luro_core::{EntityBlueprint, MeshComponent, SceneDocument, SceneMode};
        use luro_render::movie::{self, Framing};
        let server = crate::McpServer {
            vault: luro_vault::VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path =
            std::env::temp_dir().join(format!("luro_editorial_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        doc.entities
            .retain(|e| e.mesh.is_none() || e.name == "Ground");
        for (name, mesh) in [
            ("Mara", "builtin://mara"),
            ("Elias", "builtin://elias"),
            ("Photo", "builtin://coin"),
        ] {
            let mut e = EntityBlueprint::new(name);
            e.mesh = Some(MeshComponent::primitive(mesh, [1.; 4]));
            doc.entities.push(e);
        }
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let key = |t: f32, x: f32, yaw: f32| json!({"time":t,"position":[x,0.85,0],"yaw":yaw,"clip":"Idle"});
        let mut req = json!({"scene_path":path,"preview":true,
            "actors":[{"target":"Mara","keys":[key(0.,-0.6,90.),key(10.,-0.6,90.)]},
                {"target":"Elias","keys":[key(0.,0.6,-90.),key(10.,0.6,-90.)]},
                {"target":"Photo","keys":[{"time":0,"position":[-0.3,1.0,0.1]},{"time":5.5,"position":[-0.3,1.0,0.1]},{"time":6.5,"position":[0.3,1.0,0.1]},{"time":10,"position":[0.3,1.0,0.1]}]}],
            "director":{"duration":10,"min_shot":1,"editorial":{"cast":["Mara","Elias"],
                "dialogue":[{"speaker":"Mara","start":0.5,"end":2.4,"text":"Look at this."},{"speaker":"Elias","start":2.7,"end":4.0,"text":"Who is she?"}],
                "actions":[{"time":6.0,"actor":"Mara","kind":"transfer","prop":"Photo","to":"Elias"}],
                "silences":[{"start":7.5,"end":9.0,"reveal":"Elias"}],
                "tension":[{"time":0,"value":0.2},{"time":10,"value":0.8}],"max_shot":4}}});
        let out: Value = serde_json::from_str(
            server.direct(&req).unwrap()["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            original,
            "preview never writes"
        );
        let e = &out["director"]["editorial"];
        assert_eq!(
            e["compiled_cuts"], e["cuts"],
            "every planned cut is a real cut: {e}"
        );
        assert_eq!(out["track"]["cuts"], e["cuts"]);
        assert_eq!(e["matches_plan"], true);
        req["preview"] = json!(false);
        let saved: Value = serde_json::from_str(
            server.direct(&req).unwrap()["content"][0]["text"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(saved["saved"], true);
        let doc = SceneDocument::load_from_file(&path).unwrap();
        movie::validate(&doc).unwrap();
        let track = doc.cinematic_track.clone().unwrap();
        let cuts: Vec<f32> = serde_json::from_value(e["cuts"].clone()).unwrap();
        assert_eq!(track.cuts, cuts, "reloaded track keeps the planned cuts");
        for c in &cuts {
            for (a, b) in [(0.5, 2.4), (2.7, 4.0), (7.5, 9.0)] {
                assert!(!inside(*c, a, b), "cut {c} inside {a}-{b}");
            }
        }
        // Final exported camera samples frame each planned shot's subject.
        let geo = crate::visibility::from_scene(&doc, &track.actors, 10.).unwrap();
        for s in e["shots"].as_array().unwrap() {
            let mid = ((s["start"].as_f64().unwrap() + s["end"].as_f64().unwrap()) / 2.) as f32;
            let target = match s["insert"].as_str() {
                Some(p) => crate::film::FocusTarget {
                    name: p.into(),
                    point: crate::film::Point::Origin,
                    offset: [0.; 3],
                },
                None => crate::film::FocusTarget {
                    name: s["primary"].as_str().unwrap().into(),
                    point: crate::film::Point::Eyes,
                    offset: [0.; 3],
                },
            };
            let p = crate::film::target_point(&track.actors, &geo, &target, mid).unwrap();
            let cam = movie::frame_camera(&track, mid, 16. / 9., Framing::Auto).unwrap();
            let c = cam.view_projection() * p.extend(1.);
            assert!(
                c.w > 0. && c.x.abs() <= c.w && c.y.abs() <= c.w,
                "{} not framed at {mid}: {s}",
                target.name
            );
        }
        std::fs::remove_file(path).unwrap();
    }
}
