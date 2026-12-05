//! Lesson notes use a small Markdown subset (paragraphs, "- " lists, **bold**, *italic*,
//! {target-language words}),
//! rendered as elements, never as HTML, so what a scholar types can't inject markup. The
//! same subset as the Bahussuta app, so the preview matches what learners see.

use leptos::prelude::*;
use serde_json::Value;

fn inline(text: &str) -> Vec<AnyView> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let bold = rest.find("**");
        let ital = rest.find('*');
        match (bold, ital) {
            (Some(b), _) if Some(b) == ital => {
                if let Some(end) = rest[b + 2..].find("**") {
                    out.push(rest[..b].to_string().into_any());
                    out.push(view! { <b>{rest[b + 2..b + 2 + end].to_string()}</b> }.into_any());
                    rest = &rest[b + 4 + end..];
                    continue;
                }
                out.push(rest.to_string().into_any());
                break;
            }
            (_, Some(i)) => {
                if let Some(end) = rest[i + 1..].find('*') {
                    out.push(rest[..i].to_string().into_any());
                    out.push(view! { <i>{rest[i + 1..i + 1 + end].to_string()}</i> }.into_any());
                    rest = &rest[i + 2 + end..];
                    continue;
                }
                out.push(rest.to_string().into_any());
                break;
            }
            _ => {
                out.push(rest.to_string().into_any());
                break;
            }
        }
    }
    out
}

pub fn markdown(md: &str) -> AnyView {
    // {word} marks target-language text (Bahussuta shows it in the native script); here it
    // reads as italic, like any other cited word.
    let md = md.replace('{', "*").replace('}', "*");
    md.trim()
        .split("\n\n")
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map(|block| {
            let lines: Vec<&str> = block.lines().collect();
            if lines.iter().all(|l| l.trim_start().starts_with("- ")) {
                view! { <ul>{lines.into_iter().map(|l| view! { <li>{inline(l.trim_start().trim_start_matches("- "))}</li> }).collect_view()}</ul> }.into_any()
            } else {
                view! { <p>{inline(&lines.join(" "))}</p> }.into_any()
            }
        })
        .collect_view()
        .into_any()
}

const LABELS: &[(&str, &str)] = &[
    ("nom", "Nominative"), ("voc", "Vocative"), ("acc", "Accusative"), ("ins", "Instrumental"), ("instr", "Instrumental"),
    ("dat", "Dative"), ("abl", "Ablative"), ("gen", "Genitive"), ("loc", "Locative"),
    ("1st", "1st person"), ("2nd", "2nd person"), ("3rd", "3rd person"), ("sg", "Singular"), ("du", "Dual"), ("pl", "Plural"),
    ("masc", "Masculine"), ("fem", "Feminine"), ("neut", "Neuter"),
    ("pres", "Present"), ("pr", "Present"), ("opt", "Optative"), ("imp", "Imperative"), ("impf", "Imperfect"), ("fut", "Future"), ("aor", "Aorist"), ("perf", "Perfect"),
    ("act", "Active"), ("mid", "Middle"), ("pass", "Passive"),
];
pub fn label(v: &str) -> String {
    LABELS.iter().find(|(k, _)| *k == v).map(|(_, l)| l.to_string()).unwrap_or_else(|| v.to_string())
}
fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or_default().to_string()).collect()).unwrap_or_default()
}

/// A paradigm table from lessons.intro.tables.
pub fn table(t: Value) -> impl IntoView {
    let cols = strs(&t["cols"]);
    let rows = strs(&t["rows"]);
    let cells: Vec<Vec<String>> = t["cells"].as_array().map(|r| r.iter().map(strs).collect()).unwrap_or_default();
    view! {
        <figure class="paradigm">
            <figcaption><b>{t["title"].as_str().unwrap_or_default().to_string()}</b> " · " <i>{t["headword"].as_str().unwrap_or_default().to_string()}</i>
                {t["gloss"].as_str().map(|g| format!(" “{g}”"))}</figcaption>
            <table>
                <thead><tr><th></th>{cols.iter().map(|c| view! { <th>{label(c)}</th> }).collect_view()}</tr></thead>
                <tbody>{rows.iter().enumerate().map(|(i, r)| view! {
                    <tr><th>{label(r)}</th>{cells.get(i).cloned().unwrap_or_default().into_iter().map(|c| view! { <td>{if c.is_empty() { "–".to_string() } else { c }}</td> }).collect_view()}</tr>
                }).collect_view()}</tbody>
            </table>
        </figure>
    }
}
