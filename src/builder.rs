//! The lesson builder: a lesson is a list of typed sections (notes with paradigm tables, a
//! word list, letters) followed by its exercises. Scholars edit the sections in place, add,
//! remove and reorder them, and write new exercises from typed templates. Every save is one
//! attributed version in Saṅgīti; the history shows each version's before and after.
//!
//! Target-language text is checked against the forms Saṅgīti has verified for the course
//! (`check_forms`) and the language's keyboard. Anything unknown is a warning, never a block.

use crate::api::enc;
use crate::{db, text, Ctx};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

fn next_key() -> usize {
    static N: AtomicUsize = AtomicUsize::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

pub fn new_id(prefix: &str) -> String {
    let r = (js_sys::Math::random() * 4294967296.0) as u64;
    format!("{prefix}{r:08x}")
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

// ------------------------------------------------------------------ model
pub const KINDS: &[(&str, &str)] = &[("explain", "Notes and tables"), ("words", "New words"), ("letters", "Letters")];

pub fn kind_label(k: &str) -> &'static str {
    KINDS.iter().find(|(x, _)| *x == k).map(|(_, l)| *l).unwrap_or("Section")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sec {
    pub id: String,
    pub kind: String,
    pub explain: String,
    pub tables: Vec<Value>,
    pub words: Vec<Value>,
    pub letters: Vec<Value>,
}

fn arr(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

impl Sec {
    pub fn empty(kind: &str) -> Sec {
        Sec { id: new_id("s"), kind: kind.into(), explain: String::new(), tables: vec![], words: vec![], letters: vec![] }
    }
    fn from_json(v: &Value) -> Sec {
        Sec { id: s(v, "id"), kind: s(v, "type"), explain: s(v, "explain"), tables: arr(&v["tables"]), words: arr(&v["words"]), letters: arr(&v["letters"]) }
    }
    pub fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".into(), json!(self.id));
        o.insert("type".into(), json!(self.kind));
        match self.kind.as_str() {
            "explain" => {
                o.insert("explain".into(), json!(self.explain));
                o.insert("tables".into(), json!(self.tables));
            }
            "words" => {
                o.insert("words".into(), json!(self.words));
            }
            _ => {
                o.insert("letters".into(), json!(self.letters));
            }
        }
        Value::Object(o)
    }
    pub fn is_empty(&self) -> bool {
        self.explain.trim().is_empty() && self.tables.is_empty() && self.words.is_empty() && self.letters.is_empty()
    }
}

/// A lesson's sections: `intro.sections`, or (older versions) built from the flat fields the
/// same way the database does.
pub fn sections(intro: &Value) -> Vec<Sec> {
    if let Some(a) = intro["sections"].as_array() {
        return a.iter().map(Sec::from_json).collect();
    }
    let mut out = vec![];
    let explain = s(intro, "explain");
    let tables = arr(&intro["tables"]);
    if !explain.trim().is_empty() || !tables.is_empty() {
        out.push(Sec { id: "explain".into(), kind: "explain".into(), explain, tables, words: vec![], letters: vec![] });
    }
    let letters = arr(&intro["letters"]);
    if !letters.is_empty() {
        out.push(Sec { id: "letters".into(), kind: "letters".into(), explain: String::new(), tables: vec![], words: vec![], letters });
    }
    let words = arr(&intro["words"]);
    if !words.is_empty() {
        out.push(Sec { id: "words".into(), kind: "words".into(), explain: String::new(), tables: vec![], words, letters: vec![] });
    }
    out
}

/// What a version of a lesson holds, for comparing versions.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Snapshot {
    pub topic: String,
    pub sort: Option<f64>,
    pub removed: bool,
    pub sections: Vec<Sec>,
}

impl Snapshot {
    pub fn of(row: &Value) -> Snapshot {
        Snapshot { topic: s(row, "topic"), sort: row["sort"].as_f64(), removed: row["removed"].as_bool().unwrap_or(false), sections: sections(&row["intro"]) }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Line(String),
    Topic(String, String),
    Added(Sec),
    Removed(Sec),
    Edited(Sec, Sec),
}

pub fn diff(a: &Snapshot, b: &Snapshot) -> Vec<Change> {
    let mut out = vec![];
    if a.topic != b.topic {
        out.push(Change::Topic(a.topic.clone(), b.topic.clone()));
    }
    if a.sort != b.sort {
        out.push(Change::Line("Moved to a different place on the path".into()));
    }
    if a.removed != b.removed {
        out.push(Change::Line(if b.removed { "Removed from Bahussuta".into() } else { "Restored to Bahussuta".into() }));
    }
    for x in &b.sections {
        match a.sections.iter().find(|y| y.id == x.id) {
            None => out.push(Change::Added(x.clone())),
            Some(y) if y != x => out.push(Change::Edited(y.clone(), x.clone())),
            _ => {}
        }
    }
    for y in &a.sections {
        if !b.sections.iter().any(|x| x.id == y.id) {
            out.push(Change::Removed(y.clone()));
        }
    }
    let common = |v: &[Sec], w: &[Sec]| v.iter().filter(|x| w.iter().any(|y| y.id == x.id)).map(|x| x.id.clone()).collect::<Vec<_>>();
    if common(&a.sections, &b.sections) != common(&b.sections, &a.sections) {
        out.push(Change::Line("Reordered the sections".into()));
    }
    out
}

pub fn changes_view(changes: Vec<Change>) -> impl IntoView {
    changes
        .into_iter()
        .map(|c| match c {
            Change::Line(l) => view! { <div class="change">{l}</div> }.into_any(),
            Change::Topic(a, b) => view! { <div class="change">"Topic: " <del>{a}</del> " → " <ins>{b}</ins></div> }.into_any(),
            Change::Added(x) => view! {
                <div class="change"><div>"Added " {kind_label(&x.kind).to_lowercase()}</div>
                <div class="split"><div class="before muted small">"(nothing)"</div><div class="after">{section_view(&x)}</div></div></div>
            }
            .into_any(),
            Change::Removed(x) => view! {
                <div class="change"><div>"Removed " {kind_label(&x.kind).to_lowercase()}</div>
                <div class="split"><div class="before">{section_view(&x)}</div><div class="after muted small">"(nothing)"</div></div></div>
            }
            .into_any(),
            Change::Edited(a, b) if a.kind == b.kind && a.kind != "explain" => {
                let (f, la, lb) = if a.kind == "words" { (WORD_FIELDS, &a.words, &b.words) } else { (LETTER_FIELDS, &a.letters, &b.letters) };
                let line = |v: &Value| f.iter().map(|k| s(v, k)).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
                let key = |v: &Value| s(v, f[0]);
                let mut rows: Vec<AnyView> = vec![];
                for y in lb {
                    match la.iter().find(|x| key(x) == key(y)) {
                        None => rows.push(view! { <li><ins>{line(y)}</ins>" (added)"</li> }.into_any()),
                        Some(x) if line(x) != line(y) => rows.push(view! { <li><del>{line(x)}</del>" → "<ins>{line(y)}</ins></li> }.into_any()),
                        _ => {}
                    }
                }
                for x in la.iter().filter(|x| !lb.iter().any(|y| key(y) == key(x))) {
                    rows.push(view! { <li><del>{line(x)}</del>" (removed)"</li> }.into_any());
                }
                let order = |v: &[Value]| v.iter().map(key).filter(|k| la.iter().any(|x| key(x) == *k) && lb.iter().any(|y| key(y) == *k)).collect::<Vec<_>>();
                if order(la) != order(lb) {
                    rows.push(view! { <li>"Changed the order"</li> }.into_any());
                }
                view! { <div class="change"><div>"Changed " {kind_label(&b.kind).to_lowercase()}</div><ul class="small">{rows}</ul></div> }.into_any()
            }
            Change::Edited(a, b) => view! {
                <div class="change"><div>"Changed " {kind_label(&b.kind).to_lowercase()}</div>
                <div class="split"><div class="before"><div class="tag">"Before"</div>{section_view(&a)}</div>
                <div class="after"><div class="tag">"After"</div>{section_view(&b)}</div></div></div>
            }
            .into_any(),
        })
        .collect_view()
}

// ------------------------------------------------------------------ reading a section
pub fn section_view(x: &Sec) -> AnyView {
    match x.kind.as_str() {
        "explain" => view! {
            <div class="prose">{text::markdown(&x.explain)}</div>
            {x.tables.clone().into_iter().map(text::table).collect_view()}
        }
        .into_any(),
        "words" => view! {
            <table class="words"><tbody>{x.words.iter().map(|w| view! {
                <tr><td class="serif">{s(w, "headword")}</td><td>{s(w, "gloss")}</td>
                <td class="muted">{s(w, "pos")}</td><td class="muted num">{w["count"].as_f64().map(|c| format!("{c:.0}×"))}</td></tr>
            }).collect_view()}</tbody></table>
        }
        .into_any(),
        _ => view! {
            <div class="letters">{x.letters.iter().map(|l| view! {
                <div class="letter"><div class="glyph">{s(l, "glyph")}</div><b>{s(l, "roman")}</b><div class="small muted">{s(l, "sound")}</div></div>
            }).collect_view()}</div>
        }
        .into_any(),
    }
}

// ------------------------------------------------------------------ the course's language
/// What the builder needs to know about a course.
#[derive(Clone, Debug, PartialEq)]
pub struct CourseInfo {
    pub id: String,
    pub language_id: String,
    pub language: String,
    pub licence: String,
    pub input: Value,
}

impl CourseInfo {
    pub async fn load(cur: &str) -> Result<CourseInfo, String> {
        let v: Vec<Value> = db().get(&format!("curricula?id=eq.{}&select=id,language_id,licence,languages(name,input)", enc(cur))).await?;
        let c = v.into_iter().next().ok_or("No such course")?;
        Ok(CourseInfo { id: s(&c, "id"), language_id: s(&c, "language_id"), language: s(&c["languages"], "name"), licence: s(&c, "licence"), input: c["languages"]["input"].clone() })
    }
    /// Base letters (lowercase, without diacritics) on the language's keyboards.
    fn alphabet(&self) -> BTreeSet<char> {
        let mut keys = String::new();
        for kb in [&self.input["keyboard"], &self.input["script_keyboard"]] {
            for r in arr(&kb["rows"]) {
                keys.push_str(r.as_str().unwrap_or_default());
            }
            if let Some(o) = kb["long_press"].as_object() {
                o.values().for_each(|v| keys.push_str(v.as_str().unwrap_or_default()));
            }
        }
        base(&keys).chars().filter(|c| c.is_alphabetic()).collect()
    }
}

/// Lowercase, decomposed, without combining marks: the letter a learner's keyboard has.
fn base(t: &str) -> String {
    let d: String = js_sys::JsString::from(t.to_lowercase()).normalize("NFD").into();
    d.chars().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect()
}

/// The words of a target-language text, without punctuation or numbers.
pub fn tokens(t: &str) -> Vec<String> {
    let mut out: Vec<String> = t
        .split(|c: char| c.is_whitespace() || ".,;:!?\"“”‘()[]{}—–/|·;।॥".contains(c))
        .map(|w| w.trim_matches(|c: char| c == '\'' || c == '’' || c == '-').to_lowercase())
        .filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()))
        .collect();
    out.dedup();
    out
}

