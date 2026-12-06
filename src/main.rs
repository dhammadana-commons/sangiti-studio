//! Saṅgīti Studio: scholars sign in, review what the ingestion engine proposed (exercises
//! and lesson notes), correct it, and editors shape curricula. Every decision is a row in
//! Saṅgīti with the scholar's id; the database applies it and keeps the history.

mod api;
mod builder;
mod text;

use api::{enc, Config, Db, Session};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use wasm_bindgen::JsCast;

// ------------------------------------------------------------------ rows
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Scholar {
    pub user_id: String,
    pub display_name: String,
    #[serde(default)]
    pub affiliation: Option<String>,
    #[serde(default)]
    pub orcid: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    pub role: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Curriculum {
    id: String,
    title: String,
    #[serde(default)]
    credit: Option<String>,
    status: String,
    language_id: String,
    #[serde(default)]
    order_source: Option<Value>,
    /// Shown in Bahussuta's store builds (migration 0008); absent before it is applied.
    #[serde(default)]
    store_ready: bool,
    #[serde(default)]
    store_ready_at: Option<String>,
    /// The curriculum's text, embedded for its `archived` flag (migration 0006).
    #[serde(default)]
    texts: Option<TextFlags>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
struct TextFlags {
    #[serde(default)]
    archived: bool,
}

impl Curriculum {
    /// Archived texts (non-Buddhist courses retired in Dec 2026) stay in the database but
    /// are hidden from learners; the studio hides them too unless asked.
    fn archived(&self) -> bool {
        self.texts.as_ref().is_some_and(|t| t.archived)
    }
}

/// Review coverage of a course (view course_readiness), shown next to the store flag.
#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Readiness {
    items: i64,
    items_reviewed: i64,
    items_proposed: i64,
    lessons: i64,
    lesson_notes_reviewed: i64,
    readings: i64,
    readings_reviewed: i64,
}

impl Readiness {
    /// The suggested bar: nothing left in 'proposed'. Advisory; the admin decides.
    fn gaps(&self) -> Vec<String> {
        let mut g = Vec::new();
        if self.items_proposed > 0 {
            g.push(format!("{} of {} exercises not yet reviewed", self.items_proposed, self.items));
        }
        if self.lesson_notes_reviewed < self.lessons {
            g.push(format!("{} of {} lesson notes not yet reviewed", self.lessons - self.lesson_notes_reviewed, self.lessons));
        }
        if self.readings_reviewed < self.readings {
            g.push(format!("{} of {} readings not yet reviewed", self.readings - self.readings_reviewed, self.readings));
        }
        g
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Lesson {
    curriculum_id: String,
    number: i64,
    topic: String,
    kind: String,
    #[serde(default)]
    sort: Option<f64>,
    #[serde(default)]
    intro: Value,
    intro_status: String,
    #[serde(default)]
    removed: bool,
    #[serde(default)]
    edited_by: Option<String>,
    #[serde(default)]
    edited_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Item {
    id: String,
    lesson: i64,
    direction: String,
    prompt: String,
    answer: String,
    #[serde(default)]
    accepted_answers: Vec<String>,
    #[serde(default)]
    tiles: Vec<String>,
    #[serde(default)]
    verification: Value,
    status: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Count {
    curriculum_id: String,
    lesson: i64,
    status: String,
    n: i64,
}

#[derive(Clone, PartialEq)]
enum Me {
    Loading,
    SignedOut,
    Unregistered(Session),
    Ready(Session, Scholar),
    Failed(String),
}

impl Me {
    fn role(&self) -> &str {
        match self {
            Me::Ready(_, s) => &s.role,
            _ => "",
        }
    }
    fn reviews(&self) -> bool {
        matches!(self.role(), "scholar" | "editor" | "admin")
    }
    fn edits(&self) -> bool {
        matches!(self.role(), "editor" | "admin")
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Route {
    Home,
    Course(String),
    Lesson(String, i64),
    People,
    Profile,
}

impl Route {
    fn parse() -> Route {
        let hash = web_sys::window().and_then(|w| w.location().hash().ok()).unwrap_or_default();
        let parts: Vec<String> = hash
            .trim_start_matches('#')
            .trim_start_matches('/')
            .split('/')
            .map(|p| js_sys::decode_uri_component(p).ok().and_then(|s| s.as_string()).unwrap_or_default())
            .collect();
        match parts.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
            ["c", c] => Route::Course(c.to_string()),
            ["c", c, n] => n.parse().map(|n| Route::Lesson(c.to_string(), n)).unwrap_or(Route::Home),
            ["people"] => Route::People,
            ["me"] => Route::Profile,
            _ => Route::Home,
        }
    }
}

pub fn db() -> Db {
    Db { cfg: api::config() }
}

/// Everything the pages share: who is signed in, and colleagues' names for attribution.
#[derive(Clone, Copy)]
pub struct Ctx {
    me: RwSignal<Me>,
    names: RwSignal<HashMap<String, String>>,
}

impl Ctx {
    pub fn name(&self, id: &Option<String>) -> String {
        match id {
            Some(id) => self.names.with(|n| n.get(id).cloned()).unwrap_or_else(|| "a former scholar".into()),
            None => "the ingestion engine".into(),
        }
    }
}

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    let cfg = api::config();
    let me = RwSignal::new(Me::Loading);
    let names = RwSignal::new(HashMap::new());
    let ctx = Ctx { me, names };
    let sign_in_error = RwSignal::new(None::<String>);
    if let Err(e) = api::session_from_url() {
        sign_in_error.set(Some(e));
    }
    let route = RwSignal::new(Route::parse());
    let _ = window_event_listener(leptos::ev::hashchange, move |_| route.set(Route::parse()));

    let load_me = move || {
        spawn_local(async move {
            let cfg = api::config();
            let Some(s) = api::fresh(&cfg).await else { return me.set(Me::SignedOut) };
            match db().get::<Vec<Scholar>>(&format!("scholars?user_id=eq.{}&select=*", s.user_id)).await {
                Ok(rows) => match rows.into_iter().next() {
                    Some(sch) => {
                        if matches!(sch.role.as_str(), "scholar" | "editor" | "admin") {
                            if let Ok(all) = db().get::<Vec<Scholar>>("scholars?select=user_id,display_name,role").await {
                                names.set(all.into_iter().map(|x| (x.user_id, x.display_name)).collect());
                            }
                        }
                        me.set(Me::Ready(s, sch));
                    }
                    None => me.set(Me::Unregistered(s)),
                },
                Err(e) => me.set(Me::Failed(e)),
            }
        })
    };
    load_me();

    let sign_out = move |_| {
        spawn_local(async move {
            let cfg = api::config();
            if let Some(s) = api::load_session() {
                api::sign_out(&cfg, &s).await;
            }
            me.set(Me::SignedOut);
        })
    };

    let reporting = RwSignal::new(false);
    view! {
        <header class="bar">
            <a class="brand" href="#/"><span class="brand-logo" role="img" aria-label="Dhammadāna"></span>"Saṅgīti "<span>"studio"</span></a>
            <button class="link report" on:click=move |_| reporting.set(true)>"Report a problem"</button>
            {move || match me.get() {
                Me::Ready(_, s) => view! {
                    <nav>
                        {(s.role == "admin").then(|| view! { <a href="#/people">"People"</a> })}
                        <a href="#/me">{s.display_name.clone()} <span class="role">{s.role.clone()}</span></a>
                        <button class="link" on:click=sign_out>"Sign out"</button>
                    </nav>
                }.into_any(),
                Me::Unregistered(_) | Me::Failed(_) => view! { <nav><button class="link" on:click=sign_out>"Sign out"</button></nav> }.into_any(),
                _ => ().into_any(),
            }}
        </header>
        {move || reporting.get().then(|| view! { <Report route open=reporting /> })}
        <main>
            {move || match me.get() {
                Me::Loading => view! { <p class="muted">"Loading…"</p> }.into_any(),
                Me::SignedOut => view! { <SignIn cfg=cfg.clone() error=sign_in_error /> }.into_any(),
                Me::Failed(e) => view! { <p class="error">{e}</p> }.into_any(),
                Me::Unregistered(s) => view! { <Register session=s on_done=Callback::new(move |_| load_me()) /> }.into_any(),
                Me::Ready(_, s) if s.role == "blocked" => view! {
                    <section class="panel">
                        <h1>"Account blocked"</h1>
                        <p>"An admin has blocked this account, so it can't make changes. You can still browse the courses. If you think this is a mistake, contact the project."</p>
                    </section>
                    <Pages route ctx />
                }.into_any(),
                Me::Ready(_, s) if s.role == "pending" => view! {
                    <section class="panel">
                        <h1>"Waiting for approval"</h1>
                        <p>"Thanks, " {s.display_name.clone()} ". An admin will approve your account; you can browse courses meanwhile."</p>
                    </section>
                    <Pages route ctx />
                }.into_any(),
                Me::Ready(..) => view! { <Pages route ctx /> }.into_any(),
            }}
        </main>
    }
}

#[component]
fn Pages(route: RwSignal<Route>, ctx: Ctx) -> impl IntoView {
    move || match route.get() {
        Route::Home => view! { <Home /> }.into_any(),
        Route::Course(c) => view! { <Course id=c ctx /> }.into_any(),
        Route::Lesson(c, n) => view! { <LessonPage cur=c number=n ctx /> }.into_any(),
        Route::People => view! { <People ctx /> }.into_any(),
        Route::Profile => view! { <Profile ctx /> }.into_any(),
    }
}

// ------------------------------------------------------------------ sign-in
#[component]
fn SignIn(cfg: Config, error: RwSignal<Option<String>>) -> impl IntoView {
    let email = RwSignal::new(String::new());
    let sent = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let buttons = cfg
        .providers
        .iter()
        .map(|(id, label)| {
            let url = api::sign_in_url(&cfg, id);
            view! { <a class="button provider" href=url>"Continue with " {label.clone()}</a> }
        })
        .collect_view();
    let send = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        spawn_local(async move {
            match api::email_link(&api::config(), email.get_untracked().trim()).await {
                Ok(()) => sent.set(true),
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    };
    view! {
        <section class="panel narrow">
            <span class="brand-logo big" role="img" aria-label="Dhammadāna"></span>
            <h1>"Saṅgīti Studio"</h1>
            <p>"Scholars review and correct the courses Bahussuta teaches: exercises, lesson notes and lesson order. Every decision is recorded under your name."</p>
            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
            <div class="stack">{buttons}</div>
            {cfg.email.then(|| view! {
                <form class="stack" on:submit=send>
                    <label>"Or get a sign-in link by email"
                        <input type="email" required placeholder="you@university.edu" prop:value=move || email.get() on:input=move |ev| email.set(event_target_value(&ev)) />
                    </label>
                    <button class="button" disabled=move || busy.get()>"Email me a link"</button>
                    {move || sent.get().then(|| view! { <p class="ok">"Check your inbox for an email from Supabase Auth and open its link in this browser to sign in. It can take a minute; look in spam too."</p> })}
                </form>
            })}
            <p class="muted small">"New accounts start as pending until an admin approves them. Learners never need an account. "<a href="privacy.html">"Privacy"</a></p>
            <p class="muted small">"The studio and the course engine were written with the help of an AI coding assistant, and some lesson notes, templates and glosses you review here were drafted with it. Exercises are computed by fixed rules, and nothing here calls an AI model. "<a href="https://github.com/dhammadana-commons/sangiti/blob/main/AI-USE.md" target="_blank" rel="noopener">"How AI was and wasn't used"</a></p>
        </section>
    }
}

#[component]
fn Register(session: Session, on_done: Callback<()>) -> impl IntoView {
    let name = RwSignal::new(session.name.clone().unwrap_or_default());
    let affiliation = RwSignal::new(String::new());
    // Signed in with ORCID: the iD and name come from ORCID, so join straight away.
    let from_orcid = session.orcid.clone();
    let orcid = RwSignal::new(from_orcid.clone().unwrap_or_default());
    let error = RwSignal::new(None::<String>);
    let uid = session.user_id.clone();
    let email = session.email.clone();
    let send = move || {
        let body = json!({
            "user_id": uid, "display_name": name.get_untracked().trim(),
            "affiliation": Some(affiliation.get_untracked().trim().to_string()).filter(|s| !s.is_empty()),
            "orcid": Some(orcid.get_untracked().trim().to_string()).filter(|s| !s.is_empty()),
            "email": email,
        });
        spawn_local(async move {
            match db().post("scholars", &body).await {
                Ok(()) => on_done.run(()),
                Err(e) => error.set(Some(e)),
            }
        });
    };
    let submit = { let send = send.clone(); move |ev: leptos::ev::SubmitEvent| { ev.prevent_default(); send() } };
    if from_orcid.is_some() && !name.get_untracked().trim().is_empty() {
        send();
    }
    let locked = from_orcid.is_some();
    view! {
        <section class="panel narrow">
            <h1>"Join as a scholar"</h1>
            <p>"Your name appears beside every review you make."</p>
            <form class="stack" on:submit=submit>
                <label>"Name" <input required prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                <label>"Affiliation" <input placeholder="Optional" prop:value=move || affiliation.get() on:input=move |ev| affiliation.set(event_target_value(&ev)) /></label>
                <label>"ORCID iD" <input readonly=locked placeholder="0000-0000-0000-0000" pattern="\\d{4}-\\d{4}-\\d{4}-\\d{3}[\\dX]" prop:value=move || orcid.get() on:input=move |ev| orcid.set(event_target_value(&ev)) /></label>
                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
                <button class="button primary">"Request access"</button>
            </form>
        </section>
    }
}

// ------------------------------------------------------------------ courses
fn tally(counts: &[Count], cur: &str, lesson: Option<i64>) -> HashMap<String, i64> {
    let mut t = HashMap::new();
    for c in counts.iter().filter(|c| c.curriculum_id == cur && lesson.map_or(true, |l| l == c.lesson)) {
        *t.entry(c.status.clone()).or_insert(0) += c.n;
    }
    t
}

#[component]
fn Progress(t: HashMap<String, i64>) -> impl IntoView {
    let total: i64 = t.values().sum();
    let done = t.get("approved").copied().unwrap_or(0) + t.get("corrected").copied().unwrap_or(0);
    let rejected = t.get("rejected").copied().unwrap_or(0);
    let pct = |n: i64| if total == 0 { 0.0 } else { n as f64 * 100.0 / total as f64 };
    view! {
        <div class="progress" title=format!("{done} reviewed, {rejected} rejected, of {total}")>
            <span class="done" style=format!("width:{}%", pct(done))></span>
            <span class="rejected" style=format!("width:{}%", pct(rejected))></span>
        </div>
        <span class="small muted">{format!("{done}/{total} reviewed")}{(rejected > 0).then(|| format!(", {rejected} rejected"))}</span>
    }
}

#[component]
fn Home() -> impl IntoView {
    let data = RwSignal::new(None::<Result<(Vec<Curriculum>, Vec<Count>), String>>);
    let show_archived = RwSignal::new(false);
    spawn_local(async move {
        let r = async {
            let c = db().get::<Vec<Curriculum>>("curricula?select=*,texts(archived)&order=language_id,id").await?;
            let n = db().get_all::<Count>("item_counts?select=*&order=curriculum_id,lesson,status").await?;
            Ok::<_, String>((c, n))
        }
        .await;
        data.set(Some(r));
    });
    view! {
        <h1>"Courses"</h1>
        {move || match data.get() {
            None => view! { <p class="muted">"Loading…"</p> }.into_any(),
            Some(Err(e)) => view! { <p class="error">{e}</p> }.into_any(),
            Some(Ok((cs, counts))) => {
                let hidden = cs.iter().filter(|c| c.archived()).count();
                let shown: Vec<Curriculum> = cs.into_iter().filter(|c| show_archived.get() || !c.archived()).collect();
                view! {
                {(hidden > 0).then(|| view! {
                    <label class="small muted">
                        <input type="checkbox" prop:checked=move || show_archived.get()
                            on:change=move |_| show_archived.update(|v| *v = !*v) />
                        {format!(" Show {hidden} archived course{}", if hidden == 1 { "" } else { "s" })}
                    </label>
                })}
                <div class="list">
                    {shown.into_iter().map(|c| {
                        let t = tally(&counts, &c.id, None);
                        view! {
                            <a class="row" href=format!("#/c/{}", enc(&c.id))>
                                <div>
                                    <div class="title">{c.title.clone()}</div>
                                    <div class="small muted">{c.language_id.clone()} " · " {c.id.clone()} " · " <span class=format!("badge {}", c.status)>{c.status.clone()}</span>
                                        {c.store_ready.then(|| view! { " " <span class="badge store">"in store builds"</span> })}
                                        {c.archived().then(|| view! { " " <span class="badge">"archived"</span> })}</div>
                                </div>
                                <div class="right"><Progress t /></div>
                            </a>
                        }
                    }).collect_view()}
                </div>
                }.into_any()
            }
        }}
    }
}

#[component]
fn Course(id: String, ctx: Ctx) -> impl IntoView {
    let data = RwSignal::new(None::<Result<(Curriculum, Vec<Lesson>, Vec<Count>), String>>);
    let reload = {
        let id = id.clone();
        move || {
            let id = id.clone();
            spawn_local(async move {
                let r = async {
                    let c = db().get::<Vec<Curriculum>>(&format!("curricula?id=eq.{}&select=*", enc(&id))).await?.into_iter().next().ok_or("No such course")?;
                    let l = db().get::<Vec<Lesson>>(&format!("lessons?curriculum_id=eq.{}&select=curriculum_id,number,topic,kind,sort,intro_status,removed,edited_by,edited_at&order=sort,number", enc(&id))).await?;
                    let n = db().get_all::<Count>(&format!("item_counts?curriculum_id=eq.{}&order=lesson,status", enc(&id))).await?;
                    Ok::<_, String>((c, l, n))
                }
                .await;
                data.set(Some(r));
            })
        }
    };
    reload();
    let reload = StoredValue::new(reload);
    let edits = move || ctx.me.with(|m| m.edits());
    let builds = move || ctx.me.with(|m| m.reviews());
    let note = RwSignal::new(None::<String>);
    view! {
        <p><a href="#/">"‹ Courses"</a></p>
        {move || match data.get() {
            None => view! { <p class="muted">"Loading…"</p> }.into_any(),
            Some(Err(e)) => view! { <p class="error">{e}</p> }.into_any(),
            Some(Ok((c, lessons, counts))) => {
                let src = c.order_source.clone().unwrap_or(Value::Null);
                let cid = c.id.clone();
                let set_status = move |ev: leptos::ev::Event| {
                    let v = event_target_value(&ev);
                    let cid = cid.clone();
                    spawn_local(async move {
                        let r = db().patch(&format!("curricula?id=eq.{}", enc(&cid)), &json!({ "status": v })).await;
                        note.set(Some(match r { Ok(1) => "Status saved.".into(), Ok(_) => "Not allowed.".into(), Err(e) => e }));
                    });
                };
                // Learners see lessons by their place on the path, so label them that way.
                let (mut g, mut sc) = (0, 0);
                let labels: Vec<String> = lessons.iter().map(|l| {
                    if l.removed { "–".to_string() }
                    else if l.kind == "script" { sc += 1; format!("Script {sc}") }
                    // Reading lessons hold a phase-two unit's passage exercises (number 1000 + unit).
                    else if l.kind == "reading" { format!("Unit {}", l.number - 1000) }
                    else { g += 1; format!("Lesson {g}") }
                }).collect();
                let all = StoredValue::new(lessons.clone());
                let on_change = Callback::new(move |_| reload.with_value(|f| f()));
                view! {
                    <h1>{c.title.clone()}</h1>
                    <p class="muted">{c.credit.clone()}</p>
                    {src.get("title").and_then(Value::as_str).map(|t| view! {
                        <p class="small">"Lesson order follows " <i>{t.to_string()}</i>
                            {src.get("author").and_then(Value::as_str).map(|a| format!(" by {a}"))}
                            {src.get("edition").and_then(Value::as_str).map(|e| format!(" ({e})"))} ". "
                            {src.get("note").and_then(Value::as_str).map(str::to_string)}</p>
                    })}
                    <p class="small">"Status: "
                        {if edits() {
                            view! {
                                <select on:change=set_status>
                                    {["draft", "review", "published"].into_iter().map(|s| view! { <option value=s selected=c.status == s>{s}</option> }).collect_view()}
                                </select>
                            }.into_any()
                        } else { view! { <span class=format!("badge {}", c.status)>{c.status.clone()}</span> }.into_any() }}
                        {move || note.get().map(|n| view! { <span class="muted">" " {n}</span> })}
                    </p>
                    <StoreFlag c=c.clone() ctx />
                    <table class="lessons">
                        <thead><tr><th>""</th><th>"Lesson"</th><th>"Notes"</th><th>"Exercises"</th><th>"In Bahussuta"</th>{builds().then(|| view! { <th>""</th> })}</tr></thead>
                        <tbody>
                            {lessons.into_iter().zip(labels).enumerate().map(|(i, (l, label))| {
                                let t = tally(&counts, &c.id, Some(l.number));
                                view! { <LessonRow l label t index=i all builds=builds() ctx on_change /> }
                            }).collect_view()}
                        </tbody>
                    </table>
                    {builds().then(|| view! { <NewLesson all cur=c.id.clone() on_change /> })}
                }.into_any()
            }
        }}
    }
}

/// Whether Bahussuta's store builds (Play Store, App Store) offer this course. Preview builds
/// show every course. A manual admin decision, informed by review coverage.
#[component]
fn StoreFlag(c: Curriculum, ctx: Ctx) -> impl IntoView {
    let ready = RwSignal::new(c.store_ready);
    let since = RwSignal::new(c.store_ready_at.clone());
    let cov = RwSignal::new(None::<Result<Option<Readiness>, String>>);
    let note = RwSignal::new(None::<String>);
    let id = c.id.clone();
    {
        let id = id.clone();
        spawn_local(async move {
            let r = db().get::<Vec<Readiness>>(&format!("course_readiness?curriculum_id=eq.{}", enc(&id))).await;
            cov.set(Some(r.map(|v| v.into_iter().next())));
        });
    }
    let admin = move || ctx.me.with(|m| m.role() == "admin");
    let toggle = move |ev: leptos::ev::Event| {
        let on = event_target_checked(&ev);
        let id = id.clone();
        spawn_local(async move {
            let r = db().patch(&format!("curricula?id=eq.{}", enc(&id)), &json!({ "store_ready": on })).await;
            match r {
                Ok(1) => {
                    ready.set(on);
                    since.set(None);
                    note.set(Some(if on { "Marked store-ready.".into() } else { "Removed from store builds.".into() }));
                }
                Ok(_) => note.set(Some("Not allowed.".into())),
                Err(e) => note.set(Some(e)),
            }
        });
    };
    view! {
        <div class="store">
            <p class="small">
                {move || if admin() {
                    view! {
                        <label><input type="checkbox" prop:checked=move || ready.get() on:change=toggle.clone() />
                            " Ready for the app stores"</label>
                    }.into_any()
                } else if ready.get() {
                    view! { <span class="badge store">"in store builds"</span> }.into_any()
                } else {
                    view! { <span class="badge">"preview builds only"</span> }.into_any()
                }}
                {move || since.get().filter(|_| ready.get()).map(|t| view! { <span class="muted">" since " {t.chars().take(10).collect::<String>()}</span> })}
                {move || note.get().map(|n| view! { <span class="muted">" " {n}</span> })}
            </p>
            <p class="small muted">"Store builds of Bahussuta (Play Store, App Store) offer only courses marked ready; preview builds offer every course. Only admins change this."</p>
            {move || match cov.get() {
                None => None,
                Some(Err(_)) | Some(Ok(None)) => Some(view! { <p class="small muted">"Review coverage isn't available yet (database migration 0008)."</p> }.into_any()),
                Some(Ok(Some(r))) => {
                    let gaps = r.gaps();
                    Some(if gaps.is_empty() {
                        view! { <p class="small">"Everything in this course has been reviewed."</p> }.into_any()
                    } else {
                        view! {
                            <p class="small">{if ready.get() { "Marked ready, but " } else { "Before marking it ready: " }}
                                {gaps.join(", ")} "."</p>
                        }.into_any()
                    })
                }
            }}
        </div>
    }
}

#[component]
fn LessonRow(l: Lesson, label: String, t: HashMap<String, i64>, index: usize, all: StoredValue<Vec<Lesson>>, builds: bool, ctx: Ctx, on_change: Callback<()>) -> impl IntoView {
    let msg = RwSignal::new(None::<String>);
    let key = format!("lessons?curriculum_id=eq.{}&number=eq.{}", enc(&l.curriculum_id), l.number);
    let live = t.iter().filter(|(s, _)| *s != "rejected").map(|(_, n)| n).sum::<i64>() > 0;
    let stylus = if l.removed { ("removed", "Removed") } else if live { ("live", "Live") } else { ("pending", "Not yet: no exercises") };
    // Swap places with the neighbour above or below (both changes are recorded).
    let mv = move |up: bool| {
        let v = all.get_value();
        let j = if up { index.checked_sub(1) } else { Some(index + 1).filter(|j| *j < v.len()) };
        let Some(j) = j else { return };
        let (a, b) = (&v[index], &v[j]);
        let (sa, sb) = (a.sort.unwrap_or(a.number as f64), b.sort.unwrap_or(b.number as f64));
        let (na, nb) = if sa == sb { (if up { sb - 0.5 } else { sb + 0.5 }, sa) } else { (sb, sa) };
        let (ka, kb) = (format!("lessons?curriculum_id=eq.{}&number=eq.{}", enc(&a.curriculum_id), a.number), format!("lessons?curriculum_id=eq.{}&number=eq.{}", enc(&b.curriculum_id), b.number));
        spawn_local(async move {
            let r1 = db().patch(&ka, &json!({ "sort": na })).await;
            let r2 = db().patch(&kb, &json!({ "sort": nb })).await;
            match (r1, r2) { (Ok(1), Ok(1)) => on_change.run(()), (Err(e), _) | (_, Err(e)) => msg.set(Some(e)), _ => msg.set(Some("Not allowed".into())) }
        });
    };
    let removed = l.removed;
    let toggle = move |_| {
        let key = key.clone();
        spawn_local(async move {
            match db().patch(&key, &json!({ "removed": !removed })).await { Ok(1) => on_change.run(()), Ok(_) => msg.set(Some("Not allowed".into())), Err(e) => msg.set(Some(e)) }
        });
    };
    let href = format!("#/c/{}/{}", enc(&l.curriculum_id), l.number);
    let edited = l.edited_by.clone().map(|_| format!("edited by {}{}", ctx.name(&l.edited_by), l.edited_at.as_deref().map(|t| format!(", {}", &t[..10.min(t.len())])).unwrap_or_default()));
    view! {
        <tr class=if removed { "removed" } else { "" }>
            <td><a href=href.clone()>{label}</a></td>
            <td><a href=href.clone()>{l.topic.clone()}</a>{edited.map(|e| view! { <div class="small muted">{e}</div> })}</td>
            <td><span class=format!("badge {}", l.intro_status)>{l.intro_status.clone()}</span></td>
            <td><Progress t /></td>
            <td><span class=format!("badge {}", stylus.0)>{stylus.1}</span></td>
            {builds.then(|| view! {
                <td class="nowrap">
                    <button class="small" title="Earlier on the path" on:click=move |_| mv(true)>"↑"</button>
                    <button class="small" title="Later on the path" on:click=move |_| mv(false)>"↓"</button>
                    <button class=if removed { "small" } else { "small bad" } on:click=toggle>{if removed { "Restore" } else { "Remove" }}</button>
                    {move || msg.get().map(|s| view! { <span class="small error">" " {s}</span> })}
                </td>
            })}
        </tr>
    }
}

/// A new lesson: a topic, its kind, and where it goes on the path. It reaches Bahussuta once
/// it has an exercise.
#[component]
fn NewLesson(all: StoredValue<Vec<Lesson>>, cur: String, on_change: Callback<()>) -> impl IntoView {
    let topic = RwSignal::new(String::new());
    let kind = RwSignal::new("grammar".to_string());
    let after = RwSignal::new(all.with_value(|v| v.len()));
    let msg = RwSignal::new(None::<String>);
    let add = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let v = all.get_value();
        // Scholar-made lessons are numbered from 9001: script lessons use 101+, reading units
        // 1001+, and the ingestion engine's grammar lessons 1+.
        let number = v.iter().map(|l| l.number).max().unwrap_or(0).max(9000) + 1;
        let pos = after.get_untracked().min(v.len());
        let sort_of = |l: &Lesson| l.sort.unwrap_or(l.number as f64);
        let sort = match (pos.checked_sub(1).and_then(|i| v.get(i)), v.get(pos)) {
            (Some(a), Some(b)) => (sort_of(a) + sort_of(b)) / 2.0,
            (Some(a), None) => sort_of(a) + 1.0,
            (None, Some(b)) => sort_of(b) - 1.0,
            (None, None) => 1.0,
        };
        let k = kind.get_untracked();
        let first = builder::Sec::empty(if k == "script" { "letters" } else { "explain" }).to_json();
        let body = json!({ "curriculum_id": cur, "number": number, "topic": topic.get_untracked().trim(), "kind": k, "sort": sort, "intro": { "sections": [first] } });
        let href = format!("#/c/{}/{number}", enc(&cur));
        spawn_local(async move {
            match db().post("lessons", &body).await {
                Ok(()) => { on_change.run(()); let _ = web_sys::window().unwrap().location().set_hash(&href); }
                Err(e) => msg.set(Some(e)),
            }
        });
    };
    view! {
        <form class="panel stack" on:submit=add>
            <h2>"Add a lesson"</h2>
            <div class="fields">
                <label>"Topic" <input required placeholder="e.g. the accusative singular" prop:value=move || topic.get() on:input=move |ev| topic.set(event_target_value(&ev)) /></label>
                <label>"Kind" <select on:change=move |ev| kind.set(event_target_value(&ev))><option value="grammar">"Grammar"</option><option value="script">"Script or sounds"</option></select></label>
                <label>"Place" <select on:change=move |ev| after.set(event_target_value(&ev).parse().unwrap_or(0))>
                    <option value="0">"At the start"</option>
                    {all.get_value().iter().enumerate().map(|(i, l)| view! { <option value=i + 1 selected=i + 1 == all.with_value(|v| v.len())>"After: " {l.topic.clone()}</option> }).collect_view()}
                </select></label>
            </div>
            <div class="actions"><button class="button primary">"Add lesson"</button>{move || msg.get().map(|m| view! { <span class="error">{m}</span> })}</div>
            <p class="small muted">"A new lesson reaches Bahussuta once it has at least one exercise."</p>
        </form>
    }
}

// ------------------------------------------------------------------ a lesson
#[component]
fn LessonPage(cur: String, number: i64, ctx: Ctx) -> impl IntoView {
    let lesson = RwSignal::new(None::<Result<Value, String>>);
    let course = RwSignal::new(None::<Result<builder::CourseInfo, String>>);
    let items = RwSignal::new(None::<Result<Vec<Item>, String>>);
    let filter = RwSignal::new("open".to_string());
    let editing = RwSignal::new(false);
    let history = RwSignal::new(false);
    let load_lesson = {
        let cur = cur.clone();
        move || {
            let cur = cur.clone();
            spawn_local(async move {
                let r = db()
                    .get::<Vec<Value>>(&format!("lessons?curriculum_id=eq.{}&number=eq.{number}&select=*", enc(&cur)))
                    .await
                    .and_then(|v| v.into_iter().next().ok_or_else(|| "No such lesson".to_string()));
                lesson.set(Some(r));
            })
        }
    };
    let load_items = {
        let cur = cur.clone();
        move || {
            let cur = cur.clone();
            spawn_local(async move {
                items.set(Some(db().get::<Vec<Item>>(&format!("items?curriculum_id=eq.{}&lesson=eq.{number}&select=id,lesson,direction,prompt,answer,accepted_answers,tiles,verification,status,created_by,edited_by&order=id", enc(&cur))).await));
            })
        }
    };
    load_lesson();
    load_items();
    {
        let cur = cur.clone();
        spawn_local(async move { course.set(Some(builder::CourseInfo::load(&cur).await)) });
    }
    let reload = Callback::new({ let f = load_lesson.clone(); move |_| f() });
    let reload_items = Callback::new({ let f = load_items.clone(); move |_| f() });
    let builds = move || ctx.me.with(|m| m.reviews());
    let live_items = Signal::derive(move || items.with(|i| i.as_ref().and_then(|r| r.as_ref().ok()).map(|v| v.iter().filter(|x| x.status != "rejected").count()).unwrap_or(0)));
    let existing = Signal::derive(move || items.with(|i| i.as_ref().and_then(|r| r.as_ref().ok()).map(|v| v.iter().map(|x| (x.direction.clone(), x.prompt.clone())).collect()).unwrap_or_default()));
    view! {
        <p><a href=format!("#/c/{}", enc(&cur))>"‹ " {cur.clone()}</a></p>
        {move || match (lesson.get(), course.get()) {
            (Some(Err(e)), _) | (_, Some(Err(e))) => view! { <p class="error">{e}</p> }.into_any(),
            (Some(Ok(l)), Some(Ok(c))) => {
                let row = StoredValue::new(l.clone());
                let cs = StoredValue::new(c);
                let secs = builder::sections(&l["intro"]);
                let script = l["kind"] == "script";
                let removed = l["removed"].as_bool().unwrap_or(false);
                let edited_by = l["edited_by"].as_str().map(str::to_string);
                let engine = l["generated"].clone();
                let engine_diff = (edited_by.is_some() && engine.is_object()).then(|| {
                    let mut e = builder::Snapshot::of(&l);
                    let now = e.clone();
                    e.sections = builder::sections(&engine);
                    builder::diff(&now, &e).into_iter().filter(|c| !matches!(c, builder::Change::Line(_))).collect::<Vec<_>>()
                }).filter(|d| !d.is_empty());
                let use_engine = {
                    let (cur, engine) = (l["curriculum_id"].as_str().unwrap_or_default().to_string(), engine.clone());
                    move |_| {
                        let (cur, engine) = (cur.clone(), engine.clone());
                        spawn_local(async move {
                            if let Ok(1) = db().patch(&format!("lessons?curriculum_id=eq.{}&number=eq.{number}", enc(&cur)), &json!({ "intro": engine })).await { reload.run(()) }
                        });
                    }
                };
                view! {
                    <h1>{if script { "Script lesson".to_string() } else if l["kind"] == "reading" { format!("Reading unit {}: passage exercises", number - 1000) } else { "Lesson".to_string() }} <span class="muted small">" #" {number}</span></h1>
                    <p class="topic">{l["topic"].as_str().unwrap_or_default().to_string()}</p>
                    <p class="small status-line">
                        {move || {
                            let n = live_items.get();
                            if removed { view! { <span class="badge removed">"Removed"</span> " Hidden from Bahussuta; kept here with its history." }.into_any() }
                            else if n == 0 { view! { <span class="badge pending">"Not in Bahussuta yet"</span> " It appears once it has an exercise." }.into_any() }
                            else { view! { <span class="badge live">"Live in Bahussuta"</span> " Learners get each saved change the next time the course loads online." }.into_any() }
                        }}
                        {edited_by.clone().map(|_| view! { " Last edited by " {ctx.name(&edited_by)} " on " {l["edited_at"].as_str().unwrap_or_default().chars().take(16).collect::<String>().replace('T', " ")} ". Re-running the ingestion engine keeps this version." })}
                        {(l["edited_by"].is_null()).then(|| view! { " Generated by the ingestion engine." })}
                    </p>
                    {move || if editing.get() {
                        view! { <builder::LessonEditor row=row.get_value() course=cs on_done=Callback::new(move |saved: bool| { editing.set(false); if saved { reload.run(()) } }) /> }.into_any()
                    } else {
                        let secs = secs.clone();
                        view! {
                            <section class="panel">
                                <div class="head">
                                    <h2>"Teaching"</h2>
                                    <span class=format!("badge {}", row.with_value(|r| r["intro_status"].as_str().unwrap_or_default().to_string()))>{row.with_value(|r| r["intro_status"].as_str().unwrap_or_default().to_string())}</span>
                                    <span class="spacer"></span>
                                    {builds().then(|| view! { <button class="button primary" on:click=move |_| editing.set(true)>"Edit lesson"</button> })}
                                </div>
                                {if secs.is_empty() { view! { <p class="muted">"No sections yet."</p> }.into_any() } else {
                                    secs.iter().map(|x| view! { <div class="section"><div class="tag">{builder::kind_label(&x.kind)}</div>{builder::section_view(x)}</div> }).collect_view().into_any()
                                }}
                                <NotesReview row ctx on_change=reload />
                            </section>
                        }.into_any()
                    }}
                    {engine_diff.map(|d| view! {
                        <details class="panel">
                            <summary>"The ingestion engine's version of this lesson differs from the live one"</summary>
                            <p class="small muted">"Before: the live version. After: what the engine generated."</p>
                            <div class="changes">{builder::changes_view(d)}</div>
                            {builds().then(|| view! { <button class="button" on:click=use_engine.clone()>"Use the engine's sections"</button> })}
                        </details>
                    })}
                    <p><button class="link small" on:click=move |_| history.update(|h| *h = !*h)>{move || if history.get() { "Hide history" } else { "History: every version, with before and after" }}</button></p>
                    {move || history.get().then(|| view! { <builder::LessonVersions row ctx can_edit=builds() on_change=reload /> })}
                    <h2>"Exercises"</h2>
                    {builds().then(|| view! { <builder::NewExercise course=cs lesson=row existing on_done=reload_items /> })}
                }.into_any()
            }
            _ => view! { <p class="muted">"Loading…"</p> }.into_any(),
        }}
        <div class="chips">
            {[("open", "To review"), ("flag", "Flagged"), ("approved", "Accepted"), ("corrected", "Corrected or written"), ("rejected", "Removed"), ("all", "All")].into_iter().map(|(k, label)| view! {
                <button class=move || if filter.get() == k { "chip on" } else { "chip" } on:click=move |_| filter.set(k.to_string())>{label}</button>
            }).collect_view()}
        </div>
        {move || match items.get() {
            None => view! { <p class="muted">"Loading…"</p> }.into_any(),
            Some(Err(e)) => view! { <p class="error">{e}</p> }.into_any(),
            Some(Ok(list)) => {
                let f = filter.get();
                let shown: Vec<Item> = list.into_iter().filter(|i| match f.as_str() {
                    "open" => i.status == "proposed",
                    "flag" => i.verification["status"] == "flag" && i.status != "rejected",
                    "all" => true,
                    s => i.status == s,
                }).collect();
                if shown.is_empty() {
                    view! { <p class="muted">"Nothing here."</p> }.into_any()
                } else {
                    let on_change = Callback::new(move |n: Item| items.update(|l| {
                        if let Some(Ok(l)) = l {
                            if let Some(x) = l.iter_mut().find(|x| x.id == n.id) {
                                *x = n;
                            }
                        }
                    }));
                    shown.into_iter().map(|i| view! { <ItemCard item=i ctx on_change /> }).collect_view().into_any()
                }
            }
        }}
    }
}

/// Approve or reject the generated teaching notes (scholars review what the engine wrote).
#[component]
fn NotesReview(row: StoredValue<Value>, ctx: Ctx, on_change: Callback<()>) -> impl IntoView {
    let notes = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let (cur, number) = row.with_value(|r| (r["curriculum_id"].as_str().unwrap_or_default().to_string(), r["number"].as_i64().unwrap_or(0)));
    let decide = move |decision: &'static str| {
        let body = json!({ "curriculum_id": cur, "lesson": number, "decision": decision, "notes": Some(notes.get_untracked()).filter(|n| !n.trim().is_empty()) });
        spawn_local(async move {
            match db().post("lesson_reviews", &body).await {
                Ok(()) => on_change.run(()),
                Err(e) => error.set(Some(e)),
            }
        });
    };
    let can = move || ctx.me.with(|m| m.reviews());
    move || can().then(|| {
        let (a, r) = (decide.clone(), decide.clone());
        view! {
            <div class="actions">
                <input class="wide" placeholder="Note for the record (optional)" prop:value=move || notes.get() on:input=move |ev| notes.set(event_target_value(&ev)) />
                <button class="button good" on:click=move |_| a("accept")>"Approve notes"</button>
                <button class="button bad" on:click=move |_| r("reject")>"Reject notes"</button>
                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
            </div>
        }
    })
}

fn review_line(ctx: &Ctx, r: &Value) -> String {
    let who = ctx.name(&r["reviewer"].as_str().map(str::to_string));
    let what = match r["decision"].as_str() { Some("accept") => "accepted", Some("reject") => "rejected", _ => "corrected" };
    let note = r["notes"].as_str().map(|n| format!(": “{n}”")).unwrap_or_default();
    format!("{who} {what}{note}")
}

#[component]
fn HistoryList(rows: RwSignal<Option<Result<Vec<(String, String)>, String>>>) -> impl IntoView {
    move || match rows.get() {
        None => view! { <p class="muted small">"Loading…"</p> }.into_any(),
        Some(Err(e)) => view! { <p class="error">{e}</p> }.into_any(),
        Some(Ok(v)) if v.is_empty() => view! { <p class="muted small">"No reviews or edits yet."</p> }.into_any(),
        Some(Ok(v)) => view! {
            <ul class="history">{v.into_iter().map(|(at, line)| view! { <li><time>{at.chars().take(16).collect::<String>().replace('T', " ")}</time> " " {line}</li> }).collect_view()}</ul>
        }.into_any(),
    }
}

// ------------------------------------------------------------------ an exercise
#[component]
/// `on_change` gets the item as it stands after a review, so the list's filter re-applies.
fn ItemCard(item: Item, ctx: Ctx, on_change: Callback<Item>) -> impl IntoView {
    let it = RwSignal::new(item);
    let editing = RwSignal::new(false);
    let history = RwSignal::new(false);
    let prompt = RwSignal::new(String::new());
    let answer = RwSignal::new(String::new());
    let accepted = RwSignal::new(String::new());
    let notes = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let open_editor = move |_| {
        it.with_untracked(|i| {
            prompt.set(i.prompt.clone());
            answer.set(i.answer.clone());
            accepted.set(i.accepted_answers.iter().filter(|a| **a != i.answer).cloned().collect::<Vec<_>>().join("\n"));
        });
        editing.set(true);
    };
    let decide = move |decision: &'static str| {
        let id = it.with_untracked(|i| i.id.clone());
        let correction = (decision == "correct").then(|| {
            let mut acc: Vec<String> = accepted.get_untracked().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            let a = answer.get_untracked().trim().to_string();
            if !acc.contains(&a) {
                acc.insert(0, a.clone());
            }
            json!({ "prompt": prompt.get_untracked().trim(), "answer": a, "accepted_answers": acc })
        });
        let body = json!({ "item_id": id, "decision": decision, "correction": correction, "notes": Some(notes.get_untracked()).filter(|n| !n.trim().is_empty()) });
        spawn_local(async move {
            match db().post("reviews", &body).await {
                Ok(()) => {
                    editing.set(false);
                    notes.set(String::new());
                    if let Ok(v) = db().get::<Vec<Item>>(&format!("items?id=eq.{}&select=id,lesson,direction,prompt,answer,accepted_answers,tiles,verification,status", enc(&id))).await {
                        if let Some(n) = v.into_iter().next() {
                            it.set(n.clone());
                            on_change.run(n);
                        }
                    }
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };
    let can = move || ctx.me.with(|m| m.reviews());
    view! {
        <article class=move || format!("item {}", it.with(|i| i.status.clone()))>
            {move || {
                let i = it.get();
                let v = &i.verification;
                let checks: Vec<String> = v["checks"].as_array().map(|a| a.iter().filter_map(|c| {
                    let name = c["name"].as_str().or_else(|| c.as_str())?.to_string();
                    let detail = c["detail"].as_str().filter(|d| !d.trim().is_empty()).map(|d| format!(": {d}")).unwrap_or_default();
                    Some(format!("{name}{detail}"))
                }).collect()).unwrap_or_default();
                view! {
                    <div class="meta small muted">
                        <span class="dir">{i.direction.clone()}</span>
                        <span class=format!("badge {}", i.status)>{i.status.clone()}</span>
                        {(v["status"] == "flag").then(|| view! { <span class="badge flag">"flagged"</span> })}
                        <code>{i.id.clone()}</code>
                    </div>
                    <div class="prompt">{i.prompt.clone()}</div>
                    <div class="answer">"→ " {i.answer.clone()}</div>
                    {(i.accepted_answers.iter().filter(|a| **a != i.answer).count() > 0).then(|| view! {
                        <div class="small muted">"Also accepted: " {i.accepted_answers.iter().filter(|a| **a != i.answer).cloned().collect::<Vec<_>>().join(" · ")}</div>
                    })}
                    {(!i.tiles.is_empty()).then(|| view! { <div class="small muted">"Tiles: " {i.tiles.join(" · ")}</div> })}
                    {v["note"].as_str().map(|n| view! { <div class="small">"Engine note: " {n.to_string()}</div> })}
                    {(!checks.is_empty()).then(|| view! { <ul class="checks small">{checks.into_iter().map(|c| view! { <li>{c}</li> }).collect_view()}</ul> })}
                }
            }}
            {move || (can() && editing.get()).then(|| view! {
                <div class="edit stack">
                    <label>"Prompt" <input prop:value=move || prompt.get() on:input=move |ev| prompt.set(event_target_value(&ev)) /></label>
                    <label>"Answer" <input prop:value=move || answer.get() on:input=move |ev| answer.set(event_target_value(&ev)) /></label>
                    <label>"Also accept (one per line)" <textarea rows="3" prop:value=move || accepted.get() on:input=move |ev| accepted.set(event_target_value(&ev))></textarea></label>
                </div>
            })}
            {move || can().then(|| {
                let (d1, d2, d3) = (decide.clone(), decide.clone(), decide.clone());
                view! {
                    <div class="actions">
                        <input class="wide" placeholder="Note (optional)" prop:value=move || notes.get() on:input=move |ev| notes.set(event_target_value(&ev)) />
                        {move || if editing.get() {
                            let d = d1.clone();
                            view! {
                                <button class="button primary" on:click=move |_| d("correct")>"Save correction"</button>
                                <button class="button" on:click=move |_| editing.set(false)>"Cancel"</button>
                            }.into_any()
                        } else {
                            let (a, r) = (d2.clone(), d3.clone());
                            view! {
                                <button class="button good" on:click=move |_| a("accept")>"Accept"</button>
                                <button class="button" on:click=open_editor>"Correct"</button>
                                <button class="button bad" on:click=move |_| r("reject")>"Reject"</button>
                            }.into_any()
                        }}
                        <button class="link small" on:click=move |_| history.update(|h| *h = !*h)>{move || if history.get() { "Hide history" } else { "History" }}</button>
                    </div>
                }
            })}
            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
            {move || history.get().then(|| view! { <ItemHistory id=it.with_untracked(|i| i.id.clone()) ctx /> })}
        </article>
    }
}

#[component]
fn ItemHistory(id: String, ctx: Ctx) -> impl IntoView {
    let rows = RwSignal::new(None);
    spawn_local(async move {
        let r = async {
            let rv = db().get::<Vec<Value>>(&format!("reviews?item_id=eq.{}&order=created_at.desc", enc(&id))).await?;
            let ch = db().get::<Vec<Value>>(&format!("item_history?item_id=eq.{}&order=changed_at.desc", enc(&id))).await?;
            let mut out: Vec<(String, String)> = rv.iter().map(|r| (r["created_at"].as_str().unwrap_or_default().to_string(), review_line(&ctx, r))).collect();
            out.extend(ch.iter().map(|h| {
                let prev = &h["previous"];
                (
                    h["changed_at"].as_str().unwrap_or_default().to_string(),
                    format!("Changed by {}; before: “{}” → “{}” ({})", ctx.name(&h["changed_by"].as_str().map(str::to_string)),
                        prev["prompt"].as_str().unwrap_or_default(), prev["answer"].as_str().unwrap_or_default(), prev["status"].as_str().unwrap_or_default()),
                )
            }));
            out.sort_by(|a, b| b.0.cmp(&a.0));
            Ok::<_, String>(out)
        }
        .await;
        rows.set(Some(r));
    });
    view! { <HistoryList rows /> }
}

// ------------------------------------------------------------------ people
#[component]
fn People(ctx: Ctx) -> impl IntoView {
    let list = RwSignal::new(None::<Result<Vec<Scholar>, String>>);
    let load = move || spawn_local(async move { list.set(Some(db().get::<Vec<Scholar>>("scholars?select=*&order=created_at.desc").await)) });
    load();
    let admin = move || ctx.me.with(|m| m.role() == "admin");
    let me = ctx.me.with_untracked(|m| match m { Me::Ready(_, s) => s.user_id.clone(), _ => String::new() });
    let note = RwSignal::new(None::<String>);
    view! {
        <h1>"People"</h1>
        <ul class="small muted roles">
            <li><b>"blocked"</b>": can sign in and read, but can't change anything, not even their own profile."</li>
            <li><b>"pending"</b>": a new account waiting for approval; can browse like a learner."</li>
            <li><b>"scholar"</b>": reviews exercises and lesson notes, and builds lessons and exercises."</li>
            <li><b>"editor"</b>": also edits languages, texts, curricula, vocabulary and readings, deletes, sets course status, and sees archived courses."</li>
            <li><b>"admin"</b>": also manages accounts and marks courses store-ready. You can't change your own role."</li>
        </ul>
        {move || note.get().map(|n| view! { <p class="error">{n}</p> })}
        {move || match (admin(), list.get()) {
            (false, _) => view! { <p class="error">"Only admins manage accounts."</p> }.into_any(),
            (_, None) => view! { <p class="muted">"Loading…"</p> }.into_any(),
            (_, Some(Err(e))) => view! { <p class="error">{e}</p> }.into_any(),
            (_, Some(Ok(v))) => view! {
                <table class="people">
                    <thead><tr><th>"Name"</th><th>"Affiliation"</th><th>"ORCID iD"</th><th>"Email"</th><th>"Role"</th></tr></thead>
                    <tbody>{v.into_iter().map(|s| {
                        let uid = s.user_id.clone();
                        let mine = uid == me;
                        let change = move |ev: leptos::ev::Event| {
                            let role = event_target_value(&ev);
                            let uid = uid.clone();
                            spawn_local(async move {
                                note.set(match db().patch(&format!("scholars?user_id=eq.{uid}"), &json!({ "role": role })).await {
                                    Ok(1) => None,
                                    Ok(_) => Some("Not allowed.".into()),
                                    Err(e) => Some(e),
                                });
                                load();
                            });
                        };
                        view! {
                            <tr>
                                <td>{s.display_name.clone()}</td>
                                <td>{s.affiliation.clone()}</td>
                                <td>{s.orcid.clone().map(|o| view! { <a href=format!("https://orcid.org/{o}") target="_blank" rel="noopener">{o.clone()}</a> })}</td>
                                <td class="small">{s.email.clone()}</td>
                                <td><select on:change=change disabled=mine title=if mine { "You can't change your own role" } else { "" }>
                                    {["blocked", "pending", "scholar", "editor", "admin"].into_iter().map(|r| view! { <option value=r selected=s.role == r>{r}</option> }).collect_view()}
                                </select></td>
                            </tr>
                        }
                    }).collect_view()}</tbody>
                </table>
            }.into_any(),
        }}
    }
}

#[component]
fn Profile(ctx: Ctx) -> impl IntoView {
    let Me::Ready(_, s) = ctx.me.get_untracked() else { return view! { <p class="muted">"Sign in first."</p> }.into_any() };
    let name = RwSignal::new(s.display_name.clone());
    let affiliation = RwSignal::new(s.affiliation.clone().unwrap_or_default());
    let orcid = RwSignal::new(s.orcid.clone().unwrap_or_default());
    let msg = RwSignal::new(None::<String>);
    let uid = s.user_id.clone();
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let uid = uid.clone();
        let body = json!({
            "display_name": name.get_untracked().trim(),
            "affiliation": Some(affiliation.get_untracked().trim().to_string()).filter(|s| !s.is_empty()),
            "orcid": Some(orcid.get_untracked().trim().to_string()).filter(|s| !s.is_empty()),
        });
        spawn_local(async move {
            msg.set(Some(match db().patch(&format!("scholars?user_id=eq.{uid}"), &body).await { Ok(1) => "Saved.".into(), Ok(_) => "Not saved.".into(), Err(e) => e }));
        });
    };
    view! {
        <section class="panel narrow">
            <h1>"Your profile"</h1>
            <p class="muted">"Role: " {s.role.clone()}</p>
            <form class="stack" on:submit=save>
                <label>"Name" <input required prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                <label>"Affiliation" <input prop:value=move || affiliation.get() on:input=move |ev| affiliation.set(event_target_value(&ev)) /></label>
                <label>"ORCID iD" <input pattern="\\d{4}-\\d{4}-\\d{4}-\\d{3}[\\dX]" prop:value=move || orcid.get() on:input=move |ev| orcid.set(event_target_value(&ev)) /></label>
                <button class="button primary">"Save"</button>
                {move || msg.get().map(|m| view! { <p class="muted">{m}</p> })}
            </form>
        </section>
    }
    .into_any()
}

// ------------------------------------------------------------------ problem reports
/// "Report a problem": a write-only row in Saṅgīti's `reports` table, filed as a GitHub
/// issue by an Action in sangiti (docs/reports.md). It carries the text typed and the page
/// it was sent from, never who sent it.
#[component]
fn Report(route: RwSignal<Route>, open: RwSignal<bool>) -> impl IntoView {
    let here = route.get_untracked();
    let (cur, lesson) = match &here {
        Route::Course(c) => (Some(c.clone()), None),
        Route::Lesson(c, n) => (Some(c.clone()), Some(*n)),
        _ => (None, None),
    };
    let kind = RwSignal::new(if lesson.is_some() { "content" } else { "app" });
    let text = RwSignal::new(String::new());
    let state = RwSignal::new(None::<Result<(), String>>);
    let busy = RwSignal::new(false);
    let hash = web_sys::window().and_then(|w| w.location().hash().ok()).unwrap_or_default();
    let send = Callback::new(move |_: ()| {
        let message: String = text.get_untracked().trim().chars().take(2000).collect();
        if message.is_empty() {
            return;
        }
        busy.set(true);
        let body = json!({
            "id": uuid(), "app": "studio", "app_version": env!("CARGO_PKG_VERSION"), "platform": "web",
            "kind": kind.get_untracked(), "curriculum_id": cur.clone(), "lesson": lesson,
            "screen": hash.trim_start_matches('#'), "message": message,
            "context": { "route": hash.clone() },
        });
        spawn_local(async move {
            state.set(Some(db().post("reports", &body).await));
            busy.set(false);
        });
    });
    let choice = move |k: &'static str, label: &'static str| view! {
        <label class="check"><input type="radio" name="kind" prop:checked=move || kind.get() == k on:change=move |_| kind.set(k) />{label}</label>
    };
    view! {
        <div class="scrim" on:click=move |ev| {
            if ev.target() == ev.current_target() { open.set(false) }
        }>
            <section class="panel dialog" role="dialog" aria-label="Report a problem">
                {move || match state.get() {
                    Some(Ok(())) => view! {
                        <h2>"Thank you"</h2>
                        <p>"Sent. It becomes an issue for the team within a few hours."</p>
                        <button class="button primary" on:click=move |_| open.set(false)>"Close"</button>
                    }.into_any(),
                    _ => view! {
                        <h2>"Report a problem"</h2>
                        {choice("content", "Something in a course is wrong")}
                        {choice("app", "The studio isn't working properly")}
                        {choice("other", "Something else")}
                        <textarea rows="5" maxlength="2000" placeholder="What happened, and what did you expect?"
                            prop:value=move || text.get() on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                        <p class="muted">"Sent with this page's address and nothing about you."</p>
                        {move || state.get().and_then(|r| r.err()).map(|e| view! { <p class="error">{e}</p> })}
                        <div class="actions">
                            <button class="button primary" disabled=move || busy.get() || text.get().trim().is_empty() on:click=move |_| send.run(())>"Send report"</button>
                            <button class="link" on:click=move |_| open.set(false)>"Cancel"</button>
                        </div>
                    }.into_any(),
                }}
            </section>
        </div>
    }
}

fn uuid() -> String {
    let crypto = js_sys::Reflect::get(&js_sys::global(), &"crypto".into()).unwrap_or(wasm_bindgen::JsValue::UNDEFINED);
    js_sys::Reflect::get(&crypto, &"randomUUID".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call0(&crypto).ok())
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| {
            // randomUUID needs a secure context; fall back to a v4 UUID from Math.random.
            let mut h: Vec<u8> = (0..32).map(|_| (js_sys::Math::random() * 16.0) as u8).collect();
            h[12] = 4;
            h[16] = 8 | (h[16] & 3);
            let x: String = h.iter().map(|d| format!("{d:x}")).collect();
            format!("{}-{}-{}-{}-{}", &x[0..8], &x[8..12], &x[12..16], &x[16..20], &x[20..32])
        })
}