// ------------------------------------------------------------------ the verifier, as a warning
/// Checks target-language text as it is typed: every word against the forms Saṅgīti has
/// verified for this course, every letter against the language's keyboard.
#[component]
pub fn Verify(course: StoredValue<CourseInfo>, #[prop(into)] text: Signal<String>) -> impl IntoView {
    let result = RwSignal::new(None::<(Vec<String>, Vec<(String, String)>, Vec<char>)>);
    let generation = StoredValue::new(0usize);
    Effect::new(move |_| {
        let t = text.get();
        let g = generation.get_value() + 1;
        generation.set_value(g);
        set_timeout(
            move || {
                // The editor may have closed meanwhile.
                if generation.try_get_value() != Some(g) {
                    return;
                }
                let words = tokens(&t);
                if words.is_empty() {
                    result.try_set(None);
                    return;
                }
                let Some(c) = course.try_get_value() else { return };
                let abc = c.alphabet();
                let mut odd: Vec<char> = base(&t).chars().filter(|ch| ch.is_alphabetic() && !abc.is_empty() && !abc.contains(ch)).collect();
                odd.sort();
                odd.dedup();
                spawn_local(async move {
                    let r: Result<Vec<Value>, String> = db().rpc("check_forms", &json!({ "cur": c.id, "words": words })).await;
                    if generation.try_get_value() != Some(g) {
                        return;
                    }
                    let rows = r.unwrap_or_default();
                    let unknown = rows.iter().filter(|r| r["known"] == false).map(|r| s(r, "word")).collect();
                    let known = rows.iter().filter(|r| r["known"] == true).map(|r| (s(r, "word"), analyses(&r["analyses"]))).collect();
                    result.try_set(Some((unknown, known, odd)));
                });
            },
            std::time::Duration::from_millis(450),
        );
    });
    move || {
        result.get().map(|(unknown, known, odd)| {
            let title = known.iter().map(|(w, a)| format!("{w}: {a}")).collect::<Vec<_>>().join("\n");
            view! {
                <div class="verify small">
                    {(!odd.is_empty()).then(|| view! { <div class="warn">"⚠ Not on the " {course.with_value(|c| c.language.clone())} " keyboard: " {odd.iter().collect::<String>()}</div> })}
                    {if unknown.is_empty() {
                        view! { <div class="ok" title=title>"✓ Every word is a form the verifier knows for this course"</div> }.into_any()
                    } else {
                        view! { <div class="warn" title=title>"⚠ Not among this course's verified forms: " <b>{unknown.join(", ")}</b> ". Check the spelling; it saves anyway, marked for review."</div> }.into_any()
                    }}
                </div>
            }
        })
    }
}

fn analyses(v: &Value) -> String {
    let mut out: Vec<String> = arr(v)
        .iter()
        .map(|a| {
            let f = a["features"].as_object().map(|o| o.values().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            format!("{} {}", s(a, "headword"), f).trim().to_string()
        })
        .collect();
    out.sort();
    out.dedup();
    out.join("; ")
}

// ------------------------------------------------------------------ editing sections
/// One editable row of a word list (headword, gloss, part of speech) or letter list (glyph,
/// romanisation, sound). Fields the editor doesn't show (lemma ids, counts) are kept.
#[derive(Clone, Copy)]
struct RowEd {
    key: usize,
    base: StoredValue<Value>,
    a: RwSignal<String>,
    b: RwSignal<String>,
    c: RwSignal<String>,
}

const WORD_FIELDS: [&str; 3] = ["headword", "gloss", "pos"];
const LETTER_FIELDS: [&str; 3] = ["glyph", "roman", "sound"];

impl RowEd {
    fn new(v: &Value, f: [&str; 3]) -> RowEd {
        RowEd { key: next_key(), base: StoredValue::new(v.clone()), a: RwSignal::new(s(v, f[0])), b: RwSignal::new(s(v, f[1])), c: RwSignal::new(s(v, f[2])) }
    }
    fn value(&self, f: [&str; 3]) -> Value {
        let mut v = self.base.get_value();
        if !v.is_object() {
            v = json!({});
        }
        for (k, sig) in f.iter().zip([self.a, self.b, self.c]) {
            v[*k] = json!(sig.get().trim());
        }
        v
    }
}

/// A paradigm table, edited as a grid of text: the first line holds the column labels, each
/// further line a row label and its cells, separated by "|". Alternatives in a cell: "a / b".
#[derive(Clone, Copy)]
struct TableEd {
    key: usize,
    base: StoredValue<Value>,
    title: RwSignal<String>,
    headword: RwSignal<String>,
    gloss: RwSignal<String>,
    grid: RwSignal<String>,
}

fn strs(v: &Value) -> Vec<String> {
    arr(v).iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect()
}

impl TableEd {
    fn new(t: &Value) -> TableEd {
        let cols = strs(&t["cols"]);
        let mut grid = format!(" | {}", cols.join(" | "));
        for (i, r) in strs(&t["rows"]).iter().enumerate() {
            let cells = arr(&t["cells"]).get(i).map(strs).unwrap_or_default();
            grid.push_str(&format!("\n{r} | {}", cells.join(" | ")));
        }
        TableEd { key: next_key(), base: StoredValue::new(t.clone()), title: RwSignal::new(s(t, "title")), headword: RwSignal::new(s(t, "headword")), gloss: RwSignal::new(s(t, "gloss")), grid: RwSignal::new(grid) }
    }
    fn value(&self) -> Value {
        let mut v = self.base.get_value();
        if !v.is_object() {
            v = json!({});
        }
        let g = self.grid.get();
        let mut lines = g.lines().filter(|l| !l.trim().is_empty());
        let split = |l: &str| l.split('|').map(|c| c.trim().to_string()).collect::<Vec<_>>();
        let cols: Vec<String> = lines.next().map(|l| split(l).into_iter().skip(1).collect()).unwrap_or_default();
        let (mut rows, mut cells) = (vec![], vec![]);
        for l in lines {
            let mut c = split(l);
            rows.push(c.remove(0));
            c.resize(cols.len(), String::new());
            cells.push(c);
        }
        v["title"] = json!(self.title.get().trim());
        v["headword"] = json!(self.headword.get().trim());
        v["gloss"] = json!(self.gloss.get().trim());
        v["cols"] = json!(cols);
        v["rows"] = json!(rows);
        v["cells"] = json!(cells);
        v
    }
    fn forms(&self) -> String {
        self.grid.get().lines().skip(1).map(|l| l.split('|').skip(1).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Clone, Copy)]
struct SecEd {
    key: usize,
    id: StoredValue<String>,
    kind: StoredValue<String>,
    explain: RwSignal<String>,
    tables: RwSignal<Vec<TableEd>>,
    rows: RwSignal<Vec<RowEd>>,
}

impl SecEd {
    fn new(x: &Sec) -> SecEd {
        let f = if x.kind == "words" { WORD_FIELDS } else { LETTER_FIELDS };
        let list = if x.kind == "words" { &x.words } else { &x.letters };
        SecEd {
            key: next_key(),
            id: StoredValue::new(x.id.clone()),
            kind: StoredValue::new(x.kind.clone()),
            explain: RwSignal::new(x.explain.clone()),
            tables: RwSignal::new(x.tables.iter().map(TableEd::new).collect()),
            rows: RwSignal::new(list.iter().map(|v| RowEd::new(v, f)).collect()),
        }
    }
    fn sec(&self) -> Sec {
        let kind = self.kind.get_value();
        let mut x = Sec { id: self.id.get_value(), kind: kind.clone(), explain: String::new(), tables: vec![], words: vec![], letters: vec![] };
        match kind.as_str() {
            "explain" => {
                x.explain = self.explain.get();
                x.tables = self.tables.get().iter().map(TableEd::value).collect();
            }
            "words" => x.words = self.rows.get().iter().map(|r| r.value(WORD_FIELDS)).filter(|w| !s(w, "headword").is_empty()).collect(),
            _ => x.letters = self.rows.get().iter().map(|r| r.value(LETTER_FIELDS)).filter(|w| !s(w, "glyph").is_empty()).collect(),
        }
        x
    }
}

fn move_in<T: Clone>(v: &mut Vec<T>, i: usize, up: bool) {
    if up && i > 0 {
        v.swap(i, i - 1);
    } else if !up && i + 1 < v.len() {
        v.swap(i, i + 1);
    }
}

/// The whole lesson in edit mode. One save is one version, attributed to the scholar.
#[component]
pub fn LessonEditor(row: Value, course: StoredValue<CourseInfo>, on_done: Callback<bool>) -> impl IntoView {
    let original = Snapshot::of(&row);
    let topic = RwSignal::new(original.topic.clone());
    let secs = RwSignal::new(original.sections.iter().map(SecEd::new).collect::<Vec<_>>());
    let note = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let row = StoredValue::new(row);
    let original = StoredValue::new(original);
    let changes = Memo::new(move |_| original.with_value(|o| diff(o, &draft_of(row, topic, secs))));
    let save = move |_| {
        let d = draft_of(row, topic, secs);
        let (cur, num, edited_at, mut intro) = row.with_value(|r| (s(r, "curriculum_id"), r["number"].as_i64().unwrap_or(0), r["edited_at"].as_str().map(str::to_string), r["intro"].clone()));
        intro["sections"] = json!(d.sections.iter().filter(|x| !x.is_empty()).map(Sec::to_json).collect::<Vec<_>>());
        // Only if no one else saved this lesson since it was opened.
        let guard = match edited_at {
            Some(t) => format!("edited_at=eq.{}", enc(&t)),
            None => "edited_at=is.null".into(),
        };
        busy.set(true);
        spawn_local(async move {
            let r = db().patch(&format!("lessons?curriculum_id=eq.{}&number=eq.{num}&{guard}", enc(&cur)), &json!({ "topic": d.topic, "intro": intro })).await;
            busy.set(false);
            match r {
                Ok(1) => on_done.run(true),
                Ok(_) => note.set(Some("Not saved: someone else saved this lesson since you opened it (or your account can't edit). Copy your changes, reload, and try again.".into())),
                Err(e) => note.set(Some(e)),
            }
        });
    };
    let add = move |kind: &'static str| secs.update(|v| v.push(SecEd::new(&Sec::empty(kind))));
    view! {
        <section class="panel builder">
            <div class="head"><h2>"Edit lesson"</h2></div>
            <label>"Topic" <input prop:value=move || topic.get() on:input=move |ev| topic.set(event_target_value(&ev)) /></label>
            <For each=move || secs.get() key=|x| x.key children=move |x: SecEd| {
                let idx = move || secs.with(|v| v.iter().position(|y| y.key == x.key).unwrap_or(0));
                view! {
                    <div class="section-ed">
                        <div class="section-bar">
                            <b>{kind_label(&x.kind.get_value())}</b>
                            <span class="spacer"></span>
                            <button class="small" title="Move up" on:click=move |_| { let i = idx(); secs.update(|v| move_in(v, i, true)) }>"↑"</button>
                            <button class="small" title="Move down" on:click=move |_| { let i = idx(); secs.update(|v| move_in(v, i, false)) }>"↓"</button>
                            <button class="small bad" on:click=move |_| secs.update(|v| v.retain(|y| y.key != x.key))>"Remove section"</button>
                        </div>
                        {section_editor(x, course)}
                    </div>
                }
            } />
            <div class="actions">
                <span class="small muted">"Add a section:"</span>
                {KINDS.iter().map(|(k, l)| view! { <button class="small" on:click=move |_| add(k)>"+ " {*l}</button> }).collect_view()}
            </div>
            <p class="small muted">"Exercises always follow the sections. Your changes go live in Bahussuta when you save, under your name, and the version they replace stays in the history. Re-running the ingestion engine won't overwrite them."</p>
            <h3>"Changes to save"</h3>
            {move || {
                let c = changes.get();
                if c.is_empty() { view! { <p class="small muted">"No changes yet."</p> }.into_any() } else { view! { <div class="changes">{changes_view(c)}</div> }.into_any() }
            }}
            <div class="actions">
                <button class="button primary" disabled=move || busy.get() || changes.with(|c| c.is_empty()) on:click=save>"Save and publish"</button>
                <button class="button" on:click=move |_| on_done.run(false)>"Cancel"</button>
                {move || note.get().map(|n| view! { <p class="error">{n}</p> })}
            </div>
        </section>
    }
}

fn original_sort(row: &Value) -> Option<f64> {
    row["sort"].as_f64()
}

fn draft_of(row: StoredValue<Value>, topic: RwSignal<String>, secs: RwSignal<Vec<SecEd>>) -> Snapshot {
    row.with_value(|r| Snapshot {
        topic: topic.get().trim().to_string(),
        sort: original_sort(r),
        removed: r["removed"].as_bool().unwrap_or(false),
        sections: secs.get().iter().map(SecEd::sec).filter(|x| !x.is_empty()).collect(),
    })
}

fn section_editor(x: SecEd, course: StoredValue<CourseInfo>) -> AnyView {
    match x.kind.get_value().as_str() {
        "explain" => view! {
            <div class="split">
                <textarea rows="12" placeholder="Explain the grammar in your own words. Markdown: blank line between paragraphs, \"- \" for a list, **bold**, *italic*." prop:value=move || x.explain.get() on:input=move |ev| x.explain.set(event_target_value(&ev))></textarea>
                <div class="prose preview">{move || text::markdown(&x.explain.get())}</div>
            </div>
            <For each=move || x.tables.get() key=|t| t.key children=move |t: TableEd| view! {
                <div class="table-ed">
                    <div class="fields">
                        <label>"Title" <input placeholder="a-stem masculine nouns" prop:value=move || t.title.get() on:input=move |ev| t.title.set(event_target_value(&ev)) /></label>
                        <label>"Headword" <input prop:value=move || t.headword.get() on:input=move |ev| t.headword.set(event_target_value(&ev)) /></label>
                        <label>"Gloss" <input prop:value=move || t.gloss.get() on:input=move |ev| t.gloss.set(event_target_value(&ev)) /></label>
                    </div>
                    <div class="split">
                        <label>"Cells: the first line holds the column labels; then one row per line, its label first. Separate with |, alternatives with /."
                            <textarea rows="6" prop:value=move || t.grid.get() on:input=move |ev| t.grid.set(event_target_value(&ev))></textarea>
                        </label>
                        <div>{move || text::table(t.value())}</div>
                    </div>
                    <Verify course text=Signal::derive(move || t.forms()) />
                    <button class="small bad" on:click=move |_| x.tables.update(|v| v.retain(|y| y.key != t.key))>"Remove table"</button>
                </div>
            } />
            <button class="small" on:click=move |_| x.tables.update(|v| v.push(TableEd::new(&json!({ "cols": ["sg", "pl"], "rows": ["nom", "acc"], "cells": [["", ""], ["", ""]] }))))>"+ Paradigm table"</button>
        }
        .into_any(),
        kind => {
            let words = kind == "words";
            let f = if words { WORD_FIELDS } else { LETTER_FIELDS };
            let heads = if words { ["Headword", "Gloss", "Part of speech"] } else { ["Letter", "Romanised", "Sound"] };
            view! {
                <table class="rows-ed">
                    <thead><tr>{heads.iter().map(|h| view! { <th>{*h}</th> }).collect_view()}<th></th></tr></thead>
                    <tbody>
                        <For each=move || x.rows.get() key=|r| r.key children=move |r: RowEd| {
                            let idx = move || x.rows.with(|v| v.iter().position(|y| y.key == r.key).unwrap_or(0));
                            view! {
                                <tr>
                                    <td><input class="serif" prop:value=move || r.a.get() on:input=move |ev| r.a.set(event_target_value(&ev)) /></td>
                                    <td><input prop:value=move || r.b.get() on:input=move |ev| r.b.set(event_target_value(&ev)) /></td>
                                    <td><input prop:value=move || r.c.get() on:input=move |ev| r.c.set(event_target_value(&ev)) /></td>
                                    <td class="nowrap">
                                        <button class="small" on:click=move |_| { let i = idx(); x.rows.update(|v| move_in(v, i, true)) }>"↑"</button>
                                        <button class="small" on:click=move |_| { let i = idx(); x.rows.update(|v| move_in(v, i, false)) }>"↓"</button>
                                        <button class="small bad" on:click=move |_| x.rows.update(|v| v.retain(|y| y.key != r.key))>"✕"</button>
                                    </td>
                                </tr>
                            }
                        } />
                    </tbody>
                </table>
                <button class="small" on:click=move |_| x.rows.update(|v| v.push(RowEd::new(&json!({}), f)))>{if words { "+ Word" } else { "+ Letter" }}</button>
                <Verify course text=Signal::derive(move || x.rows.get().iter().map(|r| r.a.get()).collect::<Vec<_>>().join(" ")) />
                {words.then(|| view! { <p class="small muted">"Headwords are checked against the verifier; a number after a headword (\"viharati 1\") tells homonyms apart and isn't shown to learners."</p> })}
            }
            .into_any()
        }
    }
}

// ------------------------------------------------------------------ new exercises
pub const TEMPLATES: &[(&str, &str)] = &[
    ("into-target", "Translate into the language"),
    ("into-english", "Translate into English"),
    ("make-form", "Grammar: give the form (conjugate or decline)"),
    ("parse-form", "Grammar: what form is this?"),
    ("letters", "Letter drills from this lesson's letters"),
];

/// A new exercise from a typed template. The template decides the direction, how answers
/// are marked, and the word tiles; the scholar writes the sentence and its translation.
#[component]
pub fn NewExercise(course: StoredValue<CourseInfo>, lesson: StoredValue<Value>, existing: Signal<Vec<(String, String)>>, on_done: Callback<()>) -> impl IntoView {
    let script = lesson.with_value(|l| l["kind"] == "script");
    let template = RwSignal::new(if script { "letters" } else { "into-target" }.to_string());
    let prompt = RwSignal::new(String::new());
    let answer = RwSignal::new(String::new());
    let also = RwSignal::new(String::new());
    let msg = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let lang = course.with_value(|c| c.language.clone());
    let head = RwSignal::new(String::new());
    let target_text = Signal::derive(move || match template.get().as_str() { "into-target" => answer.get(), "make-form" => format!("{} {}", head.get(), answer.get()), _ => prompt.get() });
    // The verifier's reading of a form, as words a learner can answer with.
    let fill = move |_| {
        let (cur, w) = (course.with_value(|c| c.id.clone()), prompt.get_untracked());
        spawn_local(async move {
            let rows: Vec<Value> = db().rpc("check_forms", &json!({ "cur": cur, "words": tokens(&w) })).await.unwrap_or_default();
            match rows.first().map(|r| parse_answers(&r["analyses"])) {
                Some(a) if !a.is_empty() => { answer.set(a[0].clone()); also.set(a[1..].join("\n")); }
                _ => msg.set(Some("The verifier doesn't know this form; write the answer yourself.".into())),
            }
        });
    };
    let letters = move || lesson.with_value(|l| sections(&l["intro"]).into_iter().flat_map(|x| x.letters).collect::<Vec<_>>());
    let save = move |_| {
        let t = template.get_untracked();
        let (cur, num) = lesson.with_value(|l| (s(l, "curriculum_id"), l["number"].as_i64().unwrap_or(0)));
        let (code, licence) = course.with_value(|c| (c.language_id.clone(), c.licence.clone()));
        let distractors = lesson.with_value(|l| lesson_forms(&l["intro"]));
        let glosses = lesson.with_value(|l| sections(&l["intro"]).into_iter().flat_map(|x| x.words).map(|w| s(&w, "gloss")).collect::<Vec<_>>());
        let ex = existing.get_untracked();
        let glossed: Vec<(String, String)> = lesson.with_value(|l| sections(&l["intro"]).into_iter().flat_map(|x| x.words).map(|w| (s(&w, "headword").trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ').to_string(), s(&w, "gloss"))).collect());
        let readings = lesson.with_value(|l| table_readings(&l["intro"]));
        let (p, a) = (prompt.get_untracked().trim().to_string(), answer.get_untracked().trim().to_string());
        let h = head.get_untracked().trim().to_string();
        let alts: Vec<String> = also.get_untracked().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        busy.set(true);
        spawn_local(async move {
            let rows = match t.as_str() {
                "letters" => letter_items(&cur, num, &code, &licence, &letters(), &ex),
                _ if p.is_empty() || a.is_empty() => {
                    busy.set(false);
                    return msg.set(Some("Write both the prompt and the answer.".into()));
                }
                "into-target" => vec![sentence_item(&cur, num, &code, &licence, true, &p, &a, &alts, &distractors).await],
                "make-form" if h.is_empty() => {
                    busy.set(false);
                    return msg.set(Some("Name the word to inflect.".into()));
                }
                // The same shape as the engine's grammar drills (templates grammar:produce and
                // grammar:parse): "{headword} (gloss): description" marks the target-language word.
                "make-form" => {
                    let gloss = glossed.iter().find(|(w, _)| *w == h).map(|(_, g)| format!(" ({g})")).unwrap_or_default();
                    let mut v = sentence_item(&cur, num, &code, &licence, true, &format!("{{{h}}}{gloss}: {p}"), &a, &[], &distractors).await;
                    v["template"] = json!("grammar:produce");
                    vec![v]
                }
                "parse-form" => {
                    let mut v = sentence_item(&cur, num, &code, &licence, false, &p, &a, &alts, &[]).await;
                    let mut other = readings.clone();
                    let mine: Vec<String> = v["accepted_answers"].as_array().map(|x| x.iter().filter_map(|y| y.as_str().map(str::to_string)).collect()).unwrap_or_default();
                    other.retain(|r| !mine.contains(r));
                    v["tiles"] = json!(tiles(&[a.clone()], &other, &p));
                    let into = sentence_item(&cur, num, &code, &licence, true, &a, &p, &[], &[]).await;
                    v["slots"] = into["slots"].clone();
                    v["template"] = json!("grammar:parse");
                    vec![v]
                }
                _ => vec![sentence_item(&cur, num, &code, &licence, false, &p, &a, &alts, &english_distractors(&glosses)).await],
            };
            if rows.is_empty() {
                busy.set(false);
                return msg.set(Some("Nothing to add: every letter already has its drills.".into()));
            }
            let n = rows.len();
            let r = db().post("items", &Value::Array(rows)).await;
            busy.set(false);
            match r {
                Ok(()) => {
                    prompt.set(String::new());
                    answer.set(String::new());
                    head.set(String::new());
                    also.set(String::new());
                    msg.set(Some(format!("Added {n} exercise{}; live in Bahussuta now.", if n == 1 { "" } else { "s" })));
                    on_done.run(());
                }
                Err(e) => msg.set(Some(e)),
            }
        });
    };
    view! {
        <section class="panel">
            <div class="head"><h2>"New exercise"</h2></div>
            <label>"Template"
                <select on:change=move |ev| template.set(event_target_value(&ev))>
                    {TEMPLATES.iter().filter(|(k, _)| script == (*k == "letters")).map(|(k, l)| {
                        let label = if *k == "into-target" { format!("Translate into {}", lang) } else { l.to_string() };
                        view! { <option value=*k selected=move || template.get() == *k>{label}</option> }
                    }).collect_view()}
                </select>
            </label>
            {move || match template.get().as_str() {
                "letters" => view! {
                    <p class="small muted">"Makes two drills for each letter in this lesson's Letters sections that doesn't have them yet: letter → romanisation and back (or sound → spelling, for a romanised language). The other letters are the tiles."</p>
                }.into_any(),
                "make-form" => view! {
                    <div class="stack">
                        <div class="fields">
                            <label>"Word (the dictionary form)" <input class="serif" placeholder="viharati" prop:value=move || head.get() on:input=move |ev| head.set(event_target_value(&ev)) /></label>
                            <label>"Form to give" <input placeholder="3rd person plural, present" prop:value=move || prompt.get() on:input=move |ev| prompt.set(event_target_value(&ev)) /></label>
                            <label>"Answer" <input class="serif" placeholder="viharanti" prop:value=move || answer.get() on:input=move |ev| answer.set(event_target_value(&ev)) /></label>
                        </div>
                        <Verify course text=target_text />
                        <p class="small muted">"Learners see “viharati (live): 3rd person plural present” and build or type the form; a wrong form of the right word is marked as such. The tiles are other forms from this lesson's tables."</p>
                    </div>
                }.into_any(),
                "parse-form" => view! {
                    <div class="stack">
                        <label>"Form (the prompt)" <input class="serif" placeholder="viharanti" prop:value=move || prompt.get() on:input=move |ev| prompt.set(event_target_value(&ev)) /></label>
                        <Verify course text=target_text />
                        <label>"Answer" <input placeholder="3rd plural present" prop:value=move || answer.get() on:input=move |ev| answer.set(event_target_value(&ev)) /></label>
                        <div><button class="small" on:click=fill>"Fill in from the verifier's analysis"</button></div>
                        <label>"Also accept (one per line; e.g. another reading of an ambiguous form)" <textarea rows="2" prop:value=move || also.get() on:input=move |ev| also.set(event_target_value(&ev))></textarea></label>
                        <p class="small muted">"Learners answer from tiles (grammar terms) or type. Every reading listed is accepted."</p>
                    </div>
                }.into_any(),
                t => {
                    let into = t == "into-target";
                    view! {
                        <div class="stack">
                            <label>{if into { "English sentence (the prompt)".to_string() } else { format!("{} sentence (the prompt)", course.with_value(|c| c.language.clone())) }}
                                <input prop:value=move || prompt.get() on:input=move |ev| prompt.set(event_target_value(&ev)) /></label>
                            <label>{if into { format!("{} answer", course.with_value(|c| c.language.clone())) } else { "English answer".to_string() }}
                                <input prop:value=move || answer.get() on:input=move |ev| answer.set(event_target_value(&ev)) /></label>
                            <Verify course text=target_text />
                            {(!into).then(|| view! {
                                <label>"Also accept (one English answer per line)" <textarea rows="2" prop:value=move || also.get() on:input=move |ev| also.set(event_target_value(&ev))></textarea></label>
                            })}
                            <p class="small muted">{if into {
                                "Learners build the answer from word tiles (its words plus a few forms from this lesson) or type it. Word order is free; each word is marked on its own, so they're told which form is wrong."
                            } else {
                                "Learners build the English from tiles (its words plus a few glosses from this lesson) or type it; any answer listed is accepted."
                            }}</p>
                        </div>
                    }.into_any()
                }
            }}
            <div class="actions">
                <button class="button primary" disabled=move || busy.get() on:click=save>"Add exercise"</button>
                {move || msg.get().map(|m| view! { <span class="small muted">{m}</span> })}
            </div>
            <p class="small muted">"New exercises are published under the course licence (" {course.with_value(|c| c.licence.clone())} ") with your name in the history."</p>
        </section>
    }
}

/// Target-language forms already in the lesson (table cells, headwords), for tiles.
fn lesson_forms(intro: &Value) -> Vec<String> {
    let mut out = vec![];
    for x in sections(intro) {
        for t in &x.tables {
            for row in arr(&t["cells"]) {
                for c in strs(&row) {
                    out.extend(c.split('/').map(|f| f.trim().to_lowercase()).filter(|f| !f.is_empty() && f != "–"));
                }
            }
        }
        for w in &x.words {
            out.push(s(w, "headword").trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ').to_lowercase());
        }
    }
    out
}

/// The readings a lesson's paradigm tables teach ("nominative plural"), as parse tiles.
fn table_readings(intro: &Value) -> Vec<String> {
    let mut out = vec![];
    for x in sections(intro) {
        for t in &x.tables {
            let (rf, cf) = (s(t, "row_feature"), s(t, "col_feature"));
            for r in strs(&t["rows"]) {
                for c in strs(&t["cols"]) {
                    let f: Map<String, Value> = [(rf.clone(), json!(r)), (cf.clone(), json!(c))].into_iter().filter(|(k, _)| !k.is_empty()).collect();
                    out.extend(parse_answers(&json!([{ "source": "table", "features": f }])));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Each reading the verifier knows, as plain grammar words ("3rd plural present").
fn parse_answers(v: &Value) -> Vec<String> {
    const ORDER: [&str; 8] = ["person", "case", "number", "gender", "tense", "mood", "voice", "degree"];
    let all = arr(v);
    let src = if all.iter().any(|a| a["source"] == "exercise") { "exercise" } else { "table" };
    let mut out: Vec<String> = all
        .iter()
        .filter(|a| a["source"] == src)
        .filter_map(|a| a["features"].as_object().map(|o| {
            let mut kv: Vec<(&String, &Value)> = o.iter().collect();
            kv.sort_by_key(|(k, _)| ORDER.iter().position(|x| x == k).unwrap_or(99));
            kv.iter().filter_map(|(_, x)| x.as_str()).map(|x| text::label(x).to_lowercase()).collect::<Vec<_>>().join(" ")
        }))
        .filter(|x| !x.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn english_distractors(glosses: &[String]) -> Vec<String> {
    glosses.iter().filter_map(|g| g.split([',', ';']).next()).map(|g| g.trim().trim_start_matches("to ").to_lowercase()).filter(|g| !g.is_empty() && !g.contains(' ')).collect()
}

/// Up to three distractors not already among the answer's words, picked deterministically.
fn tiles(words: &[String], pool: &[String], seed: &str) -> Vec<String> {
    let mut pool: Vec<String> = pool.iter().filter(|p| !words.contains(p)).cloned().collect();
    pool.sort();
    pool.dedup();
    let h = seed.bytes().fold(7usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    let mut out = words.to_vec();
    for k in 0..pool.len().min(3) {
        let i = (h + k * 7) % pool.len();
        out.push(pool.remove(i));
    }
    out.sort();
    out
}

#[allow(clippy::too_many_arguments)]
async fn sentence_item(cur: &str, lesson: i64, code: &str, licence: &str, into: bool, prompt: &str, answer: &str, alts: &[String], pool: &[String]) -> Value {
    let target = if into { answer } else { prompt };
    let words = tokens(target);
    let rows: Vec<Value> = db().rpc("check_forms", &json!({ "cur": cur, "words": words })).await.unwrap_or_default();
    let unknown: Vec<String> = rows.iter().filter(|r| r["known"] == false).map(|r| s(r, "word")).collect();
    let checks: Vec<Value> = rows
        .iter()
        .map(|r| json!({ "name": if r["known"] == true { "known form" } else { "unknown form" }, "ok": r["known"] == true, "detail": format!("{}: {}", s(r, "word"), if r["known"] == true { analyses(&r["analyses"]) } else { "not among the course's verified forms".into() }) }))
        .collect();
    let verification = json!({ "status": if unknown.is_empty() { "pass" } else { "flag" }, "checks": checks, "note": "Written by a scholar in Saṅgīti studio." });
    let id = new_id(&format!("{cur}-l{lesson}-studio-"));
    if into {
        // Each word of the answer is a slot, marked on its own; its grammar (when the
        // verifier knows exactly one reading) is what the learner is told on a wrong form.
        let slots: Vec<Value> = words
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let a = rows.iter().find(|r| s(r, "word") == *w).map(|r| arr(&r["analyses"])).unwrap_or_default();
                // Prefer the readings from verified exercises (full feature sets), then tables.
                let pick = |src: &str| a.iter().filter(|x| x["source"] == src).map(|x| &x["features"]).collect::<Vec<&Value>>();
                let feats = Some(pick("exercise")).filter(|f| !f.is_empty()).unwrap_or_else(|| pick("table"));
                let one = feats.first().filter(|f| feats.iter().all(|g| g == *f)).map(|f| (*f).clone()).unwrap_or(json!({}));
                let head = a.first().map(|x| s(x, "headword")).unwrap_or_else(|| w.clone());
                json!({ "slot": format!("W{}", i + 1), "form": w, "accepted_forms": [w], "features": one, "headword": head })
            })
            .collect();
        json!({ "id": id, "curriculum_id": cur, "lesson": lesson, "direction": format!("en->{code}"), "template": "studio:into-target",
                "prompt": prompt, "answer": answer, "accepted_answers": [answer], "tiles": tiles(&words, pool, &id), "slots": slots,
                "verification": verification, "licence": licence, "status": "corrected" })
    } else {
        let mut accepted = vec![answer.to_string()];
        accepted.extend(alts.iter().cloned());
        let en = tokens(answer);
        json!({ "id": id, "curriculum_id": cur, "lesson": lesson, "direction": format!("{code}->en"), "template": "studio:into-english",
                "prompt": prompt, "answer": answer, "accepted_answers": accepted, "tiles": tiles(&en, pool, &id), "slots": [],
                "verification": verification, "licence": licence, "status": "corrected" })
    }
}

fn letter_items(cur: &str, lesson: i64, code: &str, licence: &str, letters: &[Value], existing: &[(String, String)]) -> Vec<Value> {
    let romanised = letters.iter().all(|l| s(l, "glyph") == s(l, "roman"));
    let mut out = vec![];
    for l in letters {
        let (g, r, snd) = (s(l, "glyph"), s(l, "roman"), s(l, "sound"));
        let dirs: Vec<(&str, String, String, Vec<String>)> = if romanised {
            vec![("sound->glyph", snd.clone(), g.clone(), letters.iter().map(|x| s(x, "glyph")).collect())]
        } else {
            vec![
                ("glyph->roman", g.clone(), r.clone(), letters.iter().map(|x| s(x, "roman")).collect()),
                ("roman->glyph", r.clone(), g.clone(), letters.iter().map(|x| s(x, "glyph")).collect()),
            ]
        };
        for (dir, prompt, answer, pool) in dirs {
            if prompt.is_empty() || answer.is_empty() || existing.iter().any(|(d, p)| d == dir && *p == prompt) {
                continue;
            }
            let id = new_id(&format!("{cur}-l{lesson}-studio-"));
            let mut t = tiles(&[answer.clone()], &pool, &id);
            t.dedup();
            out.push(json!({ "id": id, "curriculum_id": cur, "lesson": lesson, "direction": dir, "template": "studio:letters",
                "prompt": prompt, "answer": answer, "accepted_answers": [answer], "tiles": t, "slots": [],
                "verification": { "status": "pass", "checks": [], "note": snd }, "sources": [format!("language-pack:{code}")], "licence": licence, "status": "corrected" }));
        }
    }
    out
}

// ------------------------------------------------------------------ history
/// Every version of a lesson, newest first: who made it, when, and what changed, with the
/// before and after of each section, and a button to restore an earlier version.
#[component]
pub fn LessonVersions(row: StoredValue<Value>, ctx: Ctx, can_edit: bool, on_change: Callback<()>) -> impl IntoView {
    let data = RwSignal::new(None::<Result<Vec<Value>, String>>);
    let (cur, num) = row.with_value(|r| (s(r, "curriculum_id"), r["number"].as_i64().unwrap_or(0)));
    let key = format!("{cur}/{num}");
    {
        let (cur, key) = (cur.clone(), key.clone());
        spawn_local(async move {
            let r = async {
                let mut ch: Vec<Value> = db().get(&format!("content_history?table_name=eq.lessons&row_key=eq.{}&order=changed_at.asc,id.asc", enc(&key))).await?;
                let rv: Vec<Value> = db().get(&format!("lesson_reviews?curriculum_id=eq.{}&lesson=eq.{num}&order=created_at.asc", enc(&cur))).await?;
                ch.extend(rv.into_iter().map(|r| json!({ "review": r, "changed_at": r["created_at"] })));
                ch.sort_by(|a, b| s(a, "changed_at").cmp(&s(b, "changed_at")));
                Ok::<_, String>(ch)
            }
            .await;
            data.set(Some(r));
        });
    }
    let msg = RwSignal::new(None::<String>);
    move || match data.get() {
        None => view! { <p class="muted small">"Loading…"</p> }.into_any(),
        Some(Err(e)) => view! { <p class="error">{e}</p> }.into_any(),
        Some(Ok(list)) => {
            // Version k is what history entry k replaced; the one after it is the next entry's
            // previous version, or the lesson as it is now.
            let edits: Vec<&Value> = list.iter().filter(|h| h.get("review").is_none()).collect();
            let current = row.get_value();
            let mut entries: Vec<AnyView> = vec![];
            for h in &list {
                let at = s(h, "changed_at").chars().take(16).collect::<String>().replace('T', " ");
                if let Some(r) = h.get("review") {
                    let who = ctx.name(&r["reviewer"].as_str().map(str::to_string));
                    let what = match r["decision"].as_str() { Some("accept") => "approved the notes", Some("reject") => "rejected the notes", _ => "corrected the notes" };
                    let note = r["notes"].as_str().map(|n| format!(": “{n}”")).unwrap_or_default();
                    entries.push(view! { <li><time>{at}</time> " " {who} " " {what} {note}</li> }.into_any());
                    continue;
                }
                let k = edits.iter().position(|e| std::ptr::eq(*e, h)).unwrap_or(0);
                let before_row = &h["previous"];
                let after_row = edits.get(k + 1).map(|e| e["previous"].clone()).unwrap_or_else(|| current.clone());
                let who = ctx.name(&h["changed_by"].as_str().map(str::to_string));
                let latest = k + 1 == edits.len();
                if h["operation"] == "INSERT" {
                    entries.push(view! { <li><time>{at}</time> " " {who} " created this lesson"</li> }.into_any());
                    continue;
                }
                let changes = diff(&Snapshot::of(before_row), &Snapshot::of(&after_row));
                if changes.is_empty() {
                    continue;
                }
                let restore_row = before_row.clone();
                let restore = {
                    let (cur, restore_row) = (cur.clone(), restore_row.clone());
                    move |_| {
                        let (cur, r) = (cur.clone(), restore_row.clone());
                        spawn_local(async move {
                            let body = json!({ "topic": r["topic"], "sort": r["sort"], "removed": r["removed"].as_bool().unwrap_or(false), "intro": r["intro"] });
                            match db().patch(&format!("lessons?curriculum_id=eq.{}&number=eq.{num}", enc(&cur)), &body).await {
                                Ok(1) => on_change.run(()),
                                Ok(_) => msg.set(Some("Not allowed.".into())),
                                Err(e) => msg.set(Some(e)),
                            }
                        });
                    }
                };
                let state = if latest { "replaced by the live version" } else { "later replaced" };
                entries.push(view! {
                    <li>
                        <details>
                            <summary><time>{at}</time> " " {who} ": "
                                {changes.len()} {if changes.len() == 1 { " change" } else { " changes" }}</summary>
                            <div class="changes">{changes_view(changes)}</div>
                            <p class="small muted">"The “before” version was " {state} " at this time. "
                                {can_edit.then(|| view! { <button class="link" on:click=restore>"Restore the “before” version"</button> })}</p>
                        </details>
                    </li>
                }.into_any());
            }
            entries.reverse();
            if entries.is_empty() {
                return view! { <p class="muted small">"No edits or reviews yet: this is the ingestion engine's version."</p> }.into_any();
            }
            view! { <ul class="history">{entries}</ul> {move || msg.get().map(|m| view! { <p class="error">{m}</p> })} }.into_any()
        }
    }
}
